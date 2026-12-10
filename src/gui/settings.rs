use crate::config::{SoundMode, default_screen_color};
use crate::gui::state::{DesktopAppState, FilePickTarget, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, card_frame, desktop_palette, pill_badge, section_heading, subcard_frame,
};
use crate::theme::THEME_NAMES;
use crate::vibes::ordered_tier_keys;
use crate::wizard::expand_tilde_path;
use egui::{Color32, CornerRadius, RichText, Stroke, Ui, Vec2};

pub fn render_settings(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // 1. Audio Capture & DSP
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Audio Capture & DSP Detector")
                    .size(16.0)
                    .strong()
                    .color(pal.fg),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Refresh Audio Sources").clicked() {
                    state.refresh_environment_async();
                }
            });
        });
        ui.label(
            RichText::new(
                "Passive audio loopback detection. 'auto' automatically targets Path of Exile 2's own stream and falls back to system output.",
            )
            .size(12.5)
            .color(pal.muted),
        );
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Audio Source:").strong());
            egui::ComboBox::from_id_salt("settings_audio_source_combo")
                .selected_text(&state.config.audio.source)
                .width(260.0)
                .show_ui(ui, |ui| {
                    let mut chosen: Option<String> = None;
                    if ui
                        .selectable_label(state.config.audio.source == "auto", "auto (PoE2 stream -> default loopback)")
                        .clicked()
                    {
                        chosen = Some("auto".into());
                    }
                    if ui
                        .selectable_label(state.config.audio.source == "default", "default (System output monitor)")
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
                        state.save_and_apply_config(next, &format!("Audio source -> {new_src}"));
                    }
                });

            ui.add(
                egui::TextEdit::singleline(&mut state.custom_audio_source_input)
                    .hint_text("auto, default, process:PathOfExile, …")
                    .desired_width(210.0),
            );
            if ui.button("Apply Source").clicked() {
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
            ui.label(RichText::new("Detection Mode:").strong());
            let mut mode = state.config.audio.mode;
            let mut changed = false;
            for m in [SoundMode::Audible, SoundMode::Ultrasonic, SoundMode::Legacy] {
                if ui.selectable_value(&mut mode, m, m.as_str()).changed() {
                    changed = true;
                }
            }
            ui.add_space(10.0);
            let mut dual_band = state.config.audio.dual_band;
            if ui
                .checkbox(&mut dual_band, "Dual-Band (also hear ultrasonic watermarks)")
                .changed()
            {
                changed = true;
            }
            ui.add_space(10.0);
            ui.label("Sample Rate:");
            let mut sr = state.config.audio.sample_rate;
            egui::ComboBox::from_id_salt("settings_sample_rate")
                .selected_text(format!("{sr} Hz"))
                .width(105.0)
                .show_ui(ui, |ui| {
                    for rate in [44_100_u32, 48_000, 96_000, 192_000] {
                        if ui.selectable_value(&mut sr, rate, format!("{rate} Hz")).changed() {
                            changed = true;
                        }
                    }
                });
            if changed {
                let mut next = state.config.clone();
                next.audio.mode = mode;
                next.audio.dual_band = dual_band;
                next.audio.sample_rate = sr;
                state.save_and_apply_config(next, "Updated audio detection settings");
            }
        });

        ui.add_space(6.0);
        let mut min_rms = state.config.audio.min_rms;
        let mut min_snr = state.config.audio.min_snr_ratio;
        let mut dsp_changed = false;
        let mut dsp_dragging = false;
        let mut dsp_drag_stopped = false;
        let mut dsp_lost_focus = false;
        let mut dsp_reset = false;
        let wide_dsp_row = ui.available_width() >= 780.0;
        let (r_rms, r_snr) = if wide_dsp_row {
            ui.horizontal(|ui| {
                ui.label("Min RMS Gate:");
                let r_rms =
                    ui.add(egui::Slider::new(&mut min_rms, 0.0005..=0.05).fixed_decimals(4));
                ui.add_space(10.0);
                ui.label("Min Guard-Band SNR:");
                let r_snr = ui.add(
                    egui::Slider::new(&mut min_snr, 2.0..=20.0)
                        .suffix("x")
                        .fixed_decimals(1),
                );
                if ui.button("Reset DSP Defaults").clicked() {
                    dsp_reset = true;
                }
                (r_rms, r_snr)
            })
            .inner
        } else {
            let r_rms = ui
                .horizontal(|ui| {
                    ui.label("Min RMS Gate:");
                    ui.add(egui::Slider::new(&mut min_rms, 0.0005..=0.05).fixed_decimals(4))
                })
                .inner;
            let r_snr = ui
                .horizontal_wrapped(|ui| {
                    ui.label("Min Guard-Band SNR:");
                    let r_snr = ui.add(
                        egui::Slider::new(&mut min_snr, 2.0..=20.0)
                            .suffix("x")
                            .fixed_decimals(1),
                    );
                    if ui.button("Reset DSP Defaults").clicked() {
                        dsp_reset = true;
                    }
                    r_snr
                })
                .inner;
            (r_rms, r_snr)
        };
        for r in [&r_rms, &r_snr] {
            if r.changed() {
                dsp_changed = true;
            }
            if r.dragged() {
                dsp_dragging = true;
            }
            if r.drag_stopped() {
                dsp_drag_stopped = true;
            }
            if r.lost_focus() {
                dsp_lost_focus = true;
            }
        }
        let dsp_commit =
            dsp_drag_stopped || (dsp_lost_focus && !dsp_dragging && !state.draft_drag_this_frame);
        if dsp_reset {
            let mut next = state.config.clone();
            next.audio.min_rms = 0.0025;
            next.audio.min_snr_ratio = 6.5;
            state.save_and_apply_config(next, "Reset DSP thresholds to defaults");
        } else if dsp_changed {
            state.config.audio.min_rms = min_rms;
            state.config.audio.min_snr_ratio = min_snr;
            state.mark_draft_config_change("Updated DSP thresholds", dsp_dragging, dsp_commit);
        } else if dsp_commit && state.pending_save.is_some() {
            state.flush_pending_save_now();
        } else if dsp_dragging {
            state.note_draft_drag_active();
        }
    });

    ui.add_space(12.0);

    // 2. Client.txt Log Watcher
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Client.txt Game Event Watcher",
            "Passively tails Path of Exile 2's Client.txt log for non-loot game events (never reads game memory).",
            pal,
        );

        let mut lw = state.config.log_watcher.clone();
        let mut lw_changed = false;
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut lw.enabled, "Enable Client.txt Watcher").changed() {
                lw_changed = true;
            }
            if ui.checkbox(&mut lw.on_death, "Character Death").changed() {
                lw_changed = true;
            }
            if ui.checkbox(&mut lw.on_level_up, "Level Up").changed() {
                lw_changed = true;
            }
            if ui.checkbox(&mut lw.on_whisper, "Incoming Whisper").changed() {
                lw_changed = true;
            }
            if ui.checkbox(&mut lw.on_area_entered, "Area / Zone Change").changed() {
                lw_changed = true;
            }
        });
        if lw_changed {
            let mut next = state.config.clone();
            next.log_watcher = lw;
            state.save_and_apply_config(next, "Updated Client.txt event triggers");
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Client.txt Path:");
            ui.add(
                egui::TextEdit::singleline(&mut state.client_log_input)
                    .hint_text("(auto-detected)")
                    .desired_width(320.0),
            );
            if ui.button("Browse…").clicked() {
                state.spawn_file_picker(FilePickTarget::ClientLogPath);
            }
            if ui.button("Apply").clicked() {
                let mut next = state.config.clone();
                let trimmed = state.client_log_input.trim();
                next.log_watcher.client_log_path =
                    (!trimmed.is_empty()).then(|| expand_tilde_path(trimmed));
                state.save_and_apply_config(next, "Updated Client.txt path");
            }
            if state.config.log_watcher.client_log_path.is_some()
                && ui.button("Use Auto-Detect").clicked()
            {
                let mut next = state.config.clone();
                next.log_watcher.client_log_path = None;
                state.save_and_apply_config(next, "Reverted Client.txt to auto-detect");
            }
        });
        if let Some(ref resolved) = state.resolved_log_display {
            ui.label(
                RichText::new(format!("Active resolved log: {resolved}"))
                    .size(11.5)
                    .color(pal.ok),
            );
        }
    });

    ui.add_space(12.0);

    // 3. Silent Screen RGB Scanner
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Silent Screen RGB Loot Label Scanner",
            "Optional visual detector that matches custom loot filter border & background RGB boxes (works even with game audio muted).",
            pal,
        );
        let mut sc_enabled = state.config.screen.enabled;
        let mut sc_interval = state.config.screen.interval_ms;
        let mut sc_toggle_changed = false;
        let mut sc_slider_changed = false;
        let mut sc_slider_dragging = false;
        let mut sc_slider_drag_stopped = false;
        let mut sc_slider_lost_focus = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut sc_enabled, "Enable Screen RGB Scanner")
                .changed()
            {
                sc_toggle_changed = true;
            }
            ui.add_space(12.0);
            ui.label("Scan Interval:");
            let r_int = ui.add(egui::Slider::new(&mut sc_interval, 100..=5_000).suffix(" ms"));
            if r_int.changed() {
                sc_slider_changed = true;
            }
            if r_int.dragged() {
                sc_slider_dragging = true;
            }
            if r_int.drag_stopped() {
                sc_slider_drag_stopped = true;
            }
            if r_int.lost_focus() {
                sc_slider_lost_focus = true;
            }
        });
        let sc_slider_commit = sc_slider_drag_stopped
            || (sc_slider_lost_focus && !sc_slider_dragging && !state.draft_drag_this_frame);
        if sc_toggle_changed {
            let mut next = state.config.clone();
            next.screen.enabled = sc_enabled;
            state.save_and_apply_config(next, "Updated Screen RGB scanner");
        }
        if sc_slider_changed {
            state.config.screen.interval_ms = sc_interval;
            state.mark_draft_config_change(
                "Updated Screen RGB scan interval",
                sc_slider_dragging,
                sc_slider_commit,
            );
        } else if sc_slider_commit && state.pending_save.is_some() {
            state.flush_pending_save_now();
        } else if sc_slider_dragging {
            state.note_draft_drag_active();
        }
        ui.add_space(4.0);
        let tier_keys = ordered_tier_keys(&state.config);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Configured Tier Colors:").size(12.0).color(pal.muted));
            for key in &tier_keys {
                if let Some(rule) = state
                    .config
                    .tiers
                    .get(key)
                    .and_then(|p| p.screen_color.as_ref())
                {
                    let border = Color32::from_rgb(
                        rule.border_rgb[0],
                        rule.border_rgb[1],
                        rule.border_rgb[2],
                    );
                    let bg = Color32::from_rgb(rule.bg_rgb[0], rule.bg_rgb[1], rule.bg_rgb[2]);
                    egui::Frame::new()
                        .fill(bg)
                        .stroke(Stroke::new(2.0, border))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(7, 2))
                        .show(ui, |ui| {
                            ui.label(RichText::new(key).size(11.0).strong().color(border));
                        });
                }
            }
        });
        ui.add_space(4.0);
        ui.collapsing("Customize Tier Screen RGB Rules (Border / Background / Box Size)", |ui| {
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
                    ui.label(RichText::new(format!("{key:<8}")).monospace().strong());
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
                    ui.label("Min W×H:");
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
                    ui.label("×");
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
                    if default_screen_color(key).is_some() && ui.small_button("Reset").clicked() {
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
                state.mark_draft_config_change(
                    format!("Updated '{key}' screen RGB rule"),
                    color_dragging,
                    color_commit,
                );
            } else if color_commit && state.pending_save.is_some() {
                state.flush_pending_save_now();
            } else if color_dragging {
                state.note_draft_drag_active();
            }
        });
    });

    ui.add_space(12.0);

    // 4. Desktop App, Taskbar Tray & Autostart
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Desktop App, Taskbar Icon & Autostart",
            "Control how Path of Buttplug 2 runs in the background while you play Path of Exile 2.",
            pal,
        );
        let mut desk = state.config.desktop.clone();
        let mut d_changed = false;
        if ui
            .checkbox(
                &mut desk.minimize_to_tray,
                "Closing the window hides to the system tray (keeps haptic daemon & detectors running)",
            )
            .changed()
        {
            d_changed = true;
        }
        if ui
            .checkbox(
                &mut desk.start_minimized,
                "Start minimized in the taskbar / system tray (open dashboard by clicking tray icon)",
            )
            .changed()
        {
            d_changed = true;
        }
        if ui
            .checkbox(
                &mut desk.show_tray_icon,
                "Show system tray / taskbar icon (takes effect on next launch)",
            )
            .changed()
        {
            d_changed = true;
        }
        if ui
            .checkbox(
                &mut desk.check_updates_on_startup,
                "Automatically check GitHub Releases for updates on startup",
            )
            .changed()
        {
            d_changed = true;
        }
        if d_changed {
            let mut next = state.config.clone();
            next.desktop = desk;
            state.save_and_apply_config(next, "Saved desktop & tray preferences");
        }

        ui.add_space(8.0);
        subcard_frame(pal).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("OS App Launcher & Autostart").strong());
                if state.desktop_status.launcher_installed {
                    pill_badge(ui, "LAUNCHER INSTALLED", pal.ok, pal.dark);
                } else {
                    pill_badge(ui, "NOT INSTALLED", pal.muted, pal.dark);
                }
                if state.desktop_status.autostart_enabled {
                    pill_badge(ui, "AUTOSTART ON", pal.accent, pal.dark);
                }
            });
            if let Some(ref p) = state.desktop_status.launcher_path {
                ui.label(
                    RichText::new(format!("Shortcut path: {}", p.display()))
                        .size(11.5)
                        .color(pal.muted),
                );
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Install App Menu Shortcut & Icon").clicked() {
                    state.install_desktop_shortcut_async(state.desktop_status.autostart_enabled);
                }
                let auto_label = if state.desktop_status.autostart_enabled {
                    "Disable Launch at Login"
                } else {
                    "Enable Launch at Login (Starts in Tray)"
                };
                if ui.button(auto_label).clicked() {
                    state.toggle_autostart_async(!state.desktop_status.autostart_enabled);
                }
                if (state.desktop_status.launcher_installed
                    || state.desktop_status.autostart_enabled)
                    && ui.button("Uninstall Shortcuts").clicked()
                {
                    state.uninstall_desktop_shortcut_async();
                }
            });
        });
    });

    ui.add_space(12.0);

    // 5. Appearance & Themes
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Appearance & Theme",
            "Shared between the Desktop App and the terminal TUI.",
            pal,
        );
        ui.horizontal_wrapped(|ui| {
            for &name in THEME_NAMES {
                let preview = desktop_palette(name);
                let active = state.config.theme.eq_ignore_ascii_case(name);
                let frame = egui::Frame::new()
                    .fill(preview.card_bg)
                    .stroke(Stroke::new(
                        if active { 2.0 } else { 1.0 },
                        if active {
                            preview.accent
                        } else {
                            preview.border
                        },
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 7));
                frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // Mini color swatch dots
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::new(28.0, 12.0), egui::Sense::hover());
                        let p = ui.painter_at(dot_rect);
                        p.circle_filled(
                            egui::pos2(dot_rect.left() + 5.0, dot_rect.center().y),
                            4.5,
                            preview.accent,
                        );
                        p.circle_filled(
                            egui::pos2(dot_rect.left() + 14.0, dot_rect.center().y),
                            4.5,
                            preview.ok,
                        );
                        p.circle_filled(
                            egui::pos2(dot_rect.left() + 23.0, dot_rect.center().y),
                            4.5,
                            preview.warn,
                        );
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(name).size(12.0).strong().color(preview.fg),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            let mut next = state.config.clone();
                            next.theme = name.to_string();
                            state.save_and_apply_config(
                                next,
                                &format!("Theme switched to '{name}'"),
                            );
                        }
                    });
                });
            }
        });
    });

    ui.add_space(12.0);

    // 6. Local HTTP API & Config File
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Local HTTP Bridge API & Config File",
            "Allows CLI commands (`pathofbuttplug2 emit`, `pair`, `status`, `daemon stop`) and external scripts to share this running daemon.",
            pal,
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("HTTP Listen Port:");
            ui.add(egui::TextEdit::singleline(&mut state.http_port_input).desired_width(80.0));
            if ui.button("Save Port (Applies on Restart)").clicked() {
                match state.http_port_input.trim().parse::<u16>() {
                    Ok(port) if port > 0 => {
                        let mut next = state.config.clone();
                        next.http_port = port;
                        state.save_and_apply_config(
                            next,
                            &format!("Saved HTTP port {port} (restart to rebind)"),
                        );
                    }
                    _ => state.push_toast(ToastKind::Error, "Port must be between 1 and 65535."),
                }
            }
            if let Some(active_port) = state.active_http_port {
                let url = format!("http://127.0.0.1:{active_port}");
                pill_badge(ui, &format!("LISTENING {url}"), pal.ok, pal.dark);
                if ui.button("Copy URL").clicked() {
                    ui.ctx().copy_text(url);
                    state.push_toast(ToastKind::Info, "Copied local HTTP API URL!");
                }
            } else if let Some(ref err) = state.http_bind_error {
                ui.label(RichText::new(err).size(12.0).color(pal.warn));
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("Config File: {}", state.config_path.display()))
                    .monospace()
                    .size(11.5)
                    .color(pal.muted),
            );
            if ui.button("Reload From Disk").clicked() {
                state.reload_config_from_disk();
            }
            if ui
                .button(if state.show_toml_preview {
                    "Hide TOML Preview"
                } else {
                    "View TOML Config"
                })
                .clicked()
            {
                state.show_toml_preview = !state.show_toml_preview;
            }
            if ui.button("Copy TOML").clicked()
                && let Ok(toml_txt) = toml::to_string_pretty(&state.config)
            {
                ui.ctx().copy_text(toml_txt);
                state.push_toast(ToastKind::Info, "Copied full TOML config to clipboard!");
            }
        });

        if state.show_toml_preview {
            ui.add_space(6.0);
            let mut toml_text =
                toml::to_string_pretty(&state.config).unwrap_or_else(|e| format!("# Error: {e}"));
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

    ui.add_space(12.0);

    // 7. Updates & About
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Updates & Terminal Mode",
            "Self-updater verifies SHA-256 checksums before replacing the binary. Terminal TUI and all CLI subcommands remain available anytime (`pathofbuttplug2 tui`).",
            pal,
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("Version v{}", env!("CARGO_PKG_VERSION")))
                    .strong()
                    .color(pal.fg),
            );
            if ui
                .add_enabled(
                    !state.update_checking,
                    egui::Button::new(if state.update_checking {
                        "Checking GitHub Releases…"
                    } else {
                        "Check for Updates"
                    }),
                )
                .clicked()
            {
                state.check_updates_async(false);
            }
            if let Some(ref note) = state.update_status_note {
                ui.label(RichText::new(note).size(12.0).color(pal.muted));
            }
        });

        if let Some(info) = state.update_info.clone() {
            ui.add_space(6.0);
            subcard_frame(pal).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "New release available: {} ({})",
                            info.latest_tag, info.asset_name
                        ))
                        .strong()
                        .color(pal.ok),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(
                            RichText::new(if state.update_installing {
                                "Downloading & Verifying SHA-256…"
                            } else {
                                "Download & Install Update"
                            })
                            .strong()
                            .color(pal.accent_fg),
                        )
                        .fill(pal.ok);
                        if ui.add_enabled(!state.update_installing, btn).clicked() {
                            state.install_update_async();
                        }
                    });
                });
                if !info.release_body.trim().is_empty() {
                    let bullets = crate::updater::parse_changelog_bullets(&info.release_body, 6, 92);
                    for b in bullets {
                        let clean = b.trim_start_matches("- ").trim();
                        ui.label(RichText::new(format!("• {clean}")).size(12.0).color(pal.muted));
                    }
                }
            });
        }
    });
}
