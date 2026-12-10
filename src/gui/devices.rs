use crate::config::ServerMode;
use crate::gui::state::{DesktopAppState, FilePickTarget, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, card_frame, pill_badge, section_heading, subcard_frame,
};
use crate::wizard::expand_tilde_path;
use egui::{CornerRadius, RichText, Stroke, Ui, Vec2};

pub fn render_devices(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Section 1: Server Mode Selector
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Haptic Server Mode",
            "Choose whether Path of Buttplug 2 talks directly to your toy (Built-in Server) or connects to Intiface Central.",
            pal,
        );

        let avail = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        if avail >= 600.0 {
            let half = ((avail - gap) / 2.0).max(220.0);
            ui.horizontal_top(|ui| {
                server_mode_card(
                    ui,
                    half,
                    ServerMode::Embedded,
                    "Built-in Buttplug v4 Server",
                    "Recommended for beginners. Direct Bluetooth LE, WiFi/DIY WebSocket toys, and built-in Simulated Toy — no Intiface Central needed!",
                    state,
                    pal,
                );
                server_mode_card(
                    ui,
                    half,
                    ServerMode::External,
                    "External Intiface Central",
                    "Connect to an external Intiface Central WebSocket server (default ws://127.0.0.1:12345). Great if you share toys across multiple apps.",
                    state,
                    pal,
                );
            });
        } else {
            server_mode_card(
                ui,
                avail,
                ServerMode::Embedded,
                "Built-in Buttplug v4 Server",
                "Recommended for beginners. Direct Bluetooth LE, WiFi/DIY WebSocket toys, and built-in Simulated Toy — no Intiface Central needed!",
                state,
                pal,
            );
            ui.add_space(8.0);
            server_mode_card(
                ui,
                avail,
                ServerMode::External,
                "External Intiface Central",
                "Connect to an external Intiface Central WebSocket server (default ws://127.0.0.1:12345). Great if you share toys across multiple apps.",
                state,
                pal,
            );
        }
    });

    ui.add_space(12.0);

    // Section 2: Active Mode Configuration
    match state.config.server_mode {
        ServerMode::Embedded => render_embedded_config(ui, state, pal),
        ServerMode::External => render_external_config(ui, state, pal),
    }

    ui.add_space(12.0);

    // Section 3: Device Scanner & Discovered Toys
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Discovered Haptic Devices").size(16.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if state.bridge_status.scanning {
                    pill_badge(ui, "SCANNING…", pal.accent, pal.dark);
                } else if state.bridge_status.connected {
                    pill_badge(ui, "SERVER READY", pal.ok, pal.dark);
                } else {
                    pill_badge(ui, "DISCONNECTED", pal.err, pal.dark);
                }
            });
        });
        ui.label(
            RichText::new(if state.config.server_mode == ServerMode::Embedded {
                "Turn your toy ON so its LED blinks (do NOT pair it in OS Bluetooth settings), then click Start Scan."
            } else {
                "Make sure Intiface Central is running and scanning, or click Start Scan below."
            })
            .size(12.5)
            .color(pal.muted),
        );

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let scan_btn = egui::Button::new(
                RichText::new(if state.bridge_status.scanning {
                    "Stop Scanning"
                } else {
                    "Start Scanning for Toys"
                })
                .strong()
                .color(if state.bridge_status.scanning {
                    pal.fg
                } else {
                    pal.accent_fg
                }),
            )
            .fill(if state.bridge_status.scanning {
                pal.card_elevated
            } else {
                pal.accent
            });
            if ui.add(scan_btn).clicked() {
                state.toggle_scan_async();
            }
            if ui.button("Connect / Restart Server").clicked() {
                state.connect_bridge_async();
            }
            if ui.button("Disconnect").clicked() {
                state.disconnect_bridge_async();
            }
            if ui.button("Send Gentle Test Pulse").clicked() {
                state.send_test_pulse_async();
            }
        });

        if let Some(ref err) = state.bridge_status.last_error {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("Last server error: {err}")).color(pal.err));
        }

        ui.add_space(10.0);

        // Preferred device status & quick clear
        ui.horizontal_wrapped(|ui| {
            let pref = state
                .config
                .device_name
                .as_deref()
                .unwrap_or("Auto (first available device)");
            ui.label(RichText::new("Preferred Device:").strong());
            ui.label(RichText::new(pref).color(pal.accent));
            if state.config.device_name.is_some() && ui.button("Clear (Auto-pick)").clicked() {
                let mut next = state.config.clone();
                next.device_name = None;
                state.save_and_apply_config(next, "Cleared preferred device (auto-pick enabled)");
            }
        });

        ui.add_space(8.0);

        let devices = state.bridge_status.device_details.clone();
        if devices.is_empty() {
            subcard_frame(pal).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("No toys detected yet.")
                        .strong()
                        .color(pal.fg),
                );
                ui.label(
                    RichText::new(
                        "Tip: Want to test PoE2 loot vibrations right now without hardware? Enable 'Built-in Simulated Toy' above under Built-in Server Transports!",
                    )
                    .size(12.0)
                    .color(pal.muted),
                );
            });
        } else {
            for dev in devices {
                let effective = dev.effective_name().to_string();
                let outputs = if dev.outputs.is_empty() {
                    "unknown outputs".to_string()
                } else {
                    dev.outputs.join(", ")
                };
                subcard_frame(pal).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&effective).size(14.5).strong());
                                if dev.selected {
                                    pill_badge(ui, "ACTIVE", pal.ok, pal.dark);
                                }
                            });
                            ui.label(
                                RichText::new(format!(
                                    "Index #{} · Outputs: {outputs}",
                                    dev.index
                                ))
                                .size(12.0)
                                .color(pal.muted),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Test Pulse").clicked() {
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
                            if !dev.selected && ui.button("Select & Save").clicked() {
                                let mut next = state.config.clone();
                                next.device_name = Some(effective.clone());
                                state.save_and_apply_config(
                                    next,
                                    &format!("Paired & saved '{effective}'!"),
                                );
                            }
                        });
                    });
                });
                ui.add_space(6.0);
            }
        }

        ui.add_space(6.0);
        ui.collapsing("Advanced: Manual Preferred Device Name Filter", |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.manual_device_input)
                        .hint_text("Substring or exact name, e.g. Lovense Lush")
                        .desired_width(280.0),
                );
                if ui.button("Save Filter").clicked() {
                    let mut next = state.config.clone();
                    let trimmed = state.manual_device_input.trim();
                    next.device_name = (!trimmed.is_empty()).then(|| trimmed.to_string());
                    state.save_and_apply_config(next, "Saved preferred device filter");
                }
            });
        });
    });
}

fn server_mode_card(
    ui: &mut Ui,
    width: f32,
    mode: ServerMode,
    title: &str,
    desc: &str,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
) {
    let selected = state.config.server_mode == mode;
    let fill = if selected {
        pal.accent
            .gamma_multiply(if pal.dark { 0.18 } else { 0.12 })
    } else {
        pal.card_elevated
    };
    let border = if selected {
        Stroke::new(1.5, pal.accent)
    } else {
        Stroke::new(1.0, pal.border)
    };

    ui.allocate_ui_with_layout(
        Vec2::new(width, 0.0),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            egui::Frame::new()
                .fill(fill)
                .stroke(border)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(width - 26.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).size(14.5).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if selected {
                                pill_badge(ui, "SELECTED", pal.accent, pal.dark);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new(desc).size(12.0).color(pal.muted));
                    ui.add_space(8.0);
                    if !selected
                        && ui
                            .button(format!("Switch to {}", mode.short_label()))
                            .clicked()
                    {
                        let mut next = state.config.clone();
                        next.server_mode = mode;
                        if mode == ServerMode::Embedded && !next.embedded.has_any_transport() {
                            next.embedded.bluetooth_le = true;
                        }
                        state.save_and_apply_config(next, &format!("Switched to {}", mode.label()));
                    }
                });
        },
    );
}

fn render_embedded_config(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Built-in Buttplug Server Transports",
            "Configure how the built-in server discovers toys. At least one transport must be enabled.",
            pal,
        );

        // Bluetooth readiness banner
        subcard_frame(pal).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Bluetooth LE Adapter Check:").strong());
                if state.bt_probing {
                    pill_badge(ui, "CHECKING…", pal.accent, pal.dark);
                } else if let Some(ref bt) = state.bt_probe {
                    if bt.available {
                        pill_badge(ui, "READY", pal.ok, pal.dark);
                    } else {
                        pill_badge(ui, "UNAVAILABLE", pal.warn, pal.dark);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Re-check Bluetooth").clicked() {
                        state.probe_bluetooth_async();
                    }
                });
            });
            if let Some(ref bt) = state.bt_probe {
                ui.label(RichText::new(&bt.note).size(12.0).color(pal.muted));
                for adapter in &bt.adapters {
                    ui.label(RichText::new(format!("• {adapter}")).size(11.5).color(pal.fg));
                }
            }
        });

        ui.add_space(8.0);

        let mut ble = state.config.embedded.bluetooth_le;
        if ui
            .checkbox(
                &mut ble,
                "Bluetooth LE (Lovense, We-Vibe, Magic Motion, Kiiroo, Svakom, etc.)",
            )
            .changed()
        {
            let mut next = state.config.clone();
            next.embedded.bluetooth_le = ble;
            state.save_and_apply_config(next, "Updated Bluetooth LE transport");
        }

        let mut ws_dev = state.config.embedded.websocket_devices;
        if ui
            .checkbox(
                &mut ws_dev,
                "WebSocket Device Server (WiFi / ESP32 / DIY / TCode / OSR toys)",
            )
            .changed()
        {
            let mut next = state.config.clone();
            next.embedded.websocket_devices = ws_dev;
            state.save_and_apply_config(next, "Updated WebSocket Device Server");
        }

        if state.config.embedded.websocket_devices {
            ui.indent("ws_dev_opts", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("WebSocket Device Port:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.ws_port_input).desired_width(80.0),
                    );
                    if ui.button("Apply Port").clicked() {
                        match state.ws_port_input.trim().parse::<u16>() {
                            Ok(port) if port > 0 => {
                                let mut next = state.config.clone();
                                next.embedded.device_websocket_port = port;
                                state.save_and_apply_config(
                                    next,
                                    &format!("WebSocket device port set to {port}"),
                                );
                            }
                            _ => state.push_toast(
                                ToastKind::Error,
                                "Port must be between 1 and 65535.",
                            ),
                        }
                    }
                    let mut listen_all = state.config.embedded.websocket_listen_all;
                    if ui
                        .checkbox(&mut listen_all, "Listen on LAN (0.0.0.0 instead of 127.0.0.1)")
                        .changed()
                    {
                        let mut next = state.config.clone();
                        next.embedded.websocket_listen_all = listen_all;
                        state.save_and_apply_config(next, "Updated WebSocket bind interface");
                    }
                });
            });
        }

        let mut sim = state.config.embedded.simulated_device;
        if ui
            .checkbox(
                &mut sim,
                "Built-in Simulated Vibrator (great for testing PoE2 drops without physical hardware)",
            )
            .changed()
        {
            let mut next = state.config.clone();
            next.embedded.simulated_device = sim;
            state.save_and_apply_config(next, "Updated simulated device setting");
        }

        ui.add_space(6.0);
        ui.collapsing("Advanced: Custom Buttplug v5 Device Config JSON Overrides", |ui| {
            ui.label(
                RichText::new(
                    "Leave blank to use the built-in official Buttplug device database compiled into the app.",
                )
                .size(12.0)
                .color(pal.muted),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label("Base Device Config:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.base_dev_cfg_input)
                        .desired_width(280.0),
                );
                if ui.button("Browse…").clicked() {
                    state.spawn_file_picker(FilePickTarget::EmbeddedBaseDeviceConfig);
                }
                if ui.button("Apply").clicked() {
                    let mut next = state.config.clone();
                    let raw = state.base_dev_cfg_input.trim();
                    next.embedded.device_config_path =
                        (!raw.is_empty()).then(|| expand_tilde_path(raw));
                    state.save_and_apply_config(next, "Updated custom base device config");
                }
                if state.config.embedded.device_config_path.is_some() && ui.button("Clear").clicked()
                {
                    let mut next = state.config.clone();
                    next.embedded.device_config_path = None;
                    state.save_and_apply_config(next, "Reverted to built-in device database");
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.label("User Device Config:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.user_dev_cfg_input)
                        .desired_width(280.0),
                );
                if ui.button("Browse…").clicked() {
                    state.spawn_file_picker(FilePickTarget::EmbeddedUserDeviceConfig);
                }
                if ui.button("Apply").clicked() {
                    let mut next = state.config.clone();
                    let raw = state.user_dev_cfg_input.trim();
                    next.embedded.user_device_config_path =
                        (!raw.is_empty()).then(|| expand_tilde_path(raw));
                    state.save_and_apply_config(next, "Updated custom user device config");
                }
                if state.config.embedded.user_device_config_path.is_some()
                    && ui.button("Clear").clicked()
                {
                    let mut next = state.config.clone();
                    next.embedded.user_device_config_path = None;
                    state.save_and_apply_config(next, "Cleared user device config");
                }
            });
        });
    });
}

fn render_external_config(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "External Intiface Central Connection",
            "Start Intiface Central, start its Engine, and enter its WebSocket URL below (default ws://127.0.0.1:12345).",
            pal,
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("WebSocket URL:");
            ui.add(
                egui::TextEdit::singleline(&mut state.intiface_url_input)
                    .hint_text("ws://127.0.0.1:12345")
                    .desired_width(290.0),
            );
            if ui.button("Save & Connect").clicked() {
                let mut next = state.config.clone();
                next.intiface_url = state.intiface_url_input.trim().to_string();
                state.save_and_apply_config(next, "Saved Intiface Central URL & connecting…");
            }
            if ui.button("Reset Default").clicked() {
                let mut next = state.config.clone();
                next.intiface_url = "ws://127.0.0.1:12345".to_string();
                state.save_and_apply_config(next, "Reset Intiface Central URL to default");
            }
        });
    });
}
