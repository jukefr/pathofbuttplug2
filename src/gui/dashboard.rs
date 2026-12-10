use crate::gui::state::{DesktopAppState, EventFilter, NavTab};
use crate::gui::theme_egui::{
    DesktopPalette, HeaderPass, band_status_chip, bill_panel, ghost_button, hairline,
    human_tier_name, primary_button, recessed_well, secondary_button, segment_button,
    segmented_bar, soft_tag, status_indicator, text_display, text_semibold, tier_color,
    toggle_switch,
};
use crate::vibes::{VibrationFeel, ordered_tier_keys};
use egui::{CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

pub fn render_dashboard(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // First-run onboarding card (Pass-2 bubblegum pink header band)
    if state.show_first_run_banner {
        bill_panel(
            ui,
            pal,
            HeaderPass::Pass2,
            false,
            state,
            |ui, band_fg, state| {
                ui.horizontal(|ui| {
                    ui.label(text_display("WELCOME TO PATH OF BUTTPLUG 2", 13.5, band_fg));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(secondary_button("Dismiss", pal).min_size(Vec2::new(0.0, 26.0)))
                            .clicked()
                        {
                            state.show_first_run_banner = false;
                        }
                    });
                });
            },
            |ui, state| {
                ui.label(
                    RichText::new(
                        "New here? Run the 60-second setup wizard to find Path of Exile 2, install drop sounds, and connect your toy.",
                    )
                    .size(13.0)
                    .color(pal.fg),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add(primary_button("Launch Setup Wizard", pal)).clicked() {
                        state.switch_tab(NavTab::FilterStudio);
                        state.wizard_step = 0;
                    }
                    if ui.add(secondary_button("Connect a toy", pal)).clicked() {
                        state.switch_tab(NavTab::Devices);
                    }
                });
            },
        );
        ui.add_space(18.0);
    }

    // Primary 2-column home row:
    // Left  = Pass-1 Sky Blue YOUR TOY hero bill (with signature crossing Overprint plates)
    // Right = Quiet RuleBarPass2 VIBRATION STRENGTH card (calm contrast, Jukebox rhythm)
    let avail_w = ui.available_width();
    let gap = 20.0;
    if avail_w >= 720.0 {
        let col_w = (avail_w - gap) * 0.5;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(col_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(col_w);
                    render_toy_hero_panel(ui, state, pal);
                },
            );
            ui.add_space(gap - ui.spacing().item_spacing.x);
            ui.allocate_ui_with_layout(
                Vec2::new(col_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(col_w);
                    render_strength_and_triggers_panel(ui, state, pal);
                },
            );
        });
    } else {
        render_toy_hero_panel(ui, state, pal);
        ui.add_space(18.0);
        render_strength_and_triggers_panel(ui, state, pal);
    }

    ui.add_space(12.0);

    // Try a Drop card (quiet 4px Sky Blue top strip)
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBar,
        false,
        state,
        |ui, band_fg, _state| {
            ui.horizontal_wrapped(|ui| {
                ui.label(text_display("TRY A DROP", 13.0, band_fg));
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Click any item below to feel how it vibrates.")
                        .size(12.5)
                        .color(pal.muted),
                );
            });
        },
        |ui, state| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(7.0, 7.0);
                let keys = ordered_tier_keys(&state.config);
                let lw = &state.config.log_watcher;
                let mut shown = 0usize;
                for tier in &keys {
                    if let Some(prof) = state.config.tiers.get(tier) {
                        if !prof.enabled {
                            continue;
                        }
                        let log_event_active = match tier.as_str() {
                            "death" => lw.enabled && lw.on_death,
                            "level_up" => lw.enabled && lw.on_level_up,
                            "whisper" => lw.enabled && lw.on_whisper,
                            "area_entered" => lw.enabled && lw.on_area_entered,
                            _ => true,
                        };
                        if !log_event_active {
                            continue;
                        }
                        let display = human_tier_name(tier);
                        let col = tier_color(tier, pal);
                        if tier_preview_chip(ui, &display, col, true, pal)
                            .on_hover_text(format!("Test the {display} vibration on your toy"))
                            .clicked()
                        {
                            state.trigger_tier_async(tier.clone(), true);
                        }
                        shown += 1;
                    }
                }
                if shown == 0 {
                    ui.label(
                        RichText::new(
                            "All drop vibrations are turned off. Enable one in Vibrations.",
                        )
                        .size(12.5)
                        .color(pal.muted),
                    );
                }
            });
        },
    );

    ui.add_space(12.0);

    // Recent Drops card (quiet 4px Pink top strip; filters tucked behind a 1-click toggle)
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBarPass2,
        false,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display("RECENT DROPS", 13.0, band_fg));
                ui.add_space(6.0);
                let count = state.history.len();
                let count_txt = if count == 1 {
                    "1 drop".to_string()
                } else {
                    format!("{count} drops")
                };
                ui.label(RichText::new(count_txt).size(12.0).color(pal.muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let has_active_filter = state.event_filter != EventFilter::All
                        || !state.event_search.trim().is_empty();
                    let btn_lbl = if state.show_event_filters || has_active_filter {
                        "Hide filter"
                    } else {
                        "Filter"
                    };
                    if ui
                        .add(ghost_button(btn_lbl, pal).min_size(Vec2::new(0.0, 24.0)))
                        .clicked()
                    {
                        if state.show_event_filters || has_active_filter {
                            state.show_event_filters = false;
                            state.event_filter = EventFilter::All;
                            state.event_search.clear();
                        } else {
                            state.show_event_filters = true;
                        }
                    }
                });
            });
        },
        |ui, state| {
            let show_filters = state.show_event_filters
                || state.event_filter != EventFilter::All
                || !state.event_search.trim().is_empty();
            if show_filters {
                ui.horizontal_wrapped(|ui| {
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
                    ui.add(
                        egui::TextEdit::singleline(&mut state.event_search)
                            .hint_text("Search drops...")
                            .desired_width(180.0),
                    );
                });
                ui.add_space(6.0);
            }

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
                            "No drops yet. Play Path of Exile 2 or click any item in Try a drop above.",
                        )
                        .size(12.5)
                        .color(pal.muted),
                    );
                });
            } else {
                const MAX_VISIBLE_DROPS: usize = 25;
                let total_filtered = filtered.len();
                for (idx, entry) in filtered.iter().take(MAX_VISIBLE_DROPS).enumerate() {
                    if idx > 0 {
                        hairline(ui, pal);
                    }
                    let ts = entry.timestamp.format("%H:%M:%S").to_string();
                    let tcol = tier_color(&entry.tier, pal);
                    let tier_label = human_tier_name(&entry.tier);
                    ui.add_space(2.0);
                    let row_resp = ui.horizontal(|ui| {
                        ui.label(RichText::new(ts).monospace().size(11.5).color(pal.muted));
                        ui.add_space(4.0);
                        soft_tag(ui, &tier_label, tcol, pal);
                        ui.add_space(4.0);
                        ui.label(text_semibold(&entry.label, 12.5, pal.fg));

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if entry.accepted {
                                let (status, dot_col) = if entry.preempted {
                                    ("Upgraded", pal.pass2)
                                } else {
                                    ("Vibrated", pal.ok)
                                };
                                status_indicator(ui, status, dot_col, pal);
                            } else {
                                let reason = entry.reason.as_deref().unwrap_or("Skipped");
                                ui.label(RichText::new(reason).size(12.0).color(pal.warn));
                            }
                        });
                    });
                    let detail = if let Some(conf) = entry.confidence {
                        format!("Detected via {} (signal {:.1}x)", entry.source, conf)
                    } else {
                        format!("Source: {}", entry.source)
                    };
                    row_resp.response.on_hover_text(detail);
                    ui.add_space(2.0);
                }
                if total_filtered > MAX_VISIBLE_DROPS {
                    hairline(ui, pal);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Showing latest {MAX_VISIBLE_DROPS} of {total_filtered} drops — use Filter to search older drops."
                        ))
                        .size(11.5)
                        .color(pal.muted),
                    );
                }
            }
        },
    );
}

fn render_toy_hero_panel(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    bill_panel(
        ui,
        pal,
        HeaderPass::Pass1,
        true,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display("YOUR TOY", 13.5, band_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(ref tier) = state.service_state.active_tier {
                        band_status_chip(
                            ui,
                            &format!("Vibrating: {}", human_tier_name(tier)),
                            pal.pass2,
                            pal,
                        );
                    } else if state.bridge_status.connected
                        && !state.bridge_status.device_details.is_empty()
                    {
                        band_status_chip(ui, "Connected", pal.ok, pal);
                    } else if state.bridge_status.scanning {
                        band_status_chip(ui, "Searching...", pal.accent, pal);
                    } else if state.bridge_status.connected {
                        band_status_chip(ui, "Waiting for toy", pal.warn, pal);
                    } else {
                        band_status_chip(ui, "Not connected", pal.err, pal);
                    }
                });
            });
        },
        |ui, state| {
            let has_toy = state.bridge_status.device_name.is_some();
            let active_name = state
                .bridge_status
                .device_name
                .as_deref()
                .unwrap_or("No toy connected yet");
            ui.label(text_display(active_name.to_uppercase(), 17.5, pal.fg));

            let is_simulated = active_name.to_lowercase().contains("simulated");
            let friendly_status = if is_simulated {
                "Practice toy active — test drop vibrations without Bluetooth."
            } else if has_toy {
                "Connected and ready to react to Path of Exile 2."
            } else if state.bridge_status.scanning {
                "Searching for nearby Bluetooth toys..."
            } else {
                "Turn on your toy until its light blinks, then click Find my toy."
            };
            ui.label(RichText::new(friendly_status).size(12.5).color(pal.muted));

            if let Some(ref err) = state.bridge_status.last_error {
                ui.label(RichText::new(err).size(12.0).color(pal.err));
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                if has_toy {
                    if ui.add(primary_button("Test vibration", pal)).clicked() {
                        state.send_test_pulse_async();
                    }
                    if ui.add(secondary_button("Manage toys", pal)).clicked() {
                        state.switch_tab(NavTab::Devices);
                    }
                } else {
                    let scan_txt = if state.bridge_status.scanning {
                        "Stop searching"
                    } else {
                        "Find my toy"
                    };
                    if ui.add(primary_button(scan_txt, pal)).clicked() {
                        state.toggle_scan_async();
                    }
                    if ui.add(secondary_button("Toy setup", pal)).clicked() {
                        state.switch_tab(NavTab::Devices);
                    }
                }
                if (!state.bridge_status.connected || state.bridge_status.last_error.is_some())
                    && ui.add(ghost_button("Reconnect", pal)).clicked()
                {
                    state.connect_bridge_async();
                }
            });

            ui.add_space(2.0);
            hairline(ui, pal);
            ui.add_space(2.0);

            // Clean live game audio activity bar (technical SNR/Hz tucked into hover tooltip)
            let hearing_drop = state.telemetry.peak_snr >= state.config.audio.min_snr_ratio;
            let meter_status = if state.capture_status.last_error.is_some() {
                ("Audio issue", pal.err)
            } else if hearing_drop {
                (
                    "Drop sound heard",
                    if pal.dark { pal.pass2 } else { pal.fg },
                )
            } else if state.capture_status.active {
                ("Listening to PoE2", pal.muted)
            } else {
                ("Starting audio...", pal.warn)
            };
            let tech_tip = format!(
                "Audio source: {} ({} Hz)\nSignal SNR: {:.1}x{}",
                state.capture_status.source,
                state.capture_status.sample_rate,
                state.telemetry.peak_snr,
                state
                    .telemetry
                    .peak_freq_hz
                    .map(|hz| format!(" at {hz:.0} Hz"))
                    .unwrap_or_default()
            );
            ui.horizontal(|ui| {
                ui.label(text_semibold("Game audio", 12.5, pal.fg))
                    .on_hover_text(&tech_tip);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(meter_status.0)
                            .size(12.0)
                            .color(meter_status.1),
                    )
                    .on_hover_text(&tech_tip);
                });
            });
            paint_audio_meter(ui, state, pal, &tech_tip);
        },
    );
}

fn render_strength_and_triggers_panel(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
) {
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBarPass2,
        false,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display("VIBRATION STRENGTH", 13.5, band_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(ghost_button("Customize", pal).min_size(Vec2::new(0.0, 24.0)))
                        .clicked()
                    {
                        state.switch_tab(NavTab::Vibrations);
                    }
                });
            });
        },
        |ui, state| {
            ui.label(
                RichText::new("How strong should drops feel?")
                    .size(12.5)
                    .color(pal.muted),
            );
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
                        state.save_and_apply_config(
                            next,
                            &format!("Vibration strength set to {}", feel.label()),
                        );
                    }
                }
            });

            let cap_pct = (state.config.safety.max_intensity * 100.0).round() as u32;
            let drops = state.service_state.accepted_events;
            let drops_word = if drops == 1 { "drop" } else { "drops" };
            ui.label(
                RichText::new(format!(
                    "Never goes above {cap_pct}%  |  {drops} {drops_word} felt this session"
                ))
                .size(12.0)
                .color(pal.muted),
            );

            ui.add_space(2.0);
            hairline(ui, pal);
            ui.add_space(2.0);

            // Plain-English game triggers
            ui.horizontal(|ui| {
                ui.label(text_semibold("What triggers your toy", 13.0, pal.fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(ghost_button("Settings", pal).min_size(Vec2::new(0.0, 24.0)))
                        .clicked()
                    {
                        state.switch_tab(NavTab::Settings);
                    }
                    if state.capture_status.last_error.is_some() {
                        status_indicator(ui, "Audio issue", pal.err, pal);
                    } else if state.capture_status.active {
                        status_indicator(ui, "Audio ready", pal.ok, pal);
                    } else {
                        status_indicator(ui, "Starting...", pal.warn, pal);
                    }
                });
            });

            if let Some(ref err) = state.capture_status.last_error {
                ui.label(RichText::new(err).size(11.5).color(pal.err));
            }

            let mut log_on = state.config.log_watcher.enabled;
            if toggle_switch(
                ui,
                &mut log_on,
                "Character events (death, level up & whispers)",
                pal,
            )
            .changed()
            {
                let mut next = state.config.clone();
                next.log_watcher.enabled = log_on;
                state.save_and_apply_config(next, "Updated character event triggers");
            }

            let mut screen_on = state.config.screen.enabled;
            if toggle_switch(
                ui,
                &mut screen_on,
                "Screen color detection (for muted audio)",
                pal,
            )
            .changed()
            {
                let mut next = state.config.clone();
                next.screen.enabled = screen_on;
                state.save_and_apply_config(next, "Updated screen color detection");
            }

            if let Some(ref serr) = state.screen_error {
                ui.label(
                    RichText::new(format!("Screen detection: {serr}"))
                        .size(11.5)
                        .color(pal.err),
                );
            }
        },
    );
}

fn tier_preview_chip(
    ui: &mut Ui,
    label: &str,
    swatch_color: egui::Color32,
    enabled: bool,
    pal: &DesktopPalette,
) -> egui::Response {
    let text_col = if enabled { pal.fg } else { pal.muted };
    let measure = egui::WidgetText::from(text_semibold(label, 12.5, text_col)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let desired = Vec2::new(measure.size().x + 32.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let (fill, fg, stroke) = if pressed {
            (pal.ink, pal.bg, Stroke::new(2.0, pal.ink))
        } else if hovered {
            (pal.pass2, pal.pass2_fg, Stroke::new(2.0, pal.ink))
        } else {
            (
                pal.surface,
                text_col,
                Stroke::new(1.5, pal.ink.gamma_multiply(0.75)),
            )
        };
        p.rect_filled(rect, CornerRadius::ZERO, fill);
        p.rect_stroke(rect, CornerRadius::ZERO, stroke, StrokeKind::Inside);

        let swatch = Rect::from_center_size(
            Pos2::new(rect.left() + 13.0, rect.center().y),
            Vec2::splat(8.0),
        );
        p.rect_filled(
            swatch,
            CornerRadius::ZERO,
            if enabled {
                swatch_color
            } else {
                pal.muted.gamma_multiply(0.5)
            },
        );
        p.rect_stroke(
            swatch,
            CornerRadius::ZERO,
            Stroke::new(1.0, pal.ink),
            StrokeKind::Inside,
        );

        let galley = egui::WidgetText::from(text_semibold(label, 12.5, fg)).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        );
        let text_pos = Pos2::new(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5);
        p.galley(text_pos, galley, fg);
    }
    resp
}

fn paint_audio_meter(ui: &mut Ui, state: &DesktopAppState, pal: &DesktopPalette, tooltip: &str) {
    let desired = Vec2::new(ui.available_width().max(180.0), 56.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
    resp.on_hover_text(tooltip);
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::ZERO, pal.recessed);
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.5, pal.ink),
        StrokeKind::Inside,
    );

    let inner = rect.shrink2(Vec2::new(8.0, 6.0));

    // Subtle reference hairline
    let mid_y = inner.bottom() - inner.height() * 0.5;
    painter.line_segment(
        [
            Pos2::new(inner.left(), mid_y),
            Pos2::new(inner.right(), mid_y),
        ],
        Stroke::new(1.0, pal.rule.gamma_multiply(0.4)),
    );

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
        // Two-pass Overprint bars: Pass-1 Sky Blue signal, Pass-2 Bubblegum Pink drop peaks
        let col = if rms >= state.config.audio.min_rms {
            if state.telemetry.peak_snr >= state.config.audio.min_snr_ratio && h_frac >= 0.52 {
                pal.pass2
            } else {
                pal.accent
            }
        } else {
            pal.rule
        };
        painter.rect_filled(bar_rect, CornerRadius::ZERO, col);
    }

    // Quiet threshold hairline in Pass-2 Pink
    let thresh_y = inner.bottom() - inner.height() * norm_rms(state.config.audio.min_rms);
    painter.line_segment(
        [
            Pos2::new(inner.left(), thresh_y),
            Pos2::new(inner.right(), thresh_y),
        ],
        Stroke::new(1.5, pal.pass2),
    );
}
