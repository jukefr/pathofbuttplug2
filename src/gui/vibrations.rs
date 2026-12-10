use crate::config::{HapticStep, SafetyConfig, TierProfile, default_tiers};
use crate::gui::state::{DesktopAppState, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, card_frame, pill_badge, section_heading, subcard_frame, tier_color,
};
use crate::vibes::{
    MAX_PATTERN_STEPS, VIBRATION_PRESETS, VibrationFeel, format_pattern_sparkline,
    matching_preset_index, ordered_tier_keys, pattern_effective_peak, pattern_total_ms,
    reset_tier_to_default,
};
use egui::{CornerRadius, Pos2, Rect, RichText, Stroke, Ui, Vec2};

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
    // Section 1: Global Safety & Feel Controls
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Global Safety & Intensity Limits")
                    .size(16.0)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Reset All Tiers & Safety").clicked() {
                    let mut next = state.config.clone();
                    for (k, v) in default_tiers() {
                        next.tiers.insert(k, v);
                    }
                    next.safety = SafetyConfig::default();
                    state.save_and_apply_config(next, "Restored all default vibration patterns");
                }
            });
        });
        ui.label(
            RichText::new(
                "Safety cap is enforced on every single command, including previews and HTTP API triggers.",
            )
            .size(12.5)
            .color(pal.muted),
        );

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Feel Preset:").strong());
            let cur_feel = VibrationFeel::detect(&state.config.safety);
            for feel in [
                VibrationFeel::Gentle,
                VibrationFeel::Balanced,
                VibrationFeel::Intense,
            ] {
                let active = cur_feel == feel;
                let btn = egui::Button::new(
                    RichText::new(feel.summary()).color(if active {
                        pal.accent_fg
                    } else {
                        pal.fg
                    }),
                )
                .fill(if active { pal.accent } else { pal.card_elevated });
                if ui.add(btn).clicked() {
                    let mut next = state.config.clone();
                    feel.apply(&mut next.safety);
                    state.save_and_apply_config(next, &format!("Applied {} feel", feel.label()));
                }
            }
        });

        ui.add_space(6.0);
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
                ui.label("Max Ceiling:");
                let r_max = ui.add(egui::Slider::new(&mut max_pct, 5..=100).suffix("%"));
                ui.add_space(12.0);
                ui.label("Global Scale:");
                let r_scale = ui.add(egui::Slider::new(&mut scale_pct, 5..=200).suffix("%"));
                (r_max, r_scale)
            })
            .inner
        } else {
            let r_max = ui
                .horizontal(|ui| {
                    ui.label("Max Ceiling:");
                    ui.add(egui::Slider::new(&mut max_pct, 5..=100).suffix("%"))
                })
                .inner;
            let r_scale = ui
                .horizontal(|ui| {
                    ui.label("Global Scale:");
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
        if ui
            .checkbox(&mut preempt, "Higher-priority drops preempt active pattern")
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

    // Ensure selected tier exists and keep persistent label buffer synced.
    let ordered_keys = ordered_tier_keys(&state.config);
    if !state.config.tiers.contains_key(&state.selected_tier)
        && let Some(first) = ordered_keys.first()
    {
        state.selected_tier = first.clone();
    }
    state.sync_selected_tier_label();

    // Section 2: Responsive Tier List + Pattern Editor (side-by-side when wide, stacked when narrow)
    let avail_w = ui.available_width();
    if avail_w >= 720.0 {
        let gap = ui.spacing().item_spacing.x;
        let list_w = (avail_w * 0.32).clamp(250.0, 290.0);
        let editor_w = (avail_w - list_w - gap).max(340.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(list_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(list_w);
                    render_tier_list_card(ui, list_w, &ordered_keys, false, state, pal);
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(editor_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(editor_w);
                    render_tier_editor_card(ui, editor_w, state, pal);
                },
            );
        });
    } else {
        render_tier_list_card(ui, avail_w, &ordered_keys, true, state, pal);
        ui.add_space(12.0);
        render_tier_editor_card(ui, avail_w, state, pal);
    }
}

fn render_tier_list_card(
    ui: &mut Ui,
    list_w: f32,
    ordered_keys: &[String],
    compact_scroll: bool,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
) {
    card_frame(pal).show(ui, |ui| {
        let inner_w = (list_w - 28.0).max(180.0);
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        section_heading(
            ui,
            "Tiers & Game Events",
            "Select a tier to edit its waveform.",
            pal,
        );
        let row_w = (inner_w - if compact_scroll { 30.0 } else { 18.0 }).max(160.0);
        let render_rows = |ui: &mut Ui, state: &mut DesktopAppState| {
            for key in ordered_keys {
                let Some(profile) = state.config.tiers.get(key).cloned() else {
                    continue;
                };
                let selected = state.selected_tier == *key;
                let col = tier_color(key, pal);
                let spark = format_pattern_sparkline(&profile.steps, &state.config.safety);
                let dur_ms = pattern_total_ms(&profile.steps);

                let fill = if selected {
                    pal.accent
                        .gamma_multiply(if pal.dark { 0.22 } else { 0.14 })
                } else {
                    pal.card_elevated
                };
                let stroke = if selected {
                    Stroke::new(1.4, pal.accent)
                } else {
                    Stroke::new(1.0, pal.border.gamma_multiply(0.6))
                };

                egui::Frame::new()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(row_w);
                        ui.horizontal(|ui| {
                            let mut enabled = profile.enabled;
                            if ui.checkbox(&mut enabled, "").changed() {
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
                            let resp = ui.selectable_label(
                                selected,
                                RichText::new(&profile.label)
                                    .strong()
                                    .color(if profile.enabled { col } else { pal.muted }),
                            );
                            if resp.clicked() && state.selected_tier != *key {
                                state.flush_pending_save_now();
                                state.selected_tier = key.clone();
                                state.sync_selected_tier_label();
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button("Play")
                                        .on_hover_text("Test pattern")
                                        .clicked()
                                    {
                                        state.flush_pending_save_now();
                                        state.trigger_tier_async(key.clone(), true);
                                    }
                                    ui.label(
                                        RichText::new(format!("{dur_ms}ms"))
                                            .size(11.0)
                                            .color(pal.muted),
                                    );
                                },
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("P{} · {key}", profile.priority))
                                    .size(11.0)
                                    .color(pal.muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(spark).monospace().size(12.0).color(col),
                                    );
                                },
                            );
                        });
                    });
                ui.add_space(5.0);
            }
        };
        if compact_scroll {
            egui::ScrollArea::vertical()
                .id_salt("vibrations_narrow_tier_list")
                .max_height(220.0)
                .auto_shrink([false, false])
                .show(ui, |ui| render_rows(ui, state));
        } else {
            render_rows(ui, state);
        }

        ui.add_space(6.0);
        ui.collapsing("+ Add Custom Tier", |ui| {
            ui.label(
                RichText::new("Custom tiers can be triggered via HTTP `/event` or CLI `emit`.")
                    .size(11.0)
                    .color(pal.muted),
            );
            let input_w = (inner_w - 26.0).max(140.0);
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
            if ui.button("Create Tier").clicked() {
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

fn render_tier_editor_card(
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

    card_frame(pal).show(ui, |ui| {
        let inner_w = (editor_w - 28.0).max(240.0);
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.horizontal(|ui| {
            pill_badge(ui, &tier_key.to_uppercase(), tcol, pal.dark);
            ui.label(RichText::new(&profile.label).size(17.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Test Live").strong().color(pal.accent_fg))
                            .fill(pal.accent),
                    )
                    .clicked()
                {
                    state.flush_pending_save_now();
                    state.trigger_tier_async(tier_key.clone(), true);
                }
                if is_builtin {
                    if ui.button("Reset Tier").clicked() {
                        tier_reset = true;
                    }
                } else if ui.button("Delete Tier").clicked() {
                    tier_delete = true;
                }
            });
        });

        ui.add_space(8.0);

        // Tier metadata controls
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut profile.enabled, "Enabled").changed() {
                immediate_save = true;
            }
            ui.add_space(8.0);
            ui.label("Label:");
            let lbl_resp = ui
                .add(egui::TextEdit::singleline(&mut state.tier_label_input).desired_width(140.0));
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
            ui.label("Priority:");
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
            ui.add_space(8.0);
            ui.label("Cooldown:");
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

        ui.add_space(10.0);

        // Visual Waveform Canvas
        let total_ms = pattern_total_ms(&profile.steps);
        let eff_peak =
            (pattern_effective_peak(&profile.steps, &state.config.safety) * 100.0).round() as u32;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Pattern Waveform").strong());
            ui.label(
                RichText::new(format!(
                    "{} step(s) · Total {} ms · Effective Peak {}%",
                    profile.steps.len(),
                    total_ms,
                    eff_peak
                ))
                .size(12.0)
                .color(pal.muted),
            );
        });
        paint_pattern_waveform(ui, &profile.steps, &state.config.safety, tcol, pal);

        ui.add_space(10.0);

        // Built-in Pattern Presets
        ui.label(RichText::new("Built-in Presets").strong());
        let matched_preset = matching_preset_index(&profile.steps);
        ui.horizontal_wrapped(|ui| {
            for (idx, preset) in VIBRATION_PRESETS.iter().enumerate() {
                let is_match = matched_preset == Some(idx);
                let btn =
                    egui::Button::new(RichText::new(preset.name).size(12.0).color(if is_match {
                        pal.accent_fg
                    } else {
                        pal.fg
                    }))
                    .fill(if is_match {
                        pal.accent
                    } else {
                        pal.card_elevated
                    });
                if ui.add(btn).on_hover_text(preset.description).clicked() {
                    profile.steps = preset.to_steps();
                    immediate_save = true;
                }
            }
        });

        ui.add_space(10.0);

        // Per-Step Editor
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "Vibration Steps ({}/{})",
                    profile.steps.len(),
                    MAX_PATTERN_STEPS
                ))
                .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_add = profile.steps.len() < MAX_PATTERN_STEPS;
                if ui
                    .add_enabled(can_add, egui::Button::new("+ Add Step"))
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

        ui.add_space(4.0);
        let step_count = profile.steps.len();
        let mut remove_idx: Option<usize> = None;
        let mut swap_pair: Option<(usize, usize)> = None;
        let mut dup_idx: Option<usize> = None;

        for (idx, step) in profile.steps.iter_mut().enumerate() {
            subcard_frame(pal).show(ui, |ui| {
                ui.set_min_width((inner_w - 22.0).max(200.0));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Step #{}", idx + 1))
                            .monospace()
                            .strong()
                            .color(tcol),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(step_count > 1, egui::Button::new("Del"))
                            .on_hover_text("Delete step")
                            .clicked()
                        {
                            remove_idx = Some(idx);
                        }
                        if ui
                            .add_enabled(step_count < MAX_PATTERN_STEPS, egui::Button::new("Dup"))
                            .on_hover_text("Duplicate step")
                            .clicked()
                        {
                            dup_idx = Some(idx);
                        }
                        if ui
                            .add_enabled(idx + 1 < step_count, egui::Button::new("Down"))
                            .on_hover_text("Move down")
                            .clicked()
                        {
                            swap_pair = Some((idx, idx + 1));
                        }
                        if ui
                            .add_enabled(idx > 0, egui::Button::new("Up"))
                            .on_hover_text("Move up")
                            .clicked()
                        {
                            swap_pair = Some((idx - 1, idx));
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    let mut pct = (step.intensity * 100.0).round() as u32;
                    ui.label("Power:");
                    let r_pwr = ui.add(egui::Slider::new(&mut pct, 0..=100).suffix("%"));
                    if r_pwr.changed() {
                        step.intensity = (pct as f64 / 100.0).clamp(0.0, 1.0);
                        draft_changed = true;
                    }
                    if r_pwr.dragged() {
                        draft_dragging = true;
                    }
                    if r_pwr.drag_stopped() {
                        draft_drag_stopped = true;
                    }
                    if r_pwr.lost_focus() {
                        draft_lost_focus = true;
                    }

                    ui.label("Hold:");
                    let r_dur = ui.add(
                        egui::DragValue::new(&mut step.duration_ms)
                            .range(10..=10_000)
                            .speed(10.0)
                            .suffix(" ms"),
                    );
                    if r_dur.changed() {
                        draft_changed = true;
                    }
                    if r_dur.dragged() {
                        draft_dragging = true;
                    }
                    if r_dur.drag_stopped() {
                        draft_drag_stopped = true;
                    }
                    if r_dur.lost_focus() {
                        draft_lost_focus = true;
                    }

                    ui.label("Pause:");
                    let r_pause = ui.add(
                        egui::DragValue::new(&mut step.pause_ms)
                            .range(0..=10_000)
                            .speed(10.0)
                            .suffix(" ms"),
                    );
                    if r_pause.changed() {
                        draft_changed = true;
                    }
                    if r_pause.dragged() {
                        draft_dragging = true;
                    }
                    if r_pause.drag_stopped() {
                        draft_drag_stopped = true;
                    }
                    if r_pause.lost_focus() {
                        draft_lost_focus = true;
                    }
                });
            });
            ui.add_space(4.0);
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

fn paint_pattern_waveform(
    ui: &mut Ui,
    steps: &[HapticStep],
    safety: &SafetyConfig,
    tier_col: egui::Color32,
    pal: &DesktopPalette,
) {
    let desired = Vec2::new(ui.available_width().max(240.0), 110.0);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(8), pal.input_bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, pal.border.gamma_multiply(0.8)),
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink2(Vec2::new(10.0, 10.0));

    // Horizontal grid lines at 25%, 50%, 75%
    for frac in [0.25_f32, 0.50, 0.75] {
        let y = inner.bottom() - inner.height() * frac;
        painter.line_segment(
            [Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)],
            Stroke::new(0.7, pal.border.gamma_multiply(0.35)),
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

        let bar_w = (w - 2.0).max(4.0);
        // Raw step ghost bar
        let raw_rect = Rect::from_min_max(
            Pos2::new(cursor_x, inner.bottom() - raw_h.max(2.0)),
            Pos2::new(cursor_x + bar_w, inner.bottom()),
        );
        painter.rect_filled(
            raw_rect,
            CornerRadius::same(3),
            tier_col.gamma_multiply(0.22),
        );

        // Effective safety-clamped intensity bar
        let eff_rect = Rect::from_min_max(
            Pos2::new(cursor_x, inner.bottom() - eff_h.max(2.0)),
            Pos2::new(cursor_x + bar_w, inner.bottom()),
        );
        painter.rect_filled(eff_rect, CornerRadius::same(3), tier_col);

        if bar_w >= 20.0 {
            painter.text(
                Pos2::new(cursor_x + bar_w * 0.5, inner.bottom() - 8.0),
                egui::Align2::CENTER_CENTER,
                format!("#{}", idx + 1),
                egui::FontId::monospace(10.0),
                pal.accent_fg,
            );
        }

        cursor_x += w;
        if idx + 1 < steps.len() && step.pause_ms > 0 {
            let pause_w = (step.pause_ms as f32 / total_ms) * inner.width();
            cursor_x += pause_w;
        }
    }

    // Safety cap ceiling line
    let cap_y = inner.bottom() - inner.height() * max_cap;
    painter.line_segment(
        [
            Pos2::new(inner.left(), cap_y),
            Pos2::new(inner.right(), cap_y),
        ],
        Stroke::new(1.5, pal.err),
    );
    painter.text(
        Pos2::new(inner.right() - 4.0, (cap_y - 8.0).max(inner.top() + 8.0)),
        egui::Align2::RIGHT_CENTER,
        format!("Safety Cap {}%", (max_cap * 100.0).round() as u32),
        egui::FontId::proportional(10.5),
        pal.err,
    );
}
