use crate::config::{ServerMode, SoundMode};
use crate::filter::FilterMode;
use crate::gui::state::{DesktopAppState, FilePickTarget};
use crate::gui::theme_egui::{
    DesktopPalette, ghost_button, hairline, human_tier_name, panel_frame, primary_button,
    recessed_well, secondary_button, section_heading, segment_button, segmented_bar, soft_tag,
    status_indicator, text_semibold, tier_color, toggle_switch,
};
use crate::theme::THEME_NAMES;
use crate::vibes::VibrationFeel;
use crate::wizard::{WizardDetectionChoice, WizardFilterAction, expand_tilde_path};
use egui::{CornerRadius, RichText, Ui};

pub fn render_filter_studio(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Panel 1: Guided Setup Wizard
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(text_semibold(
                "Guided Path of Exile 2 setup",
                16.5,
                pal.fg,
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(ghost_button("Re-scan PoE2 Folders", pal)).clicked() {
                    state.refresh_environment_async();
                }
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Auto-detects your PoE2 folder and NeverSink/FilterBlade filters, installs lossless WAV cues, and self-tests detection.",
            )
            .size(12.5)
            .color(pal.muted),
        );

        ui.add_space(12.0);

        // Clean numbered stepper inside a recessed segmented bar
        let steps = [
            "1 Detection",
            "2 Filter & cues",
            "3 Server & feel",
            "4 Review",
        ];
        segmented_bar(ui, pal, |ui| {
            for (idx, label) in steps.iter().enumerate() {
                if ui
                    .add(segment_button(label, state.wizard_step == idx, pal))
                    .clicked()
                {
                    state.wizard_step = idx;
                }
            }
        });

        ui.add_space(14.0);
        hairline(ui, pal);
        ui.add_space(14.0);

        match state.wizard_step {
            0 => render_wizard_step_detection(ui, state, pal),
            1 => render_wizard_step_filter(ui, state, pal),
            2 => render_wizard_step_server(ui, state, pal),
            _ => render_wizard_step_review(ui, state, pal),
        }

        ui.add_space(16.0);
        hairline(ui, pal);
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            if state.wizard_step > 0 && ui.add(ghost_button("Back", pal)).clicked() {
                state.wizard_step -= 1;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if state.wizard_step < 3 {
                    if ui.add(primary_button("Next step", pal)).clicked() {
                        state.wizard_step += 1;
                    }
                } else {
                    let lbl = if state.wizard_running {
                        "Running setup..."
                    } else {
                        "Apply setup & install filter"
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
            ui.label(RichText::new(format!("Wizard error: {err}")).color(pal.err));
        }

        if let Some(ref report) = state.wizard_report {
            ui.add_space(12.0);
            recessed_well(pal).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(text_semibold("Setup complete", 14.5, pal.ok));
                    if report.dsp_total_count > 0 {
                        status_indicator(
                            ui,
                            &format!(
                                "DSP verified {}/{}",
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
                ui.label(
                    RichText::new(format!(
                        "Config saved: {}",
                        report.config_saved_path.display()
                    ))
                    .monospace()
                    .size(11.5)
                    .color(pal.muted),
                );
                if let Some(ref fpath) = report.filter_written {
                    ui.label(
                        RichText::new(format!(
                            "Filter written: {} ({} blocks patched)",
                            fpath.display(),
                            report.patched_blocks
                        ))
                        .size(12.5)
                        .color(pal.fg),
                    );
                }
                if !report.sounds_written.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "Generated {} WAV sound file(s)",
                            report.sounds_written.len()
                        ))
                        .size(12.0)
                        .color(pal.fg),
                    );
                }
                if !report.watermarked_sounds.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "Watermarked {} custom filter sound(s)",
                            report.watermarked_sounds.len()
                        ))
                        .size(12.0)
                        .color(pal.fg),
                    );
                }
                for w in &report.warnings {
                    ui.label(RichText::new(format!("Warning: {w}")).size(12.0).color(pal.warn));
                }
                if !report.next_steps.is_empty() {
                    ui.add_space(6.0);
                    ui.label(text_semibold("Next steps", 13.0, pal.fg));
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
    });

    ui.add_space(16.0);

    // Panel 2: Standalone Filter, Sound Pack & Offline DSP Tools (progressive disclosure!)
    panel_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Sound & filter utilities",
            "Generate standalone WAV packs, clone and patch FilterBlade filters, embed ultrasonic watermarks, or test audio offline.",
            pal,
        );

        ui.collapsing("Generate standalone WAV cue pack", |ui| {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Cue mode").size(12.5).color(pal.muted));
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
            ui.label(
                RichText::new(
                    "FilterBlade: WAV cues (1trash.wav, 2currency.wav, 3magic.wav, 4maps.wav, 5uniques.wav, 6jackpot.wav) install directly in the PoE2 root filter folder. In FilterBlade, enable Custom Sounds (Overview/Style -> Custom Sounds, or Customize -> Sound -> Custom per tier) and assign those filenames.",
                )
                .size(11.5)
                .color(pal.muted),
            );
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

        ui.add_space(8.0);
        hairline(ui, pal);
        ui.add_space(8.0);

        ui.collapsing("Clone & patch any .filter file (NeverSink / FilterBlade)", |ui| {
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Clones your PoE2 .filter without modifying the original and injects CustomAlertSound cues. To watermark your own FilterBlade drop sounds, enable Custom Sounds in FilterBlade before downloading your .filter.",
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
                    "Ultrasonic-watermark referenced custom sounds",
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
                        ghost_button("Install audio + screen RGB filter", pal),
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

        ui.add_space(8.0);
        hairline(ui, pal);
        ui.add_space(8.0);

        ui.collapsing("Embed ultrasonic watermark into any audio file (WAV / MP3 / OGG)", |ui| {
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
                    egui::TextEdit::singleline(&mut state.embed_output_path).desired_width(280.0),
                );
                if ui.add(ghost_button("Save as...", pal)).clicked() {
                    state.spawn_file_picker(FilePickTarget::EmbedOutputWav);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Tier:");
                egui::ComboBox::from_id_salt("embed_tier_combo")
                    .selected_text(&state.embed_tier)
                    .show_ui(ui, |ui| {
                        for t in ["trash", "normal", "magic", "rare", "unique", "jackpot"] {
                            ui.selectable_value(&mut state.embed_tier, t.to_string(), t);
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
        });

        ui.add_space(8.0);
        hairline(ui, pal);
        ui.add_space(8.0);

        ui.collapsing("Offline audio DSP tester", |ui| {
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Verify any WAV, MP3, or OGG loot sound through the live detector before entering a map, including simulated combat noise.",
                )
                .size(12.0)
                .color(pal.muted),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("Audio file:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.test_audio_path)
                        .hint_text("Choose a generated or watermarked WAV/MP3/OGG...")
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
                    "Run DSP test"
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
                            rep.active_bands.join(", ")
                        ))
                        .monospace()
                        .size(11.5)
                        .color(pal.muted),
                    );
                    if rep.matches.is_empty() {
                        ui.label(text_semibold("No loot cues detected in this file.", 12.5, pal.warn));
                    } else {
                        for m in &rep.matches {
                            ui.horizontal(|ui| {
                                soft_tag(ui, &human_tier_name(&m.tier), tier_color(&m.tier, pal), pal);
                                ui.label(format!(
                                    "{}  {}  SNR {:.1}x at {} ms",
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
    });
}

fn render_wizard_step_detection(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.label(text_semibold(
        "How should Path of Buttplug 2 detect your drops?",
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
        egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if ui
                    .radio(selected, text_semibold(choice.label(), 13.5, pal.fg))
                    .clicked()
                {
                    state.wizard_plan.detection = choice;
                    state.wizard_plan.ensure_valid_filter_action();
                }
                ui.label(
                    RichText::new(choice.description())
                        .size(12.0)
                        .color(pal.muted),
                );
            });
    }

    ui.add_space(10.0);
    toggle_switch(
        ui,
        &mut state.wizard_plan.log_watcher_enabled,
        "Also watch PoE2 Client.txt for character death and level up haptics (passive log tail)",
        pal,
    );
}

fn render_wizard_step_filter(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.horizontal_wrapped(|ui| {
        ui.label(text_semibold("PoE2 filter folder", 13.0, pal.fg));
        if ui
            .add(egui::TextEdit::singleline(&mut state.wizard_dir_input).desired_width(340.0))
            .lost_focus()
        {
            let p = expand_tilde_path(&state.wizard_dir_input);
            state.wizard_plan.target_filter_dir = p;
            state.wizard_plan.uses_staging_fallback = false;
            state.wizard_plan.refresh_existing_filters();
        }
        if ui.add(ghost_button("Browse...", pal)).clicked() {
            state.spawn_file_picker(FilePickTarget::WizardFilterDir);
        }
    });

    if state.wizard_plan.uses_staging_fallback {
        ui.label(
            RichText::new(
                "PoE2 filter folder was not auto-detected yet. Browse to Documents/My Games/Path of Exile 2 or generate into ./poe2-filter-pack.",
            )
            .size(12.0)
            .color(pal.warn),
        );
    }

    ui.add_space(10.0);
    ui.label(text_semibold("Filter installation action", 13.0, pal.fg));
    ui.add_space(4.0);
    let valid_actions = WizardFilterAction::available_for(
        state.wizard_plan.detection,
        !state.wizard_plan.existing_filters.is_empty(),
    );
    for action in valid_actions {
        if ui
            .radio(state.wizard_plan.filter_action == action, action.label())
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
            ui.label("Source .filter to clone and patch (original stays untouched):");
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
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Sound subfolder").size(12.5).color(pal.muted));
        ui.add(
            egui::TextEdit::singleline(&mut state.wizard_plan.sound_subdir)
                .hint_text("(PoE2 root - FilterBlade default)")
                .desired_width(220.0),
        );
        ui.add_space(12.0);
        toggle_switch(
            ui,
            &mut state.wizard_plan.verify_sounds_dsp,
            "Verify generated WAV cues offline with DSP detector",
            pal,
        );
    });

    ui.add_space(12.0);
    recessed_well(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(text_semibold(
            "FilterBlade tip: enable Custom Sounds",
            12.5,
            pal.accent,
        ));
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "WAV cues install directly in the PoE2 root filter folder (Documents/My Games/Path of Exile 2/), where FilterBlade looks for custom sounds. On FilterBlade (PoE2), enable Custom Sounds (Overview/Style -> Custom Sounds, or Customize -> Sound -> Custom per tier): assign 1trash.wav, 2currency.wav, 3magic.wav, 4maps.wav, 5uniques.wav, 6jackpot.wav for manual/synced filters, or enable Custom Sounds before downloading a .filter if you want PoB2 to watermark your own drop sounds.",
            )
            .size(11.5)
            .color(pal.muted),
        );
    });
}

fn render_wizard_step_server(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.label(text_semibold("Haptic server", 13.5, pal.fg));
    ui.add_space(4.0);
    segmented_bar(ui, pal, |ui| {
        if ui
            .add(segment_button(
                "Built-in Buttplug server (no Intiface needed)",
                state.wizard_plan.server_mode == ServerMode::Embedded,
                pal,
            ))
            .clicked()
        {
            state.wizard_plan.server_mode = ServerMode::Embedded;
        }
        if ui
            .add(segment_button(
                "External Intiface Central",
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
            ui.label("Intiface URL:");
            ui.add(
                egui::TextEdit::singleline(&mut state.wizard_plan.intiface_url)
                    .desired_width(250.0),
            );
        });
    }

    ui.add_space(12.0);
    ui.label(text_semibold(
        "Global vibration feel & safety cap",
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
                    feel.summary(),
                    state.wizard_plan.feel == feel,
                    pal,
                ))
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

    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(text_semibold("Theme", 13.5, pal.fg));
        egui::ComboBox::from_id_salt("wizard_theme")
            .selected_text(&state.wizard_plan.theme)
            .show_ui(ui, |ui| {
                for &t in THEME_NAMES {
                    ui.selectable_value(&mut state.wizard_plan.theme, t.to_string(), t);
                }
            });
        ui.label(
            RichText::new("Change anytime in Settings.")
                .size(12.0)
                .color(pal.muted),
        );
    });
}

fn render_wizard_step_review(ui: &mut Ui, state: &DesktopAppState, pal: &DesktopPalette) {
    ui.label(text_semibold("Setup plan summary", 14.5, pal.fg));
    ui.add_space(8.0);
    let mut rows: Vec<(&str, String)> = vec![
        ("Detection", state.wizard_plan.effective_detection_summary()),
        (
            "Filter folder",
            state.wizard_plan.target_filter_dir.display().to_string(),
        ),
        (
            "Action",
            state.wizard_plan.filter_action.short_label().to_string(),
        ),
    ];
    if let Some(f) = state.wizard_plan.selected_existing_filter()
        && matches!(
            state.wizard_plan.filter_action,
            WizardFilterAction::PatchExistingFilter | WizardFilterAction::PatchAndWatermarkFilter
        )
    {
        rows.push(("Source file", f.display().to_string()));
    }
    rows.push((
        "Server mode",
        state.wizard_plan.server_mode.label().to_string(),
    ));
    rows.push((
        "Safety feel",
        format!(
            "{} (max {}%, scale {}%)",
            state.wizard_plan.feel.label(),
            (state.wizard_plan.max_intensity * 100.0).round() as u32,
            (state.wizard_plan.intensity_scale * 100.0).round() as u32
        ),
    ));
    rows.push((
        "Client.txt",
        if state.wizard_plan.log_watcher_enabled {
            "Enabled (death and level up)".to_string()
        } else {
            "Disabled".to_string()
        },
    ));

    for (idx, (k, v)) in rows.iter().enumerate() {
        if idx > 0 {
            hairline(ui, pal);
        }
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.add_sized(
                [120.0, 18.0],
                egui::Label::new(RichText::new(*k).size(12.5).color(pal.muted)),
            );
            ui.label(RichText::new(v).size(13.0).color(pal.fg));
        });
        ui.add_space(5.0);
    }
}
