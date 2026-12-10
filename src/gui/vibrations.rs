use crate::config::{HapticStep, SafetyConfig, TierProfile, default_tiers};
use crate::gui::state::{DesktopAppState, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, compact_switch, ghost_button, hairline, panel_frame, primary_button,
    secondary_button, section_heading, segment_button, segmented_bar, soft_tag, text_semibold,
    tier_color, toggle_switch,
};
use crate::vibes::{
    MAX_PATTERN_STEPS, VIBRATION_PRESETS, VibrationFeel, matching_preset_index, ordered_tier_keys,
    pattern_effective_peak, pattern_total_ms, reset_tier_to_default,
};
use egui::{CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

const BUILTIN_TIERS: &[&str] = &[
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

pub fn render_vibrations(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Panel 1: Global Safety & Feel
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(text_semibold("Global safety & intensity", 16.5, pal.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(ghost_button("Reset All Tiers & Safety", pal))
                    .clicked()
                {
                    let mut next = state.config.clone();
                    for (k, v) in default_tiers() {
                        next.tiers.insert(k, v);
                    }
                    next.safety = SafetyConfig::default();
                    state.save_and_apply_config(next, "Restored all default vibration patterns");
                }
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Safety cap is enforced on every command, including previews and HTTP triggers.",
            )
            .size(12.5)
            .color(pal.muted),
        );

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Feel").size(12.5).color(pal.muted));
            let cur_feel = VibrationFeel::detect(&state.config.safety);
            segmented_bar(ui, pal, |ui| {
                for feel in [
                    VibrationFeel::Gentle,
                    VibrationFeel::Balanced,
                    VibrationFeel::Intense,
                ] {
                    if ui
                        .add(segment_button(feel.summary(), cur_feel == feel, pal))
                        .clicked()
                    {
                        let mut next = state.config.clone();
                        feel.apply(&mut next.safety);
                        state
                            .save_and_apply_config(next, &format!("Applied {} feel", feel.label()));
                    }
                }
            });
        });

        ui.add_space(8.0);
        let mut max_pct = (state.config.safety.max_intensity * 100.0).round() as u32;
        let mut scale_pct = (state.config.safety.intensity_scale * 100.0).round() as u32;
        let mut preempt = state.config.safety.preempt_higher_priority;
        let mut slider_changed = false;
        let mut slider_dragging = false;
        let mut slider_drag_stopped = false;
        let mut slider_lost_focus = false;
        let mut preempt_changed = false;

        let wide_safety_row = ui.available_width() >= 740.0;
        let (r_max, r_scale) = if wide_safety_row {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Max Ceiling:").size(13.0).color(pal.fg));
                let r_max = ui.add(egui::Slider::new(&mut max_pct, 5..=100).suffix("%"));
                ui.add_space(18.0);
                ui.label(RichText::new("Global Scale:").size(13.0).color(pal.fg));
                let r_scale = ui.add(egui::Slider::new(&mut scale_pct, 5..=200).suffix("%"));
                (r_max, r_scale)
            })
            .inner
        } else {
            let r_max = ui
                .horizontal(|ui| {
                    ui.label(RichText::new("Max Ceiling:").size(13.0).color(pal.fg));
                    ui.add(egui::Slider::new(&mut max_pct, 5..=100).suffix("%"))
                })
                .inner;
            let r_scale = ui
                .horizontal(|ui| {
                    ui.label(RichText::new("Global Scale:").size(13.0).color(pal.fg));
                    ui.add(egui::Slider::new(&mut scale_pct, 5..=200).suffix("%"))
                })
                .inner;
            (r_max, r_scale)
        };
        for r in [&r_max, &r_scale] {
            if r.changed() {
                slider_changed = true;
            }
            if r.dragged() {
                slider_dragging = true;
            }
            if r.drag_stopped() {
                slider_drag_stopped = true;
            }
            if r.lost_focus() {
                slider_lost_focus = true;
            }
        }

        ui.add_space(4.0);
        if toggle_switch(
            ui,
            &mut preempt,
            "Higher-priority drops preempt active pattern",
            pal,
        )
        .changed()
        {
            preempt_changed = true;
        }

        let slider_commit = slider_drag_stopped
            || (slider_lost_focus && !slider_dragging && !state.draft_drag_this_frame);
        if slider_changed {
            state.config.safety.max_intensity = (max_pct as f64 / 100.0).clamp(0.05, 1.0);
            state.config.safety.intensity_scale = (scale_pct as f64 / 100.0).clamp(0.05, 2.0);
            state.mark_draft_config_change(
                "Updated global safety settings",
                slider_dragging,
                slider_commit,
            );
        } else if slider_commit && state.pending_save.is_some() {
            state.flush_pending_save_now();
        } else if slider_dragging {
            state.note_draft_drag_active();
        }
        if preempt_changed {
            let mut next = state.config.clone();
            next.safety.preempt_higher_priority = preempt;
            state.save_and_apply_config(next, "Updated preemption setting");
        }
    });

    ui.add_space(12.0);

    let ordered_keys = ordered_tier_keys(&state.config);
    if !state.config.tiers.contains_key(&state.selected_tier)
        && let Some(first) = ordered_keys.first()
    {
        state.selected_tier = first.clone();
    }
    state.sync_selected_tier_label();

    // Panel 2: Master-Detail Vibration Pattern Studio
    let avail_w = ui.available_width();
    let gap = 16.0;
    if avail_w >= 720.0 {
        let list_w = (avail_w * 0.30).clamp(244.0, 280.0);
        let editor_w = (avail_w - list_w - gap).max(380.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(list_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(list_w);
                    render_tier_list_panel(ui, list_w, &ordered_keys, false, state, pal);
                },
            );
            ui.add_space(gap - ui.spacing().item_spacing.x);
            ui.allocate_ui_with_layout(
                Vec2::new(editor_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(editor_w);
                    render_tier_editor_panel(ui, editor_w, state, pal);
                },
            );
        });
    } else {
        render_tier_list_panel(ui, avail_w, &ordered_keys, true, state, pal);
        ui.add_space(16.0);
        render_tier_editor_panel(ui, avail_w, state, pal);
    }
}

fn render_tier_list_panel(
    ui: &mut Ui,
    list_w: f32,
    ordered_keys: &[String],
    compact_scroll: bool,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
) {
    panel_frame(pal).show(ui, |ui| {
        let inner_w = (list_w - 40.0).max(180.0);
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        section_heading(
            ui,
            "Tiers & Game Events",
            "Select a tier to shape its waveform.",
            pal,
        );

        let render_rows = |ui: &mut Ui, state: &mut DesktopAppState| {
            for (idx, key) in ordered_keys.iter().enumerate() {
                let Some(profile) = state.config.tiers.get(key).cloned() else {
                    continue;
                };
                if idx > 0 {
                    hairline(ui, pal);
                }
                let selected = state.selected_tier == *key;
                let col = tier_color(key, pal);
                let dur_ms = pattern_total_ms(&profile.steps);
                let peak_pct = (pattern_effective_peak(&profile.steps, &state.config.safety)
                    * 100.0)
                    .round() as u32;

                let row_bg = if selected {
                    pal.surface_raised
                } else {
                    egui::Color32::TRANSPARENT
                };

                let row_frame = egui::Frame::new()
                    .fill(row_bg)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(inner_w - 16.0);
                        ui.horizontal(|ui| {
                            let mut enabled = profile.enabled;
                            if compact_switch(ui, &mut enabled, pal).changed() {
                                let mut next = state.config.clone();
                                if let Some(p) = next.tiers.get_mut(key) {
                                    p.enabled = enabled;
                                }
                                state.save_and_apply_config(
                                    next,
                                    &format!(
                                        "{} tier '{key}'",
                                        if enabled { "Enabled" } else { "Muted" }
                                    ),
                                );
                            }

                            // Subtle PoE rarity color dot
                            let (dot_rect, _) =
                                ui.allocate_exact_size(Vec2::new(8.0, 14.0), Sense::hover());
                            ui.painter().circle_filled(
                                dot_rect.center(),
                                3.5,
                                if profile.enabled {
                                    col
                                } else {
                                    pal.muted.gamma_multiply(0.45)
                                },
                            );

                            let name_col = if selected || profile.enabled {
                                pal.fg
                            } else {
                                pal.muted
                            };

                            // Reserve space for right-aligned Play pill so long names truncate cleanly flush-left
                            let play_reserve = 50.0;
                            let name_max_w = (ui.available_width() - play_reserve).max(60.0);
                            let lbl = ui
                                .allocate_ui_with_layout(
                                    Vec2::new(name_max_w, 20.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(text_semibold(
                                                &profile.label,
                                                12.5,
                                                name_col,
                                            ))
                                            .truncate()
                                            .sense(Sense::click()),
                                        )
                                    },
                                )
                                .inner;
                            if lbl.clicked() && state.selected_tier != *key {
                                state.flush_pending_save_now();
                                state.selected_tier = key.clone();
                                state.sync_selected_tier_label();
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Play").size(11.0).color(pal.muted),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(Stroke::new(1.0, pal.rule.gamma_multiply(0.65)))
                                            .corner_radius(CornerRadius::same(99))
                                            .min_size(Vec2::new(0.0, 22.0)),
                                        )
                                        .on_hover_text("Preview pattern")
                                        .clicked()
                                    {
                                        state.flush_pending_save_now();
                                        state.trigger_tier_async(key.clone(), true);
                                    }
                                },
                            );
                        });
                        // Quiet secondary line: priority, peak, duration + miniature inline peak bar
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.add_space(38.0);
                            ui.label(
                                RichText::new(format!(
                                    "P{}  {}%  {}ms",
                                    profile.priority, peak_pct, dur_ms
                                ))
                                .monospace()
                                .size(10.5)
                                .color(pal.muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let bar_total = 44.0;
                                    let (bar_rect, _) = ui.allocate_exact_size(
                                        Vec2::new(bar_total, 4.0),
                                        Sense::hover(),
                                    );
                                    let p = ui.painter();
                                    p.rect_filled(bar_rect, CornerRadius::same(2), pal.recessed);
                                    let fill_w = (bar_total * (peak_pct as f32 / 100.0))
                                        .clamp(2.0, bar_total);
                                    p.rect_filled(
                                        Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, 4.0)),
                                        CornerRadius::same(2),
                                        if profile.enabled {
                                            col
                                        } else {
                                            pal.muted.gamma_multiply(0.4)
                                        },
                                    );
                                },
                            );
                        });
                    });

                // Crisp left accent bar on active row
                if selected {
                    let r = row_frame.response.rect;
                    ui.painter().line_segment(
                        [
                            Pos2::new(r.left() + 1.5, r.top() + 6.0),
                            Pos2::new(r.left() + 1.5, r.bottom() - 6.0),
                        ],
                        Stroke::new(2.5, pal.accent),
                    );
                }
            }
        };

        if compact_scroll {
            egui::ScrollArea::vertical()
                .id_salt("vibrations_narrow_tier_list")
                .max_height(240.0)
                .auto_shrink([false, false])
                .show(ui, |ui| render_rows(ui, state));
        } else {
            render_rows(ui, state);
        }

        ui.add_space(10.0);
        hairline(ui, pal);
        ui.add_space(8.0);
        ui.collapsing("+ Add custom tier", |ui| {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Custom tiers trigger via HTTP /event or CLI emit.")
                    .size(11.5)
                    .color(pal.muted),
            );
            let input_w = (inner_w - 16.0).max(140.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.new_tier_key_input)
                    .hint_text("key (e.g. boss_kill)")
                    .desired_width(input_w),
            );
            ui.add(
                egui::TextEdit::singleline(&mut state.new_tier_label_input)
                    .hint_text("Display label (optional)")
                    .desired_width(input_w),
            );
            if ui.add(secondary_button("Create tier", pal)).clicked() {
                let key: String = state
                    .new_tier_key_input
                    .trim()
                    .to_lowercase()
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                if key.is_empty() {
                    state.push_toast(
                        ToastKind::Error,
                        "Enter an alphanumeric tier key (e.g. boss_kill).",
                    );
                } else if state.config.tiers.contains_key(&key) {
                    state.push_toast(ToastKind::Warn, format!("Tier '{key}' already exists."));
                } else {
                    let label = if state.new_tier_label_input.trim().is_empty() {
                        key.clone()
                    } else {
                        state.new_tier_label_input.trim().to_string()
                    };
                    let mut next = state.config.clone();
                    next.tiers.insert(
                        key.clone(),
                        TierProfile {
                            label,
                            enabled: true,
                            priority: 5,
                            cooldown_ms: 1200,
                            steps: vec![HapticStep {
                                intensity: 0.45,
                                duration_ms: 140,
                                pause_ms: 0,
                            }],
                            audio: None,
                            ultrasonic: None,
                            screen_color: None,
                        },
                    );
                    state.selected_tier = key.clone();
                    state.new_tier_key_input.clear();
                    state.new_tier_label_input.clear();
                    state.save_and_apply_config(next, &format!("Created custom tier '{key}'"));
                    state.sync_selected_tier_label();
                }
            }
        });
    });
}

fn render_tier_editor_panel(
    ui: &mut Ui,
    editor_w: f32,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
) {
    let tier_key = state.selected_tier.clone();
    let Some(mut profile) = state.config.tiers.get(&tier_key).cloned() else {
        return;
    };
    let is_builtin = BUILTIN_TIERS.contains(&tier_key.as_str());
    let tcol = tier_color(&tier_key, pal);
    let mut immediate_save = false;
    let mut draft_changed = false;
    let mut draft_dragging = false;
    let mut draft_drag_stopped = false;
    let mut draft_lost_focus = false;
    let mut tier_reset = false;
    let mut tier_delete = false;

    panel_frame(pal).show(ui, |ui| {
        let inner_w = (editor_w - 40.0).max(260.0);
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);

        // Header
        ui.horizontal(|ui| {
            let (dot_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 20.0), Sense::hover());
            ui.painter().circle_filled(dot_r.center(), 4.5, tcol);
            ui.label(text_semibold(&profile.label, 18.0, pal.fg));
            soft_tag(ui, &tier_key, tcol, pal);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(primary_button("Test Live", pal)).clicked() {
                    state.flush_pending_save_now();
                    state.trigger_tier_async(tier_key.clone(), true);
                }
                if is_builtin {
                    if ui.add(ghost_button("Reset Tier", pal)).clicked() {
                        tier_reset = true;
                    }
                } else if ui.add(ghost_button("Delete Tier", pal)).clicked() {
                    tier_delete = true;
                }
            });
        });

        ui.add_space(10.0);

        // Compact metadata row
        ui.horizontal_wrapped(|ui| {
            if toggle_switch(ui, &mut profile.enabled, "Enabled", pal).changed() {
                immediate_save = true;
            }
            ui.add_space(10.0);
            ui.label(RichText::new("Label:").size(12.5).color(pal.muted));
            let lbl_resp = ui
                .add(egui::TextEdit::singleline(&mut state.tier_label_input).desired_width(136.0));
            let enter_pressed =
                lbl_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (lbl_resp.lost_focus() || enter_pressed)
                && !state.tier_label_input.trim().is_empty()
                && state.tier_label_input.trim() != profile.label
            {
                profile.label = state.tier_label_input.trim().to_string();
                immediate_save = true;
            }
            ui.add_space(10.0);
            ui.label(RichText::new("Priority:").size(12.5).color(pal.muted));
            let r_pri = ui.add(egui::DragValue::new(&mut profile.priority).range(1..=20));
            if r_pri.changed() {
                draft_changed = true;
            }
            if r_pri.dragged() {
                draft_dragging = true;
            }
            if r_pri.drag_stopped() {
                draft_drag_stopped = true;
            }
            if r_pri.lost_focus() {
                draft_lost_focus = true;
            }
            ui.add_space(10.0);
            ui.label(RichText::new("Cooldown:").size(12.5).color(pal.muted));
            let r_cd = ui.add(
                egui::DragValue::new(&mut profile.cooldown_ms)
                    .range(50..=300_000)
                    .speed(25.0)
                    .suffix(" ms"),
            );
            if r_cd.changed() {
                draft_changed = true;
            }
            if r_cd.dragged() {
                draft_dragging = true;
            }
            if r_cd.drag_stopped() {
                draft_drag_stopped = true;
            }
            if r_cd.lost_focus() {
                draft_lost_focus = true;
            }
        });

        ui.add_space(14.0);

        // Signature Waveform Canvas
        let total_ms = pattern_total_ms(&profile.steps);
        let eff_peak =
            (pattern_effective_peak(&profile.steps, &state.config.safety) * 100.0).round() as u32;
        ui.horizontal(|ui| {
            ui.label(text_semibold("Pattern waveform", 14.0, pal.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("Peak {eff_peak}%"))
                        .monospace()
                        .size(11.5)
                        .color(pal.accent),
                );
                ui.label(
                    RichText::new(format!("{total_ms} ms"))
                        .monospace()
                        .size(11.5)
                        .color(pal.muted),
                );
                ui.label(
                    RichText::new(format!("{} steps", profile.steps.len()))
                        .size(11.5)
                        .color(pal.muted),
                );
            });
        });
        ui.add_space(6.0);
        paint_pattern_waveform(ui, &profile.steps, &state.config.safety, tcol, pal);

        ui.add_space(14.0);

        // Presets strip
        ui.label(text_semibold("Presets", 13.5, pal.fg));
        ui.add_space(4.0);
        let matched_preset = matching_preset_index(&profile.steps);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (idx, preset) in VIBRATION_PRESETS.iter().enumerate() {
                let is_match = matched_preset == Some(idx);
                let btn = if is_match {
                    primary_button(preset.name, pal).min_size(Vec2::new(0.0, 28.0))
                } else {
                    secondary_button(preset.name, pal).min_size(Vec2::new(0.0, 28.0))
                };
                if ui.add(btn).on_hover_text(preset.description).clicked() {
                    profile.steps = preset.to_steps();
                    immediate_save = true;
                }
            }
        });

        ui.add_space(14.0);
        hairline(ui, pal);
        ui.add_space(12.0);

        // Compact Hairline-Ruled Step Table (zero nested cards!)
        ui.horizontal(|ui| {
            ui.label(text_semibold(
                format!("Steps ({}/{})", profile.steps.len(), MAX_PATTERN_STEPS),
                14.0,
                pal.fg,
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_add = profile.steps.len() < MAX_PATTERN_STEPS;
                if ui
                    .add_enabled(can_add, secondary_button("+ Add step", pal))
                    .clicked()
                {
                    let last = profile.steps.last().cloned().unwrap_or(HapticStep {
                        intensity: 0.5,
                        duration_ms: 120,
                        pause_ms: 40,
                    });
                    profile.steps.push(HapticStep {
                        intensity: last.intensity,
                        duration_ms: last.duration_ms,
                        pause_ms: 0,
                    });
                    immediate_save = true;
                }
            });
        });

        ui.add_space(8.0);
        let step_count = profile.steps.len();
        let mut remove_idx: Option<usize> = None;
        let mut swap_pair: Option<(usize, usize)> = None;
        let mut dup_idx: Option<usize> = None;

        let single_row_steps = inner_w >= 620.0;
        for (idx, step) in profile.steps.iter_mut().enumerate() {
            if idx > 0 {
                hairline(ui, pal);
            }
            ui.add_space(6.0);
            let mut pct = (step.intensity * 100.0).round() as u32;
            let render_step_actions =
                |ui: &mut Ui,
                 remove_idx: &mut Option<usize>,
                 dup_idx: &mut Option<usize>,
                 swap_pair: &mut Option<(usize, usize)>| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding = Vec2::new(7.0, 3.0);
                        if ui
                            .add_enabled(step_count > 1, compact_step_btn("Del", pal))
                            .on_hover_text("Delete step")
                            .clicked()
                        {
                            *remove_idx = Some(idx);
                        }
                        if ui
                            .add_enabled(
                                step_count < MAX_PATTERN_STEPS,
                                compact_step_btn("Dup", pal),
                            )
                            .on_hover_text("Duplicate step")
                            .clicked()
                        {
                            *dup_idx = Some(idx);
                        }
                        if ui
                            .add_enabled(idx + 1 < step_count, compact_step_btn("Down", pal))
                            .on_hover_text("Move down")
                            .clicked()
                        {
                            *swap_pair = Some((idx, idx + 1));
                        }
                        if ui
                            .add_enabled(idx > 0, compact_step_btn("Up", pal))
                            .on_hover_text("Move up")
                            .clicked()
                        {
                            *swap_pair = Some((idx - 1, idx));
                        }
                    });
                };

            let render_hold_pause =
                |ui: &mut Ui, step: &mut HapticStep| -> (bool, bool, bool, bool) {
                    let (mut chg, mut drg, mut stp, mut lf) = (false, false, false, false);
                    ui.label(RichText::new("Hold:").size(12.0).color(pal.muted));
                    let r_dur = ui.add(
                        egui::DragValue::new(&mut step.duration_ms)
                            .range(10..=10_000)
                            .speed(10.0)
                            .suffix(" ms"),
                    );
                    chg |= r_dur.changed();
                    drg |= r_dur.dragged();
                    stp |= r_dur.drag_stopped();
                    lf |= r_dur.lost_focus();

                    ui.label(RichText::new("Pause:").size(12.0).color(pal.muted));
                    let r_pause = ui.add(
                        egui::DragValue::new(&mut step.pause_ms)
                            .range(0..=10_000)
                            .speed(10.0)
                            .suffix(" ms"),
                    );
                    chg |= r_pause.changed();
                    drg |= r_pause.dragged();
                    stp |= r_pause.drag_stopped();
                    lf |= r_pause.lost_focus();
                    (chg, drg, stp, lf)
                };

            if single_row_steps {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.spacing_mut().slider_width = 96.0;
                    ui.label(
                        RichText::new(format!("#{}", idx + 1))
                            .monospace()
                            .size(12.5)
                            .color(tcol),
                    );
                    ui.label(RichText::new("Power:").size(12.0).color(pal.muted));
                    let r_pwr = ui.add(egui::Slider::new(&mut pct, 0..=100).suffix("%"));
                    if r_pwr.changed() {
                        step.intensity = (pct as f64 / 100.0).clamp(0.0, 1.0);
                        draft_changed = true;
                    }
                    draft_dragging |= r_pwr.dragged();
                    draft_drag_stopped |= r_pwr.drag_stopped();
                    draft_lost_focus |= r_pwr.lost_focus();

                    let (c, d, s, l) = render_hold_pause(ui, step);
                    draft_changed |= c;
                    draft_dragging |= d;
                    draft_drag_stopped |= s;
                    draft_lost_focus |= l;
                    render_step_actions(ui, &mut remove_idx, &mut dup_idx, &mut swap_pair);
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.spacing_mut().slider_width = 110.0;
                    ui.label(
                        RichText::new(format!("#{}", idx + 1))
                            .monospace()
                            .size(12.5)
                            .color(tcol),
                    );
                    ui.label(RichText::new("Power:").size(12.0).color(pal.muted));
                    let r_pwr = ui.add(egui::Slider::new(&mut pct, 0..=100).suffix("%"));
                    if r_pwr.changed() {
                        step.intensity = (pct as f64 / 100.0).clamp(0.0, 1.0);
                        draft_changed = true;
                    }
                    draft_dragging |= r_pwr.dragged();
                    draft_drag_stopped |= r_pwr.drag_stopped();
                    draft_lost_focus |= r_pwr.lost_focus();
                    render_step_actions(ui, &mut remove_idx, &mut dup_idx, &mut swap_pair);
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (c, d, s, l) = render_hold_pause(ui, step);
                    draft_changed |= c;
                    draft_dragging |= d;
                    draft_drag_stopped |= s;
                    draft_lost_focus |= l;
                });
            }
            ui.add_space(6.0);
        }

        if let Some(i) = remove_idx
            && profile.steps.len() > 1
        {
            profile.steps.remove(i);
            immediate_save = true;
        }
        if let Some((a, b)) = swap_pair {
            profile.steps.swap(a, b);
            immediate_save = true;
        }
        if let Some(i) = dup_idx
            && profile.steps.len() < MAX_PATTERN_STEPS
        {
            let cloned = profile.steps[i].clone();
            profile.steps.insert(i + 1, cloned);
            immediate_save = true;
        }

        let draft_commit = draft_drag_stopped
            || (draft_lost_focus && !draft_dragging && !state.draft_drag_this_frame);
        if tier_reset {
            let mut next = state.config.clone();
            if reset_tier_to_default(&mut next, &tier_key) {
                state
                    .save_and_apply_config(next, &format!("Reset '{tier_key}' to default pattern"));
            }
        } else if tier_delete && !is_builtin {
            let mut next = state.config.clone();
            next.tiers.remove(&tier_key);
            state.selected_tier = "rare".to_string();
            state.save_and_apply_config(next, &format!("Deleted custom tier '{tier_key}'"));
            state.sync_selected_tier_label();
        } else if immediate_save {
            let mut next = state.config.clone();
            next.tiers.insert(tier_key.clone(), profile);
            state.save_and_apply_config(next, &format!("Saved '{tier_key}' pattern"));
        } else if draft_changed {
            state.config.tiers.insert(tier_key.clone(), profile);
            state.mark_draft_config_change(
                format!("Saved '{tier_key}' pattern"),
                draft_dragging,
                draft_commit,
            );
        } else if draft_commit && state.pending_save.is_some() {
            state.flush_pending_save_now();
        } else if draft_dragging {
            state.note_draft_drag_active();
        }
    });
}

fn compact_step_btn(label: &str, pal: &DesktopPalette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label).size(11.0).color(pal.muted))
        .fill(egui::Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, pal.rule.gamma_multiply(0.55)))
        .corner_radius(CornerRadius::same(6))
        .min_size(Vec2::new(0.0, 24.0))
}

fn paint_pattern_waveform(
    ui: &mut Ui,
    steps: &[HapticStep],
    safety: &SafetyConfig,
    tier_col: egui::Color32,
    pal: &DesktopPalette,
) {
    let desired = Vec2::new(ui.available_width().max(240.0), 108.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(10), pal.recessed);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, pal.rule.gamma_multiply(0.6)),
        StrokeKind::Inside,
    );

    let inner = rect.shrink2(Vec2::new(12.0, 12.0));

    // Subtle graduated reference lines at 25%, 50%, 75%
    for frac in [0.25_f32, 0.50, 0.75] {
        let y = inner.bottom() - inner.height() * frac;
        painter.line_segment(
            [Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)],
            Stroke::new(0.7, pal.rule.gamma_multiply(0.32)),
        );
    }

    let total_ms = pattern_total_ms(steps).max(1) as f32;
    let max_cap = safety.max_intensity.clamp(0.05, 1.0) as f32;
    let scale = safety.intensity_scale.clamp(0.05, 2.0) as f32;

    let mut cursor_x = inner.left();
    for (idx, step) in steps.iter().enumerate() {
        let w = (step.duration_ms as f32 / total_ms) * inner.width();
        let raw_h = (step.intensity.clamp(0.0, 1.0) as f32) * inner.height();
        let eff = ((step.intensity as f32) * scale).clamp(0.0, max_cap);
        let eff_h = eff * inner.height();

        let bar_w = (w - 3.0).max(5.0);
        // Unclamped ghost silhouette when scaled past ceiling
        let raw_rect = Rect::from_min_max(
            Pos2::new(cursor_x, inner.bottom() - raw_h.max(2.0)),
            Pos2::new(cursor_x + bar_w, inner.bottom()),
        );
        painter.rect_filled(
            raw_rect,
            CornerRadius::same(4),
            tier_col.gamma_multiply(0.18),
        );

        // Effective output bar
        let eff_rect = Rect::from_min_max(
            Pos2::new(cursor_x, inner.bottom() - eff_h.max(2.0)),
            Pos2::new(cursor_x + bar_w, inner.bottom()),
        );
        painter.rect_filled(eff_rect, CornerRadius::same(4), tier_col);

        // Top machined edge highlight
        if eff_h >= 6.0 {
            painter.line_segment(
                [
                    Pos2::new(eff_rect.left() + 3.0, eff_rect.top() + 1.0),
                    Pos2::new(eff_rect.right() - 3.0, eff_rect.top() + 1.0),
                ],
                Stroke::new(1.2, pal.edge_light),
            );
        }

        if bar_w >= 22.0 {
            let (label_y, label_col) = if eff_h >= 20.0 {
                (inner.bottom() - 9.0, pal.accent_fg)
            } else {
                ((eff_rect.top() - 8.0).max(inner.top() + 8.0), pal.muted)
            };
            painter.text(
                Pos2::new(cursor_x + bar_w * 0.5, label_y),
                egui::Align2::CENTER_CENTER,
                format!("#{}", idx + 1),
                egui::FontId::monospace(10.0),
                label_col,
            );
        }

        cursor_x += w;
        if idx + 1 < steps.len() && step.pause_ms > 0 {
            let pause_w = (step.pause_ms as f32 / total_ms) * inner.width();
            cursor_x += pause_w;
        }
    }

    // Safety cap ceiling hairline
    let cap_y = inner.bottom() - inner.height() * max_cap;
    painter.line_segment(
        [
            Pos2::new(inner.left(), cap_y),
            Pos2::new(inner.right(), cap_y),
        ],
        Stroke::new(1.3, pal.err.gamma_multiply(0.85)),
    );
    painter.text(
        Pos2::new(inner.right() - 4.0, (cap_y - 9.0).max(inner.top() + 9.0)),
        egui::Align2::RIGHT_CENTER,
        format!("Safety cap {}%", (max_cap * 100.0).round() as u32),
        egui::FontId::proportional(11.0),
        pal.err,
    );
}
