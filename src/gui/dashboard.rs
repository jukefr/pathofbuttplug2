use crate::gui::state::{DesktopAppState, EventFilter, NavTab};
use crate::gui::theme_egui::{
    DesktopPalette, card_frame, pill_badge, section_heading, subcard_frame, tier_color,
};
use crate::vibes::{VibrationFeel, ordered_tier_keys};
use egui::{CornerRadius, Pos2, Rect, RichText, Stroke, Ui, Vec2};

pub fn render_dashboard(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // First-run onboarding callout for beginners
    if state.show_first_run_banner {
        egui::Frame::new()
            .fill(pal.accent.gamma_multiply(if pal.dark { 0.16 } else { 0.10 }))
            .stroke(Stroke::new(1.2, pal.accent.gamma_multiply(0.75)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Welcome to Path of Buttplug 2!")
                            .size(16.0)
                            .strong()
                            .color(pal.fg),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Dismiss").clicked() {
                            state.show_first_run_banner = false;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Launch Setup Wizard")
                                        .strong()
                                        .color(pal.accent_fg),
                                )
                                .fill(pal.accent),
                            )
                            .clicked()
                        {
                            state.switch_tab(NavTab::FilterStudio);
                            state.wizard_step = 0;
                        }
                    });
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "New here? Run the 60-second Guided Setup Wizard to auto-detect Path of Exile 2, install WAV loot cues, patch your filter, and pair a toy.",
                    )
                    .size(12.5)
                    .color(pal.muted),
                );
            });
        ui.add_space(10.0);
    }

    // Top 2x2 responsive live status cards (avoid egui::Grid row-centering vertical offsets).
    let avail_w = ui.available_width();
    let cols = if avail_w >= 860.0 { 2 } else { 1 };
    let card_w = if cols == 2 {
        (avail_w - 12.0) / 2.0
    } else {
        avail_w
    };

    if cols == 2 {
        ui.horizontal_top(|ui| {
            render_toy_card(ui, state, pal, card_w);
            ui.add_space(4.0);
            render_detectors_card(ui, state, pal, card_w);
        });
        ui.add_space(10.0);
        ui.horizontal_top(|ui| {
            render_audio_meter_card(ui, state, pal, card_w);
            ui.add_space(4.0);
            render_safety_stats_card(ui, state, pal, card_w);
        });
    } else {
        render_toy_card(ui, state, pal, card_w);
        ui.add_space(10.0);
        render_detectors_card(ui, state, pal, card_w);
        ui.add_space(10.0);
        render_audio_meter_card(ui, state, pal, card_w);
        ui.add_space(10.0);
        render_safety_stats_card(ui, state, pal, card_w);
    }

    ui.add_space(10.0);

    // Quick Test Pad card
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Quick Haptic Test Pad",
            "Click any tier to preview its vibration pattern immediately (respects global safety cap, ignores cooldown).",
            pal,
        );
        ui.horizontal_wrapped(|ui| {
            let keys = ordered_tier_keys(&state.config);
            for tier in keys {
                if let Some(prof) = state.config.tiers.get(&tier) {
                    let display = match tier.as_str() {
                        "trash" => "1 · Trash",
                        "normal" => "2 · Currency",
                        "magic" => "3 · Magic",
                        "rare" => "4 · Rare",
                        "unique" => "5 · Unique",
                        "jackpot" => "6 · Jackpot",
                        _ => prof.label.as_str(),
                    };
                    let col = tier_color(&tier, pal);
                    let muted_note = if prof.enabled { "" } else { " (off)" };
                    let btn = egui::Button::new(
                        RichText::new(format!("{display}{muted_note}"))
                            .strong()
                            .color(if pal.dark { col } else { pal.fg }),
                    )
                    .fill(col.gamma_multiply(if pal.dark { 0.16 } else { 0.12 }))
                    .stroke(Stroke::new(1.0, col.gamma_multiply(0.65)));
                    if ui.add(btn).clicked() {
                        state.trigger_tier_async(tier, true);
                    }
                }
            }
        });
    });

    ui.add_space(12.0);

    // Live Event History Feed
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Live Event Feed").size(15.5).strong());
            ui.label(
                RichText::new(format!("({} recent)", state.history.len()))
                    .size(12.0)
                    .color(pal.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.event_search)
                        .hint_text("Search tier, label, source…")
                        .desired_width(210.0),
                );
            });
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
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
                let btn = egui::Button::new(
                    RichText::new(f.label()).size(12.0).color(if selected {
                        pal.accent_fg
                    } else {
                        pal.fg
                    }),
                )
                .fill(if selected {
                    pal.accent
                } else {
                    pal.card_elevated
                });
                if ui.add(btn).clicked() {
                    state.event_filter = f;
                }
            }
        });

        ui.add_space(6.0);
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
            subcard_frame(pal).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(
                        "No events yet. Drop loot in Path of Exile 2 or click any Quick Test button above!",
                    )
                    .color(pal.muted),
                );
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("dashboard_events_scroll")
                .max_height(260.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for entry in filtered {
                        let ts = entry.timestamp.format("%H:%M:%S").to_string();
                        let tcol = tier_color(&entry.tier, pal);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(ts).monospace().size(11.5).color(pal.muted));
                            pill_badge(ui, &entry.tier.to_uppercase(), tcol, pal.dark);
                            ui.label(RichText::new(&entry.label).size(12.5).color(pal.fg));
                            ui.label(
                                RichText::new(format!("[{}]", entry.source))
                                    .size(11.5)
                                    .color(pal.muted),
                            );
                            if let Some(conf) = entry.confidence {
                                ui.label(
                                    RichText::new(format!("SNR {conf:.1}x"))
                                        .size(11.0)
                                        .color(pal.accent),
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if entry.accepted {
                                        let badge = if entry.preempted {
                                            "PREEMPTED"
                                        } else {
                                            "FIRED"
                                        };
                                        pill_badge(ui, badge, pal.ok, pal.dark);
                                    } else {
                                        let reason = entry.reason.as_deref().unwrap_or("Skipped");
                                        ui.label(
                                            RichText::new(reason).size(11.5).color(pal.warn),
                                        );
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                });
        }
    });
}

fn render_toy_card(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette, card_w: f32) {
    ui.allocate_ui_with_layout(
        Vec2::new(card_w, 0.0),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            card_frame(pal).show(ui, |ui| {
                ui.set_min_width(card_w - 30.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Haptic Toy & Server").size(14.5).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(ref tier) = state.service_state.active_tier {
                            pill_badge(
                                ui,
                                &format!("VIBRATING: {}", tier.to_uppercase()),
                                pal.warn,
                                pal.dark,
                            );
                        } else if state.bridge_status.connected
                            && !state.bridge_status.device_details.is_empty()
                        {
                            pill_badge(ui, "CONNECTED", pal.ok, pal.dark);
                        } else if state.bridge_status.scanning {
                            pill_badge(ui, "SCANNING…", pal.accent, pal.dark);
                        } else if state.bridge_status.connected {
                            pill_badge(ui, "NO TOY YET", pal.warn, pal.dark);
                        } else {
                            pill_badge(ui, "OFFLINE", pal.err, pal.dark);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Mode: {}", state.config.server_mode.label()))
                        .size(12.5)
                        .color(pal.muted),
                );
                let dev_line = match &state.bridge_status.device_name {
                    Some(name) => format!(
                        "Active Toy: {name} ({} discovered)",
                        state.bridge_status.device_details.len()
                    ),
                    None => "Active Toy: None paired yet — click Scan or open Devices".into(),
                };
                ui.label(RichText::new(dev_line).size(13.0).color(pal.fg));
                if let Some(ref err) = state.bridge_status.last_error {
                    ui.label(RichText::new(err).size(11.5).color(pal.err));
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let scan_txt = if state.bridge_status.scanning {
                        "Stop Scan"
                    } else {
                        "Scan for Toys"
                    };
                    if ui.button(scan_txt).clicked() {
                        state.toggle_scan_async();
                    }
                    if ui.button("Test Pulse").clicked() {
                        state.send_test_pulse_async();
                    }
                    if ui.button("Reconnect").clicked() {
                        state.connect_bridge_async();
                    }
                    if ui.button("Manage Devices >").clicked() {
                        state.switch_tab(NavTab::Devices);
                    }
                });
            });
        },
    );
}

fn render_detectors_card(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
    card_w: f32,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(card_w, 0.0),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            card_frame(pal).show(ui, |ui| {
                ui.set_min_width(card_w - 30.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Passive PoE2 Detectors").size(14.5).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if state.capture_status.last_error.is_some() {
                            pill_badge(ui, "AUDIO ERROR", pal.err, pal.dark);
                        } else if state.capture_status.active {
                            pill_badge(ui, "LISTENING", pal.ok, pal.dark);
                        } else {
                            pill_badge(ui, "STARTING…", pal.warn, pal.dark);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Audio: {} ({} Hz · {}{})",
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
                    "Client.txt Log Watcher: Paused".to_string()
                } else if let Some(ref p) = state.resolved_log_display {
                    format!("Client.txt: {p}")
                } else {
                    "Client.txt: Auto-watching (waiting for PoE2 log)".to_string()
                };
                ui.label(RichText::new(log_txt).size(12.0).color(pal.muted));
                if let Some(ref serr) = state.screen_error {
                    ui.label(
                        RichText::new(format!("Screen RGB: {serr}"))
                            .size(11.5)
                            .color(pal.err),
                    );
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let mut log_on = state.config.log_watcher.enabled;
                    if ui.checkbox(&mut log_on, "Client.txt Events").changed() {
                        let mut next = state.config.clone();
                        next.log_watcher.enabled = log_on;
                        state.save_and_apply_config(next, "Updated Client.txt log watcher");
                    }
                    let mut screen_on = state.config.screen.enabled;
                    if ui.checkbox(&mut screen_on, "Screen RGB").changed() {
                        let mut next = state.config.clone();
                        next.screen.enabled = screen_on;
                        state.save_and_apply_config(next, "Updated Screen RGB scanner");
                    }
                    if ui.button("Detector Settings >").clicked() {
                        state.switch_tab(NavTab::Settings);
                    }
                });
            });
        },
    );
}

fn render_audio_meter_card(
    ui: &mut Ui,
    state: &DesktopAppState,
    pal: &DesktopPalette,
    card_w: f32,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(card_w, 0.0),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            card_frame(pal).show(ui, |ui| {
                ui.set_min_width(card_w - 30.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Live Audio DSP Meter").size(14.5).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let band_txt = state
                            .telemetry
                            .active_band
                            .map(|b| b.as_str().to_uppercase())
                            .unwrap_or_else(|| "IDLE".to_string());
                        let freq_txt = state
                            .telemetry
                            .peak_freq_hz
                            .map(|hz| format!("{hz:.0} Hz"))
                            .unwrap_or_else(|| "—".into());
                        ui.label(
                            RichText::new(format!(
                                "SNR {:.1}x · Peak {} · {}",
                                state.telemetry.peak_snr, freq_txt, band_txt
                            ))
                            .size(11.5)
                            .color(pal.muted),
                        );
                    });
                });
                ui.add_space(6.0);
                paint_audio_meter(ui, state, pal);
            });
        },
    );
}

fn render_safety_stats_card(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
    card_w: f32,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(card_w, 0.0),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            card_frame(pal).show(ui, |ui| {
                ui.set_min_width(card_w - 30.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Safety & Session Stats").size(14.5).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let feel = VibrationFeel::detect(&state.config.safety);
                        pill_badge(ui, feel.label(), pal.accent, pal.dark);
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    stat_chip(
                        ui,
                        "Triggered",
                        &state.service_state.accepted_events.to_string(),
                        pal.ok,
                        pal,
                    );
                    stat_chip(
                        ui,
                        "Preempted",
                        &state.service_state.preempted_events.to_string(),
                        pal.accent,
                        pal,
                    );
                    stat_chip(
                        ui,
                        "Skipped",
                        &state.service_state.rejected_events.to_string(),
                        pal.muted,
                        pal,
                    );
                    stat_chip(
                        ui,
                        "Max Cap",
                        &format!(
                            "{}%",
                            (state.config.safety.max_intensity * 100.0).round() as u32
                        ),
                        pal.warn,
                        pal,
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Quick Feel:").size(12.0).color(pal.muted));
                    let cur_feel = VibrationFeel::detect(&state.config.safety);
                    for feel in [
                        VibrationFeel::Gentle,
                        VibrationFeel::Balanced,
                        VibrationFeel::Intense,
                    ] {
                        let selected = cur_feel == feel;
                        let btn =
                            egui::Button::new(RichText::new(feel.label()).color(if selected {
                                pal.accent_fg
                            } else {
                                pal.fg
                            }))
                            .fill(if selected {
                                pal.accent
                            } else {
                                pal.card_elevated
                            });
                        if ui.add(btn).clicked() {
                            let mut next = state.config.clone();
                            feel.apply(&mut next.safety);
                            state.save_and_apply_config(
                                next,
                                &format!("Applied {} feel", feel.label()),
                            );
                        }
                    }
                    if ui.button("Edit Patterns >").clicked() {
                        state.switch_tab(NavTab::Vibrations);
                    }
                });
            });
        },
    );
}

fn stat_chip(ui: &mut Ui, label: &str, value: &str, color: egui::Color32, pal: &DesktopPalette) {
    subcard_frame(pal).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(value).size(16.0).strong().color(color));
            ui.label(RichText::new(label).size(11.0).color(pal.muted));
        });
    });
}

fn paint_audio_meter(ui: &mut Ui, state: &DesktopAppState, pal: &DesktopPalette) {
    let desired = Vec2::new(ui.available_width().max(180.0), 66.0);
    let (rect, _resp) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(6), pal.input_bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, pal.border.gamma_multiply(0.8)),
        egui::StrokeKind::Inside,
    );

    let count = state.rms_history.len().max(1);
    let pad = 4.0;
    let inner = rect.shrink(pad);
    let bar_w = (inner.width() / count as f32).max(1.0);

    // Log-compressed scale so quiet PoE2 cues & loud combat peaks are both visible.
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
        let h = (inner.height() * h_frac).max(1.0);
        let x0 = inner.left() + idx as f32 * bar_w;
        let x1 = (x0 + bar_w - 1.0).max(x0 + 1.0);
        let bar_rect = Rect::from_min_max(
            Pos2::new(x0, inner.bottom() - h),
            Pos2::new(x1, inner.bottom()),
        );
        let col = if rms >= state.config.audio.min_rms {
            if state.telemetry.peak_snr >= state.config.audio.min_snr_ratio {
                pal.ok
            } else {
                pal.accent
            }
        } else {
            pal.muted.gamma_multiply(0.45)
        };
        painter.rect_filled(bar_rect, CornerRadius::same(1), col);
    }

    // Draw min_rms threshold reference line
    let thresh_y = inner.bottom() - inner.height() * norm_rms(state.config.audio.min_rms);
    painter.line_segment(
        [
            Pos2::new(inner.left(), thresh_y),
            Pos2::new(inner.right(), thresh_y),
        ],
        Stroke::new(1.0, pal.warn.gamma_multiply(0.75)),
    );
}
