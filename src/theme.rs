use ratatui::style::Color;

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub muted: Color,
    pub accent: Color,
    pub ok: Color,
    pub warn: Color,
    pub err: Color,
    pub border: Color,
    pub selected_bg: Color,
    pub selected_fg: Color,
    pub selected_accent: Color,
    pub selected_muted: Color,
}

pub const THEME_NAMES: &[&str] = &[
    "adaptive",
    "trans-pride",
    "tokyo-night",
    "catppuccin-mocha",
    "dracula",
    "gruvbox-dark",
    "rose-pine",
    "light",
];

pub fn resolve_theme(name: &str) -> Theme {
    match name.trim().to_lowercase().as_str() {
        "trans-pride" => Theme {
            bg: Color::Rgb(17, 19, 30),
            fg: Color::Rgb(242, 245, 252),
            muted: Color::Rgb(158, 170, 196),
            accent: Color::Rgb(91, 206, 250),
            ok: Color::Rgb(146, 224, 186),
            warn: Color::Rgb(245, 169, 184),
            err: Color::Rgb(250, 130, 152),
            border: Color::Rgb(62, 74, 102),
            selected_bg: Color::Rgb(36, 46, 72),
            selected_fg: Color::Rgb(250, 252, 255),
            selected_accent: Color::Rgb(138, 222, 255),
            selected_muted: Color::Rgb(200, 212, 236),
        },
        "tokyo-night" => Theme {
            bg: Color::Rgb(26, 27, 38),
            fg: Color::Rgb(192, 202, 245),
            muted: Color::Rgb(138, 148, 189),
            accent: Color::Rgb(122, 162, 247),
            ok: Color::Rgb(158, 206, 106),
            warn: Color::Rgb(224, 175, 104),
            err: Color::Rgb(247, 118, 142),
            border: Color::Rgb(65, 72, 104),
            selected_bg: Color::Rgb(46, 56, 92),
            selected_fg: Color::Rgb(236, 241, 255),
            selected_accent: Color::Rgb(158, 206, 255),
            selected_muted: Color::Rgb(186, 198, 232),
        },
        "catppuccin-mocha" => Theme {
            bg: Color::Rgb(30, 30, 46),
            fg: Color::Rgb(205, 214, 244),
            muted: Color::Rgb(147, 153, 178),
            accent: Color::Rgb(137, 180, 250),
            ok: Color::Rgb(166, 227, 161),
            warn: Color::Rgb(249, 226, 175),
            err: Color::Rgb(243, 139, 168),
            border: Color::Rgb(88, 91, 112),
            selected_bg: Color::Rgb(54, 58, 79),
            selected_fg: Color::Rgb(239, 241, 245),
            selected_accent: Color::Rgb(166, 209, 255),
            selected_muted: Color::Rgb(198, 208, 245),
        },
        "dracula" => Theme {
            bg: Color::Rgb(40, 42, 54),
            fg: Color::Rgb(248, 248, 242),
            muted: Color::Rgb(158, 168, 204),
            accent: Color::Rgb(189, 147, 249),
            ok: Color::Rgb(80, 250, 123),
            warn: Color::Rgb(241, 250, 140),
            err: Color::Rgb(255, 110, 110),
            border: Color::Rgb(98, 114, 164),
            selected_bg: Color::Rgb(68, 71, 90),
            selected_fg: Color::Rgb(255, 255, 255),
            selected_accent: Color::Rgb(210, 180, 255),
            selected_muted: Color::Rgb(212, 216, 236),
        },
        "gruvbox-dark" => Theme {
            bg: Color::Rgb(40, 40, 40),
            fg: Color::Rgb(235, 219, 178),
            muted: Color::Rgb(168, 153, 132),
            accent: Color::Rgb(250, 189, 47),
            ok: Color::Rgb(184, 187, 38),
            warn: Color::Rgb(254, 128, 25),
            err: Color::Rgb(254, 112, 92),
            border: Color::Rgb(102, 92, 84),
            selected_bg: Color::Rgb(70, 64, 59),
            selected_fg: Color::Rgb(251, 241, 199),
            selected_accent: Color::Rgb(250, 205, 86),
            selected_muted: Color::Rgb(213, 196, 161),
        },
        "rose-pine" => Theme {
            bg: Color::Rgb(25, 23, 36),
            fg: Color::Rgb(224, 222, 244),
            muted: Color::Rgb(144, 140, 170),
            accent: Color::Rgb(196, 167, 231),
            ok: Color::Rgb(156, 207, 216),
            warn: Color::Rgb(246, 193, 119),
            err: Color::Rgb(235, 111, 146),
            border: Color::Rgb(82, 79, 103),
            selected_bg: Color::Rgb(54, 49, 77),
            selected_fg: Color::Rgb(245, 243, 255),
            selected_accent: Color::Rgb(216, 194, 245),
            selected_muted: Color::Rgb(198, 194, 224),
        },
        "light" => Theme {
            bg: Color::Rgb(248, 249, 252),
            fg: Color::Rgb(28, 32, 42),
            muted: Color::Rgb(82, 90, 108),
            accent: Color::Rgb(26, 86, 219),
            ok: Color::Rgb(18, 114, 54),
            warn: Color::Rgb(148, 86, 0),
            err: Color::Rgb(185, 28, 28),
            border: Color::Rgb(188, 196, 210),
            selected_bg: Color::Rgb(214, 226, 248),
            selected_fg: Color::Rgb(16, 22, 34),
            selected_accent: Color::Rgb(18, 66, 180),
            selected_muted: Color::Rgb(54, 64, 84),
        },
        _ => Theme {
            // Adaptive respects native terminal colors while keeping explicit high-contrast selection tokens.
            bg: Color::Reset,
            fg: Color::Reset,
            muted: Color::Gray,
            accent: Color::LightCyan,
            ok: Color::LightGreen,
            warn: Color::LightYellow,
            err: Color::LightRed,
            border: Color::DarkGray,
            selected_bg: Color::Blue,
            selected_fg: Color::White,
            selected_accent: Color::LightYellow,
            selected_muted: Color::White,
        },
    }
}

pub fn next_theme(current: &str) -> &'static str {
    let idx = THEME_NAMES
        .iter()
        .position(|&n| n.eq_ignore_ascii_case(current))
        .unwrap_or(0);
    THEME_NAMES[(idx + 1) % THEME_NAMES.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_rgb_dark_terminal(color: Color, is_bg: bool) -> (u8, u8, u8) {
        match color {
            Color::Rgb(r, g, b) => (r, g, b),
            Color::Reset => {
                if is_bg {
                    (20, 22, 28)
                } else {
                    (230, 234, 240)
                }
            }
            Color::Black => (20, 22, 28),
            Color::White => (245, 247, 250),
            Color::Gray => (168, 174, 186),
            Color::DarkGray => (92, 98, 110),
            Color::Blue => (36, 72, 138),
            Color::LightCyan => (116, 224, 240),
            Color::LightGreen => (134, 232, 148),
            Color::LightYellow => (250, 224, 128),
            Color::LightRed => (252, 128, 136),
            _ => (200, 200, 200),
        }
    }

    fn relative_luminance((r, g, b): (u8, u8, u8)) -> f64 {
        fn channel(v: u8) -> f64 {
            let s = (v as f64) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }

    fn contrast_ratio(fg: Color, bg: Color) -> f64 {
        let l1 = relative_luminance(to_rgb_dark_terminal(fg, false));
        let l2 = relative_luminance(to_rgb_dark_terminal(bg, true));
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn all_themes_pass_wcag_aa_contrast_on_normal_and_selected_rows() {
        for &name in THEME_NAMES {
            let theme = resolve_theme(name);
            let pairs = [
                ("fg/bg", theme.fg, theme.bg),
                ("muted/bg", theme.muted, theme.bg),
                ("accent/bg", theme.accent, theme.bg),
                ("ok/bg", theme.ok, theme.bg),
                ("warn/bg", theme.warn, theme.bg),
                ("err/bg", theme.err, theme.bg),
                (
                    "selected_fg/selected_bg",
                    theme.selected_fg,
                    theme.selected_bg,
                ),
                (
                    "selected_accent/selected_bg",
                    theme.selected_accent,
                    theme.selected_bg,
                ),
                (
                    "selected_muted/selected_bg",
                    theme.selected_muted,
                    theme.selected_bg,
                ),
            ];
            for (label, fg, bg) in pairs {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "Theme '{name}' pair {label} failed WCAG AA contrast: {ratio:.2}:1 (< 4.5:1)"
                );
            }
        }
    }
}
