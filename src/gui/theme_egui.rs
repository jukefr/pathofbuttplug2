//! Hallmark · scope: app · genre: playful · theme: overprint (trans-flag passes on midnight-stock & cotton-white, inspired by Grindset/apps/jukebox) · v2.0.0
//! Hallmark · pre-emit critique: P5 H5 E5 S5 R5 V5 · 0px square screenprint register, 2px ink borders, 4px structural bars, embedded Anybody 900 Expanded + Archivo 400/600, Pass-1 trans sky-blue (#5BCEFA) and Pass-2 trans bubblegum-pink (#F5A9B8) with true multiply/screen overprint overlap plates and press-direct hover pass-swaps.
//!
//! Centralized Overprint design tokens, embedded SIL OFL typography, and square screenprint UI
//! primitives shared across all 5 Desktop App screens.

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Id,
    Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Visuals,
};
use std::sync::Arc;

pub const FONT_DISPLAY: &str = "display";
pub const FONT_SEMIBOLD: &str = "semibold";
pub const KOFI_URL: &str = "https://ko-fi.com/cmoswipe";

/// Open a verified `https://` URL in the user's default OS browser without spawning a console window.
pub fn open_external_url(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

const ANYBODY_BLACK_TTF: &[u8] = include_bytes!("../../assets/fonts/Anybody-ExpandedBlack.ttf");
const ARCHIVO_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Archivo-Regular.ttf");
const ARCHIVO_SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Archivo-SemiBold.ttf");

/// Header band ink pass for Overprint bill cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderPass {
    /// Pass 1 fill (Trans Sky Blue #5BCEFA on default/light stocks).
    Pass1,
    /// Pass 2 fill (Trans Bubblegum Pink #F5A9B8 on default/light stocks).
    Pass2,
    /// Quiet card stock with a crisp 4px Pass-1 Sky Blue top bar.
    RuleBar,
    /// Quiet card stock with a crisp 4px Pass-2 Bubblegum Pink top bar.
    RuleBarPass2,
}

/// Centralized Overprint colour and surface token block for the Desktop App.
#[derive(Debug, Clone, Copy)]
pub struct DesktopPalette {
    pub dark: bool,
    pub bg: Color32,
    pub chrome_bg: Color32,
    pub surface: Color32,
    pub surface_raised: Color32,
    pub recessed: Color32,
    pub rule: Color32,
    pub ink: Color32,
    pub fg: Color32,
    pub muted: Color32,
    /// Pass 1 primary screenprint ink (Trans Sky Blue `#5BCEFA` on Overprint stocks).
    pub accent: Color32,
    pub accent_fg: Color32,
    /// Pass 2 secondary screenprint ink (Trans Bubblegum Pink `#F5A9B8` on Overprint stocks).
    pub pass2: Color32,
    pub pass2_fg: Color32,
    /// True overprint overlap tint where Pass 1 and Pass 2 cross (periwinkle multiply on light,
    /// luminous lilac-white screen on dark). Never used as a text background.
    pub mix: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub err_fg: Color32,
}

pub fn desktop_palette(name: &str) -> DesktopPalette {
    match name.trim().to_lowercase().as_str() {
        "light" => DesktopPalette {
            // Overprint `cotton-white` stock — Trans Sky Blue (#5BCEFA) + Bubblegum Pink (#F5A9B8)
            // multiplying to periwinkle (#5789B5), matching Grindset/apps/jukebox light tokens.
            dark: false,
            bg: Color32::from_rgb(243, 245, 249),
            chrome_bg: Color32::from_rgb(243, 245, 249),
            surface: Color32::from_rgb(250, 252, 255),
            surface_raised: Color32::from_rgb(232, 236, 243),
            recessed: Color32::from_rgb(220, 226, 236),
            rule: Color32::from_rgb(180, 187, 203),
            ink: Color32::from_rgb(28, 29, 40),
            fg: Color32::from_rgb(28, 29, 40),
            muted: Color32::from_rgb(84, 89, 108),
            accent: Color32::from_rgb(91, 206, 250), // #5BCEFA
            accent_fg: Color32::from_rgb(24, 25, 36),
            pass2: Color32::from_rgb(245, 169, 184), // #F5A9B8
            pass2_fg: Color32::from_rgb(24, 25, 36),
            mix: Color32::from_rgb(87, 137, 181), // #5789B5 multiply overlap
            ok: Color32::from_rgb(18, 108, 82),
            warn: Color32::from_rgb(136, 74, 8),
            err: Color32::from_rgb(176, 32, 56),
            err_fg: Color32::from_rgb(250, 252, 255),
        },
        "trans-pride" => DesktopPalette {
            // Overprint `midnight-stock` Pink-Lead variant: Pass 1 Bubblegum Pink (#F5A9B8),
            // Pass 2 Sky Blue (#5BCEFA), screen overlap (#F9EEFE).
            dark: true,
            bg: Color32::from_rgb(21, 22, 33),
            chrome_bg: Color32::from_rgb(21, 22, 33),
            surface: Color32::from_rgb(31, 32, 48),
            surface_raised: Color32::from_rgb(42, 44, 64),
            recessed: Color32::from_rgb(14, 15, 24),
            rule: Color32::from_rgb(72, 75, 102),
            ink: Color32::from_rgb(245, 247, 252),
            fg: Color32::from_rgb(247, 249, 253),
            muted: Color32::from_rgb(172, 178, 202),
            accent: Color32::from_rgb(245, 169, 184), // #F5A9B8 pink lead
            accent_fg: Color32::from_rgb(20, 21, 33),
            pass2: Color32::from_rgb(91, 206, 250), // #5BCEFA sky blue
            pass2_fg: Color32::from_rgb(20, 21, 33),
            mix: Color32::from_rgb(249, 238, 254), // #F9EEFE screen overlap
            ok: Color32::from_rgb(112, 224, 184),
            warn: Color32::from_rgb(242, 202, 108),
            err: Color32::from_rgb(245, 124, 144),
            err_fg: Color32::from_rgb(20, 14, 22),
        },
        "tokyo-night" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(18, 20, 30),
            chrome_bg: Color32::from_rgb(18, 20, 30),
            surface: Color32::from_rgb(26, 29, 44),
            surface_raised: Color32::from_rgb(37, 42, 62),
            recessed: Color32::from_rgb(13, 14, 22),
            rule: Color32::from_rgb(62, 70, 102),
            ink: Color32::from_rgb(220, 228, 252),
            fg: Color32::from_rgb(224, 232, 255),
            muted: Color32::from_rgb(154, 166, 204),
            accent: Color32::from_rgb(122, 162, 247),
            accent_fg: Color32::from_rgb(16, 18, 28),
            pass2: Color32::from_rgb(247, 154, 192),
            pass2_fg: Color32::from_rgb(16, 18, 28),
            mix: Color32::from_rgb(232, 236, 255),
            ok: Color32::from_rgb(148, 212, 114),
            warn: Color32::from_rgb(232, 182, 102),
            err: Color32::from_rgb(247, 118, 142),
            err_fg: Color32::from_rgb(22, 12, 16),
        },
        "catppuccin-mocha" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(22, 22, 34),
            chrome_bg: Color32::from_rgb(22, 22, 34),
            surface: Color32::from_rgb(30, 30, 46),
            surface_raised: Color32::from_rgb(43, 45, 66),
            recessed: Color32::from_rgb(15, 15, 25),
            rule: Color32::from_rgb(72, 76, 106),
            ink: Color32::from_rgb(224, 230, 250),
            fg: Color32::from_rgb(226, 232, 252),
            muted: Color32::from_rgb(162, 170, 200),
            accent: Color32::from_rgb(137, 220, 235),
            accent_fg: Color32::from_rgb(17, 17, 27),
            pass2: Color32::from_rgb(245, 194, 231),
            pass2_fg: Color32::from_rgb(17, 17, 27),
            mix: Color32::from_rgb(244, 240, 255),
            ok: Color32::from_rgb(166, 227, 161),
            warn: Color32::from_rgb(249, 226, 175),
            err: Color32::from_rgb(243, 139, 168),
            err_fg: Color32::from_rgb(24, 14, 20),
        },
        "dracula" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(28, 30, 40),
            chrome_bg: Color32::from_rgb(28, 30, 40),
            surface: Color32::from_rgb(38, 40, 54),
            surface_raised: Color32::from_rgb(52, 55, 74),
            recessed: Color32::from_rgb(20, 21, 30),
            rule: Color32::from_rgb(80, 86, 118),
            ink: Color32::from_rgb(248, 248, 242),
            fg: Color32::from_rgb(248, 248, 242),
            muted: Color32::from_rgb(172, 182, 216),
            accent: Color32::from_rgb(139, 233, 253),
            accent_fg: Color32::from_rgb(22, 23, 32),
            pass2: Color32::from_rgb(255, 148, 208),
            pass2_fg: Color32::from_rgb(22, 23, 32),
            mix: Color32::from_rgb(246, 242, 255),
            ok: Color32::from_rgb(98, 236, 138),
            warn: Color32::from_rgb(241, 234, 136),
            err: Color32::from_rgb(252, 108, 118),
            err_fg: Color32::from_rgb(24, 12, 16),
        },
        "gruvbox-dark" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(28, 28, 28),
            chrome_bg: Color32::from_rgb(28, 28, 28),
            surface: Color32::from_rgb(39, 37, 36),
            surface_raised: Color32::from_rgb(54, 50, 46),
            recessed: Color32::from_rgb(20, 20, 20),
            rule: Color32::from_rgb(92, 82, 74),
            ink: Color32::from_rgb(238, 224, 186),
            fg: Color32::from_rgb(238, 224, 186),
            muted: Color32::from_rgb(178, 164, 142),
            accent: Color32::from_rgb(131, 192, 168),
            accent_fg: Color32::from_rgb(24, 22, 20),
            pass2: Color32::from_rgb(242, 174, 82),
            pass2_fg: Color32::from_rgb(24, 22, 20),
            mix: Color32::from_rgb(242, 234, 214),
            ok: Color32::from_rgb(184, 190, 62),
            warn: Color32::from_rgb(246, 144, 58),
            err: Color32::from_rgb(246, 104, 88),
            err_fg: Color32::from_rgb(24, 14, 12),
        },
        "rose-pine" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(22, 20, 34),
            chrome_bg: Color32::from_rgb(22, 20, 34),
            surface: Color32::from_rgb(31, 29, 48),
            surface_raised: Color32::from_rgb(44, 41, 66),
            recessed: Color32::from_rgb(15, 14, 24),
            rule: Color32::from_rgb(76, 72, 104),
            ink: Color32::from_rgb(236, 232, 250),
            fg: Color32::from_rgb(236, 232, 250),
            muted: Color32::from_rgb(164, 160, 192),
            accent: Color32::from_rgb(156, 207, 216),
            accent_fg: Color32::from_rgb(22, 18, 28),
            pass2: Color32::from_rgb(235, 188, 186),
            pass2_fg: Color32::from_rgb(22, 18, 28),
            mix: Color32::from_rgb(246, 240, 248),
            ok: Color32::from_rgb(156, 207, 216),
            warn: Color32::from_rgb(246, 193, 119),
            err: Color32::from_rgb(235, 111, 146),
            err_fg: Color32::from_rgb(24, 12, 18),
        },
        _ => DesktopPalette {
            // Default (`adaptive`): Overprint `midnight-stock` — Trans Sky Blue (#5BCEFA) Pass 1 +
            // Trans Bubblegum Pink (#F5A9B8) Pass 2 + Crisp Cotton-White ink (#F7F9FD) on deep
            // midnight stock (#151621), screening to luminous lilac-white (#F9EEFE) where passes cross.
            dark: true,
            bg: Color32::from_rgb(21, 22, 33),
            chrome_bg: Color32::from_rgb(21, 22, 33),
            surface: Color32::from_rgb(31, 32, 48),
            surface_raised: Color32::from_rgb(42, 44, 64),
            recessed: Color32::from_rgb(14, 15, 24),
            rule: Color32::from_rgb(72, 75, 102),
            ink: Color32::from_rgb(245, 247, 252),
            fg: Color32::from_rgb(247, 249, 253),
            muted: Color32::from_rgb(172, 178, 202),
            accent: Color32::from_rgb(91, 206, 250), // #5BCEFA Trans Sky Blue
            accent_fg: Color32::from_rgb(20, 21, 33),
            pass2: Color32::from_rgb(245, 169, 184), // #F5A9B8 Trans Bubblegum Pink
            pass2_fg: Color32::from_rgb(20, 21, 33),
            mix: Color32::from_rgb(249, 238, 254), // #F9EEFE Screen Overprint overlap
            ok: Color32::from_rgb(112, 224, 184),
            warn: Color32::from_rgb(242, 202, 108),
            err: Color32::from_rgb(245, 124, 144),
            err_fg: Color32::from_rgb(20, 14, 22),
        },
    }
}

/// Install the bundled Overprint SIL OFL fonts (Anybody 900 Expanded, Archivo 400, Archivo 600)
/// plus native system Monospace (with `egui`'s bundled fallbacks) once per `egui::Context`.
pub fn install_desktop_fonts(ctx: &Context) {
    let flag_id = Id::unique("pob2_overprint_fonts_installed_v2");
    let already = ctx.data(|d| d.get_temp::<bool>(flag_id).unwrap_or(false));
    if already {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(flag_id, true));

    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "anybody_black".to_owned(),
        Arc::new(FontData::from_static(ANYBODY_BLACK_TTF)),
    );
    fonts.font_data.insert(
        "archivo_regular".to_owned(),
        Arc::new(FontData::from_static(ARCHIVO_REGULAR_TTF)),
    );
    fonts.font_data.insert(
        "archivo_semibold".to_owned(),
        Arc::new(FontData::from_static(ARCHIVO_SEMIBOLD_TTF)),
    );

    #[cfg(target_os = "linux")]
    let mono_candidates = [
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf",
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

    if let Some(bytes) = mono_candidates
        .iter()
        .find_map(|path| std::fs::read(path).ok())
    {
        fonts
            .font_data
            .insert("ui_mono".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "ui_mono".to_owned());
    }

    let existing_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let mut prop_chain = vec!["archivo_regular".to_owned()];
    for f in &existing_prop {
        if !prop_chain.contains(f) {
            prop_chain.push(f.clone());
        }
    }
    fonts
        .families
        .insert(FontFamily::Proportional, prop_chain.clone());

    let mut semibold_chain = vec!["archivo_semibold".to_owned(), "archivo_regular".to_owned()];
    for f in &existing_prop {
        if !semibold_chain.contains(f) {
            semibold_chain.push(f.clone());
        }
    }
    fonts
        .families
        .insert(FontFamily::Name(FONT_SEMIBOLD.into()), semibold_chain);

    let mut display_chain = vec![
        "anybody_black".to_owned(),
        "archivo_semibold".to_owned(),
        "archivo_regular".to_owned(),
    ];
    for f in &existing_prop {
        if !display_chain.contains(f) {
            display_chain.push(f.clone());
        }
    }
    fonts
        .families
        .insert(FontFamily::Name(FONT_DISPLAY.into()), display_chain);

    ctx.set_fonts(fonts);
}

pub fn display_family() -> FontFamily {
    FontFamily::Name(FONT_DISPLAY.into())
}

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(FONT_SEMIBOLD.into())
}

/// Wide heavy Anybody 900 Expanded display text (all-caps poster voice).
pub fn text_display(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text)
        .font(FontId::new(size, display_family()))
        .color(color)
}

/// Crisp Archivo 600 SemiBold UI text.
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
    visuals.window_stroke = Stroke::new(2.0, pal.ink);
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.faint_bg_color = pal.surface;
    visuals.extreme_bg_color = pal.recessed;
    visuals.text_edit_bg_color = Some(pal.recessed);
    visuals.hyperlink_color = if pal.dark {
        pal.accent
    } else {
        Color32::from_rgb(20, 88, 148)
    };
    visuals.warn_fg_color = pal.warn;
    visuals.error_fg_color = pal.err;
    visuals.override_text_color = Some(pal.fg);
    visuals.weak_text_color = Some(pal.muted);
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.65 };

    visuals.selection.bg_fill = pal.accent;
    visuals.selection.stroke = Stroke::new(1.5, pal.ink);

    // Non-interactive surfaces (labels, slider rails): 0px sharp register
    visuals.widgets.noninteractive.bg_fill = pal.recessed;
    visuals.widgets.noninteractive.weak_bg_fill = pal.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.rule);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.fg);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::ZERO;

    // Inactive controls: flat square with crisp ink edge
    visuals.widgets.inactive.bg_fill = pal.surface_raised;
    visuals.widgets.inactive.weak_bg_fill = pal.surface_raised;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.5, pal.ink.gamma_multiply(0.72));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.2, pal.fg);
    visuals.widgets.inactive.corner_radius = CornerRadius::ZERO;

    // Hovered controls: press-direct border snap (high contrast on all stocks)
    visuals.widgets.hovered.bg_fill = pal.surface_raised;
    visuals.widgets.hovered.weak_bg_fill = pal.surface_raised;
    visuals.widgets.hovered.bg_stroke = Stroke::new(2.0, pal.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, pal.fg);
    visuals.widgets.hovered.corner_radius = CornerRadius::ZERO;

    visuals.widgets.active.bg_fill = pal.surface_raised;
    visuals.widgets.active.weak_bg_fill = pal.surface_raised;
    visuals.widgets.active.bg_stroke = Stroke::new(2.0, pal.pass2);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, pal.fg);
    visuals.widgets.active.corner_radius = CornerRadius::ZERO;

    visuals.widgets.open.bg_fill = pal.surface;
    visuals.widgets.open.weak_bg_fill = pal.surface;
    visuals.widgets.open.bg_stroke = Stroke::new(2.0, pal.ink);
    visuals.widgets.open.fg_stroke = Stroke::new(1.5, pal.fg);
    visuals.widgets.open.corner_radius = CornerRadius::ZERO;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 9.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.slider_width = 180.0;
    style.spacing.slider_rail_height = 6.0;
    style.spacing.interact_size = egui::vec2(40.0, 24.0);
    style.spacing.combo_height = 240.0;
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(13.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(12.5, semibold_family()),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        FontId::new(17.0, display_family()),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );
    ctx.set_global_style(style);

    pal
}

/// Full-bleed Overprint bill card with an edge-to-edge screenprint header band (`Pass1`, `Pass2`,
/// `RuleBar`, or `RuleBarPass2`), separated from the body cleanly.
/// When `with_overprint_plates` is true, paints Jukebox's crossing two-pass print plates behind
/// the bottom-right corner with the authentic `pal.mix` overlap strip where they intersect.
pub fn bill_panel<S>(
    ui: &mut Ui,
    pal: &DesktopPalette,
    header_pass: HeaderPass,
    with_overprint_plates: bool,
    ctx: &mut S,
    header_ui: impl FnOnce(&mut Ui, Color32, &mut S),
    body_ui: impl FnOnce(&mut Ui, &mut S),
) {
    // Reserve background shape slots before drawing the bill so crossing overprint plates sit cleanly behind it.
    let bg_plate_p1 = with_overprint_plates.then(|| ui.painter().add(egui::Shape::Noop));
    let bg_plate_p2 = with_overprint_plates.then(|| ui.painter().add(egui::Shape::Noop));
    let bg_plate_mix = with_overprint_plates.then(|| ui.painter().add(egui::Shape::Noop));

    let resp = Frame::new()
        .fill(pal.surface)
        .stroke(Stroke::new(2.0, pal.ink))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;

            match header_pass {
                HeaderPass::Pass1 | HeaderPass::Pass2 => {
                    let (band_bg, band_fg) = match header_pass {
                        HeaderPass::Pass1 => (pal.accent, pal.accent_fg),
                        HeaderPass::Pass2 => (pal.pass2, pal.pass2_fg),
                        HeaderPass::RuleBar | HeaderPass::RuleBarPass2 => unreachable!(),
                    };
                    Frame::new()
                        .fill(band_bg)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::ZERO)
                        .inner_margin(Margin::symmetric(18, 11))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            header_ui(ui, band_fg, ctx);
                        });
                    // 2px crisp ink divider below header band
                    let w = ui.available_width().max(1.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 2.0), Sense::hover());
                    if ui.is_rect_visible(r) {
                        ui.painter().rect_filled(r, CornerRadius::ZERO, pal.ink);
                    }
                }
                HeaderPass::RuleBar | HeaderPass::RuleBarPass2 => {
                    // 4px top structural bar inside the top edge + clean quiet header strip
                    let bar_col = if header_pass == HeaderPass::RuleBarPass2 {
                        pal.pass2
                    } else {
                        pal.accent
                    };
                    let w = ui.available_width().max(1.0);
                    let (bar_r, _) = ui.allocate_exact_size(Vec2::new(w, 4.0), Sense::hover());
                    if ui.is_rect_visible(bar_r) {
                        ui.painter().rect_filled(bar_r, CornerRadius::ZERO, bar_col);
                    }
                    Frame::new()
                        .fill(pal.surface)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::ZERO)
                        .inner_margin(Margin::symmetric(18, 11))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            header_ui(ui, pal.fg, ctx);
                        });
                    let w = ui.available_width().max(1.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
                    if ui.is_rect_visible(r) {
                        ui.painter().rect_filled(r, CornerRadius::ZERO, pal.rule);
                    }
                }
            }

            Frame::new()
                .fill(pal.surface)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(Margin::symmetric(18, 16))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 10.0;
                    body_ui(ui, ctx);
                });
        });

    if let (Some(i1), Some(i2), Some(im)) = (bg_plate_p1, bg_plate_p2, bg_plate_mix) {
        let card = resp.response.rect;
        // Crossing Overprint print plates peeking past the right & bottom edges:
        // Pass-1 (Sky Blue) projects right by 7px, Pass-2 (Bubblegum Pink) projects down by 7px,
        // and the vertical spine where both passes physically cross prints `pal.mix`!
        let p1_rect = Rect::from_min_max(
            Pos2::new(card.right() - 1.0, card.top() + 8.0),
            Pos2::new(card.right() + 7.0, card.bottom() + 2.0),
        );
        let p2_rect = Rect::from_min_max(
            Pos2::new(card.left() + 8.0, card.bottom() - 1.0),
            Pos2::new(card.right() + 2.0, card.bottom() + 7.0),
        );
        let mix_rect = Rect::from_min_max(
            Pos2::new(card.right() - 1.0, card.bottom() - 1.0),
            Pos2::new(card.right() + 7.0, card.bottom() + 7.0),
        );
        let painter = ui.painter();
        painter.set(
            i1,
            egui::Shape::rect_filled(p1_rect, CornerRadius::ZERO, pal.accent),
        );
        painter.set(
            i2,
            egui::Shape::rect_filled(p2_rect, CornerRadius::ZERO, pal.pass2),
        );
        painter.set(
            im,
            egui::Shape::rect_filled(mix_rect, CornerRadius::ZERO, pal.mix),
        );
    }
}

/// Square recessed slot well (0px radius, crisp 1px rule) for inline callouts and empty states.
pub fn recessed_well(pal: &DesktopPalette) -> Frame {
    Frame::new()
        .fill(pal.recessed)
        .stroke(Stroke::new(1.0, pal.rule))
        .corner_radius(CornerRadius::ZERO)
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
            Stroke::new(1.0, pal.rule),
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
            Stroke::new(1.0, pal.rule),
        );
    }
}

/// Square Overprint status badge with an 8x8 square live dot (inspired by Jukebox `.conn`).
pub fn status_indicator(ui: &mut Ui, text: &str, color: Color32, pal: &DesktopPalette) {
    let text_col = if pal.dark { color } else { pal.fg };
    let galley = egui::WidgetText::from(text_semibold(text, 11.5, text_col)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let desired = Vec2::new(galley.size().x + 26.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if pal.dark { pal.recessed } else { pal.surface };
        p.rect_filled(rect, CornerRadius::ZERO, bg);
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, pal.ink.gamma_multiply(0.75)),
            StrokeKind::Inside,
        );
        let dot = Rect::from_center_size(
            Pos2::new(rect.left() + 10.0, rect.center().y),
            Vec2::splat(7.0),
        );
        p.rect_filled(dot, CornerRadius::ZERO, color);
        let text_pos = Pos2::new(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5);
        p.galley(text_pos, galley, text_col);
    }
}

/// Status badge styled to sit directly on top of a Pass-1 / Pass-2 colored header band.
pub fn band_status_chip(ui: &mut Ui, text: &str, dot_color: Color32, pal: &DesktopPalette) {
    let galley = egui::WidgetText::from(text_semibold(text, 11.5, pal.fg)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let desired = Vec2::new(galley.size().x + 26.0, 24.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, pal.surface);
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.5, pal.ink),
            StrokeKind::Inside,
        );
        let dot = Rect::from_center_size(
            Pos2::new(rect.left() + 10.0, rect.center().y),
            Vec2::splat(7.0),
        );
        p.rect_filled(dot, CornerRadius::ZERO, dot_color);
        let text_pos = Pos2::new(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5);
        p.galley(text_pos, galley, pal.fg);
    }
}

/// Crisp square inline tag (`0px` radius, `1px` ink border, soft pass tint).
pub fn soft_tag(ui: &mut Ui, text: &str, color: Color32, pal: &DesktopPalette) {
    let fill = color.gamma_multiply(if pal.dark { 0.20 } else { 0.16 });
    let text_col = if pal.dark { color } else { pal.fg };
    let galley = egui::WidgetText::from(text_semibold(text, 11.0, text_col)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let desired = galley.size() + Vec2::new(14.0, 6.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, fill);
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, color.gamma_multiply(0.75)),
            StrokeKind::Inside,
        );
        let text_pos = rect.center() - galley.size() * 0.5;
        p.galley(text_pos, galley, text_col);
    }
}

/// Press-direct Overprint primary button: Pass-1 Trans Sky Blue fill, 2px ink border, 0px square.
/// Snaps instantly to Pass-2 Trans Bubblegum Pink on hover (just like Jukebox).
pub fn primary_button(text: &str, pal: &DesktopPalette) -> OverprintButton {
    OverprintButton {
        label: text.to_owned(),
        kind: OverprintBtnKind::Primary,
        pal: *pal,
        min_size: Vec2::new(0.0, 32.0),
    }
}

/// Primary action button designed to sit directly on top of a colored Pass-1 or Pass-2 header band:
/// Pass-1 Sky Blue fill with 2px ink border, snapping to solid ink (bg text) on hover so it never
/// blends into a Pass-2 Pink header band.
pub fn band_action_button(text: &str, pal: &DesktopPalette) -> OverprintButton {
    OverprintButton {
        label: text.to_owned(),
        kind: OverprintBtnKind::BandPrimary,
        pal: *pal,
        min_size: Vec2::new(0.0, 26.0),
    }
}

/// Secondary crisp 2px ink-outlined square button on bright stock (snaps to Pass-2 on hover).
pub fn secondary_button(text: &str, pal: &DesktopPalette) -> OverprintButton {
    OverprintButton {
        label: text.to_owned(),
        kind: OverprintBtnKind::Secondary,
        pal: *pal,
        min_size: Vec2::new(0.0, 30.0),
    }
}

/// Low-emphasis square ghost button (1px rule border, snaps to 2px ink + Pass-1 hover).
pub fn ghost_button(text: &str, pal: &DesktopPalette) -> OverprintButton {
    OverprintButton {
        label: text.to_owned(),
        kind: OverprintBtnKind::Ghost,
        pal: *pal,
        min_size: Vec2::new(0.0, 28.0),
    }
}

/// Square emergency/danger button with 2px ink border.
pub fn danger_button(text: &str, pal: &DesktopPalette) -> OverprintButton {
    OverprintButton {
        label: text.to_owned(),
        kind: OverprintBtnKind::Danger,
        pal: *pal,
        min_size: Vec2::new(62.0, 30.0),
    }
}

#[derive(Debug, Clone, Copy)]
enum OverprintBtnKind {
    Primary,
    BandPrimary,
    Secondary,
    Ghost,
    Danger,
}

pub struct OverprintButton {
    label: String,
    kind: OverprintBtnKind,
    pal: DesktopPalette,
    min_size: Vec2,
}

impl OverprintButton {
    pub fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }
}

impl egui::Widget for OverprintButton {
    fn ui(self, ui: &mut Ui) -> Response {
        let pal = self.pal;
        let enabled = ui.is_enabled();
        let font_size = match self.kind {
            OverprintBtnKind::Primary
            | OverprintBtnKind::BandPrimary
            | OverprintBtnKind::Danger => 12.5,
            OverprintBtnKind::Secondary | OverprintBtnKind::Ghost => 12.0,
        };
        let measure_galley = egui::WidgetText::from(text_semibold(&self.label, font_size, pal.fg))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Button,
            );
        let desired = Vec2::new(
            (measure_galley.size().x + 22.0).max(self.min_size.x),
            (measure_galley.size().y + 12.0).max(self.min_size.y),
        );
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, resp) = ui.allocate_exact_size(desired, sense);
        if ui.is_rect_visible(rect) {
            let hovered = enabled && resp.hovered();
            let pressed = enabled && resp.is_pointer_button_down_on();
            let (fill, fg, stroke) = match self.kind {
                OverprintBtnKind::Primary => {
                    if !enabled {
                        (pal.recessed, pal.muted, Stroke::new(1.5, pal.rule))
                    } else if pressed {
                        (pal.ink, pal.bg, Stroke::new(2.0, pal.ink))
                    } else if hovered {
                        // Press-direct snap from Pass 1 (Sky Blue) -> Pass 2 (Bubblegum Pink)!
                        (pal.pass2, pal.pass2_fg, Stroke::new(2.0, pal.ink))
                    } else {
                        (pal.accent, pal.accent_fg, Stroke::new(2.0, pal.ink))
                    }
                }
                OverprintBtnKind::BandPrimary => {
                    if !enabled {
                        (pal.recessed, pal.muted, Stroke::new(1.5, pal.rule))
                    } else if hovered || pressed {
                        (pal.ink, pal.bg, Stroke::new(2.0, pal.ink))
                    } else {
                        (pal.accent, pal.accent_fg, Stroke::new(2.0, pal.ink))
                    }
                }
                OverprintBtnKind::Secondary => {
                    if !enabled {
                        (pal.recessed, pal.muted, Stroke::new(1.5, pal.rule))
                    } else if pressed {
                        (pal.ink, pal.bg, Stroke::new(2.0, pal.ink))
                    } else if hovered {
                        (pal.pass2, pal.pass2_fg, Stroke::new(2.0, pal.ink))
                    } else {
                        (pal.surface, pal.fg, Stroke::new(2.0, pal.ink))
                    }
                }
                OverprintBtnKind::Ghost => {
                    if !enabled {
                        (Color32::TRANSPARENT, pal.muted, Stroke::new(1.0, pal.rule))
                    } else if pressed {
                        (pal.ink, pal.bg, Stroke::new(1.5, pal.ink))
                    } else if hovered {
                        (pal.accent, pal.accent_fg, Stroke::new(1.5, pal.ink))
                    } else {
                        (pal.surface, pal.fg, Stroke::new(1.0, pal.rule))
                    }
                }
                OverprintBtnKind::Danger => {
                    if !enabled {
                        (pal.recessed, pal.muted, Stroke::new(1.5, pal.rule))
                    } else if hovered || pressed {
                        (pal.ink, pal.bg, Stroke::new(2.0, pal.err))
                    } else {
                        (pal.err, pal.err_fg, Stroke::new(2.0, pal.ink))
                    }
                }
            };
            let p = ui.painter();
            p.rect_filled(rect, CornerRadius::ZERO, fill);
            p.rect_stroke(rect, CornerRadius::ZERO, stroke, StrokeKind::Inside);

            let galley = egui::WidgetText::from(text_semibold(&self.label, font_size, fg))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Button,
                );
            let text_pos = rect.center() - galley.size() * 0.5;
            p.galley(text_pos, galley, fg);
        }
        resp
    }
}

/// Square Overprint segmented control item (active = Pass-1 fill or solid ink; hover snaps Pass-2).
pub fn segment_button(text: &str, active: bool, pal: &DesktopPalette) -> SegmentButton {
    SegmentButton {
        label: text.to_owned(),
        active,
        pal: *pal,
    }
}

pub struct SegmentButton {
    label: String,
    active: bool,
    pal: DesktopPalette,
}

impl egui::Widget for SegmentButton {
    fn ui(self, ui: &mut Ui) -> Response {
        let pal = self.pal;
        let measure = egui::WidgetText::from(text_semibold(&self.label, 12.0, pal.fg)).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        );
        let desired = Vec2::new(measure.size().x + 18.0, 26.0);
        let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
        if ui.is_rect_visible(rect) {
            let (fill, fg) = if self.active {
                (pal.accent, pal.accent_fg)
            } else if resp.hovered() {
                (pal.pass2, pal.pass2_fg)
            } else {
                (Color32::TRANSPARENT, pal.fg)
            };
            let p = ui.painter();
            if fill != Color32::TRANSPARENT {
                p.rect_filled(rect, CornerRadius::ZERO, fill);
            }
            let galley = egui::WidgetText::from(text_semibold(&self.label, 12.0, fg)).into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Button,
            );
            p.galley(rect.center() - galley.size() * 0.5, galley, fg);
        }
        resp
    }
}

/// Sharp 0px 2px-ink-framed segmented control bar.
pub fn segmented_bar(ui: &mut Ui, pal: &DesktopPalette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(pal.recessed)
        .stroke(Stroke::new(2.0, pal.ink))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal_wrapped(add_contents);
        });
}

/// Square press-direct Overprint toggle switch (0px radius, 2px ink border, hard snap).
pub fn toggle_switch(ui: &mut Ui, on: &mut bool, label: &str, pal: &DesktopPalette) -> Response {
    let enabled = ui.is_enabled();
    let mut clicked = false;
    let resp = ui
        .horizontal(|ui| {
            let desired = Vec2::new(36.0, 20.0);
            let sense = if enabled {
                Sense::click()
            } else {
                Sense::hover()
            };
            let (rect, mut sw_resp) = ui.allocate_exact_size(desired, sense);
            if enabled && sw_resp.clicked() {
                *on = !*on;
                sw_resp.mark_changed();
                clicked = true;
            }
            if ui.is_rect_visible(rect) {
                let (track_fill, border_col, thumb_col) = if !enabled {
                    (pal.recessed, pal.rule, pal.muted.gamma_multiply(0.55))
                } else if *on {
                    let fill = if sw_resp.hovered() {
                        pal.pass2
                    } else {
                        pal.accent
                    };
                    (fill, pal.ink, pal.accent_fg)
                } else {
                    (pal.recessed, pal.ink, pal.muted)
                };
                let p = ui.painter();
                p.rect_filled(rect, CornerRadius::ZERO, track_fill);
                p.rect_stroke(
                    rect,
                    CornerRadius::ZERO,
                    Stroke::new(if enabled { 2.0 } else { 1.5 }, border_col),
                    StrokeKind::Inside,
                );
                let thumb_size = Vec2::new(12.0, 12.0);
                let thumb_x = if *on {
                    rect.right() - 4.0 - thumb_size.x
                } else {
                    rect.left() + 4.0
                };
                let thumb_rect = Rect::from_min_size(
                    Pos2::new(thumb_x, rect.center().y - thumb_size.y * 0.5),
                    thumb_size,
                );
                p.rect_filled(thumb_rect, CornerRadius::ZERO, thumb_col);
            }
            if !label.is_empty() {
                let text_col = if enabled { pal.fg } else { pal.muted };
                let lbl_resp = ui.add(
                    egui::Label::new(RichText::new(label).size(13.0).color(text_col)).sense(sense),
                );
                if enabled && lbl_resp.clicked() {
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

/// Compact square inline switch (no label) for table rows like the Vibrations tier rail.
pub fn compact_switch(ui: &mut Ui, on: &mut bool, pal: &DesktopPalette) -> Response {
    let desired = Vec2::new(28.0, 16.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let track_fill = if *on {
            if resp.hovered() {
                pal.pass2
            } else {
                pal.accent
            }
        } else {
            pal.recessed
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, track_fill);
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.5, pal.ink),
            StrokeKind::Inside,
        );
        let thumb_size = Vec2::new(9.0, 9.0);
        let thumb_x = if *on {
            rect.right() - 3.5 - thumb_size.x
        } else {
            rect.left() + 3.5
        };
        let thumb_rect = Rect::from_min_size(
            Pos2::new(thumb_x, rect.center().y - thumb_size.y * 0.5),
            thumb_size,
        );
        let thumb_col = if *on { pal.accent_fg } else { pal.muted };
        p.rect_filled(thumb_rect, CornerRadius::ZERO, thumb_col);
    }
    resp
}

/// Compute sRGB relative luminance per WCAG 2.1.
pub fn relative_luminance(c: Color32) -> f64 {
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

/// Choose crisp near-black or crisp cotton-white ink for maximum WCAG contrast over any fill color.
pub fn contrast_fg_for(bg: Color32) -> Color32 {
    let dark_ink = Color32::from_rgb(20, 21, 33);
    let light_ink = Color32::from_rgb(250, 252, 255);
    let l_bg = relative_luminance(bg);
    let l_dark = relative_luminance(dark_ink);
    let l_light = relative_luminance(light_ink);
    let c_dark = (l_bg.max(l_dark) + 0.05) / (l_bg.min(l_dark) + 0.05);
    let c_light = (l_bg.max(l_light) + 0.05) / (l_bg.min(l_light) + 0.05);
    if c_dark >= c_light {
        dark_ink
    } else {
        light_ink
    }
}

/// Path of Exile 2 rarity-inspired tier colors (tuned for legibility on Overprint dark & light stock).
pub fn tier_color(tier: &str, pal: &DesktopPalette) -> Color32 {
    match tier.to_lowercase().as_str() {
        "trash" => pal.muted,
        "normal" => {
            if pal.dark {
                Color32::from_rgb(228, 232, 245)
            } else {
                Color32::from_rgb(66, 72, 88)
            }
        }
        "magic" => pal.accent, // Trans Sky Blue #5BCEFA
        "rare" => {
            if pal.dark {
                Color32::from_rgb(242, 202, 92)
            } else {
                Color32::from_rgb(176, 118, 18)
            }
        }
        "unique" => {
            if pal.dark {
                Color32::from_rgb(238, 148, 82)
            } else {
                Color32::from_rgb(186, 86, 28)
            }
        }
        "jackpot" => pal.pass2, // Trans Bubblegum Pink #F5A9B8
        "death" => pal.err,
        "level_up" => pal.ok,
        "whisper" => {
            if pal.dark {
                Color32::from_rgb(192, 152, 248)
            } else {
                Color32::from_rgb(112, 68, 178)
            }
        }
        "area_entered" => pal.mix,
        _ => pal.accent,
    }
}

pub fn human_tier_name(tier: &str) -> String {
    match tier {
        "trash" => "Small Drop".into(),
        "normal" => "Currency".into(),
        "magic" => "Magic".into(),
        "rare" => "Rare".into(),
        "unique" => "Unique".into(),
        "jackpot" => "Jackpot".into(),
        "death" => "Death".into(),
        "level_up" => "Level up".into(),
        "whisper" => "Whisper".into(),
        "area_entered" => "New area".into(),
        other => other.replace('_', " "),
    }
}

/// Friendly human-readable label for a canonical `config.theme` identifier.
pub fn human_theme_name(name: &str) -> &'static str {
    match name {
        "adaptive" => "Overprint Dark",
        "light" => "Overprint Light",
        "trans-pride" => "Trans Pride Pink",
        "tokyo-night" => "Tokyo Night",
        "catppuccin-mocha" => "Catppuccin Mocha",
        "dracula" => "Dracula",
        "gruvbox-dark" => "Gruvbox Dark",
        "rose-pine" => "Rose Pine",
        _ => "Custom",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::THEME_NAMES;

    fn contrast(a: Color32, b: Color32) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn all_desktop_palettes_pass_wcag_aa_contrast() {
        let tiers = [
            "trash",
            "normal",
            "magic",
            "rare",
            "unique",
            "jackpot",
            "death",
            "level_up",
            "whisper",
            "area_entered",
        ];
        for &name in THEME_NAMES {
            let p = desktop_palette(name);
            let pairs = [
                ("fg/bg", p.fg, p.bg),
                ("fg/surface", p.fg, p.surface),
                ("fg/recessed", p.fg, p.recessed),
                ("muted/bg", p.muted, p.bg),
                ("muted/surface", p.muted, p.surface),
                ("muted/recessed", p.muted, p.recessed),
                ("ok/surface", p.ok, p.surface),
                ("ok/recessed", p.ok, p.recessed),
                ("warn/surface", p.warn, p.surface),
                ("warn/recessed", p.warn, p.recessed),
                ("err/surface", p.err, p.surface),
                ("err/recessed", p.err, p.recessed),
                ("err/chrome_bg", p.err, p.chrome_bg),
                ("accent_fg/accent", p.accent_fg, p.accent),
                ("pass2_fg/pass2", p.pass2_fg, p.pass2),
                ("err_fg/err", p.err_fg, p.err),
            ];
            for (label, fg, bg) in pairs {
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "Desktop palette '{name}' failed WCAG AA on {label}: {ratio:.2}:1"
                );
            }
            for tier in tiers {
                let bg = tier_color(tier, &p);
                let fg = contrast_fg_for(bg);
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "Desktop palette '{name}' failed WCAG AA on tier badge '{tier}': {ratio:.2}:1"
                );
            }
        }
    }
}
