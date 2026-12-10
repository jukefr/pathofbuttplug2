//! Hallmark · scope: app · genre: atmospheric · theme: ribbon (two-in-the-morning, dealt 2/3, seed desktop-haptic-audio-bridge-0a02·dd2e0dab·2026-12-10·r0) · v2.0.0
//! Hallmark · pre-emit critique: P5 H5 E5 S5 R5 V5 · weakest: R, kept one subtle hairline on recessed panels for clarity across 8 themes; cut all nested boxes, tracked-caps pills, and permanent left sidebar
//!
//! Centralized design tokens, native font installation, and machined Ribbon UI controls
//! shared across all 5 Desktop App screens.

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Id,
    Margin, Pos2, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Visuals,
};
use std::sync::Arc;

pub const FONT_SEMIBOLD: &str = "semibold";

/// Centralized colour and surface token block for the Desktop App.
#[derive(Debug, Clone, Copy)]
pub struct DesktopPalette {
    pub dark: bool,
    pub bg: Color32,
    pub chrome_bg: Color32,
    pub surface: Color32,
    pub surface_raised: Color32,
    pub recessed: Color32,
    pub rule: Color32,
    pub edge_light: Color32,
    pub fg: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_fg: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub err_fg: Color32,
}

pub fn desktop_palette(name: &str) -> DesktopPalette {
    match name.trim().to_lowercase().as_str() {
        "trans-pride" => DesktopPalette {
            // Nocturnal slate-indigo canvas with trans-pride sky-blue signal & rose-pink secondary
            dark: true,
            bg: Color32::from_rgb(13, 16, 26),
            chrome_bg: Color32::from_rgb(10, 13, 22),
            surface: Color32::from_rgb(19, 24, 38),
            surface_raised: Color32::from_rgb(28, 35, 54),
            recessed: Color32::from_rgb(9, 12, 20),
            rule: Color32::from_rgb(44, 54, 78),
            edge_light: Color32::from_rgba_unmultiplied(168, 226, 255, 18),
            fg: Color32::from_rgb(242, 245, 252),
            muted: Color32::from_rgb(154, 168, 196),
            accent: Color32::from_rgb(91, 206, 250), // #5BCEFA
            accent_fg: Color32::from_rgb(12, 18, 28),
            ok: Color32::from_rgb(132, 222, 180),
            warn: Color32::from_rgb(245, 169, 184), // #F5A9B8
            err: Color32::from_rgb(244, 118, 146),
            err_fg: Color32::from_rgb(22, 10, 14),
        },
        "tokyo-night" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(17, 19, 28),
            chrome_bg: Color32::from_rgb(13, 15, 23),
            surface: Color32::from_rgb(23, 26, 39),
            surface_raised: Color32::from_rgb(33, 38, 56),
            recessed: Color32::from_rgb(12, 14, 21),
            rule: Color32::from_rgb(47, 54, 80),
            edge_light: Color32::from_rgba_unmultiplied(212, 220, 250, 14),
            fg: Color32::from_rgb(218, 226, 250),
            muted: Color32::from_rgb(142, 154, 192),
            accent: Color32::from_rgb(122, 162, 247),
            accent_fg: Color32::from_rgb(14, 18, 28),
            ok: Color32::from_rgb(148, 212, 114),
            warn: Color32::from_rgb(232, 182, 102),
            err: Color32::from_rgb(247, 118, 142),
            err_fg: Color32::from_rgb(26, 12, 16),
        },
        "catppuccin-mocha" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(20, 20, 32),
            chrome_bg: Color32::from_rgb(16, 16, 26),
            surface: Color32::from_rgb(28, 28, 43),
            surface_raised: Color32::from_rgb(40, 42, 62),
            recessed: Color32::from_rgb(14, 14, 24),
            rule: Color32::from_rgb(60, 64, 88),
            edge_light: Color32::from_rgba_unmultiplied(220, 226, 250, 14),
            fg: Color32::from_rgb(220, 226, 248),
            muted: Color32::from_rgb(152, 160, 188),
            accent: Color32::from_rgb(137, 180, 250),
            accent_fg: Color32::from_rgb(17, 17, 27),
            ok: Color32::from_rgb(166, 227, 161),
            warn: Color32::from_rgb(249, 226, 175),
            err: Color32::from_rgb(243, 139, 168),
            err_fg: Color32::from_rgb(28, 14, 20),
        },
        "dracula" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(27, 29, 38),
            chrome_bg: Color32::from_rgb(22, 23, 31),
            surface: Color32::from_rgb(35, 37, 49),
            surface_raised: Color32::from_rgb(49, 52, 68),
            recessed: Color32::from_rgb(20, 21, 29),
            rule: Color32::from_rgb(68, 74, 102),
            edge_light: Color32::from_rgba_unmultiplied(248, 248, 242, 14),
            fg: Color32::from_rgb(246, 246, 240),
            muted: Color32::from_rgb(162, 172, 206),
            accent: Color32::from_rgb(189, 147, 249),
            accent_fg: Color32::from_rgb(22, 23, 32),
            ok: Color32::from_rgb(98, 236, 138),
            warn: Color32::from_rgb(241, 234, 136),
            err: Color32::from_rgb(252, 108, 118),
            err_fg: Color32::from_rgb(28, 12, 16),
        },
        "gruvbox-dark" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(26, 27, 28),
            chrome_bg: Color32::from_rgb(21, 22, 23),
            surface: Color32::from_rgb(36, 35, 34),
            surface_raised: Color32::from_rgb(50, 47, 44),
            recessed: Color32::from_rgb(20, 20, 20),
            rule: Color32::from_rgb(76, 68, 62),
            edge_light: Color32::from_rgba_unmultiplied(235, 219, 178, 14),
            fg: Color32::from_rgb(236, 222, 184),
            muted: Color32::from_rgb(172, 158, 136),
            accent: Color32::from_rgb(242, 186, 64),
            accent_fg: Color32::from_rgb(26, 24, 20),
            ok: Color32::from_rgb(184, 190, 62),
            warn: Color32::from_rgb(246, 144, 58),
            err: Color32::from_rgb(246, 104, 88),
            err_fg: Color32::from_rgb(28, 14, 12),
        },
        "rose-pine" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(20, 18, 30),
            chrome_bg: Color32::from_rgb(16, 14, 24),
            surface: Color32::from_rgb(28, 26, 42),
            surface_raised: Color32::from_rgb(41, 38, 60),
            recessed: Color32::from_rgb(14, 13, 22),
            rule: Color32::from_rgb(66, 62, 88),
            edge_light: Color32::from_rgba_unmultiplied(235, 228, 250, 14),
            fg: Color32::from_rgb(232, 228, 246),
            muted: Color32::from_rgb(154, 150, 180),
            accent: Color32::from_rgb(235, 188, 186),
            accent_fg: Color32::from_rgb(24, 18, 26),
            ok: Color32::from_rgb(156, 207, 216),
            warn: Color32::from_rgb(246, 193, 119),
            err: Color32::from_rgb(235, 111, 146),
            err_fg: Color32::from_rgb(26, 12, 18),
        },
        "light" => DesktopPalette {
            // Hallmark Ribbon `dawn` warm plaster colourway
            dark: false,
            bg: Color32::from_rgb(247, 245, 240),
            chrome_bg: Color32::from_rgb(241, 238, 231),
            surface: Color32::from_rgb(252, 251, 248),
            surface_raised: Color32::from_rgb(236, 232, 223),
            recessed: Color32::from_rgb(232, 228, 219),
            rule: Color32::from_rgb(212, 207, 196),
            edge_light: Color32::from_rgba_unmultiplied(255, 255, 255, 140),
            fg: Color32::from_rgb(30, 31, 34),
            muted: Color32::from_rgb(104, 102, 96),
            accent: Color32::from_rgb(34, 114, 126),
            accent_fg: Color32::from_rgb(248, 248, 246),
            ok: Color32::from_rgb(28, 126, 76),
            warn: Color32::from_rgb(172, 102, 18),
            err: Color32::from_rgb(194, 48, 60),
            err_fg: Color32::from_rgb(252, 250, 250),
        },
        _ => DesktopPalette {
            // Hallmark Ribbon `two-in-the-morning` colourway:
            // deep blue-black night ground, parchment-ivory ink, single warm lit-amber signal
            dark: true,
            bg: Color32::from_rgb(11, 15, 24),
            chrome_bg: Color32::from_rgb(9, 12, 20),
            surface: Color32::from_rgb(17, 22, 34),
            surface_raised: Color32::from_rgb(25, 32, 48),
            recessed: Color32::from_rgb(8, 11, 18),
            rule: Color32::from_rgb(38, 47, 68),
            edge_light: Color32::from_rgba_unmultiplied(236, 232, 220, 14),
            fg: Color32::from_rgb(236, 233, 224),
            muted: Color32::from_rgb(140, 153, 179),
            accent: Color32::from_rgb(230, 182, 112), // warm lit amber / PoE divine gold
            accent_fg: Color32::from_rgb(28, 20, 10),
            ok: Color32::from_rgb(120, 208, 160),
            warn: Color32::from_rgb(232, 176, 98),
            err: Color32::from_rgb(232, 110, 122),
            err_fg: Color32::from_rgb(26, 11, 14),
        },
    }
}

/// Install crisp native system Regular, Medium/SemiBold, and Monospace fonts once per `egui::Context`
/// (with `egui`'s bundled fonts preserved as fallback so every glyph renders reliably anywhere).
pub fn install_desktop_fonts(ctx: &Context) {
    let flag_id = Id::unique("pob2_desktop_fonts_installed_v1");
    let already = ctx.data(|d| d.get_temp::<bool>(flag_id).unwrap_or(false));
    if already {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(flag_id, true));

    let mut fonts = FontDefinitions::default();

    #[cfg(target_os = "linux")]
    let regular_candidates = [
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
        "/usr/share/fonts/TTF/Inter-Regular.ttf",
        "/usr/share/fonts/inter/Inter-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    #[cfg(target_os = "windows")]
    let regular_candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let regular_candidates: [&str; 0] = [];

    #[cfg(target_os = "linux")]
    let semibold_candidates = [
        "/usr/share/fonts/noto/NotoSans-Medium.ttf",
        "/usr/share/fonts/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/TTF/Inter-SemiBold.ttf",
        "/usr/share/fonts/inter/Inter-SemiBold.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    ];
    #[cfg(target_os = "windows")]
    let semibold_candidates = [
        r"C:\Windows\Fonts\seguisb.ttf",
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
    ];
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let semibold_candidates: [&str; 0] = [];

    #[cfg(target_os = "linux")]
    let mono_candidates = [
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    ];
    #[cfg(target_os = "windows")]
    let mono_candidates = [
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        r"C:\Windows\Fonts\consola.ttf",
    ];
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let mono_candidates: [&str; 0] = [];

    let load_first = |paths: &[&str]| -> Option<Vec<u8>> {
        for p in paths {
            if let Ok(bytes) = std::fs::read(p)
                && !bytes.is_empty()
            {
                return Some(bytes);
            }
        }
        None
    };

    let mut semibold_chain: Vec<String> = Vec::new();
    if let Some(bytes) = load_first(&semibold_candidates) {
        fonts.font_data.insert(
            "ui_semibold".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        semibold_chain.push("ui_semibold".to_owned());
    }

    if let Some(bytes) = load_first(&regular_candidates) {
        fonts.font_data.insert(
            "ui_regular".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui_regular".to_owned());
        semibold_chain.push("ui_regular".to_owned());
    }

    if let Some(bytes) = load_first(&mono_candidates) {
        fonts
            .font_data
            .insert("ui_mono".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "ui_mono".to_owned());
    }

    if let Some(prop_fallbacks) = fonts.families.get(&FontFamily::Proportional).cloned() {
        for name in prop_fallbacks {
            if !semibold_chain.contains(&name) {
                semibold_chain.push(name);
            }
        }
    }
    fonts
        .families
        .insert(FontFamily::Name(FONT_SEMIBOLD.into()), semibold_chain);

    ctx.set_fonts(fonts);
}

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(FONT_SEMIBOLD.into())
}

pub fn text_semibold(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text)
        .font(FontId::new(size, semibold_family()))
        .color(color)
}

pub fn apply_desktop_theme(ctx: &Context, theme_name: &str) -> DesktopPalette {
    install_desktop_fonts(ctx);
    let pal = desktop_palette(theme_name);
    let mut visuals = if pal.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = pal.dark;
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.surface;
    visuals.window_stroke = Stroke::new(1.0, pal.rule);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.faint_bg_color = pal.surface;
    visuals.extreme_bg_color = pal.recessed;
    visuals.text_edit_bg_color = Some(pal.recessed);
    visuals.hyperlink_color = pal.accent;
    visuals.warn_fg_color = pal.warn;
    visuals.error_fg_color = pal.err;
    visuals.override_text_color = Some(pal.fg);
    visuals.weak_text_color = Some(pal.muted);
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;

    visuals.selection.bg_fill = pal
        .accent
        .gamma_multiply(if pal.dark { 0.28 } else { 0.22 });
    visuals.selection.stroke = Stroke::new(1.5, pal.accent);

    // Non-interactive surfaces (labels, slider rails)
    visuals.widgets.noninteractive.bg_fill = pal.recessed;
    visuals.widgets.noninteractive.weak_bg_fill = pal.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.rule.gamma_multiply(0.8));
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.fg);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    // Inactive controls: quiet recessed pill/soft-rect, hairline edge
    visuals.widgets.inactive.bg_fill = pal.surface_raised;
    visuals.widgets.inactive.weak_bg_fill = pal.surface_raised;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.rule);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.fg);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(9);

    // Hovered controls: single signal contrast lift
    visuals.widgets.hovered.bg_fill = pal.surface_raised.blend(pal.accent.gamma_multiply(0.14));
    visuals.widgets.hovered.weak_bg_fill =
        pal.surface_raised.blend(pal.accent.gamma_multiply(0.12));
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent.gamma_multiply(0.7));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, pal.fg);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(9);

    let strong_fg = if pal.dark {
        Color32::from_rgb(248, 246, 240)
    } else {
        Color32::from_rgb(18, 20, 24)
    };
    visuals.widgets.active.bg_fill = pal.surface_raised.blend(pal.accent.gamma_multiply(0.24));
    visuals.widgets.active.weak_bg_fill = pal.surface_raised.blend(pal.accent.gamma_multiply(0.20));
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, pal.accent);
    // egui uses `widgets.active.fg_stroke.color` for `RichText::strong()`.
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, strong_fg);
    visuals.widgets.active.corner_radius = CornerRadius::same(9);

    visuals.widgets.open.bg_fill = pal.surface_raised;
    visuals.widgets.open.weak_bg_fill = pal.surface_raised;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, pal.accent.gamma_multiply(0.75));
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, pal.fg);
    visuals.widgets.open.corner_radius = CornerRadius::same(9);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 9.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.slider_width = 188.0;
    style.spacing.slider_rail_height = 5.0;
    style.spacing.interact_size = egui::vec2(40.0, 24.0);
    style.spacing.combo_height = 240.0;
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(13.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(13.0, semibold_family()),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        FontId::new(18.0, semibold_family()),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );
    ctx.set_global_style(style);

    pal
}

/// Primary elevated panel surface (`--radius-card: 14px`, quiet hairline edge, generous 20px inset).
/// Never nest one `panel_frame` inside another.
pub fn panel_frame(pal: &DesktopPalette) -> Frame {
    Frame::new()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0, pal.rule.gamma_multiply(0.72)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(20, 16))
}

/// Borderless recessed well for compact grouped controls (segmented bar, inline notices, empty states).
pub fn recessed_well(pal: &DesktopPalette) -> Frame {
    Frame::new()
        .fill(pal.recessed)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 10))
}

/// Draw a clean 1px horizontal hairline rule across the current available width.
pub fn hairline(ui: &mut Ui, pal: &DesktopPalette) {
    let w = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [
                Pos2::new(rect.left(), rect.center().y),
                Pos2::new(rect.right(), rect.center().y),
            ],
            Stroke::new(1.0, pal.rule.gamma_multiply(0.75)),
        );
    }
}

/// Draw a clean 1px vertical hairline rule of given height.
pub fn vertical_hairline(ui: &mut Ui, height: f32, pal: &DesktopPalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [
                Pos2::new(rect.center().x, rect.top()),
                Pos2::new(rect.center().x, rect.bottom()),
            ],
            Stroke::new(1.0, pal.rule.gamma_multiply(0.75)),
        );
    }
}

/// Section heading with clear typographic weight hierarchy and optional muted subtitle.
pub fn section_heading(ui: &mut Ui, title: &str, subtitle: &str, pal: &DesktopPalette) {
    ui.label(text_semibold(title, 16.5, pal.fg));
    if !subtitle.is_empty() {
        ui.add_space(2.0);
        ui.label(RichText::new(subtitle).size(12.5).color(pal.muted));
    }
    ui.add_space(8.0);
}

/// Calm sentence-case status indicator with a subtle 7px live dot (no ALL-CAPS bordered pill soup).
pub fn status_indicator(ui: &mut Ui, text: &str, color: Color32, pal: &DesktopPalette) {
    let text_col = if pal.dark { color } else { darken(color, 0.72) };
    let galley = egui::WidgetText::from(text_semibold(text, 12.0, text_col)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let dot_space = 14.0;
    let desired = Vec2::new(galley.size().x + dot_space + 4.0, galley.size().y.max(18.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.circle_filled(Pos2::new(rect.left() + 4.0, rect.center().y), 3.5, color);
        let text_pos = Pos2::new(
            rect.left() + dot_space,
            rect.center().y - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, text_col);
    }
}

/// Subtle soft-tinted inline status tag (sentence case, borderless, quiet).
pub fn soft_tag(ui: &mut Ui, text: &str, color: Color32, pal: &DesktopPalette) {
    let fill = color.gamma_multiply(if pal.dark { 0.16 } else { 0.12 });
    let text_col = if pal.dark { color } else { darken(color, 0.72) };
    let galley = egui::WidgetText::from(text_semibold(text, 11.5, text_col)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let desired = galley.size() + Vec2::new(16.0, 6.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(99), fill);
        let text_pos = rect.center() - galley.size() * 0.5;
        p.galley(text_pos, galley, text_col);
    }
}

/// Primary filled Ribbon pill button (lit amber/accent surface + dark high-contrast ink).
pub fn primary_button(text: &str, pal: &DesktopPalette) -> egui::Button<'static> {
    egui::Button::new(text_semibold(text, 13.0, pal.accent_fg))
        .fill(pal.accent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(99))
        .min_size(Vec2::new(0.0, 34.0))
}

/// Secondary quiet outlined pill button.
pub fn secondary_button(text: &str, pal: &DesktopPalette) -> egui::Button<'static> {
    egui::Button::new(text_semibold(text, 12.5, pal.fg))
        .fill(pal.surface_raised)
        .stroke(Stroke::new(1.0, pal.rule))
        .corner_radius(CornerRadius::same(99))
        .min_size(Vec2::new(0.0, 32.0))
}

/// Quiet ghost/text pill button for low-emphasis actions.
pub fn ghost_button(text: &str, pal: &DesktopPalette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).size(12.5).color(pal.muted))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, pal.rule.gamma_multiply(0.55)))
        .corner_radius(CornerRadius::same(99))
        .min_size(Vec2::new(0.0, 30.0))
}

/// Segmented control item (active = crisp accent fill or raised pill, inactive = transparent).
pub fn segment_button(text: &str, active: bool, pal: &DesktopPalette) -> egui::Button<'static> {
    if active {
        egui::Button::new(text_semibold(text, 12.5, pal.accent_fg))
            .fill(pal.accent)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(99))
            .min_size(Vec2::new(0.0, 28.0))
    } else {
        egui::Button::new(RichText::new(text).size(12.5).color(pal.muted))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(99))
            .min_size(Vec2::new(0.0, 28.0))
    }
}

/// Recessed pill frame holding a row of `segment_button` items.
pub fn segmented_bar(ui: &mut Ui, pal: &DesktopPalette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(pal.recessed)
        .stroke(Stroke::new(1.0, pal.rule.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(99))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.horizontal_wrapped(add_contents);
        });
}

/// Machined Ribbon toggle switch (pill track + sliding circular knob + optional text label).
pub fn toggle_switch(ui: &mut Ui, on: &mut bool, label: &str, pal: &DesktopPalette) -> Response {
    let mut clicked = false;
    let resp = ui
        .horizontal(|ui| {
            let desired = Vec2::new(36.0, 20.0);
            let (rect, mut sw_resp) = ui.allocate_exact_size(desired, Sense::click());
            if sw_resp.clicked() {
                *on = !*on;
                sw_resp.mark_changed();
                clicked = true;
            }
            if ui.is_rect_visible(rect) {
                let how_on = ui.ctx().animate_bool_responsive(sw_resp.id, *on);
                let radius = rect.height() * 0.5;
                let track_fill = if *on {
                    pal.accent
                } else {
                    pal.recessed.blend(pal.surface_raised.gamma_multiply(0.65))
                };
                let track_stroke = if sw_resp.hovered() {
                    Stroke::new(1.2, pal.accent.gamma_multiply(0.85))
                } else if *on {
                    Stroke::NONE
                } else {
                    Stroke::new(1.0, pal.rule)
                };
                let p = ui.painter();
                p.rect_filled(rect, CornerRadius::same(radius as u8), track_fill);
                if track_stroke != Stroke::NONE {
                    p.rect_stroke(
                        rect,
                        CornerRadius::same(radius as u8),
                        track_stroke,
                        StrokeKind::Inside,
                    );
                }
                let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
                let knob_center = Pos2::new(knob_x, rect.center().y);
                let knob_col = if *on { pal.accent_fg } else { pal.fg };
                p.circle_filled(knob_center, radius - 3.0, knob_col);
            }
            if !label.is_empty() {
                let lbl_resp = ui.add(
                    egui::Label::new(RichText::new(label).size(13.0).color(pal.fg))
                        .sense(Sense::click()),
                );
                if lbl_resp.clicked() {
                    *on = !*on;
                    clicked = true;
                }
            }
            sw_resp
        })
        .inner;
    let mut resp = resp;
    if clicked {
        resp.mark_changed();
    }
    resp
}

/// Compact inline switch (no label) for table rows like the Vibrations tier rail.
pub fn compact_switch(ui: &mut Ui, on: &mut bool, pal: &DesktopPalette) -> Response {
    let desired = Vec2::new(30.0, 17.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(resp.id, *on);
        let radius = rect.height() * 0.5;
        let track_fill = if *on { pal.accent } else { pal.recessed };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(radius as u8), track_fill);
        if !*on {
            p.rect_stroke(
                rect,
                CornerRadius::same(radius as u8),
                Stroke::new(1.0, pal.rule),
                StrokeKind::Inside,
            );
        }
        let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let knob_col = if *on { pal.accent_fg } else { pal.muted };
        p.circle_filled(Pos2::new(knob_x, rect.center().y), radius - 2.5, knob_col);
    }
    resp
}

/// Large tabular Ribbon readout column (figure over label, zero nested border boxes).
pub fn stat_figure(ui: &mut Ui, label: &str, value: &str, color: Color32, pal: &DesktopPalette) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(text_semibold(value, 22.0, color));
        ui.label(RichText::new(label).size(11.5).color(pal.muted));
    });
}

/// Path of Exile 2 rarity-inspired tier colors (tuned for legibility on dark & light Ribbon surfaces).
pub fn tier_color(tier: &str, pal: &DesktopPalette) -> Color32 {
    match tier.to_lowercase().as_str() {
        "trash" => pal.muted,
        "normal" => {
            if pal.dark {
                Color32::from_rgb(220, 224, 236)
            } else {
                Color32::from_rgb(70, 76, 88)
            }
        }
        "magic" => Color32::from_rgb(106, 174, 248),
        "rare" => Color32::from_rgb(240, 202, 92),
        "unique" => Color32::from_rgb(236, 146, 78),
        "jackpot" => Color32::from_rgb(245, 110, 158),
        "death" => pal.err,
        "level_up" => pal.ok,
        "whisper" => Color32::from_rgb(186, 144, 242),
        "area_entered" => Color32::from_rgb(104, 204, 218),
        _ => pal.accent,
    }
}

pub fn human_tier_name(tier: &str) -> String {
    match tier {
        "trash" => "Trash".into(),
        "normal" => "Currency".into(),
        "magic" => "Magic".into(),
        "rare" => "Rare".into(),
        "unique" => "Unique".into(),
        "jackpot" => "Jackpot".into(),
        "death" => "Death".into(),
        "level_up" => "Level up".into(),
        "whisper" => "Whisper".into(),
        "area_entered" => "Area entered".into(),
        other => other.replace('_', " "),
    }
}

fn darken(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (c.r() as f32 * factor) as u8,
        (c.g() as f32 * factor) as u8,
        (c.b() as f32 * factor) as u8,
        c.a(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::THEME_NAMES;

    fn relative_luminance(c: Color32) -> f64 {
        fn ch(v: u8) -> f64 {
            let s = v as f64 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn all_desktop_palettes_pass_wcag_aa_contrast() {
        for &name in THEME_NAMES {
            let p = desktop_palette(name);
            let pairs = [
                ("fg/bg", p.fg, p.bg),
                ("fg/surface", p.fg, p.surface),
                ("muted/bg", p.muted, p.bg),
                ("muted/surface", p.muted, p.surface),
                ("accent_fg/accent", p.accent_fg, p.accent),
                ("err_fg/err", p.err_fg, p.err),
            ];
            for (label, fg, bg) in pairs {
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "Desktop palette '{name}' failed WCAG AA on {label}: {ratio:.2}:1"
                );
            }
        }
    }
}
