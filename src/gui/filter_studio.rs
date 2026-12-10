use crate::config::{ServerMode, SoundMode};
use crate::filter::FilterMode;
use crate::gui::state::{DesktopAppState, FilePickTarget};
use crate::gui::theme_egui::{
    DesktopPalette, HeaderPass, bill_panel, ghost_button, hairline, human_theme_name,
    human_tier_name, primary_button, recessed_well, secondary_button, segment_button,
    segmented_bar, soft_tag, status_indicator, text_display, text_semibold, tier_color,
    toggle_switch,
};
use crate::theme::THEME_NAMES;
use crate::vibes::VibrationFeel;
use crate::wizard::{WizardDetectionChoice, WizardFilterAction, expand_tilde_path};
use egui::{CornerRadius, RichText, Ui};

fn friendly_detection_copy(choice: WizardDetectionChoice) -> (&'static str, &'static str) {
    match choice {
        WizardDetectionChoice::Audible => (
            "Drop sounds (Recommended)",
            "Plays short gentle chimes when loot drops. Works with every headset, speaker, and Bluetooth audio.",
        ),
        WizardDetectionChoice::Ultrasonic => (
            "Silent high-frequency sounds",
            "Inaudible to human ears. Works best on wired headphones or speakers (Bluetooth headphones may block it).",
        ),
        WizardDetectionChoice::ScreenOnly => (
            "Visual screen colors only (Muted play)",
            "Watches colored loot label borders on screen. Works even if you play with PoE2 audio muted.",
        ),
        WizardDetectionChoice::AudioAndScreen => (
            "Drop sounds + screen colors together",
            "Installs both drop sounds and colored borders for extra backup detection.",
        ),
    }
}

fn friendly_action_label(action: WizardFilterAction) -> &'static str {
    match action {
        WizardFilterAction::StarterFilter => {
            "Create a ready-to-use PathOfButtplug2.filter for me (easiest)"
        }
        WizardFilterAction::PatchExistingFilter => {
            "Add drop sounds to a safe copy of my existing loot filter"
        }
        WizardFilterAction::PatchAndWatermarkFilter => {
            "Keep my custom filter sounds and add silent triggers to a copy"
        }
        WizardFilterAction::SoundsOnly => {
            "Install sound files only (if I configure FilterBlade myself)"
        }
        WizardFilterAction::Skip => "Skip filter files (save app settings only)",
    }
}

fn sync_wizard_dir_from_input(state: &mut DesktopAppState) {
    let trimmed = state.wizard_dir_input.trim();
    if !trimmed.is_empty() {
        let p = expand_tilde_path(trimmed);
        if p != state.wizard_plan.target_filter_dir {
            state.wizard_plan.target_filter_dir = p;
            state.wizard_plan.uses_staging_fallback = false;
            state.wizard_plan.refresh_existing_filters();
        }
    }
}

pub fn render_filter_studio(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Panel 1 (Hero): Guided PoE2 Setup Wizard (Pass-1 Sky Blue header + crossing Overprint plates)
    bill_panel(
        ui,
        pal,
        HeaderPass::Pass1,
        true,
        state,
        |ui, band_fg, state| {
            ui.horizontal(|ui| {
                ui.label(text_display("PATH OF EXILE 2 SETUP", 13.5, band_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            secondary_button("Re-scan PoE2 Folders", pal)
                                .min_size(egui::Vec2::new(0.0, 24.0)),
                        )
                        .clicked()
                    {
                        state.refresh_environment_async();
                    }
                });
            });
        },
        |ui, state| {
            ui.label(
                RichText::new(
                    "Connect Path of Exile 2 in 4 quick steps. We auto-detect your game folder and install drop sounds for you.",
                )
                .size(12.5)
                .color(pal.muted),
            );

            ui.add_space(10.0);

            let steps = [
                "1 How to detect",
                "2 Loot filter",
                "3 Toy & strength",
                "4 Finish",
            ];
            segmented_bar(ui, pal, |ui| {
                for (idx, label) in steps.iter().enumerate() {
                    if ui
                        .add(segment_button(label, state.wizard_step == idx, pal))
                        .clicked()
                    {
                        if state.wizard_step == 1 && idx != 1 {
                            sync_wizard_dir_from_input(state);
                        }
                        state.wizard_step = idx;
                    }
                }
            });

            ui.add_space(12.0);
            hairline(ui, pal);
            ui.add_space(12.0);

            match state.wizard_step {
                0 => render_wizard_step_detection(ui, state, pal),
                1 => render_wizard_step_filter(ui, state, pal),
                2 => render_wizard_step_server(ui, state, pal),
                _ => render_wizard_step_review(ui, state, pal),
            }

            ui.add_space(14.0);
            hairline(ui, pal);
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                if state.wizard_step > 0 && ui.add(secondary_button("Back", pal)).clicked() {
                    if state.wizard_step == 1 {
                        sync_wizard_dir_from_input(state);
                    }
                    state.wizard_step -= 1;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if state.wizard_step < 3 {
                        if ui.add(primary_button("Next step", pal)).clicked() {
                            if state.wizard_step == 1 {
                                sync_wizard_dir_from_input(state);
                            }
                            state.wizard_step += 1;
                        }
                    } else {
                        let lbl = if state.wizard_running {
                            "Installing setup..."
                        } else {
                            "Finish setup & install"
                        };
                        if ui
                            .add_enabled(!state.wizard_running, primary_button(lbl, pal))
                            .clicked()
                        {
                            state.run_wizard_async();
                        }
                    }
                });
            });

            if let Some(ref err) = state.wizard_error {
                ui.add_space(8.0);
                ui.label(RichText::new(format!("Setup error: {err}")).color(pal.err));
            }

            if let Some(ref report) = state.wizard_report {
                ui.add_space(10.0);
                recessed_well(pal).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(text_display("ALL SET!", 13.5, pal.ok));
                        if report.dsp_total_count > 0 {
                            status_indicator(
                                ui,
                                &format!(
                                    "Sounds verified {}/{}",
                                    report.dsp_verified_count, report.dsp_total_count
                                ),
                                if report.dsp_verified_count == report.dsp_total_count {
                                    pal.ok
                                } else {
                                    pal.warn
                                },
                                pal,
                            );
                        }
                    });
                    ui.add_space(4.0);
                    if let Some(ref fpath) = report.filter_written {
                        ui.label(
                            RichText::new(format!("Loot filter saved: {}", fpath.display()))
                                .size(12.5)
                                .color(pal.fg),
                        );
                    }
                    if !report.sounds_written.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Installed {} drop sound file(s).",
                                report.sounds_written.len()
                            ))
                            .size(12.0)
                            .color(pal.fg),
                        );
                    }
                    if !report.watermarked_sounds.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Added silent triggers to {} custom sound(s).",
                                report.watermarked_sounds.len()
                            ))
                            .size(12.0)
                            .color(pal.fg),
                        );
                    }
                    for w in &report.warnings {
                        ui.label(
                            RichText::new(format!("Note: {w}"))
                                .size(12.0)
                                .color(pal.warn),
                        );
                    }
                    if !report.next_steps.is_empty() {
                        ui.add_space(6.0);
                        ui.label(text_semibold(
                            "What to do next in Path of Exile 2",
                            13.0,
                            pal.fg,
                        ));
                        for (i, step) in report.next_steps.iter().enumerate() {
                            ui.label(
                                RichText::new(format!("{}. {step}", i + 1))
                                    .size(12.0)
                                    .color(pal.muted),
                            );
                        }
                    }
                });
            }
        },
    );

    ui.add_space(18.0);

    // Panel 2 (Quiet RuleBarPass2): Advanced Sound & Filter Tools (tucked away neatly!)
    bill_panel(
        ui,
        pal,
        HeaderPass::RuleBarPass2,
        false,
        state,
        |ui, band_fg, _state| {
            ui.label(text_display("ADVANCED FILTER & SOUND TOOLS", 13.0, band_fg));
        },
        |ui, state| {
            ui.label(
                RichText::new(
                    "Optional power tools if you build your own NeverSink/FilterBlade filters or custom audio cues.",
                )
                .size(12.5)
                .color(pal.muted),
            );
            ui.add_space(6.0);

            ui.collapsing("Generate standalone drop sound pack (.wav)", |ui| {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Sound style").size(12.5).color(pal.muted));
                    segmented_bar(ui, pal, |ui| {
                        for mode in [SoundMode::Audible, SoundMode::Ultrasonic, SoundMode::Legacy] {
                            if ui
                                .add(segment_button(
                                    mode.as_str(),
                                    state.sound_pack_mode == mode,
                                    pal,
                                ))
                                .clicked()
                            {
                                state.sound_pack_mode = mode;
                            }
                        }
                    });
                    ui.add_space(10.0);
                    ui.label(RichText::new("Sample rate").size(12.5).color(pal.muted));
                    segmented_bar(ui, pal, |ui| {
                        for rate in [44_100_u32, 48_000, 96_000] {
                            let lbl = format!("{rate} Hz");
                            if ui
                                .add(segment_button(&lbl, state.sound_pack_rate == rate, pal))
                                .clicked()
                            {
                                state.sound_pack_rate = rate;
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                toggle_switch(
                    ui,
                    &mut state.sound_pack_install_poe2,
                    "Install directly into auto-detected PoE2 filter folder",
                    pal,
                );
                ui.add_space(4.0);
                if state.sound_pack_install_poe2 {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Sound subfolder").size(12.5).color(pal.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.sound_pack_subdir)
                                .hint_text("(PoE2 root - FilterBlade default)")
                                .desired_width(240.0),
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Output folder").size(12.5).color(pal.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.sound_pack_dir_input)
                                .desired_width(280.0),
                        );
                        if ui.add(ghost_button("Browse...", pal)).clicked() {
                            state.spawn_file_picker(FilePickTarget::SoundPackOutDir);
                        }
                    });
                }
                ui.add_space(6.0);
                let lbl = if state.sound_pack_busy {
                    "Generating..."
                } else {
                    "Generate WAV pack"
                };
                if ui
                    .add_enabled(!state.sound_pack_busy, secondary_button(lbl, pal))
                    .clicked()
                {
                    state.generate_sound_pack_async();
                }
            });

            ui.add_space(6.0);
            hairline(ui, pal);
            ui.add_space(6.0);

            ui.collapsing("Clone & patch any .filter file (NeverSink / FilterBlade)", |ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Makes a copy of your PoE2 .filter without modifying the original and adds drop sound cues.",
                    )
                    .size(12.0)
                    .color(pal.muted),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Source .filter:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.filter_patch_input)
                            .hint_text("Pick e.g. NeverSink_SemiStrict.filter")
                            .desired_width(280.0),
                    );
                    if ui.add(ghost_button("Browse...", pal)).clicked() {
                        state.spawn_file_picker(FilePickTarget::FilterPatchInput);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Output .filter:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.filter_patch_output)
                            .hint_text("(auto: <name>_PathOfButtplug2.filter)")
                            .desired_width(280.0),
                    );
                    if ui.add(ghost_button("Save as...", pal)).clicked() {
                        state.spawn_file_picker(FilePickTarget::FilterPatchOutput);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Sound subfolder:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.filter_patch_subdir)
                            .hint_text("(PoE2 root - FilterBlade default)")
                            .desired_width(210.0),
                    );
                    toggle_switch(
                        ui,
                        &mut state.filter_patch_watermark,
                        "Add silent ultrasonic triggers to referenced custom sounds",
                        pal,
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let patch_lbl = if state.filter_patch_busy {
                        "Patching..."
                    } else {
                        "Clone & patch filter"
                    };
                    if ui
                        .add_enabled(!state.filter_patch_busy, secondary_button(patch_lbl, pal))
                        .clicked()
                    {
                        state.run_filter_patch_async();
                    }
                    if ui
                        .add_enabled(
                            !state.filter_patch_busy,
                            ghost_button("Install starter audio filter", pal),
                        )
                        .clicked()
                    {
                        state.install_starter_filter_async(FilterMode::Audio);
                    }
                    if ui
                        .add_enabled(
                            !state.filter_patch_busy,
                            ghost_button("Install audio + screen filter", pal),
                        )
                        .clicked()
                    {
                        state.install_starter_filter_async(FilterMode::Both);
                    }
                });
                if let Some(ref res) = state.filter_patch_result {
                    let col = if res.starts_with("Error:") {
                        pal.err
                    } else {
                        pal.ok
                    };
                    ui.label(RichText::new(res).size(12.0).color(col));
                }
            });

            ui.add_space(6.0);
            hairline(ui, pal);
            ui.add_space(6.0);

            ui.collapsing(
                "Add a silent trigger to my own sound file (WAV / MP3 / OGG)",
                |ui| {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Source audio:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.embed_input_path)
                                .hint_text("Pick e.g. DivineOrb.mp3 or CustomSound.wav")
                                .desired_width(280.0),
                        );
                        if ui.add(ghost_button("Browse...", pal)).clicked() {
                            state.spawn_file_picker(FilePickTarget::EmbedInputAudio);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Output WAV:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.embed_output_path)
                                .desired_width(280.0),
                        );
                        if ui.add(ghost_button("Save as...", pal)).clicked() {
                            state.spawn_file_picker(FilePickTarget::EmbedOutputWav);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Tier:");
                        egui::ComboBox::from_id_salt("embed_tier_combo")
                            .selected_text(human_tier_name(&state.embed_tier))
                            .show_ui(ui, |ui| {
                                for t in ["trash", "normal", "magic", "rare", "unique", "jackpot"] {
                                    ui.selectable_value(
                                        &mut state.embed_tier,
                                        t.to_string(),
                                        human_tier_name(t),
                                    );
                                }
                            });
                        ui.label("Band:");
                        segmented_bar(ui, pal, |ui| {
                            if ui
                                .add(segment_button(
                                    "ultrasonic",
                                    state.embed_mode == SoundMode::Ultrasonic,
                                    pal,
                                ))
                                .clicked()
                            {
                                state.embed_mode = SoundMode::Ultrasonic;
                            }
                            if ui
                                .add(segment_button(
                                    "audible",
                                    state.embed_mode == SoundMode::Audible,
                                    pal,
                                ))
                                .clicked()
                            {
                                state.embed_mode = SoundMode::Audible;
                            }
                        });
                        ui.label("Strength:");
                        ui.add(egui::Slider::new(&mut state.embed_amplitude, 0.05..=0.60));
                    });
                    ui.add_space(6.0);
                    let lbl = if state.embed_busy {
                        "Embedding..."
                    } else {
                        "Embed watermark into WAV"
                    };
                    if ui
                        .add_enabled(!state.embed_busy, secondary_button(lbl, pal))
                        .clicked()
                    {
                        state.run_watermark_async();
                    }
                },
            );

            ui.add_space(6.0);
            hairline(ui, pal);
            ui.add_space(6.0);

            ui.collapsing("Test a drop sound file offline", |ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Check whether any WAV, MP3, or OGG loot sound triggers cleanly before playing.",
                    )
                    .size(12.0)
                    .color(pal.muted),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Audio file:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.test_audio_path)
                            .hint_text("Choose a WAV, MP3, or OGG file...")
                            .desired_width(300.0),
                    );
                    if ui.add(ghost_button("Browse...", pal)).clicked() {
                        state.spawn_file_picker(FilePickTarget::TestAudioFile);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Simulated combat noise:");
                    ui.add(egui::Slider::new(&mut state.test_audio_noise, 0.0..=0.50));
                    let lbl = if state.test_audio_busy {
                        "Testing..."
                    } else {
                        "Run test"
                    };
                    if ui
                        .add_enabled(!state.test_audio_busy, secondary_button(lbl, pal))
                        .clicked()
                    {
                        state.run_audio_test_async();
                    }
                });

                if let Some(ref err) = state.test_audio_error {
                    ui.label(RichText::new(err).color(pal.err));
                }
                if let Some(ref rep) = state.test_audio_report {
                    ui.add_space(6.0);
                    recessed_well(pal).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new(format!(
                                "{}  {} Hz  {} ms  noise {:.2}  bands: {}",
                                rep.file.display(),
                                rep.sample_rate,
                                rep.duration_ms,
                                rep.noise_amplitude,
                                rep.active_bands.join(", "),
                            ))
                            .monospace()
                            .size(11.5)
                            .color(pal.muted),
                        );
                        if rep.matches.is_empty() {
                            ui.label(text_semibold(
                                "No drop triggers found in this file.",
                                12.5,
                                pal.warn,
                            ));
                        } else {
                            for m in &rep.matches {
                                ui.horizontal(|ui| {
                                    soft_tag(
                                        ui,
                                        &human_tier_name(&m.tier),
                                        tier_color(&m.tier, pal),
                                        pal,
                                    );
                                    ui.label(format!(
                                        "{} ({}, {:.1}x signal at {} ms)",
                                        m.label,
                                        m.band.as_str(),
                                        m.avg_snr,
                                        m.timestamp_ms
                                    ));
                                });
                            }
                        }
                    });
                }
            });
        },
    );
}

fn render_wizard_step_detection(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.label(text_semibold(
        "How should the app know when loot drops?",
        14.0,
        pal.fg,
    ));
    ui.add_space(8.0);
    for (idx, &choice) in WizardDetectionChoice::ALL.iter().enumerate() {
        if idx > 0 {
            hairline(ui, pal);
        }
        let selected = state.wizard_plan.detection == choice;
        let fill = if selected {
            pal.surface_raised
        } else {
            egui::Color32::TRANSPARENT
        };
        let (title, desc) = friendly_detection_copy(choice);
        let mut picked = false;
        let card_resp = egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if ui
                    .radio(selected, text_semibold(title, 13.5, pal.fg))
                    .clicked()
                {
                    picked = true;
                }
                if ui
                    .add(
                        egui::Label::new(RichText::new(desc).size(12.0).color(pal.muted))
                            .sense(egui::Sense::click()),
                    )
                    .clicked()
                {
                    picked = true;
                }
            })
            .response;
        let row_click = ui.interact(
            card_resp.rect,
            ui.scope_id().with(("wiz_detect_choice", idx)),
            egui::Sense::click(),
        );
        if picked || row_click.clicked() {
            state.wizard_plan.detection = choice;
            state.wizard_plan.ensure_valid_filter_action();
        }
    }

    ui.add_space(10.0);
    toggle_switch(
        ui,
        &mut state.wizard_plan.log_watcher_enabled,
        "Also vibrate when my character dies or levels up",
        pal,
    );
}

fn render_wizard_step_filter(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.horizontal_wrapped(|ui| {
        ui.label(text_semibold("Path of Exile 2 folder", 13.0, pal.fg));
        if !state.wizard_plan.uses_staging_fallback {
            status_indicator(ui, "Found automatically", pal.ok, pal);
        }
        if ui
            .add(egui::TextEdit::singleline(&mut state.wizard_dir_input).desired_width(330.0))
            .lost_focus()
        {
            sync_wizard_dir_from_input(state);
        }
        if ui.add(ghost_button("Browse...", pal)).clicked() {
            state.spawn_file_picker(FilePickTarget::WizardFilterDir);
        }
    });

    if state.wizard_plan.uses_staging_fallback {
        ui.label(
            RichText::new(
                "Could not find your PoE2 folder automatically. Click Browse... and pick Documents/My Games/Path of Exile 2 (or keep the default folder).",
            )
            .size(12.0)
            .color(pal.warn),
        );
    }

    ui.add_space(10.0);
    ui.label(text_semibold("What should we install?", 13.0, pal.fg));
    ui.add_space(4.0);
    let valid_actions = WizardFilterAction::available_for(
        state.wizard_plan.detection,
        !state.wizard_plan.existing_filters.is_empty(),
    );
    for action in valid_actions {
        if ui
            .radio(
                state.wizard_plan.filter_action == action,
                friendly_action_label(action),
            )
            .clicked()
        {
            state.wizard_plan.filter_action = action;
        }
    }

    if matches!(
        state.wizard_plan.filter_action,
        WizardFilterAction::PatchExistingFilter | WizardFilterAction::PatchAndWatermarkFilter
    ) && !state.wizard_plan.existing_filters.is_empty()
    {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Pick your existing loot filter (we make a safe copy):");
            let cur_name = state
                .wizard_plan
                .selected_existing_filter()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "(none)".into());
            egui::ComboBox::from_id_salt("wizard_existing_filter")
                .selected_text(cur_name)
                .show_ui(ui, |ui| {
                    for (idx, fpath) in state.wizard_plan.existing_filters.iter().enumerate() {
                        let fname = fpath
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| fpath.display().to_string());
                        ui.selectable_value(&mut state.wizard_plan.existing_filter_idx, idx, fname);
                    }
                });
        });
    }

    ui.add_space(10.0);
    ui.collapsing("FilterBlade tips & extra filter options", |ui| {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Sound subfolder").size(12.5).color(pal.muted));
            ui.add(
                egui::TextEdit::singleline(&mut state.wizard_plan.sound_subdir)
                    .hint_text("(PoE2 root - FilterBlade default)")
                    .desired_width(220.0),
            );
            ui.add_space(10.0);
            toggle_switch(
                ui,
                &mut state.wizard_plan.verify_sounds_dsp,
                "Self-test generated sounds after install",
                pal,
            );
        });
        ui.add_space(6.0);
        recessed_well(pal).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(text_semibold("Using FilterBlade?", 12.5, pal.fg));
            ui.label(
                RichText::new(
                    "Sound files install straight into Documents/My Games/Path of Exile 2/. On FilterBlade, turn on Custom Sounds and assign 1trash.wav, 2currency.wav, 3magic.wav, 4maps.wav, 5uniques.wav, and 6jackpot.wav.",
                )
                .size(11.5)
                .color(pal.muted),
            );
        });
    });
}

fn render_wizard_step_server(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.label(text_semibold(
        "How will you connect your toy?",
        13.5,
        pal.fg,
    ));
    ui.add_space(4.0);
    segmented_bar(ui, pal, |ui| {
        if ui
            .add(segment_button(
                "Direct Bluetooth (Recommended)",
                state.wizard_plan.server_mode == ServerMode::Embedded,
                pal,
            ))
            .clicked()
        {
            state.wizard_plan.server_mode = ServerMode::Embedded;
        }
        if ui
            .add(segment_button(
                "Intiface Central",
                state.wizard_plan.server_mode == ServerMode::External,
                pal,
            ))
            .clicked()
        {
            state.wizard_plan.server_mode = ServerMode::External;
        }
    });
    if state.wizard_plan.server_mode == ServerMode::External {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Intiface address:");
            ui.add(
                egui::TextEdit::singleline(&mut state.wizard_plan.intiface_url)
                    .desired_width(250.0),
            );
        });
    }

    ui.add_space(12.0);
    ui.label(text_semibold(
        "How strong should vibrations feel?",
        13.5,
        pal.fg,
    ));
    ui.add_space(4.0);
    segmented_bar(ui, pal, |ui| {
        for feel in [
            VibrationFeel::Gentle,
            VibrationFeel::Balanced,
            VibrationFeel::Intense,
        ] {
            if ui
                .add(segment_button(
                    feel.label(),
                    state.wizard_plan.feel == feel,
                    pal,
                ))
                .on_hover_text(feel.summary())
                .clicked()
            {
                state.wizard_plan.feel = feel;
                let mut tmp = crate::config::SafetyConfig::default();
                feel.apply(&mut tmp);
                state.wizard_plan.max_intensity = tmp.max_intensity;
                state.wizard_plan.intensity_scale = tmp.intensity_scale;
            }
        }
    });
    ui.label(
        RichText::new(state.wizard_plan.feel.summary())
            .size(12.0)
            .color(pal.muted),
    );

    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(text_semibold("App look", 13.5, pal.fg));
        egui::ComboBox::from_id_salt("wizard_theme")
            .selected_text(human_theme_name(&state.wizard_plan.theme))
            .show_ui(ui, |ui| {
                for &t in THEME_NAMES {
                    ui.selectable_value(
                        &mut state.wizard_plan.theme,
                        t.to_string(),
                        human_theme_name(t),
                    );
                }
            });
        ui.label(
            RichText::new("You can change colors anytime in Settings.")
                .size(12.0)
                .color(pal.muted),
        );
    });
}

fn render_wizard_step_review(ui: &mut Ui, state: &DesktopAppState, pal: &DesktopPalette) {
    ui.label(text_semibold("Ready to apply your setup", 14.5, pal.fg));
    ui.add_space(8.0);
    let mut rows: Vec<(&str, String)> = vec![
        (
            "Loot detection",
            friendly_detection_copy(state.wizard_plan.detection)
                .0
                .to_string(),
        ),
        (
            "PoE2 folder",
            state.wizard_plan.target_filter_dir.display().to_string(),
        ),
        (
            "Loot filter",
            friendly_action_label(state.wizard_plan.filter_action).to_string(),
        ),
    ];
    if let Some(f) = state.wizard_plan.selected_existing_filter()
        && matches!(
            state.wizard_plan.filter_action,
            WizardFilterAction::PatchExistingFilter | WizardFilterAction::PatchAndWatermarkFilter
        )
    {
        rows.push(("Source filter", f.display().to_string()));
    }
    rows.push((
        "Toy connection",
        match state.wizard_plan.server_mode {
            ServerMode::Embedded => "Direct Bluetooth (built-in)".to_string(),
            ServerMode::External => "Intiface Central".to_string(),
        },
    ));
    rows.push((
        "Strength",
        format!(
            "{} (max {}%)",
            state.wizard_plan.feel.label(),
            (state.wizard_plan.max_intensity * 100.0).round() as u32,
        ),
    ));
    rows.push((
        "Character events",
        if state.wizard_plan.log_watcher_enabled {
            "On (death & level up)".to_string()
        } else {
            "Off".to_string()
        },
    ));

    for (idx, (k, v)) in rows.iter().enumerate() {
        if idx > 0 {
            hairline(ui, pal);
        }
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.add_sized(
                [130.0, 18.0],
                egui::Label::new(RichText::new(*k).size(12.5).color(pal.muted)),
            );
            ui.label(RichText::new(v).size(13.0).color(pal.fg));
        });
        ui.add_space(5.0);
    }
}
