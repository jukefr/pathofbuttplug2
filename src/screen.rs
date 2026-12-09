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
                .insert(compiled.tier.clone(), count)
                .unwrap_or(0);
            if count > prev {
                newly_detected.push(ScreenMatch {
                    tier: compiled.tier.clone(),
                    label: compiled.label.clone(),
                    visible_boxes: count,
                    new_boxes: count - prev,
                });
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

            // Verify interior rows below top border contain background pixels (text occupies part
            // of the middle, so sample near top/bottom inside the label box at several X positions).
            let inner_y = (y + 3).min(h - 1);
            let sample_xs = [
                start_x + 3,
                start_x + run_w / 4,
                start_x + run_w / 2,
                start_x + (run_w * 3) / 4,
                run_end.saturating_sub(4),
            ];
            let bg_hits = sample_xs
                .iter()
                .filter(|&&sx| {
                    let sx = sx.min(w - 1);
                    let p = &rgb[inner_y * row_stride + sx * 3..inner_y * row_stride + sx * 3 + 3];
                    color_matches(p, rule.bg_rgb, tol.saturating_add(6))
                })
                .count();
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

/// Capture a single RGB24 desktop frame on Linux (`grim` for Wayland wlroots/Hyprland) or Windows (native GDI).
pub fn capture_screen_rgb24() -> Result<(u32, u32, Vec<u8>)> {
    #[cfg(windows)]
    {
        capture_windows_gdi_rgb24()
    }
    #[cfg(target_os = "linux")]
    {
        capture_linux_grim_rgb24()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        bail!("Screen capture is currently supported on Linux (Wayland grim) and Windows (GDI).");
    }
}

#[cfg(target_os = "linux")]
fn capture_linux_grim_rgb24() -> Result<(u32, u32, Vec<u8>)> {
    let output = std::process::Command::new("grim")
        .args(["-t", "ppm", "-"])
        .output()
        .context("Failed to execute `grim` for Linux Wayland screen capture. Install `grim` or use audio/log detection.")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("`grim` screen capture failed: {}", stderr.trim());
    }
    parse_ppm_p6(&output.stdout)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn capture_windows_gdi_rgb24() -> Result<(u32, u32, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
    };

    unsafe {
        let width = GetSystemMetrics(SM_CXSCREEN);
        let height = GetSystemMetrics(SM_CYSCREEN);
        if width <= 0 || height <= 0 {
            bail!("Windows GetSystemMetrics returned invalid screen dimensions {width}x{height}");
        }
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
        let blt_ok = BitBlt(mem_dc, 0, 0, width, height, screen_dc, 0, 0, SRCCOPY);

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
            bail!("Windows GDI screen capture failed (BitBlt/GetDIBits). Ensure PoE2 runs in Borderless Windowed mode.");
        }

        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for px in bgra.chunks_exact(4) {
            rgb.push(px[2]); // R
            rgb.push(px[1]); // G
            rgb.push(px[0]); // B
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
            tokens.push(std::str::from_utf8(&data[start..i]).context("Invalid UTF-8 in PPM header")?);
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
        assert!(detector.inspect_rgb24(w as u32, h as u32, &frame).is_empty());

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
