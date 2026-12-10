use crate::config::ServerMode;
use crate::gui::state::{DesktopAppState, FilePickTarget, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, ghost_button, hairline, panel_frame, primary_button, recessed_well,
    secondary_button, section_heading, segment_button, segmented_bar, status_indicator,
    text_semibold, toggle_switch,
};
use crate::wizard::expand_tilde_path;
use egui::{RichText, Ui};

pub fn render_devices(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Panel 1: Haptic Server Mode & Active Transport Configuration (unified, zero card-in-card!)
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(text_semibold("Haptic server", 16.5, pal.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let active_lbl = match state.config.server_mode {
                    ServerMode::Embedded => "Active: Built-in",
                    ServerMode::External => "Active: Intiface",
                };
                status_indicator(ui, active_lbl, pal.accent, pal);
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Talk directly to Bluetooth LE or WiFi toys with the built-in server, or connect to Intiface Central.",
            )
            .size(12.5)
            .color(pal.muted),
        );

        ui.add_space(12.0);
        segmented_bar(ui, pal, |ui| {
            for (mode, label) in [
                (ServerMode::Embedded, "Built-in Buttplug v4 Server"),
                (ServerMode::External, "External Intiface Central"),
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

        ui.add_space(10.0);
        hairline(ui, pal);
        ui.add_space(10.0);

        match state.config.server_mode {
            ServerMode::Embedded => render_embedded_config(ui, state, pal),
            ServerMode::External => render_external_config(ui, state, pal),
        }
    });

    ui.add_space(12.0);

    // Panel 2: Discovered Haptic Devices
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(text_semibold("Discovered devices", 16.5, pal.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if state.bridge_status.scanning {
                    status_indicator(ui, "Scanning...", pal.accent, pal);
                } else if state.bridge_status.connected {
                    status_indicator(ui, "Server ready", pal.ok, pal);
                } else {
                    status_indicator(ui, "Disconnected", pal.err, pal);
                }
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(if state.config.server_mode == ServerMode::Embedded {
                "Turn your toy on so its LED blinks (do not pair it in OS Bluetooth settings), then start scanning."
            } else {
                "Start Intiface Central and its engine, then scan or connect below."
            })
            .size(12.5)
            .color(pal.muted),
        );

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            let scan_clicked = if state.bridge_status.scanning {
                ui.add(secondary_button("Stop scanning", pal)).clicked()
            } else {
                ui.add(primary_button("Start scanning for toys", pal))
                    .clicked()
            };
            if scan_clicked {
                state.toggle_scan_async();
            }
            if ui
                .add(secondary_button("Connect / restart", pal))
                .clicked()
            {
                state.connect_bridge_async();
            }
            if ui.add(ghost_button("Disconnect", pal)).clicked() {
                state.disconnect_bridge_async();
            }
            if ui.add(ghost_button("Test pulse", pal)).clicked() {
                state.send_test_pulse_async();
            }
        });

        if let Some(ref err) = state.bridge_status.last_error {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Server error: {err}")).color(pal.err));
        }

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            let pref = state
                .config
                .device_name
                .as_deref()
                .unwrap_or("Auto (first available device)");
            ui.label(RichText::new("Preferred device").size(12.5).color(pal.muted));
            ui.label(text_semibold(pref, 13.0, pal.fg));
            if state.config.device_name.is_some()
                && ui.add(ghost_button("Clear", pal)).clicked()
            {
                let mut next = state.config.clone();
                next.device_name = None;
                state.save_and_apply_config(next, "Cleared preferred device (auto-pick enabled)");
            }
        });

        ui.add_space(12.0);
        hairline(ui, pal);
        ui.add_space(12.0);

        let devices = state.bridge_status.device_details.clone();
        if devices.is_empty() {
            recessed_well(pal).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(text_semibold("No toys detected yet", 13.5, pal.fg));
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Want to try Path of Exile 2 drop vibrations right now without hardware? Toggle Simulated Vibrator on above.",
                    )
                    .size(12.0)
                    .color(pal.muted),
                );
            });
        } else {
            for (idx, dev) in devices.iter().enumerate() {
                if idx > 0 {
                    hairline(ui, pal);
                }
                let effective = dev.effective_name().to_string();
                let outputs = if dev.outputs.is_empty() {
                    "unknown outputs".to_string()
                } else {
                    dev.outputs.join(", ")
                };
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(text_semibold(&effective, 14.5, pal.fg));
                            if dev.selected {
                                status_indicator(ui, "Active", pal.ok, pal);
                            }
                        });
                        ui.label(
                            RichText::new(format!("Index #{}  Outputs: {outputs}", dev.index))
                                .size(12.0)
                                .color(pal.muted),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(secondary_button("Test pulse", pal)).clicked() {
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
                            && ui.add(primary_button("Select & save", pal)).clicked()
                        {
                            let mut next = state.config.clone();
                            next.device_name = Some(effective.clone());
                            state.save_and_apply_config(
                                next,
                                &format!("Paired and saved '{effective}'"),
                            );
                        }
                    });
                });
                ui.add_space(6.0);
            }
        }

        ui.add_space(10.0);
        ui.collapsing("Manual preferred device name filter", |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.manual_device_input)
                        .hint_text("Substring or exact name, e.g. Lovense Lush")
                        .desired_width(280.0),
                );
                if ui.add(secondary_button("Save filter", pal)).clicked() {
                    let mut next = state.config.clone();
                    let trimmed = state.manual_device_input.trim();
                    next.device_name = (!trimmed.is_empty()).then(|| trimmed.to_string());
                    state.save_and_apply_config(next, "Saved preferred device filter");
                }
            });
        });
    });
}

fn render_embedded_config(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Inline Bluetooth adapter status row (no nested bordered card!)
    ui.horizontal(|ui| {
        ui.label(text_semibold("Bluetooth LE adapter", 13.5, pal.fg));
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
            if ui.add(ghost_button("Re-check", pal)).clicked() {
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
    hairline(ui, pal);
    ui.add_space(8.0);

    ui.label(text_semibold("Transports", 13.5, pal.fg));
    ui.add_space(4.0);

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

    ui.add_space(4.0);
    let mut sim = state.config.embedded.simulated_device;
    if toggle_switch(
        ui,
        &mut sim,
        "Built-in Simulated Vibrator (test drops without hardware)",
        pal,
    )
    .changed()
    {
        let mut next = state.config.clone();
        next.embedded.simulated_device = sim;
        state.save_and_apply_config(next, "Updated simulated device setting");
    }

    ui.add_space(10.0);
    ui.collapsing("Custom Buttplug v5 device config overrides", |ui| {
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Leave blank to use the official Buttplug device database compiled into the app.",
            )
            .size(12.0)
            .color(pal.muted),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Base config:");
            ui.add(egui::TextEdit::singleline(&mut state.base_dev_cfg_input).desired_width(270.0));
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
            ui.add(egui::TextEdit::singleline(&mut state.user_dev_cfg_input).desired_width(270.0));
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
    section_heading(
        ui,
        "External Intiface Central",
        "Start Intiface Central and its engine, then connect to its WebSocket URL (default ws://127.0.0.1:12345).",
        pal,
    );
    ui.horizontal_wrapped(|ui| {
        ui.label("WebSocket URL:");
        ui.add(
            egui::TextEdit::singleline(&mut state.intiface_url_input)
                .hint_text("ws://127.0.0.1:12345")
                .desired_width(290.0),
        );
        if ui.add(primary_button("Save & connect", pal)).clicked() {
            let mut next = state.config.clone();
            next.intiface_url = state.intiface_url_input.trim().to_string();
            state.save_and_apply_config(next, "Saved Intiface Central URL & connecting...");
        }
        if ui.add(ghost_button("Reset default", pal)).clicked() {
            let mut next = state.config.clone();
            next.intiface_url = "ws://127.0.0.1:12345".to_string();
            state.save_and_apply_config(next, "Reset Intiface Central URL to default");
        }
    });
}
