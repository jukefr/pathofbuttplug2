use egui::{Color32, Context, CornerRadius, Frame, Margin, RichText, Stroke, Ui, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct DesktopPalette {
    pub dark: bool,
    pub bg: Color32,
    pub sidebar_bg: Color32,
    pub card_bg: Color32,
    pub card_elevated: Color32,
    pub input_bg: Color32,
    pub border: Color32,
    pub fg: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_fg: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
}

pub fn desktop_palette(name: &str) -> DesktopPalette {
    match name.trim().to_lowercase().as_str() {
        "tokyo-night" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(20, 22, 32),
            sidebar_bg: Color32::from_rgb(16, 18, 27),
            card_bg: Color32::from_rgb(26, 29, 43),
            card_elevated: Color32::from_rgb(35, 40, 60),
            input_bg: Color32::from_rgb(18, 20, 30),
            border: Color32::from_rgb(56, 64, 96),
            fg: Color32::from_rgb(212, 220, 250),
            muted: Color32::from_rgb(142, 152, 192),
            accent: Color32::from_rgb(122, 162, 247),
            accent_fg: Color32::from_rgb(14, 18, 28),
            ok: Color32::from_rgb(148, 212, 114),
            warn: Color32::from_rgb(232, 182, 102),
            err: Color32::from_rgb(247, 118, 142),
        },
        "catppuccin-mocha" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(24, 24, 37),
            sidebar_bg: Color32::from_rgb(17, 17, 27),
            card_bg: Color32::from_rgb(30, 30, 46),
            card_elevated: Color32::from_rgb(44, 46, 68),
            input_bg: Color32::from_rgb(22, 22, 34),
            border: Color32::from_rgb(76, 80, 106),
            fg: Color32::from_rgb(214, 222, 248),
            muted: Color32::from_rgb(154, 161, 188),
            accent: Color32::from_rgb(137, 180, 250),
            accent_fg: Color32::from_rgb(17, 17, 27),
            ok: Color32::from_rgb(166, 227, 161),
            warn: Color32::from_rgb(249, 226, 175),
            err: Color32::from_rgb(243, 139, 168),
        },
        "dracula" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(32, 34, 44),
            sidebar_bg: Color32::from_rgb(26, 27, 36),
            card_bg: Color32::from_rgb(40, 42, 54),
            card_elevated: Color32::from_rgb(56, 59, 76),
            input_bg: Color32::from_rgb(29, 31, 40),
            border: Color32::from_rgb(84, 92, 128),
            fg: Color32::from_rgb(248, 248, 242),
            muted: Color32::from_rgb(164, 174, 210),
            accent: Color32::from_rgb(189, 147, 249),
            accent_fg: Color32::from_rgb(24, 25, 34),
            ok: Color32::from_rgb(80, 250, 123),
            warn: Color32::from_rgb(241, 250, 140),
            err: Color32::from_rgb(255, 102, 112),
        },
        "gruvbox-dark" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(29, 32, 33),
            sidebar_bg: Color32::from_rgb(24, 26, 27),
            card_bg: Color32::from_rgb(40, 40, 40),
            card_elevated: Color32::from_rgb(56, 53, 50),
            input_bg: Color32::from_rgb(26, 28, 29),
            border: Color32::from_rgb(96, 86, 78),
            fg: Color32::from_rgb(235, 219, 178),
            muted: Color32::from_rgb(174, 158, 136),
            accent: Color32::from_rgb(250, 189, 47),
            accent_fg: Color32::from_rgb(29, 32, 33),
            ok: Color32::from_rgb(184, 187, 38),
            warn: Color32::from_rgb(254, 128, 25),
            err: Color32::from_rgb(251, 96, 82),
        },
        "rose-pine" => DesktopPalette {
            dark: true,
            bg: Color32::from_rgb(21, 19, 31),
            sidebar_bg: Color32::from_rgb(17, 15, 26),
            card_bg: Color32::from_rgb(31, 29, 46),
            card_elevated: Color32::from_rgb(45, 42, 66),
            input_bg: Color32::from_rgb(20, 18, 30),
            border: Color32::from_rgb(82, 79, 103),
            fg: Color32::from_rgb(228, 226, 246),
            muted: Color32::from_rgb(152, 148, 178),
            accent: Color32::from_rgb(196, 167, 231),
            accent_fg: Color32::from_rgb(21, 19, 31),
            ok: Color32::from_rgb(156, 207, 216),
            warn: Color32::from_rgb(246, 193, 119),
            err: Color32::from_rgb(235, 111, 146),
        },
        "light" => DesktopPalette {
            dark: false,
            bg: Color32::from_rgb(244, 246, 250),
            sidebar_bg: Color32::from_rgb(234, 238, 246),
            card_bg: Color32::from_rgb(255, 255, 255),
            card_elevated: Color32::from_rgb(238, 243, 252),
            input_bg: Color32::from_rgb(248, 250, 253),
            border: Color32::from_rgb(196, 204, 218),
            fg: Color32::from_rgb(24, 28, 38),
            muted: Color32::from_rgb(86, 95, 114),
            accent: Color32::from_rgb(34, 94, 224),
            accent_fg: Color32::WHITE,
            ok: Color32::from_rgb(22, 128, 62),
            warn: Color32::from_rgb(176, 98, 8),
            err: Color32::from_rgb(198, 34, 46),
        },
        _ => DesktopPalette {
            // Adaptive obsidian/gold-violet Path-of-Exile-inspired desktop palette
            dark: true,
            bg: Color32::from_rgb(17, 19, 27),
            sidebar_bg: Color32::from_rgb(13, 15, 22),
            card_bg: Color32::from_rgb(24, 27, 39),
            card_elevated: Color32::from_rgb(34, 39, 56),
            input_bg: Color32::from_rgb(16, 18, 26),
            border: Color32::from_rgb(56, 62, 86),
            fg: Color32::from_rgb(232, 236, 246),
            muted: Color32::from_rgb(148, 158, 184),
            accent: Color32::from_rgb(156, 132, 252),
            accent_fg: Color32::from_rgb(14, 15, 22),
            ok: Color32::from_rgb(88, 216, 136),
            warn: Color32::from_rgb(246, 192, 92),
            err: Color32::from_rgb(244, 102, 118),
        },
    }
}

pub fn apply_desktop_theme(ctx: &Context, theme_name: &str) -> DesktopPalette {
    let pal = desktop_palette(theme_name);
    let mut visuals = if pal.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = pal.dark;
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.card_bg;
    visuals.window_stroke = Stroke::new(1.0, pal.border);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.faint_bg_color = pal.card_bg;
    visuals.extreme_bg_color = pal.input_bg;
    visuals.text_edit_bg_color = Some(pal.input_bg);
    visuals.hyperlink_color = pal.accent;
    visuals.warn_fg_color = pal.warn;
    visuals.error_fg_color = pal.err;
    visuals.override_text_color = Some(pal.fg);
    visuals.weak_text_color = Some(pal.muted);

    visuals.selection.bg_fill = pal
        .accent
        .gamma_multiply(if pal.dark { 0.35 } else { 0.25 });
    visuals.selection.stroke = Stroke::new(1.5, pal.accent);

    visuals.widgets.noninteractive.bg_fill = pal.card_bg;
    visuals.widgets.noninteractive.weak_bg_fill = pal.card_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.fg);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = pal.card_elevated;
    visuals.widgets.inactive.weak_bg_fill = pal.card_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.fg);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = pal.card_elevated.blend(pal.accent.gamma_multiply(0.22));
    visuals.widgets.hovered.weak_bg_fill = pal.card_elevated.blend(pal.accent.gamma_multiply(0.18));
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2, pal.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, pal.fg);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    let strong_fg = if pal.dark {
        Color32::from_rgb(246, 248, 255)
    } else {
        Color32::from_rgb(16, 20, 30)
    };
    visuals.widgets.active.bg_fill = pal.card_elevated.blend(pal.accent.gamma_multiply(0.35));
    visuals.widgets.active.weak_bg_fill = pal.card_elevated.blend(pal.accent.gamma_multiply(0.30));
    visuals.widgets.active.bg_stroke = Stroke::new(1.2, pal.accent);
    // egui uses `widgets.active.fg_stroke.color` as `Visuals::strong_text_color()`, so keep it
    // high-contrast against the dark/light panel & card surfaces.
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, strong_fg);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.widgets.open.bg_fill = pal.card_elevated;
    visuals.widgets.open.weak_bg_fill = pal.card_elevated;
    visuals.widgets.open.bg_stroke = Stroke::new(1.2, pal.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, pal.fg);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(11.0, 6.0);
    style.spacing.slider_width = 180.0;
    style.spacing.interact_size = egui::vec2(40.0, 26.0);
    ctx.set_global_style(style);

    pal
}

pub fn card_frame(pal: &DesktopPalette) -> Frame {
    Frame::new()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
}

pub fn subcard_frame(pal: &DesktopPalette) -> Frame {
    Frame::new()
        .fill(pal.card_elevated)
        .stroke(Stroke::new(1.0, pal.border.gamma_multiply(0.8)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}

pub fn pill_badge(ui: &mut Ui, text: &str, color: Color32, dark: bool) {
    let fill = color.gamma_multiply(if dark { 0.22 } else { 0.14 });
    let text_col = if dark { color } else { darken(color, 0.72) };
    // Measure text upfront and allocate exact size so `right_to_left` layouts position the badge
    // flush inside the parent's right edge instead of overflowing past it (unlike `Frame::show`).
    let galley = egui::WidgetText::from(RichText::new(text).size(11.5).strong().color(text_col))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        );
    let pad = egui::vec2(18.0, 6.0);
    let desired = galley.size() + pad;
    let (rect, _resp) = ui.allocate_exact_size(desired, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(99), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(99),
            Stroke::new(1.0, color.gamma_multiply(0.55)),
            egui::StrokeKind::Inside,
        );
        let text_pos = rect.center() - galley.size() * 0.5;
        painter.galley(text_pos, galley, text_col);
    }
}

pub fn section_heading(ui: &mut Ui, title: &str, subtitle: &str, pal: &DesktopPalette) {
    ui.label(RichText::new(title).size(16.0).strong().color(pal.fg));
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).size(12.5).color(pal.muted));
    }
    ui.add_space(4.0);
}

/// Path of Exile 2 rarity-inspired tier colors.
pub fn tier_color(tier: &str, pal: &DesktopPalette) -> Color32 {
    match tier.to_lowercase().as_str() {
        "trash" => Color32::from_rgb(150, 158, 174),
        "normal" => {
            if pal.dark {
                Color32::from_rgb(220, 226, 240)
            } else {
                Color32::from_rgb(72, 82, 102)
            }
        }
        "magic" => Color32::from_rgb(104, 168, 255),
        "rare" => Color32::from_rgb(246, 210, 74),
        "unique" => Color32::from_rgb(242, 140, 62),
        "jackpot" => Color32::from_rgb(255, 86, 148),
        "death" => pal.err,
        "level_up" => pal.ok,
        "whisper" => Color32::from_rgb(188, 134, 252),
        "area_entered" => Color32::from_rgb(92, 206, 224),
        _ => pal.accent,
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
