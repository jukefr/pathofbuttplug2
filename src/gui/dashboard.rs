use crate::gui::state::{DesktopAppState, EventFilter, NavTab};
use crate::gui::theme_egui::{
    DesktopPalette, ghost_button, hairline, human_tier_name, panel_frame, primary_button,
    recessed_well, secondary_button, segment_button, segmented_bar, soft_tag, stat_figure,
    status_indicator, text_semibold, tier_color, toggle_switch, vertical_hairline,
};
use crate::vibes::{VibrationFeel, ordered_tier_keys};
use egui::{CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

pub fn render_dashboard(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // First-run onboarding callout
    if state.show_first_run_banner {
        egui::Frame::new()
            .fill(pal.surface)
            .stroke(Stroke::new(1.0, pal.accent.gamma_multiply(0.55)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(egui::Margin::symmetric(20, 16))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(text_semibold("Welcome to Path of Buttplug 2", 16.0, pal.fg));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(ghost_button("Dismiss", pal)).clicked() {
                            state.show_first_run_banner = false;
                        }
                        if ui.add(primary_button("Launch Setup Wizard", pal)).clicked() {
                            state.switch_tab(NavTab::FilterStudio);
                            state.wizard_step = 0;
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "New here? Run the 60-second setup wizard to detect Path of Exile 2, install WAV loot cues, and pair a toy.",
                    )
                    .size(12.5)
                    .color(pal.muted),
                );
            });
        ui.add_space(16.0);
    }

    // Primary 2-pane studio row: Left = Live Haptic Instrument & Audio Signal, Right = Session, Safety & Detectors
    let avail_w = ui.available_width();
    let gap = 16.0;
    if avail_w >= 780.0 {
        let col_w = (avail_w - gap) * 0.5;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(col_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(col_w);
                    render_instrument_panel(ui, state, pal);
                },
            );
            ui.add_space(gap - ui.spacing().item_spacing.x);
            ui.allocate_ui_with_layout(
                Vec2::new(col_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(col_w);
                    render_session_and_detectors_panel(ui, state, pal);
                },
            );
        });
    } else {
        render_instrument_panel(ui, state, pal);
        ui.add_space(16.0);
        render_session_and_detectors_panel(ui, state, pal);
    }

    ui.add_space(12.0);

    // Quick Haptic Preview Strip (restrained pills with subtle PoE rarity dot, zero rainbow box borders)
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(text_semibold("Quick preview", 15.5, pal.fg));
            ui.add_space(6.0);
            ui.label(
                RichText::new("Trigger any tier immediately within your safety cap.")
                    .size(12.5)
                    .color(pal.muted),
            );
        });
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            let keys = ordered_tier_keys(&state.config);
            for tier in keys {
                if let Some(prof) = state.config.tiers.get(&tier) {
                    let base = human_tier_name(&tier);
                    let display = if prof.enabled {
                        base
                    } else {
                        format!("{base} (off)")
                    };
                    let col = tier_color(&tier, pal);
                    if tier_preview_pill(ui, &display, col, prof.enabled, pal).clicked() {
                        state.trigger_tier_async(tier, true);
                    }
                }
            }
        });
    });

    ui.add_space(12.0);

    // Live Activity Table (hairline-ruled rows, zero nested card boxes)
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(text_semibold("Recent activity", 15.5, pal.fg));
            ui.label(
                RichText::new(format!("{} events", state.history.len()))
                    .size(12.0)
                    .color(pal.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.event_search)
                        .hint_text("Search tier, label, source...")
                        .desired_width(220.0),
                );
            });
        });
        ui.add_space(10.0);

        segmented_bar(ui, pal, |ui| {
            for f in [
                EventFilter::All,
                EventFilter::Accepted,
                EventFilter::Rejected,
                EventFilter::Audio,
                EventFilter::Log,
                EventFilter::Screen,
                EventFilter::Manual,
            ] {
                let selected = state.event_filter == f;
                if ui.add(segment_button(f.label(), selected, pal)).clicked() {
                    state.event_filter = f;
                }
            }
        });

        ui.add_space(12.0);
        let search_q = state.event_search.trim().to_lowercase();
        let filtered: Vec<_> = state
            .history
            .iter()
            .rev()
            .filter(|e| state.event_filter.matches(e))
            .filter(|e| {
                search_q.is_empty()
                    || e.tier.to_lowercase().contains(&search_q)
                    || e.label.to_lowercase().contains(&search_q)
                    || e.source.to_lowercase().contains(&search_q)
                    || e.reason
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&search_q)
            })
            .collect();

        if filtered.is_empty() {
            recessed_well(pal).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(
                        "No drops recorded yet. Play Path of Exile 2 or click any tier in Quick preview above.",
                    )
                    .size(12.5)
                    .color(pal.muted),
                );
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("dashboard_events_scroll")
                .max_height(260.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (idx, entry) in filtered.iter().enumerate() {
                        if idx > 0 {
                            hairline(ui, pal);
                        }
                        let ts = entry.timestamp.format("%H:%M:%S").to_string();
                        let tcol = tier_color(&entry.tier, pal);
                        let tier_label = human_tier_name(&entry.tier);
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(ts).monospace().size(12.0).color(pal.muted));
                            ui.add_space(4.0);
                            soft_tag(ui, &tier_label, tcol, pal);
                            ui.add_space(4.0);
                            ui.label(RichText::new(&entry.label).size(13.0).color(pal.fg));
                            ui.label(
                                RichText::new(&entry.source)
                                    .size(11.5)
                                    .color(pal.muted),
                            );
                            if let Some(conf) = entry.confidence {
                                ui.label(
                                    RichText::new(format!("SNR {conf:.1}x"))
                                        .monospace()
                                        .size(11.5)
                                        .color(pal.accent),
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if entry.accepted {
                                        let status = if entry.preempted {
                                            "Preempted"
                                        } else {
                                            "Fired"
                                        };
                                        status_indicator(ui, status, pal.ok, pal);
                                    } else {
                                        let reason = entry.reason.as_deref().unwrap_or("Skipped");
                                        ui.label(
                                            RichText::new(reason).size(12.0).color(pal.warn),
                                        );
                                    }
                                },
                            );
                        });
                        ui.add_space(5.0);
                    }
                });
        }
    });
}

fn render_instrument_panel(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());

        // Top: Active toy & live playback status
        ui.horizontal(|ui| {
            ui.label(text_semibold("Haptic device", 15.5, pal.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(ref tier) = state.service_state.active_tier {
                    status_indicator(
                        ui,
                        &format!("Vibrating: {}", human_tier_name(tier)),
                        pal.accent,
                        pal,
                    );
                } else if state.bridge_status.connected
                    && !state.bridge_status.device_details.is_empty()
                {
                    status_indicator(ui, "Connected", pal.ok, pal);
                } else if state.bridge_status.scanning {
                    status_indicator(ui, "Scanning...", pal.accent, pal);
                } else if state.bridge_status.connected {
                    status_indicator(ui, "Waiting for toy", pal.warn, pal);
                } else {
                    status_indicator(ui, "Offline", pal.err, pal);
                }
            });
        });

        ui.add_space(6.0);
        let active_name = state
            .bridge_status
            .device_name
            .as_deref()
            .unwrap_or("No toy paired yet");
        ui.label(text_semibold(active_name, 20.0, pal.fg));
        ui.add_space(2.0);
        let mode_detail = if state.bridge_status.device_details.is_empty() {
            state.config.server_mode.label().to_string()
        } else {
            format!(
                "{}, {} discovered",
                state.config.server_mode.label(),
                state.bridge_status.device_details.len()
            )
        };
        ui.label(RichText::new(mode_detail).size(12.5).color(pal.muted));
        if let Some(ref err) = state.bridge_status.last_error {
            ui.add_space(4.0);
            ui.label(RichText::new(err).size(12.0).color(pal.err));
        }

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            let has_toy = state.bridge_status.device_name.is_some();
            if has_toy {
                if ui.add(primary_button("Test pulse", pal)).clicked() {
                    state.send_test_pulse_async();
                }
                let scan_txt = if state.bridge_status.scanning {
                    "Stop scan"
                } else {
                    "Scan for toys"
                };
                if ui.add(secondary_button(scan_txt, pal)).clicked() {
                    state.toggle_scan_async();
                }
            } else {
                let scan_txt = if state.bridge_status.scanning {
                    "Stop scan"
                } else {
                    "Scan for toys"
                };
                if ui.add(primary_button(scan_txt, pal)).clicked() {
                    state.toggle_scan_async();
                }
                if ui.add(secondary_button("Test pulse", pal)).clicked() {
                    state.send_test_pulse_async();
                }
            }
            if ui.add(ghost_button("Reconnect", pal)).clicked() {
                state.connect_bridge_async();
            }
            if ui.add(ghost_button("Devices", pal)).clicked() {
                state.switch_tab(NavTab::Devices);
            }
        });

        ui.add_space(10.0);
        hairline(ui, pal);
        ui.add_space(10.0);

        // Bottom: Live Audio Signal Instrument
        ui.horizontal(|ui| {
            ui.label(text_semibold("Audio signal", 14.5, pal.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let band_txt = state
                    .telemetry
                    .active_band
                    .map(|b| b.as_str().to_string())
                    .unwrap_or_else(|| "idle".to_string());
                ui.label(RichText::new(band_txt).size(11.5).color(pal.muted));
                if let Some(hz) = state.telemetry.peak_freq_hz {
                    ui.label(
                        RichText::new(format!("{hz:.0} Hz"))
                            .monospace()
                            .size(11.5)
                            .color(pal.muted),
                    );
                }
                ui.label(
                    RichText::new(format!("SNR {:.1}x", state.telemetry.peak_snr))
                        .monospace()
                        .size(11.5)
                        .color(
                            if state.telemetry.peak_snr >= state.config.audio.min_snr_ratio {
                                pal.accent
                            } else {
                                pal.muted
                            },
                        ),
                );
            });
        });
        ui.add_space(8.0);
        paint_audio_meter(ui, state, pal);
    });
}

fn render_session_and_detectors_panel(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
) {
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());

        // Top: Session stats on hairlines (zero nested boxes!)
        ui.horizontal(|ui| {
            ui.label(text_semibold("Session & safety", 15.5, pal.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(ghost_button("Edit patterns", pal)).clicked() {
                    state.switch_tab(NavTab::Vibrations);
                }
            });
        });
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            stat_figure(
                ui,
                "Triggered",
                &state.service_state.accepted_events.to_string(),
                pal.fg,
                pal,
            );
            vertical_hairline(ui, 38.0, pal);
            stat_figure(
                ui,
                "Preempted",
                &state.service_state.preempted_events.to_string(),
                pal.fg,
                pal,
            );
            vertical_hairline(ui, 38.0, pal);
            stat_figure(
                ui,
                "Skipped",
                &state.service_state.rejected_events.to_string(),
                pal.muted,
                pal,
            );
            vertical_hairline(ui, 38.0, pal);
            stat_figure(
                ui,
                "Max cap",
                &format!(
                    "{}%",
                    (state.config.safety.max_intensity * 100.0).round() as u32
                ),
                pal.accent,
                pal,
            );
        });

        ui.add_space(12.0);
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
                        .add(segment_button(feel.label(), cur_feel == feel, pal))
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

        ui.add_space(14.0);
        hairline(ui, pal);
        ui.add_space(12.0);

        // Bottom: Passive PoE2 Detectors
        ui.horizontal(|ui| {
            ui.label(text_semibold("Passive detectors", 14.5, pal.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(ghost_button("Settings", pal)).clicked() {
                    state.switch_tab(NavTab::Settings);
                }
                if state.capture_status.last_error.is_some() {
                    status_indicator(ui, "Audio error", pal.err, pal);
                } else if state.capture_status.active {
                    status_indicator(ui, "Listening", pal.ok, pal);
                } else {
                    status_indicator(ui, "Starting...", pal.warn, pal);
                }
            });
        });

        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Audio: {} ({} Hz, {}{})",
                state.capture_status.source,
                state.capture_status.sample_rate,
                state.config.audio.mode.as_str(),
                if state.config.audio.dual_band {
                    " + ultrasonic"
                } else {
                    ""
                }
            ))
            .size(12.5)
            .color(pal.fg),
        );
        if let Some(ref err) = state.capture_status.last_error {
            ui.label(RichText::new(err).size(11.5).color(pal.err));
        }
        let log_txt = if !state.config.log_watcher.enabled {
            "Client.txt watcher paused".to_string()
        } else if let Some(ref p) = state.resolved_log_display {
            format!("Client.txt: {p}")
        } else {
            "Client.txt auto-watching (waiting for PoE2 log)".to_string()
        };
        ui.label(RichText::new(log_txt).size(12.0).color(pal.muted));
        if let Some(ref serr) = state.screen_error {
            ui.label(
                RichText::new(format!("Screen RGB: {serr}"))
                    .size(11.5)
                    .color(pal.err),
            );
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            let mut log_on = state.config.log_watcher.enabled;
            if toggle_switch(ui, &mut log_on, "Client.txt events", pal).changed() {
                let mut next = state.config.clone();
                next.log_watcher.enabled = log_on;
                state.save_and_apply_config(next, "Updated Client.txt log watcher");
            }
            let mut screen_on = state.config.screen.enabled;
            if toggle_switch(ui, &mut screen_on, "Screen RGB", pal).changed() {
                let mut next = state.config.clone();
                next.screen.enabled = screen_on;
                state.save_and_apply_config(next, "Updated Screen RGB scanner");
            }
        });
    });
}

fn tier_preview_pill(
    ui: &mut Ui,
    label: &str,
    dot_color: egui::Color32,
    enabled: bool,
    pal: &DesktopPalette,
) -> egui::Response {
    let text_col = if enabled { pal.fg } else { pal.muted };
    let galley = egui::WidgetText::from(text_semibold(label, 12.5, text_col)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let desired = Vec2::new(galley.size().x + 34.0, 32.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if resp.is_pointer_button_down_on() {
            pal.surface_raised.blend(dot_color.gamma_multiply(0.24))
        } else if resp.hovered() {
            pal.surface_raised.blend(dot_color.gamma_multiply(0.14))
        } else {
            pal.recessed
        };
        let stroke = if resp.hovered() {
            Stroke::new(1.0, dot_color.gamma_multiply(0.75))
        } else {
            Stroke::new(1.0, pal.rule.gamma_multiply(0.8))
        };
        p.rect_filled(rect, CornerRadius::same(99), fill);
        p.rect_stroke(rect, CornerRadius::same(99), stroke, StrokeKind::Inside);

        let dot_pos = Pos2::new(rect.left() + 13.0, rect.center().y);
        p.circle_filled(
            dot_pos,
            3.5,
            if enabled {
                dot_color
            } else {
                pal.muted.gamma_multiply(0.5)
            },
        );
        let text_pos = Pos2::new(rect.left() + 23.0, rect.center().y - galley.size().y * 0.5);
        p.galley(text_pos, galley, text_col);
    }
    resp
}

fn paint_audio_meter(ui: &mut Ui, state: &DesktopAppState, pal: &DesktopPalette) {
    let desired = Vec2::new(ui.available_width().max(180.0), 62.0);
    let (rect, _resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(10), pal.recessed);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, pal.rule.gamma_multiply(0.6)),
        StrokeKind::Inside,
    );

    let pad = 8.0;
    let inner = rect.shrink(pad);

    // Subtle horizontal level guides
    for frac in [0.33_f32, 0.66] {
        let y = inner.bottom() - inner.height() * frac;
        painter.line_segment(
            [Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)],
            Stroke::new(0.8, pal.rule.gamma_multiply(0.32)),
        );
    }

    let count = state.rms_history.len().max(1);
    let bar_w = (inner.width() / count as f32).max(2.0);

    let norm_rms = |rms: f32| -> f32 {
        let clamped = rms.clamp(0.0, 1.0);
        if clamped <= 0.0001 {
            0.0
        } else {
            ((clamped * 120.0).ln_1p() / 121.0_f32.ln()).clamp(0.0, 1.0)
        }
    };

    for (idx, &rms) in state.rms_history.iter().enumerate() {
        let h_frac = norm_rms(rms);
        let h = (inner.height() * h_frac).max(2.0);
        let x0 = inner.left() + idx as f32 * bar_w;
        let x1 = (x0 + bar_w - 2.0).max(x0 + 1.5);
        let bar_rect = Rect::from_min_max(
            Pos2::new(x0, inner.bottom() - h),
            Pos2::new(x1, inner.bottom()),
        );
        let col = if rms >= state.config.audio.min_rms {
            if state.telemetry.peak_snr >= state.config.audio.min_snr_ratio {
                pal.accent
            } else {
                pal.ok
            }
        } else {
            pal.rule.gamma_multiply(0.95)
        };
        painter.rect_filled(bar_rect, CornerRadius::same(2), col);
    }

    // Min RMS gate threshold hairline
    let thresh_y = inner.bottom() - inner.height() * norm_rms(state.config.audio.min_rms);
    painter.line_segment(
        [
            Pos2::new(inner.left(), thresh_y),
            Pos2::new(inner.right(), thresh_y),
        ],
        Stroke::new(1.0, pal.accent.gamma_multiply(0.55)),
    );
}
