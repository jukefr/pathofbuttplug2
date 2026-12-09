use crate::config::{AppConfig, ScreenColorRule};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenMatch {
    pub tier: String,
    pub label: String,
    pub visible_boxes: usize,
    pub new_boxes: usize,
}

#[derive(Debug, Clone)]
struct CompiledColorRule {
    tier: String,
    label: String,
    priority: u8,
    rule: ScreenColorRule,
}

/// Pure-Rust silent loot-label box detector matching Path of Exile 2 loot filter
/// `SetBorderColor` + `SetBackgroundColor` rectangles on captured RGB24 frames.
///
/// Tracks persistent box counts per tier so an unpicked item remaining on screen
/// triggers once on appearance (or when another item of the same tier drops),
/// rather than spamming on every captured frame.
pub struct ScreenColorDetector {
    rules: Vec<CompiledColorRule>,
    previous_counts: BTreeMap<String, usize>,
    drop_streaks: BTreeMap<String, u8>,
}

impl ScreenColorDetector {
    pub fn from_config(config: &AppConfig) -> Self {
        let mut rules: Vec<CompiledColorRule> = config
            .tiers
            .iter()
            .filter_map(|(tier, profile)| {
                profile.screen_color.clone().map(|rule| CompiledColorRule {
                    tier: tier.clone(),
                    label: profile.label.clone(),
                    priority: profile.priority,
                    rule,
                })
            })
            .collect();
        rules.sort_by_key(|a| std::cmp::Reverse(a.priority));
        Self {
            rules,
            previous_counts: BTreeMap::new(),
            drop_streaks: BTreeMap::new(),
        }
    }

    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    /// Inspect a packed RGB24 frame (`width * height * 3` bytes) and return newly appeared tier drops.
    pub fn inspect_rgb24(&mut self, width: u32, height: u32, rgb: &[u8]) -> Vec<ScreenMatch> {
        let w = width as usize;
        let h = height as usize;
        if w == 0 || h == 0 || rgb.len() < w * h * 3 {
            return Vec::new();
        }

        let mut newly_detected = Vec::new();

        for compiled in &self.rules {
            let count = count_loot_boxes(w, h, rgb, &compiled.rule);
            let prev = self
                .previous_counts
                .get(&compiled.tier)
                .copied()
                .unwrap_or(0);
            if count > prev {
                self.previous_counts.insert(compiled.tier.clone(), count);
                self.drop_streaks.insert(compiled.tier.clone(), 0);
                newly_detected.push(ScreenMatch {
                    tier: compiled.tier.clone(),
                    label: compiled.label.clone(),
                    visible_boxes: count,
                    new_boxes: count - prev,
                });
            } else if count == prev {
                self.drop_streaks.insert(compiled.tier.clone(), 0);
            } else {
                // 1-frame occlusion hysteresis: wait 2 consecutive lower frames before dropping
                // previous_counts so a single-frame spell/tooltip covering a label does not
                // falsely re-trigger the same item on the ground.
                let streak = self.drop_streaks.entry(compiled.tier.clone()).or_insert(0);
                *streak = streak.saturating_add(1);
                if *streak >= 2 {
                    self.previous_counts.insert(compiled.tier.clone(), count);
                    *streak = 0;
                }
            }
        }

        newly_detected
    }
}

#[inline]
fn color_matches(pixel: &[u8], target: [u8; 3], tol: u8) -> bool {
    let dr = pixel[0].abs_diff(target[0]);
    let dg = pixel[1].abs_diff(target[1]);
    let db = pixel[2].abs_diff(target[2]);
    dr <= tol && dg <= tol && db <= tol
}

/// Detect distinct loot-label rectangles defined by a horizontal top border run of `border_rgb`,
/// interior rows containing `bg_rgb`, and a matching horizontal bottom border run.
fn count_loot_boxes(w: usize, h: usize, rgb: &[u8], rule: &ScreenColorRule) -> usize {
    let min_w = (rule.min_width as usize).max(12);
    let min_h = (rule.min_height as usize).max(8);
    let max_h = (min_h * 8).min(140);
    let tol = rule.tolerance;

    if w < min_w || h < min_h + 2 {
        return 0;
    }

    let mut boxes: Vec<(usize, usize, usize, usize)> = Vec::new();
    let row_stride = w * 3;

    // Step vertically by 1 px on top border scan; skip already claimed box regions.
    for y in 0..h.saturating_sub(min_h) {
        let row = &rgb[y * row_stride..(y + 1) * row_stride];
        let mut x = 0usize;
        while x + min_w <= w {
            if !color_matches(&row[x * 3..x * 3 + 3], rule.border_rgb, tol) {
                x += 1;
                continue;
            }

            // Measure horizontal border run length (allow 1-px anti-alias gap).
            let start_x = x;
            let mut end_x = x;
            let mut misses = 0usize;
            while end_x < w {
                if color_matches(&row[end_x * 3..end_x * 3 + 3], rule.border_rgb, tol) {
                    misses = 0;
                } else {
                    misses += 1;
                    if misses > 1 {
                        break;
                    }
                }
                end_x += 1;
            }
            let run_end = end_x.saturating_sub(misses);
            let run_w = run_end.saturating_sub(start_x);
            x = run_end.max(start_x + 1);

            if run_w < min_w {
                continue;
            }

            // Skip if this top edge sits inside or overlaps an already-recorded box.
            if boxes.iter().any(|&(bx0, by0, bx1, by1)| {
                start_x < bx1 && run_end > bx0 && y >= by0 && y <= by1 + 2
            }) {
                continue;
            }

            // Verify interior rows below top border contain background pixels.
            // Check both y+2 and y+3 (plus left/right padding) so tall SetFontSize 45 item text
            // or 2px HiDPI borders never break background verification.
            let sample_xs = [
                start_x + 2,
                start_x + run_w / 4,
                start_x + run_w / 2,
                start_x + (run_w * 3) / 4,
                run_end.saturating_sub(3),
            ];
            let bg_tol = tol.saturating_add(6);
            let bg_hits = [2usize, 3usize]
                .into_iter()
                .map(|dy| {
                    let iy = (y + dy).min(h - 1);
                    sample_xs
                        .iter()
                        .filter(|&&sx| {
                            let sx = sx.min(w - 1);
                            let p = &rgb[iy * row_stride + sx * 3..iy * row_stride + sx * 3 + 3];
                            color_matches(p, rule.bg_rgb, bg_tol)
                        })
                        .count()
                })
                .max()
                .unwrap_or(0);
            if bg_hits < 3 {
                continue;
            }

            // Find matching bottom border between [y + min_h, y + max_h].
            let search_max_y = (y + max_h).min(h - 1);
            let mut bottom_y = None;
            for cy in (y + min_h)..=search_max_y {
                let border_hits = sample_xs
                    .iter()
                    .filter(|&&sx| {
                        let sx = sx.min(w - 1);
                        let p = &rgb[cy * row_stride + sx * 3..cy * row_stride + sx * 3 + 3];
                        color_matches(p, rule.border_rgb, tol)
                    })
                    .count();
                if border_hits >= 4 {
                    bottom_y = Some(cy);
                    break;
                }
            }

            if let Some(by) = bottom_y {
                boxes.push((start_x, y, run_end, by));
            }
        }
    }

    boxes.len()
}

/// Capture a single RGB24 desktop frame on Linux (`grim` on Wayland or `import` on X11) or Windows (DPI-aware GDI).
/// Returns `Ok(None)` if `shutdown_rx` fires while waiting for capture so shutdown never hangs.
pub async fn capture_screen_rgb24(
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<Option<(u32, u32, Vec<u8>)>> {
    if *shutdown_rx.borrow() {
        return Ok(None);
    }

    #[cfg(windows)]
    {
        let mut task = tokio::task::spawn_blocking(capture_windows_gdi_rgb24);
        tokio::select! {
            res = &mut task => {
                let frame = res
                    .map_err(|e| anyhow::anyhow!("screen capture worker failed: {e}"))??;
                Ok(Some(frame))
            }
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    return Ok(None);
                }
                let frame = task
                    .await
                    .map_err(|e| anyhow::anyhow!("screen capture worker failed: {e}"))??;
                Ok(Some(frame))
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        capture_linux_screen_rgb24(shutdown_rx).await
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        bail!(
            "Screen capture is currently supported on Linux (Wayland grim / X11 import) and Windows (GDI)."
        );
    }
}

#[cfg(target_os = "linux")]
async fn capture_linux_screen_rgb24(
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<Option<(u32, u32, Vec<u8>)>> {
    use std::process::Stdio;
    use tokio::process::Command;
    use tokio::time::{Duration, sleep};

    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let has_x11 = std::env::var_os("DISPLAY").is_some();

    let candidates: Vec<(&str, &[&str])> = if has_wayland {
        let mut v: Vec<(&str, &[&str])> = vec![("grim", &["-t", "ppm", "-"])];
        if has_x11 {
            v.push(("import", &["-window", "root", "ppm:-"]));
        }
        v
    } else {
        vec![
            ("import", &["-window", "root", "ppm:-"]),
            ("grim", &["-t", "ppm", "-"]),
        ]
    };

    let mut errors = Vec::new();
    for (cmd, args) in candidates {
        if *shutdown_rx.borrow() {
            return Ok(None);
        }
        let child = match Command::new(cmd)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(c) => c,
            Err(err) => {
                errors.push(format!("{cmd}: {err}"));
                continue;
            }
        };

        let wait_fut = child.wait_with_output();
        tokio::pin!(wait_fut);

        tokio::select! {
            out_res = &mut wait_fut => {
                match out_res {
                    Ok(output) if output.status.success() => {
                        return parse_ppm_p6(&output.stdout).map(Some);
                    }
                    Ok(output) => {
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        errors.push(format!("{cmd}: {}", stderr.trim()));
                    }
                    Err(err) => {
                        errors.push(format!("{cmd}: {err}"));
                    }
                }
            }
            _ = sleep(Duration::from_secs(3)) => {
                errors.push(format!("{cmd}: timed out after 3s"));
            }
            res = shutdown_rx.changed() => {
                if res.is_err() || *shutdown_rx.borrow() {
                    return Ok(None);
                }
            }
        }
    }

    bail!(
        "Linux screen capture failed (install `grim` for wlroots Wayland or ImageMagick `import` for X11): {}",
        errors.join("; ")
    )
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn ensure_windows_dpi_aware() {
    use std::sync::Once;
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;

    static DPI_INIT: Once = Once::new();
    DPI_INIT.call_once(|| unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            let _ = SetProcessDPIAware();
        }
    });
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn resolve_windows_capture_rect() -> Result<(i32, i32, i32, i32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetSystemMetrics, GetWindowRect, IsIconic, SM_CXSCREEN, SM_CXVIRTUALSCREEN,
        SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    unsafe {
        // Prefer capturing Path of Exile 2's exact window bounds (works on secondary monitors & scans faster).
        let title: Vec<u16> = "Path of Exile 2\0".encode_utf16().collect();
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if !hwnd.is_null() && IsIconic(hwnd) == 0 {
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut rect) != 0 {
                let w = rect.right - rect.left;
                let h = rect.bottom - rect.top;
                if w >= 320 && h >= 200 {
                    return Ok((rect.left, rect.top, w, h));
                }
            }
        }

        // Fall back to virtual desktop (multi-monitor) or primary monitor physical dimensions.
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw > 0 && vh > 0 {
            return Ok((vx, vy, vw, vh));
        }

        let width = GetSystemMetrics(SM_CXSCREEN);
        let height = GetSystemMetrics(SM_CYSCREEN);
        if width <= 0 || height <= 0 {
            bail!("Windows GetSystemMetrics returned invalid screen dimensions {width}x{height}");
        }
        Ok((0, 0, width, height))
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn capture_windows_gdi_rgb24() -> Result<(u32, u32, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };

    ensure_windows_dpi_aware();
    let (origin_x, origin_y, width, height) = resolve_windows_capture_rect()?;

    unsafe {
        let w = width as u32;
        let h = height as u32;

        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            bail!("Windows GetDC failed");
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            bail!("Windows CreateCompatibleDC failed");
        }
        let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
        if bitmap.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            bail!("Windows CreateCompatibleBitmap failed");
        }

        let old_obj = SelectObject(mem_dc, bitmap.cast());
        let blt_ok = BitBlt(
            mem_dc, 0, 0, width, height, screen_dc, origin_x, origin_y, SRCCOPY,
        );

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            ..Default::default()
        };

        let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = if blt_ok != 0 {
            GetDIBits(
                mem_dc,
                bitmap,
                0,
                h,
                bgra.as_mut_ptr().cast(),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        SelectObject(mem_dc, old_obj);
        DeleteObject(bitmap.cast());
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);

        if blt_ok == 0 || lines == 0 {
            bail!(
                "Windows GDI screen capture failed (BitBlt/GetDIBits). Ensure PoE2 runs in Borderless Windowed mode."
            );
        }

        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for &[b, g, r, _] in bgra.as_chunks::<4>().0 {
            rgb.push(r);
            rgb.push(g);
            rgb.push(b);
        }
        Ok((w, h, rgb))
    }
}

/// Parse binary Netpbm P6 (`P6\n<width> <height>\n<maxval>\n<RGB24 bytes>`) cleanly.
#[allow(dead_code)]
pub fn parse_ppm_p6(data: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut i = 0usize;
    let mut tokens = Vec::with_capacity(4);

    while tokens.len() < 4 && i < data.len() {
        while i < data.len() && data[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < data.len() && data[i] == b'#' {
            while i < data.len() && data[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < data.len() && !data[i].is_ascii_whitespace() {
            i += 1;
        }
        if start < i {
            tokens
                .push(std::str::from_utf8(&data[start..i]).context("Invalid UTF-8 in PPM header")?);
        }
    }

    if tokens.len() < 4 || tokens[0] != "P6" {
        bail!("Expected binary P6 PPM image");
    }
    let width: u32 = tokens[1].parse().context("Invalid PPM width")?;
    let height: u32 = tokens[2].parse().context("Invalid PPM height")?;
    let maxval: u32 = tokens[3].parse().context("Invalid PPM maxval")?;
    if maxval != 255 {
        bail!("Unsupported PPM maxval {maxval} (expected 255)");
    }

    // Exactly one whitespace byte separates maxval from raw pixel payload.
    if i < data.len() && data[i].is_ascii_whitespace() {
        i += 1;
    }

    let expected = (width as usize) * (height as usize) * 3;
    if data.len().saturating_sub(i) < expected {
        bail!(
            "Truncated PPM pixel payload: expected {expected} bytes, got {}",
            data.len().saturating_sub(i)
        );
    }

    Ok((width, height, data[i..i + expected].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn draw_box(
        buf: &mut [u8],
        w: usize,
        x0: usize,
        y0: usize,
        bw: usize,
        bh: usize,
        border: [u8; 3],
        bg: [u8; 3],
    ) {
        for y in y0..(y0 + bh) {
            for x in x0..(x0 + bw) {
                let is_border = y == y0 || y == y0 + bh - 1 || x == x0 || x == x0 + bw - 1;
                let color = if is_border { border } else { bg };
                let idx = (y * w + x) * 3;
                buf[idx..idx + 3].copy_from_slice(&color);
            }
        }
    }

    #[test]
    fn detects_new_loot_label_and_debounces_persistent_label() {
        let cfg = AppConfig::default();
        let mut detector = ScreenColorDetector::from_config(&cfg);
        let jackpot = cfg.tiers["jackpot"].screen_color.as_ref().unwrap();

        let (w, h) = (320usize, 200usize);
        let mut frame = vec![20u8; w * h * 3];

        // Frame 1: no loot on ground.
        assert!(
            detector
                .inspect_rgb24(w as u32, h as u32, &frame)
                .is_empty()
        );

        // Frame 2: Divine Orb drops (1 jackpot label box).
        draw_box(
            &mut frame,
            w,
            60,
            40,
            90,
            26,
            jackpot.border_rgb,
            jackpot.bg_rgb,
        );
        let m1 = detector.inspect_rgb24(w as u32, h as u32, &frame);
        assert_eq!(m1.len(), 1);
        assert_eq!(m1[0].tier, "jackpot");
        assert_eq!(m1[0].visible_boxes, 1);
        assert_eq!(m1[0].new_boxes, 1);

        // Frame 3: same item still sitting on ground -> must NOT re-trigger!
        let m2 = detector.inspect_rgb24(w as u32, h as u32, &frame);
        assert!(m2.is_empty());

        // Frame 4: a SECOND jackpot item drops -> count increases 1 -> 2, triggers once!
        draw_box(
            &mut frame,
            w,
            180,
            110,
            85,
            24,
            jackpot.border_rgb,
            jackpot.bg_rgb,
        );
        let m3 = detector.inspect_rgb24(w as u32, h as u32, &frame);
        assert_eq!(m3.len(), 1);
        assert_eq!(m3[0].visible_boxes, 2);
        assert_eq!(m3[0].new_boxes, 1);
    }

    #[test]
    fn ignores_single_frame_occlusion_flicker_and_detects_tall_font_label() {
        let cfg = AppConfig::default();
        let mut detector = ScreenColorDetector::from_config(&cfg);
        let jackpot = cfg.tiers["jackpot"].screen_color.as_ref().unwrap();

        let (w, h) = (320usize, 200usize);
        let empty = vec![20u8; w * h * 3];
        let mut with_box = empty.clone();
        draw_box(
            &mut with_box,
            w,
            60,
            40,
            100,
            26,
            jackpot.border_rgb,
            jackpot.bg_rgb,
        );
        // Simulate tall SetFontSize 45 red text starting at row y+3 across the middle of the box.
        for x in 72..148 {
            let idx = ((40 + 3) * w + x) * 3;
            with_box[idx..idx + 3].copy_from_slice(&[200, 10, 10]);
        }

        // Frame 1: tall-font box detected cleanly via y+2 padding row.
        assert_eq!(
            detector.inspect_rgb24(w as u32, h as u32, &with_box).len(),
            1
        );

        // Frame 2: monster spell occludes box for 1 single frame -> count drops to 0.
        assert!(
            detector
                .inspect_rgb24(w as u32, h as u32, &empty)
                .is_empty()
        );

        // Frame 3: box reappears immediately -> must NOT re-trigger due to 1-frame hysteresis!
        assert!(
            detector
                .inspect_rgb24(w as u32, h as u32, &with_box)
                .is_empty(),
            "1-frame occlusion must not falsely re-trigger same unpicked label"
        );

        // Frames 4 & 5: player actually picks up the item (gone for 2 consecutive frames).
        assert!(
            detector
                .inspect_rgb24(w as u32, h as u32, &empty)
                .is_empty()
        );
        assert!(
            detector
                .inspect_rgb24(w as u32, h as u32, &empty)
                .is_empty()
        );

        // Frame 6: a genuinely new jackpot drops -> triggers cleanly!
        assert_eq!(
            detector.inspect_rgb24(w as u32, h as u32, &with_box).len(),
            1
        );
    }

    #[test]
    fn parses_ppm_p6_header_with_comments() {
        let mut ppm = b"P6\n# grim capture\n2 2\n255\n".to_vec();
        ppm.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 10, 20, 30]);
        let (w, h, rgb) = parse_ppm_p6(&ppm).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(rgb.len(), 12);
        assert_eq!(&rgb[0..3], &[255, 0, 0]);
        assert_eq!(&rgb[9..12], &[10, 20, 30]);
    }
}
