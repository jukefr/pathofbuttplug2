use crate::config::{HapticStep, SafetyConfig, TierProfile, default_tiers};
use crate::gui::state::{DesktopAppState, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, HeaderPass, band_action_button, bill_panel, compact_switch, contrast_fg_for,
    ghost_button, hairline, primary_button, secondary_button, segment_button, segmented_bar,
    text_display, text_semibold, tier_color, toggle_switch,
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

fn format_duration_friendly(ms: u64) -> String {
    if ms >= 1000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{ms}ms")
    }
}

pub fn render_vibrations(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Panel 1: Calm Overall Strength & Safety card (quiet 4px Sky Blue top strip)
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBar,
        false,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display("OVERALL STRENGTH & SAFETY", 13.5, band_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(ghost_button("Reset all", pal).min_size(Vec2::new(0.0, 24.0)))
                        .on_hover_text(
                            "Restore all vibration patterns and safety limits to defaults",
                        )
                        .clicked()
                    {
                        let mut next = state.config.clone();
                        for (k, v) in default_tiers() {
                            next.tiers.insert(k, v);
                        }
                        next.safety = SafetyConfig::default();
                        state
                            .save_and_apply_config(next, "Restored all default vibration patterns");
                    }
                });
            });
        },
        |ui, state| {
            ui.label(
                RichText::new(
                    "Your toy will never go stronger than the safety cap — even during tests.",
                )
                .size(12.5)
                .color(pal.muted),
            );

            ui.add_space(6.0);
            let mut max_pct = (state.config.safety.max_intensity * 100.0).round() as u32;
            let mut scale_pct = (state.config.safety.intensity_scale * 100.0).round() as u32;
            let mut preempt = state.config.safety.preempt_higher_priority;
            let mut slider_changed = false;
            let mut slider_dragging = false;
            let mut slider_drag_stopped = false;
            let mut slider_lost_focus = false;
            let mut preempt_changed = false;

            let cur_feel = VibrationFeel::detect(&state.config.safety);
            let mut chosen_feel: Option<VibrationFeel> = None;

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                segmented_bar(ui, pal, |ui| {
                    for feel in [
                        VibrationFeel::Gentle,
                        VibrationFeel::Balanced,
                        VibrationFeel::Intense,
                    ] {
                        if ui
                            .add(segment_button(feel.label(), cur_feel == feel, pal))
                            .on_hover_text(feel.summary())
                            .clicked()
                        {
                            chosen_feel = Some(feel);
                        }
                    }
                });

                ui.add_space(6.0);
                ui.label(RichText::new("Max Ceiling:").size(13.0).color(pal.fg));
                let r_max = ui
                    .add(egui::Slider::new(&mut max_pct, 5..=100).suffix("%"))
                    .on_hover_text("Hard upper limit for every vibration");
                slider_changed |= r_max.changed();
                slider_dragging |= r_max.dragged();
                slider_drag_stopped |= r_max.drag_stopped();
                slider_lost_focus |= r_max.lost_focus();
            });

            ui.add_space(4.0);
            ui.collapsing("More strength options", |ui| {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Global Scale:").size(12.5).color(pal.muted));
                    let r_scale = ui
                        .add(egui::Slider::new(&mut scale_pct, 5..=200).suffix("%"))
                        .on_hover_text(
                            "Scales all patterns up or down before applying Max Ceiling",
                        );
                    slider_changed |= r_scale.changed();
                    slider_dragging |= r_scale.dragged();
                    slider_drag_stopped |= r_scale.drag_stopped();
                    slider_lost_focus |= r_scale.lost_focus();
                });
                ui.add_space(4.0);
                if toggle_switch(
                    ui,
                    &mut preempt,
                    "Let rarer drops interrupt smaller vibrations immediately",
                    pal,
                )
                .changed()
                {
                    preempt_changed = true;
                }
            });

            if let Some(feel) = chosen_feel {
                let mut next = state.config.clone();
                feel.apply(&mut next.safety);
                state.save_and_apply_config(
                    next,
                    &format!("Vibration strength set to {}", feel.label()),
                );
            } else {
                let slider_commit = slider_drag_stopped
                    || (slider_lost_focus && !slider_dragging && !state.draft_drag_this_frame);
                if slider_changed {
                    state.config.safety.max_intensity = (max_pct as f64 / 100.0).clamp(0.05, 1.0);
                    state.config.safety.intensity_scale =
                        (scale_pct as f64 / 100.0).clamp(0.05, 2.0);
                    state.mark_draft_config_change(
                        "Updated global safety settings",
                        slider_dragging,
                        slider_drag_stopped,
                    );
                    if slider_commit && !slider_drag_stopped {
                        state.request_draft_commit();
                    }
                } else if slider_commit && state.pending_save.is_some() {
                    state.request_draft_commit();
                } else if slider_dragging {
                    state.note_draft_drag_active();
                }
                if preempt_changed {
                    let mut next = state.config.clone();
                    next.safety.preempt_higher_priority = preempt;
                    state.save_and_apply_config(next, "Updated drop interrupt setting");
                }
            }
        },
    );

    ui.add_space(18.0);

    let ordered_keys = ordered_tier_keys(&state.config);
    if !state.config.tiers.contains_key(&state.selected_tier)
        && let Some(first) = ordered_keys.first()
    {
        state.selected_tier = first.clone();
    }
    state.sync_selected_tier_label();

    // Panel 2: Master-Detail Vibration Pattern Studio
    let avail_w = ui.available_width();
    let gap = 20.0;
    if avail_w >= 720.0 {
        let list_w = (avail_w * 0.30).clamp(244.0, 280.0);
        let editor_w = (avail_w - list_w - gap - 8.0).max(380.0);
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
        render_tier_editor_panel(ui, avail_w - 8.0, state, pal);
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
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBar,
        false,
        state,
        |ui, band_fg, _state| {
            ui.label(text_display("DROPS & EVENTS", 12.0, band_fg));
            ui.add_space(2.0);
            ui.label(
                RichText::new("Pick one to customize its feel.")
                    .size(11.5)
                    .color(pal.muted),
            );
        },
        |ui, state| {
            let inner_w = (list_w - 36.0).max(180.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);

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

                    let mut row_clicked = false;
                    let row_frame = egui::Frame::new()
                        .fill(row_bg)
                        .corner_radius(CornerRadius::ZERO)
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
                                            "{} '{}'",
                                            if enabled { "Enabled" } else { "Muted" },
                                            profile.label
                                        ),
                                    );
                                }

                                let play_reserve = 52.0;
                                let middle_w = (ui.available_width() - play_reserve).max(96.0);
                                let name_col = if selected || profile.enabled {
                                    pal.fg
                                } else {
                                    pal.muted
                                };

                                // Whole middle block (swatch + name + strength summary) is clickable to select!
                                let mid_resp = ui
                                    .allocate_ui_with_layout(
                                        Vec2::new(middle_w, 36.0),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| {
                                            ui.set_min_width(middle_w);
                                            ui.set_max_width(middle_w);
                                            ui.spacing_mut().item_spacing.y = 3.0;
                                            ui.horizontal(|ui| {
                                                let (dot_rect, dot_resp) = ui.allocate_exact_size(
                                                    Vec2::new(8.0, 14.0),
                                                    Sense::click(),
                                                );
                                                row_clicked |= dot_resp.clicked();
                                                let sq = Rect::from_center_size(
                                                    dot_rect.center(),
                                                    Vec2::splat(7.0),
                                                );
                                                ui.painter().rect_filled(
                                                    sq,
                                                    CornerRadius::ZERO,
                                                    if profile.enabled {
                                                        col
                                                    } else {
                                                        pal.muted.gamma_multiply(0.45)
                                                    },
                                                );
                                                let lbl = ui.add(
                                                    egui::Label::new(text_semibold(
                                                        &profile.label,
                                                        12.5,
                                                        name_col,
                                                    ))
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                );
                                                row_clicked |= lbl.clicked();
                                            });
                                            ui.horizontal(|ui| {
                                                let sub_lbl = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "{peak_pct}% peak  {}",
                                                            format_duration_friendly(dur_ms)
                                                        ))
                                                        .size(11.0)
                                                        .color(pal.muted),
                                                    )
                                                    .sense(Sense::click()),
                                                );
                                                row_clicked |= sub_lbl.clicked();
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        let bar_total = 38.0;
                                                        let (bar_rect, bar_resp) = ui
                                                            .allocate_exact_size(
                                                                Vec2::new(bar_total, 5.0),
                                                                Sense::click(),
                                                            );
                                                        row_clicked |= bar_resp.clicked();
                                                        let p = ui.painter();
                                                        p.rect_filled(
                                                            bar_rect,
                                                            CornerRadius::ZERO,
                                                            pal.recessed,
                                                        );
                                                        let fill_w = (bar_total
                                                            * (peak_pct as f32 / 100.0))
                                                            .clamp(2.0, bar_total);
                                                        p.rect_filled(
                                                            Rect::from_min_size(
                                                                bar_rect.min,
                                                                Vec2::new(fill_w, 5.0),
                                                            ),
                                                            CornerRadius::ZERO,
                                                            if profile.enabled {
                                                                col
                                                            } else {
                                                                pal.muted.gamma_multiply(0.4)
                                                            },
                                                        );
                                                    },
                                                );
                                            });
                                        },
                                    )
                                    .response;
                                let body_click = ui.interact(
                                    mid_resp.rect,
                                    ui.scope_id().with(("tier_row_select", key)),
                                    Sense::click(),
                                );
                                row_clicked |= body_click.clicked();

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Play").size(11.0).color(pal.fg),
                                                )
                                                .fill(pal.surface)
                                                .stroke(Stroke::new(1.0, pal.rule))
                                                .corner_radius(CornerRadius::ZERO)
                                                .min_size(Vec2::new(0.0, 22.0)),
                                            )
                                            .on_hover_text("Test this vibration now")
                                            .clicked()
                                        {
                                            state.flush_pending_save_now();
                                            state.trigger_tier_async(key.clone(), true);
                                        }
                                    },
                                );
                            });
                        });
                    if row_clicked && state.selected_tier != *key {
                        state.flush_pending_save_now();
                        state.selected_tier = key.clone();
                        state.sync_selected_tier_label();
                    }

                    // Bold 4px Pass-2 Pink left accent bar on selected row
                    if selected {
                        let r = row_frame.response.rect;
                        let bar = Rect::from_min_max(
                            Pos2::new(r.left(), r.top()),
                            Pos2::new(r.left() + 4.0, r.bottom()),
                        );
                        ui.painter().rect_filled(bar, CornerRadius::ZERO, pal.pass2);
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
            ui.collapsing("+ Add custom event", |ui| {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Custom events can be triggered by external scripts or tools.")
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
                        .hint_text("Display name (optional)")
                        .desired_width(input_w),
                );
                if ui.add(secondary_button("Create event", pal)).clicked() {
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
                            "Enter letters, numbers, or underscores (e.g. boss_kill).",
                        );
                    } else if state.config.tiers.contains_key(&key) {
                        state.push_toast(ToastKind::Warn, format!("Event '{key}' already exists."));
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
                        state.save_and_apply_config(next, &format!("Created custom event '{key}'"));
                        state.sync_selected_tier_label();
                    }
                }
            });
        },
    );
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

    let header_title = profile.label.to_uppercase();
    let mut editor_ctx = (state, false, false);
    bill_panel(
        ui,
        pal,
        HeaderPass::Pass2,
        true,
        &mut editor_ctx,
        |ui, band_fg, (state, reset_flag, delete_flag)| {
            ui.horizontal(|ui| {
                ui.label(text_display(&header_title, 14.5, band_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(band_action_button("Test now", pal).min_size(Vec2::new(0.0, 26.0)))
                        .clicked()
                    {
                        state.flush_pending_save_now();
                        state.trigger_tier_async(tier_key.clone(), true);
                    }
                    if is_builtin {
                        if ui
                            .add(secondary_button("Reset", pal).min_size(Vec2::new(0.0, 26.0)))
                            .on_hover_text("Reset this event back to its default vibration")
                            .clicked()
                        {
                            *reset_flag = true;
                        }
                    } else if ui
                        .add(secondary_button("Delete", pal).min_size(Vec2::new(0.0, 26.0)))
                        .clicked()
                    {
                        *delete_flag = true;
                    }
                });
            });
        },
        |ui, (state, reset_flag, delete_flag)| {
            tier_reset = *reset_flag;
            tier_delete = *delete_flag;
            let inner_w = (editor_w - 36.0).max(260.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);

            // 1. Visual Waveform Preview FIRST — immediate clarity!
            let total_ms = pattern_total_ms(&profile.steps);
            let eff_peak = (pattern_effective_peak(&profile.steps, &state.config.safety) * 100.0)
                .round() as u32;
            ui.horizontal(|ui| {
                ui.label(text_semibold("Vibration preview", 13.0, pal.fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}  |  Peak {eff_peak}%",
                            format_duration_friendly(total_ms)
                        ))
                        .size(12.0)
                        .color(pal.muted),
                    );
                });
            });
            ui.add_space(4.0);
            paint_pattern_waveform(ui, &profile.steps, &state.config.safety, tcol, pal);

            ui.add_space(12.0);

            // 2. One-click Feel Presets — the fastest way for anyone to customize!
            ui.label(text_semibold("Quick feel presets", 12.5, pal.fg));
            ui.add_space(4.0);
            let matched_preset = matching_preset_index(&profile.steps);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for (idx, preset) in VIBRATION_PRESETS.iter().enumerate() {
                    let is_match = matched_preset == Some(idx);
                    let btn = if is_match {
                        primary_button(preset.name, pal).min_size(Vec2::new(0.0, 26.0))
                    } else {
                        secondary_button(preset.name, pal).min_size(Vec2::new(0.0, 26.0))
                    };
                    if ui.add(btn).on_hover_text(preset.description).clicked() {
                        profile.steps = preset.to_steps();
                        immediate_save = true;
                    }
                }
            });

            ui.add_space(12.0);
            hairline(ui, pal);
            ui.add_space(10.0);

            // 3. Clean Step Editor
            ui.horizontal(|ui| {
                ui.label(text_semibold(
                    format!(
                        "Fine-tune pulses ({}/{})",
                        profile.steps.len(),
                        MAX_PATTERN_STEPS
                    ),
                    12.5,
                    pal.fg,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_add = profile.steps.len() < MAX_PATTERN_STEPS;
                    if ui
                        .add_enabled(
                            can_add,
                            ghost_button("+ Add pulse", pal).min_size(Vec2::new(0.0, 24.0)),
                        )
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

            ui.add_space(6.0);
            let step_count = profile.steps.len();
            let mut remove_idx: Option<usize> = None;
            let mut swap_pair: Option<(usize, usize)> = None;
            let mut dup_idx: Option<usize> = None;

            let single_row_steps = inner_w >= 655.0;
            for (idx, step) in profile.steps.iter_mut().enumerate() {
                if idx > 0 {
                    hairline(ui, pal);
                }
                ui.add_space(5.0);
                let mut pct = (step.intensity * 100.0).round() as u32;
                let render_step_actions =
                    |ui: &mut Ui,
                     remove_idx: &mut Option<usize>,
                     dup_idx: &mut Option<usize>,
                     swap_pair: &mut Option<(usize, usize)>| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);
                            if ui
                                .add_enabled(step_count > 1, compact_step_btn("Del", pal))
                                .on_hover_text("Remove pulse")
                                .clicked()
                            {
                                *remove_idx = Some(idx);
                            }
                            if ui
                                .add_enabled(
                                    step_count < MAX_PATTERN_STEPS,
                                    compact_step_btn("Dup", pal),
                                )
                                .on_hover_text("Duplicate pulse")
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
                        let r_dur = ui
                            .add(
                                egui::DragValue::new(&mut step.duration_ms)
                                    .range(10..=10_000)
                                    .speed(10.0)
                                    .suffix(" ms"),
                            )
                            .on_hover_text("How long this pulse lasts");
                        chg |= r_dur.changed();
                        drg |= r_dur.dragged();
                        stp |= r_dur.drag_stopped();
                        lf |= r_dur.lost_focus();

                        ui.label(RichText::new("Pause:").size(12.0).color(pal.muted));
                        let r_pause = ui
                            .add(
                                egui::DragValue::new(&mut step.pause_ms)
                                    .range(0..=10_000)
                                    .speed(10.0)
                                    .suffix(" ms"),
                            )
                            .on_hover_text("Rest gap before the next pulse");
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
                        paint_step_index_badge(ui, idx + 1, tcol, pal);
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
                        paint_step_index_badge(ui, idx + 1, tcol, pal);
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
                        ui.add_space(32.0);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (c, d, s, l) = render_hold_pause(ui, step);
                        draft_changed |= c;
                        draft_dragging |= d;
                        draft_drag_stopped |= s;
                        draft_lost_focus |= l;
                    });
                }
                ui.add_space(5.0);
            }

            ui.add_space(8.0);
            hairline(ui, pal);
            ui.add_space(8.0);

            // 4. Quiet Event Details row at bottom (Enabled, Name, Priority, Cooldown)
            ui.horizontal_wrapped(|ui| {
                if toggle_switch(ui, &mut profile.enabled, "Enabled", pal).changed() {
                    immediate_save = true;
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Name:").size(12.0).color(pal.muted));
                let lbl_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.tier_label_input).desired_width(128.0),
                );
                let enter_pressed =
                    lbl_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (lbl_resp.lost_focus() || enter_pressed)
                    && !state.tier_label_input.trim().is_empty()
                    && state.tier_label_input.trim() != profile.label
                {
                    profile.label = state.tier_label_input.trim().to_string();
                    immediate_save = true;
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Priority:").size(12.0).color(pal.muted))
                    .on_hover_text("Higher numbers can interrupt smaller drops");
                let r_pri = ui
                    .add(egui::DragValue::new(&mut profile.priority).range(1..=20))
                    .on_hover_text("Higher numbers can interrupt smaller drops");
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
                ui.add_space(8.0);
                ui.label(RichText::new("Cooldown:").size(12.0).color(pal.muted))
                    .on_hover_text("Wait time before this drop can vibrate again");
                let r_cd = ui
                    .add(
                        egui::DragValue::new(&mut profile.cooldown_ms)
                            .range(50..=300_000)
                            .speed(25.0)
                            .suffix(" ms"),
                    )
                    .on_hover_text("Wait time before this drop can vibrate again");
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
                    state.save_and_apply_config(
                        next,
                        &format!("Reset '{}' to default vibration", profile.label),
                    );
                }
            } else if tier_delete && !is_builtin {
                let mut next = state.config.clone();
                next.tiers.remove(&tier_key);
                state.selected_tier = "rare".to_string();
                state.save_and_apply_config(next, &format!("Deleted custom event '{tier_key}'"));
                state.sync_selected_tier_label();
            } else if immediate_save {
                let mut next = state.config.clone();
                next.tiers.insert(tier_key.clone(), profile);
                state.save_and_apply_config(next, "Saved vibration pattern");
            } else if draft_changed {
                state.config.tiers.insert(tier_key.clone(), profile);
                state.mark_draft_config_change(
                    "Saved vibration pattern",
                    draft_dragging,
                    draft_drag_stopped,
                );
                if draft_commit && !draft_drag_stopped {
                    state.request_draft_commit();
                }
            } else if draft_commit && state.pending_save.is_some() {
                state.request_draft_commit();
            } else if draft_dragging {
                state.note_draft_drag_active();
            }
        },
    );
}

fn paint_step_index_badge(
    ui: &mut Ui,
    index: usize,
    tier_col: egui::Color32,
    pal: &DesktopPalette,
) {
    let fg = contrast_fg_for(tier_col);
    let label = format!("#{index}");
    let desired = Vec2::new(26.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, tier_col);
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, pal.ink),
            StrokeKind::Inside,
        );
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(10.5),
            fg,
        );
    }
}

fn compact_step_btn(label: &str, pal: &DesktopPalette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label).size(11.0).color(pal.fg))
        .fill(pal.surface)
        .stroke(Stroke::new(1.0, pal.rule))
        .corner_radius(CornerRadius::ZERO)
        .min_size(Vec2::new(0.0, 22.0))
}

fn paint_pattern_waveform(
    ui: &mut Ui,
    steps: &[HapticStep],
    safety: &SafetyConfig,
    tier_col: egui::Color32,
    pal: &DesktopPalette,
) {
    let desired = Vec2::new(ui.available_width().max(240.0), 104.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::ZERO, pal.recessed);
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(2.0, pal.ink),
        StrokeKind::Inside,
    );

    let inner = rect.shrink2(Vec2::new(12.0, 12.0));

    // Subtle graduated reference lines at 25%, 50%, 75%
    for frac in [0.25_f32, 0.50, 0.75] {
        let y = inner.bottom() - inner.height() * frac;
        painter.line_segment(
            [Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)],
            Stroke::new(1.0, pal.rule.gamma_multiply(0.42)),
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

        let bar_w = (w - 4.0).max(5.0);
        let raw_rect = Rect::from_min_max(
            Pos2::new(cursor_x, inner.bottom() - raw_h.max(2.0)),
            Pos2::new(cursor_x + bar_w, inner.bottom()),
        );
        painter.rect_filled(raw_rect, CornerRadius::ZERO, tier_col.gamma_multiply(0.24));

        let eff_rect = Rect::from_min_max(
            Pos2::new(cursor_x, inner.bottom() - eff_h.max(2.0)),
            Pos2::new(cursor_x + bar_w, inner.bottom()),
        );
        painter.rect_filled(eff_rect, CornerRadius::ZERO, tier_col);
        painter.rect_stroke(
            eff_rect,
            CornerRadius::ZERO,
            Stroke::new(1.5, pal.ink),
            StrokeKind::Inside,
        );

        if bar_w >= 22.0 {
            let (label_y, label_col) = if eff_h >= 20.0 {
                (inner.bottom() - 9.0, contrast_fg_for(tier_col))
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

    // Safety cap ceiling hairline + crisp non-overlapping tag box
    let cap_y = inner.bottom() - inner.height() * max_cap;
    painter.line_segment(
        [
            Pos2::new(inner.left(), cap_y),
            Pos2::new(inner.right(), cap_y),
        ],
        Stroke::new(2.0, pal.err),
    );
    let cap_label = format!("Cap {}%", (max_cap * 100.0).round() as u32);
    let cap_galley =
        ui.painter()
            .layout_no_wrap(cap_label.clone(), egui::FontId::monospace(10.0), pal.err);
    let tag_w = (cap_galley.size().x + 12.0).max(58.0);
    let tag_pos_y = if cap_y > inner.top() + 18.0 {
        cap_y - 11.0
    } else {
        cap_y + 11.0
    };
    let tag_rect = Rect::from_min_size(
        Pos2::new(inner.right() - tag_w, tag_pos_y - 8.0),
        Vec2::new(tag_w, 16.0),
    );
    painter.rect_filled(tag_rect, CornerRadius::ZERO, pal.surface);
    painter.rect_stroke(
        tag_rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.err),
        StrokeKind::Inside,
    );
    painter.galley(
        tag_rect.center() - cap_galley.size() * 0.5,
        cap_galley,
        pal.err,
    );
}
