use crate::config::{ServerMode, SoundMode};
use crate::filter::FilterMode;
use crate::gui::state::{DesktopAppState, FilePickTarget};
use crate::gui::theme_egui::{
    DesktopPalette, card_frame, pill_badge, section_heading, subcard_frame, tier_color,
};
use crate::theme::THEME_NAMES;
use crate::vibes::VibrationFeel;
use crate::wizard::{WizardDetectionChoice, WizardFilterAction, expand_tilde_path};
use egui::{CornerRadius, RichText, Stroke, Ui};

pub fn render_filter_studio(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    // Section 1: Guided Beginner Setup Wizard
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Guided Path of Exile 2 Setup Wizard")
                    .size(16.5)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Re-scan PoE2 Folders").clicked() {
                    state.refresh_environment_async();
                }
            });
        });
        ui.label(
            RichText::new(
                "Auto-detects your PoE2 folder & existing loot filters (NeverSink/FilterBlade), installs lossless WAV cues, patches your filter safely, and self-tests detection.",
            )
            .size(12.5)
            .color(pal.muted),
        );

        ui.add_space(8.0);

        // Stepper pills
        let steps = [
            "1. Detection Mode",
            "2. PoE2 Filter & Cues",
            "3. Server & Feel",
            "4. Review & Run",
        ];
        ui.horizontal_wrapped(|ui| {
            for (idx, label) in steps.iter().enumerate() {
                let active = state.wizard_step == idx;
                let btn = egui::Button::new(
                    RichText::new(*label).size(12.5).strong().color(if active {
                        pal.accent_fg
                    } else {
                        pal.fg
                    }),
                )
                .fill(if active {
                    pal.accent
                } else {
                    pal.card_elevated
                });
                if ui.add(btn).clicked() {
                    state.wizard_step = idx;
                }
            }
        });

        ui.add_space(10.0);

        match state.wizard_step {
            0 => render_wizard_step_detection(ui, state, pal),
            1 => render_wizard_step_filter(ui, state, pal),
            2 => render_wizard_step_server(ui, state, pal),
            _ => render_wizard_step_review(ui, state, pal),
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if state.wizard_step > 0 && ui.button("< Back").clicked() {
                state.wizard_step -= 1;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if state.wizard_step < 3 {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Next Step >")
                                    .strong()
                                    .color(pal.accent_fg),
                            )
                            .fill(pal.accent),
                        )
                        .clicked()
                    {
                        state.wizard_step += 1;
                    }
                } else {
                    let run_btn = egui::Button::new(
                        RichText::new(if state.wizard_running {
                            "Running Setup…"
                        } else {
                            "Apply Setup & Install Filter Now"
                        })
                        .strong()
                        .color(pal.accent_fg),
                    )
                    .fill(pal.ok);
                    if ui
                        .add_enabled(!state.wizard_running, run_btn)
                        .clicked()
                    {
                        state.run_wizard_async();
                    }
                }
            });
        });

        if let Some(ref err) = state.wizard_error {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("Wizard error: {err}")).color(pal.err));
        }

        if let Some(ref report) = state.wizard_report {
            ui.add_space(10.0);
            subcard_frame(pal).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Setup Complete!").size(14.5).strong().color(pal.ok));
                    if report.dsp_total_count > 0 {
                        pill_badge(
                            ui,
                            &format!(
                                "DSP VERIFIED {}/{}",
                                report.dsp_verified_count, report.dsp_total_count
                            ),
                            if report.dsp_verified_count == report.dsp_total_count {
                                pal.ok
                            } else {
                                pal.warn
                            },
                            pal.dark,
                        );
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "Config saved: {}",
                        report.config_saved_path.display()
                    ))
                    .size(12.0)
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
                    ui.add_space(4.0);
                    ui.label(RichText::new("Next Steps in Path of Exile 2:").strong());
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

    ui.add_space(12.0);

    // Section 2: Sound Pack Generator + Custom Audio Watermarker
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Sound Pack Generator & Ultrasonic Watermarker",
            "Generate standalone lossless WAV packs or embed invisible ultrasonic signatures into your favorite FilterBlade/NeverSink drop sounds.",
            pal,
        );

        ui.collapsing("Generate Standalone WAV Cue Pack", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Cue Mode:");
                for mode in [SoundMode::Audible, SoundMode::Ultrasonic, SoundMode::Legacy] {
                    ui.selectable_value(&mut state.sound_pack_mode, mode, mode.as_str());
                }
                ui.add_space(10.0);
                ui.label("Sample Rate:");
                for rate in [44_100_u32, 48_000, 96_000] {
                    ui.selectable_value(&mut state.sound_pack_rate, rate, format!("{rate} Hz"));
                }
            });
            ui.checkbox(
                &mut state.sound_pack_install_poe2,
                "Install directly into auto-detected PoE2 filter folder",
            );
            if state.sound_pack_install_poe2 {
                ui.horizontal(|ui| {
                    ui.label("Sound Subfolder:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.sound_pack_subdir)
                            .hint_text("(PoE2 root - FilterBlade default)")
                            .desired_width(220.0),
                    );
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label("Output Folder:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.sound_pack_dir_input)
                            .desired_width(280.0),
                    );
                    if ui.button("Browse...").clicked() {
                        state.spawn_file_picker(FilePickTarget::SoundPackOutDir);
                    }
                });
            }
            ui.label(
                RichText::new(
                    "FilterBlade: WAV cues (1trash.wav, 2currency.wav, 3magic.wav, 4maps.wav, 5uniques.wav, 6jackpot.wav) install directly in the PoE2 root filter folder. In FilterBlade, enable Custom Sounds (Overview/Style -> Custom Sounds, or Customize -> Sound -> Custom per tier) and assign those filenames.",
                )
                .size(11.5)
                .color(pal.muted),
            );
            if ui
                .add_enabled(
                    !state.sound_pack_busy,
                    egui::Button::new(if state.sound_pack_busy {
                        "Generating…"
                    } else {
                        "Generate WAV Pack"
                    }),
                )
                .clicked()
            {
                state.generate_sound_pack_async();
            }
        });

        ui.add_space(6.0);

        ui.collapsing("Clone & Patch Any Existing .filter File (NeverSink / FilterBlade)", |ui| {
            ui.label(
                RichText::new(
                    "Safely clones your existing PoE2 .filter without modifying the original, injecting CustomAlertSound cues (and optionally ultrasonic-watermarking your custom sounds). Tip: if you want to watermark your own FilterBlade drop sounds, enable Custom Sounds in FilterBlade before downloading your .filter.",
                )
                .size(12.0)
                .color(pal.muted),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label("Source .filter:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.filter_patch_input)
                        .hint_text("Pick e.g. NeverSink_SemiStrict.filter")
                        .desired_width(280.0),
                );
                if ui.button("Browse…").clicked() {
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
                if ui.button("Save As…").clicked() {
                    state.spawn_file_picker(FilePickTarget::FilterPatchOutput);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Sound Subfolder:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.filter_patch_subdir)
                        .hint_text("(PoE2 root - FilterBlade default)")
                        .desired_width(210.0),
                );
                ui.checkbox(
                    &mut state.filter_patch_watermark,
                    "Ultrasonic-watermark custom sounds referenced by the filter",
                );
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !state.filter_patch_busy,
                        egui::Button::new(if state.filter_patch_busy {
                            "Patching…"
                        } else {
                            "Clone & Patch Filter"
                        }),
                    )
                    .clicked()
                {
                    state.run_filter_patch_async();
                }
                if ui
                    .add_enabled(
                        !state.filter_patch_busy,
                        egui::Button::new("Install Starter Audio Filter to PoE2"),
                    )
                    .clicked()
                {
                    state.install_starter_filter_async(FilterMode::Audio);
                }
                if ui
                    .add_enabled(
                        !state.filter_patch_busy,
                        egui::Button::new("Install Audio + Screen RGB Filter"),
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

        ui.collapsing("Embed Watermark into Any Custom Audio File (WAV / MP3 / OGG)", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Source Audio:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.embed_input_path)
                        .hint_text("Pick e.g. DivineOrb.mp3 or CustomSound.wav")
                        .desired_width(280.0),
                );
                if ui.button("Browse…").clicked() {
                    state.spawn_file_picker(FilePickTarget::EmbedInputAudio);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Output WAV:  ");
                ui.add(
                    egui::TextEdit::singleline(&mut state.embed_output_path)
                        .desired_width(280.0),
                );
                if ui.button("Save As…").clicked() {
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
                ui.selectable_value(&mut state.embed_mode, SoundMode::Ultrasonic, "ultrasonic");
                ui.selectable_value(&mut state.embed_mode, SoundMode::Audible, "audible");
                ui.label("Strength:");
                ui.add(egui::Slider::new(&mut state.embed_amplitude, 0.05..=0.60));
            });
            if ui
                .add_enabled(
                    !state.embed_busy,
                    egui::Button::new(if state.embed_busy {
                        "Embedding…"
                    } else {
                        "Embed Watermark into WAV"
                    }),
                )
                .clicked()
            {
                state.run_watermark_async();
            }
        });
    });

    ui.add_space(12.0);

    // Section 3: Offline DSP Audio Tester
    card_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        section_heading(
            ui,
            "Offline Audio DSP Tester",
            "Verify any WAV, MP3, or OGG loot sound through the live TonePatternDetector before entering a map — even with simulated boss fight noise!",
            pal,
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("Audio File:");
            ui.add(
                egui::TextEdit::singleline(&mut state.test_audio_path)
                    .hint_text("Choose a generated or watermarked WAV/MP3/OGG…")
                    .desired_width(300.0),
            );
            if ui.button("Browse…").clicked() {
                state.spawn_file_picker(FilePickTarget::TestAudioFile);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Simulated Combat Noise:");
            ui.add(egui::Slider::new(&mut state.test_audio_noise, 0.0..=0.50));
            if ui
                .add_enabled(
                    !state.test_audio_busy,
                    egui::Button::new(if state.test_audio_busy {
                        "Testing…"
                    } else {
                        "Run DSP Test"
                    }),
                )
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
            subcard_frame(pal).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(format!(
                        "{} · {} Hz · {} ms · noise {:.2} · bands: {}",
                        rep.file.display(),
                        rep.sample_rate,
                        rep.duration_ms,
                        rep.noise_amplitude,
                        rep.active_bands.join(", ")
                    ))
                    .size(12.0)
                    .color(pal.muted),
                );
                if rep.matches.is_empty() {
                    ui.label(
                        RichText::new("No loot cues detected in this file.")
                            .strong()
                            .color(pal.warn),
                    );
                } else {
                    for m in &rep.matches {
                        ui.horizontal(|ui| {
                            pill_badge(
                                ui,
                                &m.tier.to_uppercase(),
                                tier_color(&m.tier, pal),
                                pal.dark,
                            );
                            ui.label(format!(
                                "{} · band: {} · SNR {:.1}x @ {} ms",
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
}

fn render_wizard_step_detection(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.label(RichText::new("How should Path of Buttplug 2 detect your PoE2 drops?").strong());
    ui.add_space(4.0);
    for &choice in WizardDetectionChoice::ALL {
        let selected = state.wizard_plan.detection == choice;
        let fill = if selected {
            pal.accent
                .gamma_multiply(if pal.dark { 0.18 } else { 0.12 })
        } else {
            pal.card_elevated
        };
        let stroke = if selected {
            Stroke::new(1.4, pal.accent)
        } else {
            Stroke::new(1.0, pal.border.gamma_multiply(0.7))
        };
        egui::Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if ui
                    .radio(selected, RichText::new(choice.label()).strong())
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
        ui.add_space(5.0);
    }

    ui.add_space(4.0);
    ui.checkbox(
        &mut state.wizard_plan.log_watcher_enabled,
        "Also watch PoE2 Client.txt for Character Death & Level Up haptics (100% passive log tail)",
    );
}

fn render_wizard_step_filter(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("PoE2 Filter Folder:").strong());
        if ui
            .add(egui::TextEdit::singleline(&mut state.wizard_dir_input).desired_width(340.0))
            .lost_focus()
        {
            let p = expand_tilde_path(&state.wizard_dir_input);
            state.wizard_plan.target_filter_dir = p;
            state.wizard_plan.uses_staging_fallback = false;
            state.wizard_plan.refresh_existing_filters();
        }
        if ui.button("Browse…").clicked() {
            state.spawn_file_picker(FilePickTarget::WizardFilterDir);
        }
    });

    if state.wizard_plan.uses_staging_fallback {
        ui.label(
            RichText::new(
                "Note: PoE2 filter folder wasn't auto-detected yet — you can Browse to it (e.g. Documents/My Games/Path of Exile 2) or generate into ./poe2-filter-pack.",
            )
            .size(12.0)
            .color(pal.warn),
        );
    }

    ui.add_space(6.0);
    ui.label(RichText::new("Filter Installation Action:").strong());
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
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Existing .filter to Clone & Patch (original is never modified):");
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

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Sound Subfolder:");
        ui.add(
            egui::TextEdit::singleline(&mut state.wizard_plan.sound_subdir)
                .hint_text("(PoE2 root - FilterBlade default)")
                .desired_width(210.0),
        );
        ui.add_space(10.0);
        ui.checkbox(
            &mut state.wizard_plan.verify_sounds_dsp,
            "Self-test all generated WAV cues offline with DSP detector",
        );
    });

    ui.add_space(8.0);
    subcard_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("FilterBlade Tip: Enable Custom Sounds")
                .size(12.5)
                .strong()
                .color(pal.accent),
        );
        ui.label(
            RichText::new(
                "By default, WAV cues install straight into the PoE2 root filter folder (Documents/My Games/Path of Exile 2/), where FilterBlade looks for custom sounds. On FilterBlade (PoE2), enable Custom Sounds (Overview/Style -> Custom Sounds, or Customize -> Sound -> Custom per tier): assign 1trash.wav, 2currency.wav, 3magic.wav, 4maps.wav, 5uniques.wav, 6jackpot.wav for manual/synced filters, or enable Custom Sounds before downloading a .filter if you want PoB2 to watermark your own custom sounds.",
            )
            .size(11.5)
            .color(pal.muted),
        );
    });
}

fn render_wizard_step_server(ui: &mut Ui, state: &mut DesktopAppState, pal: &DesktopPalette) {
    ui.label(RichText::new("Haptic Server:").strong());
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(
            &mut state.wizard_plan.server_mode,
            ServerMode::Embedded,
            "Built-in Buttplug Server (No Intiface needed)",
        );
        ui.selectable_value(
            &mut state.wizard_plan.server_mode,
            ServerMode::External,
            "External Intiface Central",
        );
    });
    if state.wizard_plan.server_mode == ServerMode::External {
        ui.horizontal(|ui| {
            ui.label("Intiface URL:");
            ui.add(
                egui::TextEdit::singleline(&mut state.wizard_plan.intiface_url)
                    .desired_width(240.0),
            );
        });
    }

    ui.add_space(8.0);
    ui.label(RichText::new("Global Vibration Feel & Safety Cap:").strong());
    ui.horizontal_wrapped(|ui| {
        for feel in [
            VibrationFeel::Gentle,
            VibrationFeel::Balanced,
            VibrationFeel::Intense,
        ] {
            if ui
                .selectable_label(state.wizard_plan.feel == feel, feel.summary())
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

    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Theme:").strong());
        egui::ComboBox::from_id_salt("wizard_theme")
            .selected_text(&state.wizard_plan.theme)
            .show_ui(ui, |ui| {
                for &t in THEME_NAMES {
                    ui.selectable_value(&mut state.wizard_plan.theme, t.to_string(), t);
                }
            });
        ui.label(
            RichText::new("(Can be changed anytime in Settings)")
                .size(11.5)
                .color(pal.muted),
        );
    });
}

fn render_wizard_step_review(ui: &mut Ui, state: &DesktopAppState, pal: &DesktopPalette) {
    subcard_frame(pal).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new("Setup Plan Summary").size(14.5).strong());
        ui.add_space(4.0);
        ui.label(format!(
            "• Detection:   {}",
            state.wizard_plan.effective_detection_summary()
        ));
        ui.label(format!(
            "• Filter Dir:  {}",
            state.wizard_plan.target_filter_dir.display()
        ));
        ui.label(format!(
            "• Action:      {}",
            state.wizard_plan.filter_action.short_label()
        ));
        if let Some(f) = state.wizard_plan.selected_existing_filter()
            && matches!(
                state.wizard_plan.filter_action,
                WizardFilterAction::PatchExistingFilter
                    | WizardFilterAction::PatchAndWatermarkFilter
            )
        {
            ui.label(format!("• Source File: {}", f.display()));
        }
        ui.label(format!(
            "• Server Mode: {}",
            state.wizard_plan.server_mode.label()
        ));
        ui.label(format!(
            "• Safety Feel: {} (max {}%, scale {}%)",
            state.wizard_plan.feel.label(),
            (state.wizard_plan.max_intensity * 100.0).round() as u32,
            (state.wizard_plan.intensity_scale * 100.0).round() as u32
        ));
        ui.label(format!(
            "• Client.txt:  {}",
            if state.wizard_plan.log_watcher_enabled {
                "Enabled (Death + Level Up)"
            } else {
                "Disabled"
            }
        ));
    });
}
