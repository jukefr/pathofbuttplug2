use crate::config::{SoundMode, default_screen_color};
use crate::gui::state::{DesktopAppState, FilePickTarget, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, HeaderPass, KOFI_URL, bill_panel, desktop_palette, ghost_button, hairline,
    human_theme_name, human_tier_name, open_external_url, primary_button, recessed_well,
    secondary_button, segment_button, segmented_bar, status_indicator, text_display, text_semibold,
    toggle_switch,
};
use crate::theme::THEME_NAMES;
use crate::vibes::ordered_tier_keys;
use crate::wizard::expand_tilde_path;
use egui::{CornerRadius, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

fn friendly_audio_source_label(src: &str) -> String {
    match src {
        "auto" => "Automatic (Path of Exile 2)".to_string(),
        "default" => "All system audio".to_string(),
        other => other.to_string(),
    }
}

fn friendly_sound_mode_label(mode: SoundMode) -> &'static str {
    match mode {
        SoundMode::Audible => "Audible chimes",
        SoundMode::Ultrasonic => "Silent ultrasonic",
        SoundMode::Legacy => "Legacy",
    }
}

pub fn render_settings(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Panel 1 (Hero Pass-1 Sky Blue): Look & App Behavior — the everyday settings people expect!
    bill_panel(
        ui,
        pal,
        HeaderPass::Pass1,
        false,
        state,
        |ui, band_fg, _state| {
            ui.label(text_display("APPEARANCE & APP BEHAVIOR", 13.5, band_fg));
        },
        |ui, state| {
            ui.label(text_semibold("Color theme", 13.0, pal.fg));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                // Present signature Overprint stocks & Trans Pride first, then the remaining shared palettes
                let mut ordered_themes: Vec<&str> = Vec::with_capacity(THEME_NAMES.len());
                for preferred in ["adaptive", "light", "trans-pride"] {
                    if THEME_NAMES.contains(&preferred) {
                        ordered_themes.push(preferred);
                    }
                }
                for &name in THEME_NAMES {
                    if !ordered_themes.contains(&name) {
                        ordered_themes.push(name);
                    }
                }
                for name in ordered_themes {
                    let preview = desktop_palette(name);
                    let active = state.config.theme.eq_ignore_ascii_case(name);
                    if theme_swatch_card(ui, human_theme_name(name), &preview, active, pal)
                        .clicked()
                    {
                        let mut next = state.config.clone();
                        next.theme = name.to_string();
                        state.save_and_apply_config(
                            next,
                            &format!("Theme switched to {}", human_theme_name(name)),
                        );
                    }
                }
            });

            ui.add_space(12.0);
            hairline(ui, pal);
            ui.add_space(10.0);

            let mut desk = state.config.desktop.clone();
            let mut d_changed = false;
            if toggle_switch(
                ui,
                &mut desk.minimize_to_tray,
                "Keep running in the system tray when I close the window",
                pal,
            )
            .changed()
            {
                d_changed = true;
            }
            ui.add_space(4.0);
            if toggle_switch(
                ui,
                &mut desk.start_minimized,
                "Start hidden in the system tray",
                pal,
            )
            .changed()
            {
                d_changed = true;
            }
            ui.add_space(4.0);
            if toggle_switch(
                ui,
                &mut desk.show_tray_icon,
                "Show system tray icon (takes effect next launch)",
                pal,
            )
            .changed()
            {
                d_changed = true;
            }
            ui.add_space(4.0);
            if toggle_switch(
                ui,
                &mut desk.check_updates_on_startup,
                "Check for app updates automatically when opening",
                pal,
            )
            .changed()
            {
                d_changed = true;
            }
            if d_changed {
                let mut next = state.config.clone();
                next.desktop = desk;
                state.save_and_apply_config(next, "Saved app preferences");
            }

            ui.add_space(12.0);
            hairline(ui, pal);
            ui.add_space(10.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(text_semibold("App menu & startup", 13.0, pal.fg));
                if state.desktop_status.launcher_installed {
                    status_indicator(ui, "Shortcut installed", pal.ok, pal);
                } else {
                    status_indicator(ui, "Not installed", pal.muted, pal);
                }
                if state.desktop_status.autostart_enabled {
                    status_indicator(ui, "Starts on login", pal.accent, pal);
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(secondary_button("Install app shortcut", pal))
                    .clicked()
                {
                    state.install_desktop_shortcut_async(state.desktop_status.autostart_enabled);
                }
                let auto_label = if state.desktop_status.autostart_enabled {
                    "Disable launch at login"
                } else {
                    "Launch at login"
                };
                if ui.add(ghost_button(auto_label, pal)).clicked() {
                    state.toggle_autostart_async(!state.desktop_status.autostart_enabled);
                }
                if (state.desktop_status.launcher_installed
                    || state.desktop_status.autostart_enabled)
                    && ui.add(ghost_button("Remove shortcuts", pal)).clicked()
                {
                    state.uninstall_desktop_shortcut_async();
                }
            });
        },
    );

    ui.add_space(18.0);

    // Panel 2 (Quiet RuleBarPass2): Simple Game Detection toggles + 1-click Screen RGB drawer
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBarPass2,
        false,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display("GAME DETECTION", 13.5, band_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            ghost_button("Refresh Audio Sources", pal)
                                .min_size(Vec2::new(0.0, 24.0)),
                        )
                        .clicked()
                    {
                        state.refresh_environment_async();
                    }
                });
            });
        },
        |ui, state| {
            // Simple audio source dropdown (no scary duplicate raw text input!)
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Listen to audio from")
                        .size(12.5)
                        .color(pal.muted),
                );
                egui::ComboBox::from_id_salt("settings_audio_source_combo")
                    .selected_text(friendly_audio_source_label(&state.config.audio.source))
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        let mut chosen: Option<String> = None;
                        if ui
                            .selectable_label(
                                state.config.audio.source == "auto",
                                "Automatic (Path of Exile 2)",
                            )
                            .clicked()
                        {
                            chosen = Some("auto".into());
                        }
                        if ui
                            .selectable_label(
                                state.config.audio.source == "default",
                                "All system audio",
                            )
                            .clicked()
                        {
                            chosen = Some("default".into());
                        }
                        for src in &state.audio_sources {
                            let def_mark = if src.is_default { " (default)" } else { "" };
                            let label = format!("{} [{}]{def_mark}", src.name, src.kind);
                            if ui
                                .selectable_label(state.config.audio.source == src.id, label)
                                .clicked()
                            {
                                chosen = Some(src.id.clone());
                            }
                        }
                        if let Some(new_src) = chosen {
                            let mut next = state.config.clone();
                            next.audio.source = new_src.clone();
                            state.save_and_apply_config(
                                next,
                                &format!(
                                    "Audio source set to {}",
                                    friendly_audio_source_label(&new_src)
                                ),
                            );
                        }
                    });

                ui.add_space(10.0);
                ui.label(RichText::new("Drop sounds").size(12.5).color(pal.muted));
                let cur_mode = state.config.audio.mode;
                segmented_bar(ui, pal, |ui| {
                    for m in [SoundMode::Audible, SoundMode::Ultrasonic, SoundMode::Legacy] {
                        if ui
                            .add(segment_button(
                                friendly_sound_mode_label(m),
                                cur_mode == m,
                                pal,
                            ))
                            .clicked()
                            && cur_mode != m
                        {
                            let mut next = state.config.clone();
                            next.audio.mode = m;
                            state.save_and_apply_config(next, "Updated drop sound mode");
                        }
                    }
                });
            });

            ui.add_space(10.0);
            hairline(ui, pal);
            ui.add_space(10.0);

            // Plain-English character events (clear master -> indented child triggers)
            let mut lw = state.config.log_watcher.clone();
            let mut lw_changed = false;
            if toggle_switch(
                ui,
                &mut lw.enabled,
                "Character events (react to deaths, level ups, whispers & new areas)",
                pal,
            )
            .changed()
            {
                lw_changed = true;
            }
            ui.add_space(4.0);
            ui.indent("settings_char_events_indent", |ui| {
                ui.add_enabled_ui(lw.enabled, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        if toggle_switch(ui, &mut lw.on_death, "Death", pal).changed() {
                            lw_changed = true;
                        }
                        if toggle_switch(ui, &mut lw.on_level_up, "Level up", pal).changed() {
                            lw_changed = true;
                        }
                        if toggle_switch(ui, &mut lw.on_whisper, "Whisper", pal).changed() {
                            lw_changed = true;
                        }
                        if toggle_switch(ui, &mut lw.on_area_entered, "New area", pal).changed() {
                            lw_changed = true;
                        }
                    });
                });
            });
            if lw_changed {
                let mut next = state.config.clone();
                next.log_watcher = lw;
                state.save_and_apply_config(next, "Updated character event triggers");
            }
            if state.config.log_watcher.enabled {
                if let Some(ref resolved) = state.resolved_log_display {
                    ui.label(
                        RichText::new(format!("Watching PoE2 log automatically ({resolved})"))
                            .size(11.5)
                            .color(pal.muted),
                    );
                } else {
                    ui.label(
                        RichText::new("Waiting for Path of Exile 2 to open.")
                            .size(11.5)
                            .color(pal.muted),
                    );
                }
            }

            ui.add_space(10.0);
            hairline(ui, pal);
            ui.add_space(10.0);

            // Simple muted-play Screen Color toggle + directly reachable collapsing RGB rules
            let mut sc_enabled = state.config.screen.enabled;
            if toggle_switch(
                ui,
                &mut sc_enabled,
                "Detect colored loot borders on screen (only needed if game audio is muted)",
                pal,
            )
            .changed()
            {
                let mut next = state.config.clone();
                next.screen.enabled = sc_enabled;
                state.save_and_apply_config(next, "Updated screen color detection");
            }

            ui.add_space(6.0);
            let tier_keys = ordered_tier_keys(&state.config);
            ui.collapsing("Customize Tier Screen RGB Rules", |ui| {
                ui.add_space(4.0);
                let mut color_save: Option<(String, crate::config::ScreenColorRule)> = None;
                let mut color_reset: Option<String> = None;
                let mut color_dragging = false;
                let mut color_drag_stopped = false;
                let mut color_lost_focus = false;
                let mut picker_changed = false;
                for key in &tier_keys {
                    let Some(mut rule) = state
                        .config
                        .tiers
                        .get(key)
                        .and_then(|p| p.screen_color.clone())
                    else {
                        continue;
                    };
                    let mut changed = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(text_semibold(
                            format!("{:<10}", human_tier_name(key)),
                            12.0,
                            pal.fg,
                        ));
                        ui.label("Border:");
                        if ui.color_edit_button_srgb(&mut rule.border_rgb).changed() {
                            changed = true;
                            picker_changed = true;
                        }
                        ui.label("Bg:");
                        if ui.color_edit_button_srgb(&mut rule.bg_rgb).changed() {
                            changed = true;
                            picker_changed = true;
                        }
                        ui.label("Tol:");
                        let r_tol = ui.add(egui::DragValue::new(&mut rule.tolerance).range(0..=80));
                        if r_tol.changed() {
                            changed = true;
                        }
                        if r_tol.dragged() {
                            color_dragging = true;
                        }
                        if r_tol.drag_stopped() {
                            color_drag_stopped = true;
                        }
                        if r_tol.lost_focus() {
                            color_lost_focus = true;
                        }
                        ui.label("Min WxH:");
                        let r_w = ui.add(egui::DragValue::new(&mut rule.min_width).range(8..=600));
                        if r_w.changed() {
                            changed = true;
                        }
                        if r_w.dragged() {
                            color_dragging = true;
                        }
                        if r_w.drag_stopped() {
                            color_drag_stopped = true;
                        }
                        if r_w.lost_focus() {
                            color_lost_focus = true;
                        }
                        ui.label("x");
                        let r_h = ui.add(egui::DragValue::new(&mut rule.min_height).range(8..=200));
                        if r_h.changed() {
                            changed = true;
                        }
                        if r_h.dragged() {
                            color_dragging = true;
                        }
                        if r_h.drag_stopped() {
                            color_drag_stopped = true;
                        }
                        if r_h.lost_focus() {
                            color_lost_focus = true;
                        }
                        if default_screen_color(key).is_some()
                            && ui.add(ghost_button("Reset", pal)).clicked()
                        {
                            color_reset = Some(key.clone());
                        }
                    });
                    if changed {
                        color_save = Some((key.clone(), rule));
                    }
                }

                let (pointer_down, pointer_released) = ui.ctx().input(|i| {
                    (
                        i.pointer.any_down() || i.any_touches(),
                        i.pointer.any_released(),
                    )
                });
                let ctx_dragging = ui.ctx().dragged_id().is_some();
                let ctx_drag_stopped = ui.ctx().drag_stopped_id().is_some();
                let popup_open = egui::Popup::is_any_open(ui.ctx());

                let mut color_commit = color_drag_stopped
                    || (color_lost_focus && !color_dragging && !state.draft_drag_this_frame);
                if picker_changed {
                    if pointer_down || ctx_dragging {
                        color_dragging = true;
                        color_commit = false;
                        state.color_picker_dragging = true;
                    } else if pointer_released || ctx_drag_stopped {
                        color_commit = true;
                        state.color_picker_dragging = false;
                    }
                } else if state.color_picker_dragging {
                    if popup_open && (pointer_down || ctx_dragging) {
                        color_dragging = true;
                        color_commit = false;
                    } else {
                        state.color_picker_dragging = false;
                        if state.pending_save.is_some()
                            && (pointer_released || ctx_drag_stopped || !popup_open)
                        {
                            color_commit = true;
                        }
                    }
                }

                if let Some(key) = color_reset
                    && let Some(def) = default_screen_color(&key)
                {
                    state.color_picker_dragging = false;
                    let mut next = state.config.clone();
                    if let Some(prof) = next.tiers.get_mut(&key) {
                        prof.screen_color = Some(def);
                    }
                    state.save_and_apply_config(next, &format!("Reset '{key}' screen RGB color"));
                } else if let Some((key, rule)) = color_save {
                    if let Some(prof) = state.config.tiers.get_mut(&key) {
                        prof.screen_color = Some(rule);
                    }
                    let immediate_color_commit =
                        color_drag_stopped || (picker_changed && !color_dragging && color_commit);
                    state.mark_draft_config_change(
                        format!("Updated '{key}' screen RGB rule"),
                        color_dragging,
                        immediate_color_commit,
                    );
                    if color_commit && !immediate_color_commit {
                        state.request_draft_commit();
                    }
                } else if color_commit && state.pending_save.is_some() {
                    state.request_draft_commit();
                } else if color_dragging {
                    state.note_draft_drag_active();
                }
            });
        },
    );

    ui.add_space(18.0);

    // Panel 3 (Quiet RuleBar): Updates, Ko-fi & Collapsed Advanced Tuning/Developer Tools
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBar,
        false,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display(
                    format!("UPDATES & ABOUT  (V{})", env!("CARGO_PKG_VERSION")),
                    13.0,
                    band_fg,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lbl = if state.update_checking {
                        "Checking..."
                    } else {
                        "Check for updates"
                    };
                    if ui
                        .add_enabled(
                            !state.update_checking,
                            secondary_button(lbl, pal).min_size(Vec2::new(0.0, 24.0)),
                        )
                        .clicked()
                    {
                        state.check_updates_async(false);
                    }
                });
            });
        },
        |ui, state| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Free & open-source under GPL-3.0. Enjoying Path of Buttplug 2?")
                        .size(12.5)
                        .color(pal.muted),
                );
                if ui
                    .add(ghost_button("Support on Ko-fi", pal).min_size(Vec2::new(0.0, 24.0)))
                    .on_hover_text("Open https://ko-fi.com/cmoswipe in your browser")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    open_external_url(KOFI_URL);
                }
            });

            if let Some(ref note) = state.update_status_note {
                ui.add_space(4.0);
                ui.label(RichText::new(note).size(12.0).color(pal.muted));
            }

            if let Some(info) = state.update_info.clone() {
                ui.add_space(8.0);
                recessed_well(pal).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(text_semibold(
                            format!(
                                "New version {} available ({})",
                                info.latest_tag, info.asset_name
                            ),
                            13.5,
                            pal.ok,
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let lbl = if state.update_installing {
                                "Verifying SHA-256..."
                            } else {
                                "Download & install"
                            };
                            if ui
                                .add_enabled(!state.update_installing, primary_button(lbl, pal))
                                .clicked()
                            {
                                state.install_update_async();
                            }
                        });
                    });
                    if !info.release_body.trim().is_empty() {
                        let bullets =
                            crate::updater::parse_changelog_bullets(&info.release_body, 6, 92);
                        for b in bullets {
                            let clean = b.trim_start_matches("- ").trim();
                            ui.label(
                                RichText::new(format!("- {clean}"))
                                    .size(12.0)
                                    .color(pal.muted),
                            );
                        }
                    }
                });
            }

            ui.add_space(10.0);
            hairline(ui, pal);
            ui.add_space(8.0);

            // Collapsed Drawer 1: Advanced Audio, DSP & Log/Screen Tuning
            ui.collapsing("Advanced audio, DSP & log tuning", |ui| {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Custom source ID:")
                            .size(12.0)
                            .color(pal.muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.custom_audio_source_input)
                            .hint_text("auto, default, process:PathOfExile...")
                            .desired_width(220.0),
                    );
                    if ui.add(secondary_button("Apply", pal)).clicked() {
                        let raw = state.custom_audio_source_input.trim();
                        let mut next = state.config.clone();
                        next.audio.source = if raw.is_empty() {
                            "auto".to_string()
                        } else {
                            raw.to_string()
                        };
                        state.save_and_apply_config(next, "Updated audio capture source");
                    }
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let mut dual_band = state.config.audio.dual_band;
                    let mut changed = false;
                    if toggle_switch(ui, &mut dual_band, "Dual-band ultrasonic", pal).changed() {
                        changed = true;
                    }
                    ui.add_space(12.0);
                    ui.label(RichText::new("Sample rate").size(12.0).color(pal.muted));
                    let mut sr = state.config.audio.sample_rate;
                    egui::ComboBox::from_id_salt("settings_sample_rate")
                        .selected_text(format!("{sr} Hz"))
                        .width(104.0)
                        .show_ui(ui, |ui| {
                            for rate in [44_100_u32, 48_000, 96_000, 192_000] {
                                if ui
                                    .selectable_value(&mut sr, rate, format!("{rate} Hz"))
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                    if changed {
                        let mut next = state.config.clone();
                        next.audio.dual_band = dual_band;
                        next.audio.sample_rate = sr;
                        state.save_and_apply_config(next, "Updated advanced audio settings");
                    }
                });

                ui.add_space(6.0);
                let mut min_rms = state.config.audio.min_rms;
                let mut min_snr = state.config.audio.min_snr_ratio;
                let mut sc_interval = state.config.screen.interval_ms;
                let mut dsp_changed = false;
                let mut sc_changed = false;
                let mut dsp_dragging = false;
                let mut dsp_drag_stopped = false;
                let mut dsp_lost_focus = false;
                let mut dsp_reset = false;

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Min RMS gate").size(12.0).color(pal.muted));
                    let r_rms =
                        ui.add(egui::Slider::new(&mut min_rms, 0.0005..=0.05).fixed_decimals(4));
                    ui.add_space(10.0);
                    ui.label(RichText::new("Min SNR").size(12.0).color(pal.muted));
                    let r_snr = ui.add(
                        egui::Slider::new(&mut min_snr, 2.0..=20.0)
                            .suffix("x")
                            .fixed_decimals(1),
                    );
                    if ui.add(ghost_button("Reset DSP Defaults", pal)).clicked() {
                        dsp_reset = true;
                    }
                    for r in [&r_rms, &r_snr] {
                        dsp_changed |= r.changed();
                        dsp_dragging |= r.dragged();
                        dsp_drag_stopped |= r.drag_stopped();
                        dsp_lost_focus |= r.lost_focus();
                    }
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Screen scan interval")
                            .size(12.0)
                            .color(pal.muted),
                    );
                    let r_int =
                        ui.add(egui::Slider::new(&mut sc_interval, 100..=5_000).suffix(" ms"));
                    sc_changed |= r_int.changed();
                    dsp_dragging |= r_int.dragged();
                    dsp_drag_stopped |= r_int.drag_stopped();
                    dsp_lost_focus |= r_int.lost_focus();
                });

                let dsp_commit = dsp_drag_stopped
                    || (dsp_lost_focus && !dsp_dragging && !state.draft_drag_this_frame);
                if dsp_reset {
                    let mut next = state.config.clone();
                    next.audio.min_rms = 0.0025;
                    next.audio.min_snr_ratio = 6.5;
                    state.save_and_apply_config(next, "Reset DSP thresholds to defaults");
                } else if dsp_changed || sc_changed {
                    if dsp_changed {
                        state.config.audio.min_rms = min_rms;
                        state.config.audio.min_snr_ratio = min_snr;
                    }
                    if sc_changed {
                        state.config.screen.interval_ms = sc_interval;
                    }
                    state.mark_draft_config_change(
                        "Updated advanced detection tuning",
                        dsp_dragging,
                        dsp_drag_stopped,
                    );
                    if dsp_commit && !dsp_drag_stopped {
                        state.request_draft_commit();
                    }
                } else if dsp_commit && state.pending_save.is_some() {
                    state.request_draft_commit();
                } else if dsp_dragging {
                    state.note_draft_drag_active();
                }

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Custom Client.txt path:")
                            .size(12.0)
                            .color(pal.muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.client_log_input)
                            .hint_text("(auto-detected)")
                            .desired_width(280.0),
                    );
                    if ui.add(ghost_button("Browse...", pal)).clicked() {
                        state.spawn_file_picker(FilePickTarget::ClientLogPath);
                    }
                    if ui.add(secondary_button("Apply", pal)).clicked() {
                        let mut next = state.config.clone();
                        let trimmed = state.client_log_input.trim();
                        next.log_watcher.client_log_path =
                            (!trimmed.is_empty()).then(|| expand_tilde_path(trimmed));
                        state.save_and_apply_config(next, "Updated Client.txt path");
                    }
                    if state.config.log_watcher.client_log_path.is_some()
                        && ui.add(ghost_button("Auto-detect", pal)).clicked()
                    {
                        let mut next = state.config.clone();
                        next.log_watcher.client_log_path = None;
                        state.save_and_apply_config(next, "Reverted Client.txt to auto-detect");
                    }
                });
            });

            ui.add_space(6.0);
            hairline(ui, pal);
            ui.add_space(6.0);

            // Collapsed Drawer 2: Developer Tools (HTTP API & TOML)
            ui.collapsing("Developer tools (Local HTTP API & config file)", |ui| {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("HTTP port:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.http_port_input).desired_width(80.0),
                    );
                    if ui.add(secondary_button("Save port", pal)).clicked() {
                        match state.http_port_input.trim().parse::<u16>() {
                            Ok(port) if port > 0 => {
                                let mut next = state.config.clone();
                                next.http_port = port;
                                state.save_and_apply_config(
                                    next,
                                    &format!("Saved HTTP port {port} (restart to rebind)"),
                                );
                            }
                            _ => state
                                .push_toast(ToastKind::Error, "Port must be between 1 and 65535."),
                        }
                    }
                    if let Some(active_port) = state.active_http_port {
                        let url = format!("http://127.0.0.1:{active_port}");
                        status_indicator(ui, &format!("Listening {url}"), pal.ok, pal);
                        if ui.add(ghost_button("Copy URL", pal)).clicked() {
                            ui.ctx().copy_text(url);
                            state.push_toast(ToastKind::Info, "Copied local HTTP API URL.");
                        }
                    } else if let Some(ref err) = state.http_bind_error {
                        ui.label(RichText::new(err).size(12.0).color(pal.warn));
                    }
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("Config: {}", state.config_path.display()))
                            .monospace()
                            .size(11.5)
                            .color(pal.muted),
                    );
                    if ui.add(ghost_button("Reload from disk", pal)).clicked() {
                        state.reload_config_from_disk();
                    }
                    let prev_lbl = if state.show_toml_preview {
                        "Hide TOML"
                    } else {
                        "View TOML"
                    };
                    if ui.add(ghost_button(prev_lbl, pal)).clicked() {
                        state.show_toml_preview = !state.show_toml_preview;
                    }
                    if ui.add(ghost_button("Copy TOML", pal)).clicked()
                        && let Ok(toml_txt) = toml::to_string_pretty(&state.config)
                    {
                        ui.ctx().copy_text(toml_txt);
                        state.push_toast(ToastKind::Info, "Copied TOML config to clipboard.");
                    }
                });

                if state.show_toml_preview {
                    ui.add_space(6.0);
                    let mut toml_text = toml::to_string_pretty(&state.config)
                        .unwrap_or_else(|e| format!("# Error: {e}"));
                    egui::ScrollArea::vertical()
                        .id_salt("toml_preview_scroll")
                        .max_height(200.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut toml_text)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        });
                }
            });
        },
    );
}

/// Square Overprint 3-stripe print swatch card (`Pass1 | Pass2 | Ink` + friendly label).
fn theme_swatch_card(
    ui: &mut Ui,
    label: &str,
    preview: &DesktopPalette,
    active: bool,
    pal: &DesktopPalette,
) -> egui::Response {
    let galley = egui::WidgetText::from(text_semibold(label, 12.0, preview.fg)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let desired = Vec2::new(galley.size().x + 48.0, 32.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let border = if active {
            Stroke::new(2.5, pal.ink)
        } else if resp.hovered() {
            Stroke::new(2.0, pal.pass2)
        } else {
            Stroke::new(1.5, pal.ink.gamma_multiply(0.65))
        };
        p.rect_filled(rect, CornerRadius::ZERO, preview.surface);
        if active {
            // Bold 4px Pass-1 top active bar inside the border — unmistakably visible on both light & dark stocks
            let top_bar = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 2.0, rect.top() + 2.0),
                egui::pos2(rect.right() - 2.0, rect.top() + 6.0),
            );
            p.rect_filled(top_bar, CornerRadius::ZERO, pal.accent);
        }
        p.rect_stroke(rect, CornerRadius::ZERO, border, StrokeKind::Inside);

        let stripe_h = 14.0;
        let top = rect.center().y - stripe_h * 0.5;
        let x0 = rect.left() + 9.0;
        for (i, col) in [preview.accent, preview.pass2, preview.fg]
            .into_iter()
            .enumerate()
        {
            let r = egui::Rect::from_min_size(
                egui::pos2(x0 + i as f32 * 8.0, top),
                Vec2::new(7.0, stripe_h),
            );
            p.rect_filled(r, CornerRadius::ZERO, col);
        }
        let sw_frame = egui::Rect::from_min_size(egui::pos2(x0, top), Vec2::new(23.0, stripe_h));
        p.rect_stroke(
            sw_frame,
            CornerRadius::ZERO,
            Stroke::new(1.0, preview.ink),
            StrokeKind::Inside,
        );

        let text_pos = egui::pos2(x0 + 30.0, rect.center().y - galley.size().y * 0.5);
        p.galley(text_pos, galley, preview.fg);
    }
    resp
}
