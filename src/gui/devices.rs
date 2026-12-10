use crate::config::ServerMode;
use crate::gui::state::{DesktopAppState, FilePickTarget, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, HeaderPass, band_status_chip, bill_panel, ghost_button, hairline,
    primary_button, recessed_well, secondary_button, segment_button, segmented_bar,
    status_indicator, text_display, text_semibold, toggle_switch,
};
use crate::wizard::expand_tilde_path;
use egui::{RichText, Ui, Vec2};

pub fn render_devices(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Panel 1 (Hero): Connect Your Toy FIRST — plain 3-step instructions, big Find button, toy list!
    bill_panel(
        ui,
        pal,
        HeaderPass::Pass1,
        true,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display("CONNECT YOUR TOY", 13.5, band_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if state.bridge_status.scanning {
                        band_status_chip(ui, "Searching...", pal.accent, pal);
                    } else if state.bridge_status.connected
                        && !state.bridge_status.device_details.is_empty()
                    {
                        band_status_chip(ui, "Toy ready", pal.ok, pal);
                    } else if state.bridge_status.connected {
                        band_status_chip(ui, "Ready to scan", pal.ok, pal);
                    } else {
                        band_status_chip(ui, "Not connected", pal.err, pal);
                    }
                });
            });
        },
        |ui, state| {
            let guide = if state.config.server_mode == ServerMode::Embedded {
                "1. Turn your toy on until its light blinks (do not pair it in Windows or Linux Bluetooth settings).  2. Click Find my toy.  3. Click Test vibration."
            } else {
                "Open Intiface Central and click Start Server, then click Find my toy below."
            };
            ui.label(RichText::new(guide).size(12.5).color(pal.muted));

            // Surface Bluetooth warning ONLY if unavailable, so beginners immediately see why scanning might fail
            let bt_unavailable_note = if state.config.server_mode == ServerMode::Embedded {
                state
                    .bt_probe
                    .as_ref()
                    .filter(|bt| !bt.available)
                    .map(|bt| bt.note.clone())
            } else {
                None
            };
            if let Some(bt_note) = bt_unavailable_note {
                ui.add_space(6.0);
                recessed_well(pal).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        status_indicator(ui, "Bluetooth unavailable", pal.warn, pal);
                        ui.label(RichText::new(&bt_note).size(12.0).color(pal.fg));
                        if ui.add(ghost_button("Check again", pal)).clicked() {
                            state.probe_bluetooth_async();
                        }
                    });
                });
            }

            let has_toy = !state.bridge_status.device_details.is_empty();
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                if has_toy {
                    if ui.add(primary_button("Test vibration", pal)).clicked() {
                        state.send_test_pulse_async();
                    }
                    let scan_txt = if state.bridge_status.scanning {
                        "Stop searching"
                    } else {
                        "Find my toy"
                    };
                    if ui.add(secondary_button(scan_txt, pal)).clicked() {
                        state.toggle_scan_async();
                    }
                } else {
                    let scan_clicked = if state.bridge_status.scanning {
                        ui.add(secondary_button("Stop searching", pal)).clicked()
                    } else {
                        ui.add(primary_button("Find my toy", pal)).clicked()
                    };
                    if scan_clicked {
                        state.toggle_scan_async();
                    }
                    if ui.add(secondary_button("Test vibration", pal)).clicked() {
                        state.send_test_pulse_async();
                    }
                }
                if (!state.bridge_status.connected || state.bridge_status.last_error.is_some())
                    && ui.add(ghost_button("Reconnect", pal)).clicked()
                {
                    state.connect_bridge_async();
                }
            });

            if let Some(ref err) = state.bridge_status.last_error {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Connection issue: {err}")).color(pal.err));
            }

            ui.add_space(10.0);
            hairline(ui, pal);
            ui.add_space(10.0);

            let devices = state.bridge_status.device_details.clone();
            if devices.is_empty() {
                recessed_well(pal).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(text_semibold("No toys found yet", 13.5, pal.fg));
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(
                            "Want to try Path of Exile 2 drop vibrations right now without a real toy? Turn on Practice Toy below.",
                        )
                        .size(12.5)
                        .color(pal.muted),
                    );
                    if state.config.server_mode == ServerMode::Embedded
                        && !state.config.embedded.simulated_device
                    {
                        ui.add_space(6.0);
                        if ui
                            .add(secondary_button("Turn on Practice Toy", pal))
                            .clicked()
                        {
                            let mut next = state.config.clone();
                            next.embedded.simulated_device = true;
                            state.save_and_apply_config(next, "Practice Toy enabled");
                        }
                    }
                });
            } else {
                for (idx, dev) in devices.iter().enumerate() {
                    if idx > 0 {
                        hairline(ui, pal);
                    }
                    let effective = dev.effective_name().to_string();
                    let is_sim = effective.to_lowercase().contains("simulated");
                    let subtitle = if is_sim {
                        "Built-in practice toy (no Bluetooth required)".to_string()
                    } else if dev.outputs.is_empty() {
                        "Ready to vibrate".to_string()
                    } else {
                        format!("Supports: {}", dev.outputs.join(", "))
                    };
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(text_display(effective.to_uppercase(), 14.0, pal.fg));
                                if dev.selected {
                                    status_indicator(ui, "Active", pal.ok, pal);
                                }
                            });
                            ui.label(RichText::new(subtitle).size(12.0).color(pal.muted));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(secondary_button("Test", pal)).clicked() {
                                if !dev.selected {
                                    let mut next = state.config.clone();
                                    next.device_name = Some(effective.clone());
                                    state.save_and_apply_config(
                                        next,
                                        &format!("Selected toy '{effective}'"),
                                    );
                                }
                                state.send_test_pulse_async();
                            }
                            if !dev.selected
                                && ui.add(primary_button("Use this toy", pal)).clicked()
                            {
                                let mut next = state.config.clone();
                                next.device_name = Some(effective.clone());
                                state.save_and_apply_config(
                                    next,
                                    &format!("Saved '{effective}' as your toy"),
                                );
                            }
                        });
                    });
                    ui.add_space(6.0);
                }
            }

            if let Some(ref pref) = state.config.device_name.clone() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Remembered toy:").size(12.0).color(pal.muted));
                    ui.label(text_semibold(pref, 12.5, pal.fg));
                    if ui
                        .add(ghost_button("Auto-pick instead", pal).min_size(Vec2::new(0.0, 24.0)))
                        .clicked()
                    {
                        let mut next = state.config.clone();
                        next.device_name = None;
                        state.save_and_apply_config(next, "Auto-pick any connected toy enabled");
                    }
                });
            }
        },
    );

    ui.add_space(18.0);

    // Panel 2 (Quiet RuleBarPass2): Simple Connection Method + Collapsed Advanced Drawer
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBarPass2,
        false,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display("HOW TO CONNECT", 13.0, band_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mode_badge = match state.config.server_mode {
                        ServerMode::Embedded => "Direct Bluetooth",
                        ServerMode::External => "Intiface Central",
                    };
                    status_indicator(ui, mode_badge, pal.accent, pal);
                });
            });
        },
        |ui, state| {
            ui.label(
                RichText::new(
                    "Most people can leave Direct Bluetooth on — no extra app needed. Switch to Intiface Central only if you already use it.",
                )
                .size(12.5)
                .color(pal.muted),
            );
            ui.add_space(8.0);
            segmented_bar(ui, pal, |ui| {
                for (mode, label) in [
                    (ServerMode::Embedded, "Direct Bluetooth (Recommended)"),
                    (ServerMode::External, "Intiface Central"),
                ] {
                    let selected = state.config.server_mode == mode;
                    if ui.add(segment_button(label, selected, pal)).clicked() && !selected {
                        let mut next = state.config.clone();
                        next.server_mode = mode;
                        if mode == ServerMode::Embedded && !next.embedded.has_any_transport() {
                            next.embedded.bluetooth_le = true;
                        }
                        state.save_and_apply_config(next, &format!("Switched to {}", mode.label()));
                    }
                }
            });

            if state.config.server_mode == ServerMode::External {
                ui.add_space(10.0);
                render_external_config(ui, state, pal);
            } else {
                ui.add_space(10.0);
                let mut sim = state.config.embedded.simulated_device;
                if toggle_switch(
                    ui,
                    &mut sim,
                    "Practice Toy (test drop vibrations without real hardware)",
                    pal,
                )
                .changed()
                {
                    let mut next = state.config.clone();
                    next.embedded.simulated_device = sim;
                    state.save_and_apply_config(next, "Updated practice toy setting");
                }
            }

            ui.add_space(10.0);
            hairline(ui, pal);
            ui.add_space(8.0);

            ui.collapsing("Advanced connection & WiFi / DIY toy options", |ui| {
                ui.add_space(6.0);
                if state.config.server_mode == ServerMode::Embedded {
                    render_embedded_advanced(ui, state, pal);
                    ui.add_space(10.0);
                    hairline(ui, pal);
                    ui.add_space(8.0);
                }

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Preferred toy name filter:")
                            .size(12.5)
                            .color(pal.muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.manual_device_input)
                            .hint_text("e.g. Lovense Lush")
                            .desired_width(240.0),
                    );
                    if ui.add(secondary_button("Save filter", pal)).clicked() {
                        let mut next = state.config.clone();
                        let trimmed = state.manual_device_input.trim();
                        next.device_name = (!trimmed.is_empty()).then(|| trimmed.to_string());
                        state.save_and_apply_config(next, "Saved preferred toy filter");
                    }
                    if ui.add(ghost_button("Reconnect", pal)).clicked() {
                        state.connect_bridge_async();
                    }
                    if ui.add(ghost_button("Disconnect", pal)).clicked() {
                        state.disconnect_bridge_async();
                    }
                });
            });
        },
    );
}

fn render_embedded_advanced(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.horizontal(|ui| {
        ui.label(text_semibold("Bluetooth LE adapter", 12.5, pal.fg));
        if state.bt_probing {
            status_indicator(ui, "Checking...", pal.accent, pal);
        } else if let Some(ref bt) = state.bt_probe {
            if bt.available {
                status_indicator(ui, "Ready", pal.ok, pal);
            } else {
                status_indicator(ui, "Unavailable", pal.warn, pal);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(ghost_button("Re-check", pal).min_size(Vec2::new(0.0, 24.0)))
                .clicked()
            {
                state.probe_bluetooth_async();
            }
        });
    });
    if let Some(ref bt) = state.bt_probe {
        ui.label(RichText::new(&bt.note).size(12.0).color(pal.muted));
        if !bt.adapters.is_empty() {
            ui.label(
                RichText::new(bt.adapters.join(", "))
                    .monospace()
                    .size(11.5)
                    .color(pal.fg),
            );
        }
    }

    ui.add_space(8.0);
    let mut ble = state.config.embedded.bluetooth_le;
    if toggle_switch(
        ui,
        &mut ble,
        "Bluetooth LE (Lovense, We-Vibe, Magic Motion, Kiiroo, Svakom)",
        pal,
    )
    .changed()
    {
        let mut next = state.config.clone();
        next.embedded.bluetooth_le = ble;
        state.save_and_apply_config(next, "Updated Bluetooth LE transport");
    }

    ui.add_space(4.0);
    let mut ws_dev = state.config.embedded.websocket_devices;
    if toggle_switch(
        ui,
        &mut ws_dev,
        "WebSocket device server (WiFi, ESP32, DIY, TCode, OSR toys)",
        pal,
    )
    .changed()
    {
        let mut next = state.config.clone();
        next.embedded.websocket_devices = ws_dev;
        state.save_and_apply_config(next, "Updated WebSocket Device Server");
    }

    if state.config.embedded.websocket_devices {
        ui.indent("ws_dev_opts", |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Port").size(12.5).color(pal.muted));
                ui.add(egui::TextEdit::singleline(&mut state.ws_port_input).desired_width(80.0));
                if ui.add(secondary_button("Apply port", pal)).clicked() {
                    match state.ws_port_input.trim().parse::<u16>() {
                        Ok(port) if port > 0 => {
                            let mut next = state.config.clone();
                            next.embedded.device_websocket_port = port;
                            state.save_and_apply_config(
                                next,
                                &format!("WebSocket device port set to {port}"),
                            );
                        }
                        _ => {
                            state.push_toast(ToastKind::Error, "Port must be between 1 and 65535.")
                        }
                    }
                }
                let mut listen_all = state.config.embedded.websocket_listen_all;
                if toggle_switch(ui, &mut listen_all, "Listen on LAN (0.0.0.0)", pal).changed() {
                    let mut next = state.config.clone();
                    next.embedded.websocket_listen_all = listen_all;
                    state.save_and_apply_config(next, "Updated WebSocket bind interface");
                }
            });
        });
    }

    ui.add_space(8.0);
    ui.collapsing("Custom Buttplug v5 device config files", |ui| {
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Leave blank to use the official Buttplug device database built into the app.",
            )
            .size(12.0)
            .color(pal.muted),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Base config:");
            ui.add(egui::TextEdit::singleline(&mut state.base_dev_cfg_input).desired_width(260.0));
            if ui.add(ghost_button("Browse...", pal)).clicked() {
                state.spawn_file_picker(FilePickTarget::EmbeddedBaseDeviceConfig);
            }
            if ui.add(secondary_button("Apply", pal)).clicked() {
                let mut next = state.config.clone();
                let raw = state.base_dev_cfg_input.trim();
                next.embedded.device_config_path =
                    (!raw.is_empty()).then(|| expand_tilde_path(raw));
                state.save_and_apply_config(next, "Updated custom base device config");
            }
            if state.config.embedded.device_config_path.is_some()
                && ui.add(ghost_button("Clear", pal)).clicked()
            {
                let mut next = state.config.clone();
                next.embedded.device_config_path = None;
                state.save_and_apply_config(next, "Reverted to built-in device database");
            }
        });

        ui.horizontal_wrapped(|ui| {
            ui.label("User config:");
            ui.add(egui::TextEdit::singleline(&mut state.user_dev_cfg_input).desired_width(260.0));
            if ui.add(ghost_button("Browse...", pal)).clicked() {
                state.spawn_file_picker(FilePickTarget::EmbeddedUserDeviceConfig);
            }
            if ui.add(secondary_button("Apply", pal)).clicked() {
                let mut next = state.config.clone();
                let raw = state.user_dev_cfg_input.trim();
                next.embedded.user_device_config_path =
                    (!raw.is_empty()).then(|| expand_tilde_path(raw));
                state.save_and_apply_config(next, "Updated custom user device config");
            }
            if state.config.embedded.user_device_config_path.is_some()
                && ui.add(ghost_button("Clear", pal)).clicked()
            {
                let mut next = state.config.clone();
                next.embedded.user_device_config_path = None;
                state.save_and_apply_config(next, "Cleared user device config");
            }
        });
    });
}

fn render_external_config(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.label(
        RichText::new(
            "Start Intiface Central and its server engine, then connect to its address below.",
        )
        .size(12.0)
        .color(pal.muted),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Intiface address:");
        ui.add(
            egui::TextEdit::singleline(&mut state.intiface_url_input)
                .hint_text("ws://127.0.0.1:12345")
                .desired_width(270.0),
        );
        if ui.add(primary_button("Save & connect", pal)).clicked() {
            let mut next = state.config.clone();
            next.intiface_url = state.intiface_url_input.trim().to_string();
            state.save_and_apply_config(next, "Saved Intiface Central address & connecting...");
        }
        if ui.add(ghost_button("Reset default", pal)).clicked() {
            let mut next = state.config.clone();
            next.intiface_url = "ws://127.0.0.1:12345".to_string();
            state.save_and_apply_config(next, "Reset Intiface Central address to default");
        }
    });
}
