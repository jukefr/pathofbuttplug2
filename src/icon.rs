#[cfg(any(target_os = "linux", target_os = "windows", test))]
use flate2::Compression;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
use flate2::write::ZlibEncoder;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
use std::io::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub enum TrayStatusKind {
    /// Connected to haptic server with at least one device ready.
    Ready,
    /// Actively playing a vibration pattern right now.
    Vibrating,
    /// Scanning for toys or connecting to server.
    Scanning,
    /// Server connected or idle, but no haptic device connected yet.
    Disconnected,
    /// Error state (e.g. bridge or audio capture error).
    Error,
}

#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
impl TrayStatusKind {
    pub fn accent_rgb(self) -> [u8; 3] {
        match self {
            Self::Ready => [80, 220, 130],         // Emerald green
            Self::Vibrating => [250, 195, 65],     // Radiant divine gold
            Self::Scanning => [90, 190, 255],      // Bright arcane cyan
            Self::Disconnected => [148, 158, 184], // Muted slate
            Self::Error => [242, 95, 110],         // Alert crimson
        }
    }

    pub fn core_rgb(self) -> [u8; 3] {
        match self {
            Self::Ready => [168, 128, 252],
            Self::Vibrating => [255, 110, 180],
            Self::Scanning => [110, 210, 255],
            Self::Disconnected => [130, 124, 160],
            Self::Error => [235, 82, 98],
        }
    }
}

/// Generate a crisp anti-aliased RGBA app/tray icon (`size` x `size`, 4 bytes per pixel).
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub fn render_app_icon_rgba(size: u32, status: TrayStatusKind) -> Vec<u8> {
    let s = size.max(16);
    let mut pixels = vec![0u8; (s * s * 4) as usize];

    let accent = status.accent_rgb();
    let core = status.core_rgb();
    let bg_dark: [f32; 3] = [20.0, 22.0, 34.0];
    let bg_inner: [f32; 3] = [38.0, 34.0, 62.0];
    let ring_gold: [f32; 3] = [accent[0] as f32, accent[1] as f32, accent[2] as f32];
    let core_col: [f32; 3] = [core[0] as f32, core[1] as f32, core[2] as f32];

    let inv_s = 1.0 / (s as f32);
    let aa = (1.6 * inv_s).max(0.015);

    for y in 0..s {
        for x in 0..s {
            // Normalized coordinates in [-1, 1]
            let nx = ((x as f32 + 0.5) * inv_s) * 2.0 - 1.0;
            let ny = ((y as f32 + 0.5) * inv_s) * 2.0 - 1.0;
            let r = (nx * nx + ny * ny).sqrt();

            // Outer circular medallion with subtle bevel
            let outer_alpha = smoothstep(0.96, 0.96 - aa * 2.0, r);
            if outer_alpha <= 0.0 {
                continue;
            }

            // Radial gradient background inside medallion
            let grad = (1.0 - (r / 0.96).clamp(0.0, 1.0)).powf(1.3);
            let mut rgb = [
                lerp(bg_dark[0], bg_inner[0], grad),
                lerp(bg_dark[1], bg_inner[1], grad),
                lerp(bg_dark[2], bg_inner[2], grad),
            ];

            // Outer status ring
            let ring_dist = (r - 0.84).abs();
            let ring_mask = smoothstep(0.085, 0.085 - aa * 1.8, ring_dist);
            blend_rgb(&mut rgb, ring_gold, ring_mask * 0.92);

            // Inner haptic wave arcs on left & right of core orb
            let angle = ny.atan2(nx).abs();
            let in_side_arc = (angle < 0.82) || (angle > std::f32::consts::PI - 0.82);
            if in_side_arc {
                let wave1 = smoothstep(0.055, 0.055 - aa * 1.5, (r - 0.56).abs());
                blend_rgb(&mut rgb, core_col, wave1 * 0.78);

                if matches!(status, TrayStatusKind::Vibrating | TrayStatusKind::Ready) {
                    let wave2 = smoothstep(0.045, 0.045 - aa * 1.5, (r - 0.39).abs());
                    blend_rgb(&mut rgb, [240.0, 232.0, 255.0], wave2 * 0.65);
                }
            }

            // Central faceted diamond/orb glyph (PoE-inspired jewel core)
            let diamond = nx.abs() + ny.abs();
            let core_mask = smoothstep(0.32, 0.32 - aa * 2.0, diamond);
            if core_mask > 0.0 {
                let highlight = (1.0 - ((nx + 0.08).powi(2) + (ny + 0.10).powi(2)).sqrt() * 2.2)
                    .clamp(0.0, 1.0);
                let jewel = [
                    lerp(core_col[0], 255.0, highlight * 0.55),
                    lerp(core_col[1], 248.0, highlight * 0.55),
                    lerp(core_col[2], 255.0, highlight * 0.55),
                ];
                blend_rgb(&mut rgb, jewel, core_mask);
            }

            // Crisp bottom-right status badge dot for immediate taskbar readability
            let bx = nx - 0.56;
            let by = ny - 0.56;
            let br = (bx * bx + by * by).sqrt();
            let badge_border = smoothstep(0.30, 0.30 - aa * 2.0, br);
            if badge_border > 0.0 {
                blend_rgb(&mut rgb, [14.0, 16.0, 24.0], badge_border);
                let badge_fill = smoothstep(0.22, 0.22 - aa * 2.0, br);
                blend_rgb(&mut rgb, ring_gold, badge_fill);
            }

            let idx = ((y * s + x) * 4) as usize;
            pixels[idx] = rgb[0].clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = rgb[1].clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = rgb[2].clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = (outer_alpha * 255.0).clamp(0.0, 255.0) as u8;
        }
    }

    pixels
}

/// Convert RGBA8 pixels to ARGB32 big-endian bytes (used by Linux StatusNotifierItem / `ksni`).
#[cfg(any(all(target_os = "linux", feature = "desktop"), test))]
pub fn rgba_to_argb32_be(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for chunk in rgba.as_chunks::<4>().0 {
        out.push(chunk[3]); // A
        out.push(chunk[0]); // R
        out.push(chunk[1]); // G
        out.push(chunk[2]); // B
    }
    out
}

/// Encode raw RGBA8 pixels into a standards-compliant PNG byte buffer (using `flate2`).
#[cfg(any(target_os = "linux", target_os = "windows", test))]
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), (width * height * 4) as usize);

    let mut png = Vec::with_capacity(rgba.len() / 2 + 128);
    // PNG signature
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    // IHDR chunk
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type: RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    write_png_chunk(&mut png, b"IHDR", &ihdr);

    // Filtered scanlines (filter byte 0 = None per row)
    let row_bytes = (width * 4) as usize;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for row in 0..height as usize {
        raw.push(0);
        let start = row * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    let _ = encoder.write_all(&raw);
    let compressed = encoder.finish().unwrap_or_default();
    write_png_chunk(&mut png, b"IDAT", &compressed);

    // IEND chunk
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}

/// Encode raw RGBA8 pixels into a Windows `.ico` container wrapping an embedded PNG image.
/// Supported natively on Windows Vista/10/11 for Start Menu and taskbar shortcuts.
#[cfg(any(target_os = "windows", test))]
pub fn encode_rgba_ico(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert!(
        (1..=256).contains(&width) && (1..=256).contains(&height),
        "ICO dimensions must be in 1..=256"
    );
    let png = encode_rgba_png(width, height, rgba);
    let mut ico = Vec::with_capacity(22 + png.len());
    // ICONDIR (6 bytes): reserved=0, type=1 (ICO), count=1
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY (16 bytes): width/height (0 means 256), color_count=0, reserved=0,
    // planes=1, bit_count=32, bytes_in_res, image_offset=22
    ico.push(if width >= 256 { 0 } else { width as u8 });
    ico.push(if height >= 256 { 0 } else { height as u8 });
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&png);
    ico
}

#[cfg(any(target_os = "linux", target_os = "windows", test))]
fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32_png(chunk_type, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

#[cfg(any(target_os = "linux", target_os = "windows", test))]
fn crc32_png(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
fn blend_rgb(dst: &mut [f32; 3], src: [f32; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    dst[0] = dst[0] * (1.0 - a) + src[0] * a;
    dst[1] = dst[1] * (1.0 - a) + src[1] * a;
    dst[2] = dst[2] * (1.0 - a) + src[2] * a;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_distinct_status_icons_and_argb_conversion() {
        let ready = render_app_icon_rgba(32, TrayStatusKind::Ready);
        let err = render_app_icon_rgba(32, TrayStatusKind::Error);
        assert_eq!(ready.len(), 32 * 32 * 4);
        assert_ne!(ready, err, "distinct status icons must differ visually");

        let argb = rgba_to_argb32_be(&[10, 20, 30, 255]);
        assert_eq!(argb, vec![255, 10, 20, 30]);
    }

    #[test]
    fn encodes_valid_png_with_expected_header_and_dimensions() {
        let rgba = render_app_icon_rgba(64, TrayStatusKind::Ready);
        let png = encode_rgba_png(64, 64, &rgba);
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
        let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
        assert_eq!((w, h), (64, 64));
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn encodes_valid_windows_ico_wrapping_256px_png() {
        let rgba = render_app_icon_rgba(256, TrayStatusKind::Ready);
        let ico = encode_rgba_ico(256, 256, &rgba);
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!((ico[6], ico[7]), (0, 0)); // 0 denotes 256px in ICO header
        let img_len = u32::from_le_bytes([ico[14], ico[15], ico[16], ico[17]]) as usize;
        let img_off = u32::from_le_bytes([ico[18], ico[19], ico[20], ico[21]]) as usize;
        assert_eq!(img_off, 22);
        assert_eq!(img_len + 22, ico.len());
        assert_eq!(&ico[22..30], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }
}
