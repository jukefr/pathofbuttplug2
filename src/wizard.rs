use crate::audio_capture::list_audio_sources;
use crate::config::{AppConfig, ServerMode, SoundMode, save_config, validate_intiface_url};
use crate::dsp::TonePatternDetector;
use crate::filter::{
    FilterMode, discover_custom_sound_files, discover_existing_filter_files,
    discover_poe2_filter_dirs, format_sound_ref, patch_filter_file, sanitize_sound_subdir,
    suggested_patched_filter_path, write_filter_file,
};
use crate::log_watcher::discover_client_log_paths;
use crate::sounds::{decode_audio_to_mono_f32, tier_filename, write_sound_pack};
use crate::theme::THEME_NAMES;
use crate::vibes::VibrationFeel;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct WizardEnvironment {
    pub poe2_filter_dirs: Vec<PathBuf>,
    pub existing_filters: Vec<PathBuf>,
    pub existing_custom_sounds: Vec<PathBuf>,
    pub client_log_paths: Vec<PathBuf>,
    pub audio_sources: Vec<String>,
}

/// Auto-detect local Path of Exile 2 filter directories, existing `.filter` files,
/// custom sounds, `Client.txt`, and audio capture sources.
pub fn detect_wizard_environment() -> WizardEnvironment {
    let poe2_filter_dirs = discover_poe2_filter_dirs();
    let (existing_filters, existing_custom_sounds) = if let Some(primary) = poe2_filter_dirs.first()
    {
        (
            discover_existing_filter_files(primary),
            discover_custom_sound_files(primary),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let client_log_paths = discover_client_log_paths();

    let mut audio_sources = vec!["auto".to_string(), "default".to_string()];
    for src in list_audio_sources() {
        let name = src.name.trim().to_string();
        if !name.is_empty() && !audio_sources.iter().any(|s| s == &name) {
            audio_sources.push(name);
        }
    }

    WizardEnvironment {
        poe2_filter_dirs,
        existing_filters,
        existing_custom_sounds,
        client_log_paths,
        audio_sources,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WizardDetectionChoice {
    Audible,
    Ultrasonic,
    ScreenOnly,
    AudioAndScreen,
}

impl WizardDetectionChoice {
    pub const ALL: &'static [Self] = &[
        Self::Audible,
        Self::Ultrasonic,
        Self::ScreenOnly,
        Self::AudioAndScreen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Audible => "Audible Dual-Tone Chimes (Recommended)",
            Self::Ultrasonic => "Stealth Ultrasonic WAV (16.3-19 kHz)",
            Self::ScreenOnly => "Silent Screen RGB Borders (No Audio)",
            Self::AudioAndScreen => "Audio + Screen Combined",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Audible => "Audible dual-tone WAV",
            Self::Ultrasonic => "Ultrasonic stealth WAV",
            Self::ScreenOnly => "Silent screen RGB",
            Self::AudioAndScreen => "Audible + screen RGB",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Audible => {
                "Musical dual-tone WAV cues; works reliably on all headsets, speakers & Bluetooth."
            }
            Self::Ultrasonic => {
                "Silent to human ears; lossless on wired DACs/headphones (Bluetooth may roll off >15kHz)."
            }
            Self::ScreenOnly => {
                "Detects custom loot label borders on screen; works even with PoE2 audio muted."
            }
            Self::AudioAndScreen => {
                "Installs both audible WAV cues and RGB screen borders for redundant detection."
            }
        }
    }

    pub fn uses_audio_cues(self) -> bool {
        !matches!(self, Self::ScreenOnly)
    }

    pub fn filter_mode(self) -> FilterMode {
        match self {
            Self::Audible | Self::Ultrasonic => FilterMode::Audio,
            Self::ScreenOnly => FilterMode::Screen,
            Self::AudioAndScreen => FilterMode::Both,
        }
    }

    pub fn sound_mode(self) -> SoundMode {
        match self {
            Self::Ultrasonic => SoundMode::Ultrasonic,
            Self::Audible | Self::ScreenOnly | Self::AudioAndScreen => SoundMode::Audible,
        }
    }

    pub fn cycle_next(self) -> Self {
        let idx = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn cycle_prev(self) -> Self {
        let idx = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WizardFilterAction {
    StarterFilter,
    PatchExistingFilter,
    PatchAndWatermarkFilter,
    SoundsOnly,
    Skip,
}

impl WizardFilterAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::StarterFilter => "Install sounds + Starter PathOfButtplug2.filter",
            Self::PatchExistingFilter => "Install sounds + Clone & patch existing .filter",
            Self::PatchAndWatermarkFilter => {
                "Watermark existing sounds + Patch .filter (Ultrasonic)"
            }
            Self::SoundsOnly => "Install WAV sound pack only (manual FilterBlade)",
            Self::Skip => "Skip filter & sound installation (config only)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::StarterFilter => "Starter PathOfButtplug2.filter",
            Self::PatchExistingFilter => "Clone & patch existing .filter",
            Self::PatchAndWatermarkFilter => "Watermark + patch existing .filter",
            Self::SoundsOnly => "WAV sound pack only",
            Self::Skip => "Skip (config only)",
        }
    }

    pub fn available_for(
        detection: WizardDetectionChoice,
        has_existing_filters: bool,
    ) -> Vec<Self> {
        match (detection, has_existing_filters) {
            (WizardDetectionChoice::ScreenOnly, _) => vec![Self::StarterFilter, Self::Skip],
            (_, true) => vec![
                Self::PatchExistingFilter,
                Self::PatchAndWatermarkFilter,
                Self::StarterFilter,
                Self::SoundsOnly,
                Self::Skip,
            ],
            (_, false) => vec![Self::StarterFilter, Self::SoundsOnly, Self::Skip],
        }
    }
}

/// Expand a leading `~`, `~/`, or `~\` path prefix to the user's home directory.
pub fn expand_tilde_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(trimmed)
}

#[derive(Debug, Clone, Default)]
pub struct WizardStartupOverrides {
    pub mode: Option<WizardDetectionChoice>,
    pub poe2_dir: Option<PathBuf>,
    pub server_mode: Option<ServerMode>,
}

#[derive(Debug, Clone)]
pub struct WizardPlan {
    pub detection: WizardDetectionChoice,
    pub audio_source: String,
    pub log_watcher_enabled: bool,
    pub filter_action: WizardFilterAction,
    pub target_filter_dir: PathBuf,
    pub uses_staging_fallback: bool,
    pub existing_filters: Vec<PathBuf>,
    pub existing_filter_idx: usize,
    pub sound_subdir: String,
    pub verify_sounds_dsp: bool,
    pub feel: VibrationFeel,
    pub max_intensity: f64,
    pub intensity_scale: f64,
    pub preempt_higher_priority: bool,
    pub server_mode: ServerMode,
    pub intiface_url: String,
    pub theme: String,
}

impl WizardPlan {
    pub fn from_env_and_config(env: &WizardEnvironment, config: &AppConfig) -> Self {
        let detection = if config.screen.enabled && config.audio.mode == SoundMode::Audible {
            WizardDetectionChoice::AudioAndScreen
        } else if config.audio.mode == SoundMode::Ultrasonic {
            WizardDetectionChoice::Ultrasonic
        } else {
            WizardDetectionChoice::Audible
        };

        let (target_filter_dir, uses_staging_fallback) =
            if let Some(first) = env.poe2_filter_dirs.first() {
                (first.clone(), false)
            } else {
                (PathBuf::from("./poe2-filter-pack"), true)
            };

        let existing_filters = env.existing_filters.clone();
        let filter_action = if !existing_filters.is_empty() && detection.uses_audio_cues() {
            WizardFilterAction::PatchExistingFilter
        } else {
            WizardFilterAction::StarterFilter
        };

        Self {
            detection,
            audio_source: config.audio.source.clone(),
            log_watcher_enabled: config.log_watcher.enabled,
            filter_action,
            target_filter_dir,
            uses_staging_fallback,
            existing_filters,
            existing_filter_idx: 0,
            sound_subdir: String::new(),
            verify_sounds_dsp: true,
            feel: VibrationFeel::detect(&config.safety),
            max_intensity: config.safety.max_intensity,
            intensity_scale: config.safety.intensity_scale,
            preempt_higher_priority: config.safety.preempt_higher_priority,
            server_mode: config.server_mode,
            intiface_url: config.intiface_url.clone(),
            theme: config.theme.clone(),
        }
    }

    pub fn apply_overrides(&mut self, overrides: &WizardStartupOverrides) {
        if let Some(ref dir) = overrides.poe2_dir {
            self.target_filter_dir = expand_tilde_path(&dir.to_string_lossy());
            self.uses_staging_fallback = false;
            self.refresh_existing_filters();
        }
        if let Some(mode) = overrides.mode {
            self.detection = mode;
            self.ensure_valid_filter_action();
        }
        if let Some(sm) = overrides.server_mode {
            self.server_mode = sm;
        }
    }

    pub fn effective_sound_mode(&self) -> SoundMode {
        match self.filter_action {
            WizardFilterAction::PatchAndWatermarkFilter => SoundMode::Ultrasonic,
            _ => self.detection.sound_mode(),
        }
    }

    pub fn effective_detection_summary(&self) -> String {
        if self.filter_action == WizardFilterAction::PatchAndWatermarkFilter {
            match self.detection {
                WizardDetectionChoice::AudioAndScreen => {
                    "Ultrasonic watermark + screen RGB".to_string()
                }
                _ => "Ultrasonic watermark + WAV cues".to_string(),
            }
        } else {
            self.detection.short_label().to_string()
        }
    }

    pub fn refresh_existing_filters(&mut self) {
        let had_existing = !self.existing_filters.is_empty();
        self.existing_filters = discover_existing_filter_files(&self.target_filter_dir);
        if self.existing_filter_idx >= self.existing_filters.len() {
            self.existing_filter_idx = 0;
        }
        if !had_existing
            && !self.existing_filters.is_empty()
            && self.detection.uses_audio_cues()
            && self.filter_action == WizardFilterAction::StarterFilter
        {
            self.filter_action = WizardFilterAction::PatchExistingFilter;
        }
        self.ensure_valid_filter_action();
    }

    pub fn ensure_valid_filter_action(&mut self) {
        let valid =
            WizardFilterAction::available_for(self.detection, !self.existing_filters.is_empty());
        if !valid.contains(&self.filter_action) {
            self.filter_action = valid[0];
        }
    }

    pub fn selected_existing_filter(&self) -> Option<&Path> {
        self.existing_filters
            .get(self.existing_filter_idx)
            .map(PathBuf::as_path)
    }

    pub fn clean_sound_subdir(&self) -> String {
        sanitize_sound_subdir(&self.sound_subdir)
    }

    /// Construct the resulting `AppConfig` by applying wizard choices onto `base`.
    pub fn build_config(&self, base: &AppConfig) -> AppConfig {
        let mut cfg = base.clone();
        cfg.server_mode = self.server_mode;
        if cfg.server_mode == ServerMode::Embedded && !cfg.embedded.has_any_transport() {
            cfg.embedded.bluetooth_le = true;
        }
        cfg.intiface_url = self.intiface_url.trim().to_string();
        cfg.theme = self.theme.clone();
        cfg.audio.source = self.audio_source.trim().to_string();
        cfg.audio.mode = self.effective_sound_mode();
        // Keep dual_band enabled so both audible & ultrasonic cues/watermarks are always heard.
        cfg.audio.dual_band = true;
        cfg.log_watcher.enabled = self.log_watcher_enabled;
        cfg.screen.enabled = matches!(
            self.detection,
            WizardDetectionChoice::ScreenOnly | WizardDetectionChoice::AudioAndScreen
        );
        cfg.safety.max_intensity = self.max_intensity;
        cfg.safety.intensity_scale = self.intensity_scale;
        cfg.safety.preempt_higher_priority = self.preempt_higher_priority;
        cfg
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WizardExecutionReport {
    pub config_saved_path: PathBuf,
    pub applied_config: AppConfig,
    pub sounds_written: Vec<PathBuf>,
    pub watermarked_sounds: Vec<PathBuf>,
    pub dsp_verified_count: usize,
    pub dsp_total_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_written: Option<PathBuf>,
    pub patched_blocks: usize,
    pub warnings: Vec<String>,
    pub next_steps: Vec<String>,
}

/// Execute a `WizardPlan`: atomically save config, generate/watermark WAV cues,
/// optionally self-test every WAV through `TonePatternDetector`, and write or patch the `.filter`.
pub fn execute_wizard_plan(
    plan: &WizardPlan,
    base_config: &AppConfig,
    config_path: &Path,
) -> Result<WizardExecutionReport> {
    let mut applied_config = plan.build_config(base_config);
    applied_config.normalize()?;
    if applied_config.server_mode == ServerMode::External {
        applied_config.intiface_url = validate_intiface_url(&applied_config.intiface_url)?;
    } else if validate_intiface_url(&applied_config.intiface_url).is_err() {
        applied_config.intiface_url = AppConfig::default().intiface_url;
    }

    let mut sounds_written = Vec::new();
    let mut watermarked_sounds = Vec::new();
    let mut dsp_verified_count = 0usize;
    let mut dsp_total_count = 0usize;
    let mut filter_written = None;
    let mut patched_blocks = 0usize;
    let mut warnings = Vec::new();
    let mut next_steps = Vec::new();

    let clean_sub = plan.clean_sound_subdir();
    let sub_opt = if clean_sub.is_empty() {
        None
    } else {
        Some(clean_sub.as_str())
    };
    let sound_out_dir = if clean_sub.is_empty() {
        plan.target_filter_dir.clone()
    } else {
        plan.target_filter_dir.join(&clean_sub)
    };

    let should_generate_wavs =
        plan.detection.uses_audio_cues() && !matches!(plan.filter_action, WizardFilterAction::Skip);

    if should_generate_wavs {
        let pack_mode = plan.effective_sound_mode();
        let (_manifest, files) = write_sound_pack(
            &applied_config,
            &sound_out_dir,
            applied_config.audio.sample_rate,
            pack_mode,
        )
        .with_context(|| {
            format!(
                "Failed to write WAV cue pack into {}",
                sound_out_dir.display()
            )
        })?;

        for info in files {
            if plan.verify_sounds_dsp {
                dsp_total_count += 1;
                match verify_wav_tier(&applied_config, &info.path, &info.preset.tier) {
                    Ok(true) => dsp_verified_count += 1,
                    Ok(false) => warnings.push(format!(
                        "DSP self-test did not match {} for tier '{}'",
                        info.path.display(),
                        info.preset.tier
                    )),
                    Err(err) => warnings.push(format!(
                        "DSP self-test failed to decode {}: {err}",
                        info.path.display()
                    )),
                }
            }
            sounds_written.push(info.path);
        }
    }

    match plan.filter_action {
        WizardFilterAction::StarterFilter => {
            let out_filter = plan.target_filter_dir.join("PathOfButtplug2.filter");
            write_filter_file(
                &applied_config,
                &out_filter,
                plan.detection.filter_mode(),
                sub_opt,
            )?;
            filter_written = Some(out_filter);
        }
        WizardFilterAction::PatchExistingFilter | WizardFilterAction::PatchAndWatermarkFilter => {
            let watermark = matches!(
                plan.filter_action,
                WizardFilterAction::PatchAndWatermarkFilter
            );
            if let Some(src_filter) = plan.selected_existing_filter() {
                let suggested = suggested_patched_filter_path(src_filter);
                let out_filter = plan.target_filter_dir.join(
                    suggested
                        .file_name()
                        .unwrap_or_else(|| std::ffi::OsStr::new("Patched_PathOfButtplug2.filter")),
                );
                let patch_report = patch_filter_file(
                    src_filter,
                    &out_filter,
                    &applied_config,
                    sub_opt,
                    watermark,
                )?;
                patched_blocks = patch_report.patched_blocks;
                warnings.extend(patch_report.warnings);
                for wm in patch_report.watermarked_files {
                    if plan.verify_sounds_dsp {
                        dsp_total_count += 1;
                        match verify_wav_tier(&applied_config, &wm.output, &wm.tier) {
                            Ok(true) => dsp_verified_count += 1,
                            Ok(false) => warnings.push(format!(
                                "DSP self-test did not match watermarked {} for tier '{}'",
                                wm.output.display(),
                                wm.tier
                            )),
                            Err(err) => warnings.push(format!(
                                "DSP self-test failed to decode watermarked {}: {err}",
                                wm.output.display()
                            )),
                        }
                    }
                    watermarked_sounds.push(wm.output);
                }
                if patched_blocks == 0 {
                    warnings.push(
                        "Selected .filter had 0 active PlayAlertSound/CustomAlertSound Show blocks."
                            .to_string(),
                    );
                }
                filter_written = Some(out_filter);
            } else {
                warnings.push(
                    "No existing .filter selected; generated starter PathOfButtplug2.filter instead."
                        .to_string(),
                );
                let out_filter = plan.target_filter_dir.join("PathOfButtplug2.filter");
                write_filter_file(
                    &applied_config,
                    &out_filter,
                    plan.detection.filter_mode(),
                    sub_opt,
                )?;
                filter_written = Some(out_filter);
            }
        }
        WizardFilterAction::SoundsOnly => {
            let refs: Vec<String> = AppConfig::loot_tier_names()
                .iter()
                .map(|tier| format_sound_ref(&tier_filename(tier), sub_opt))
                .collect();
            let jackpot_ref = format_sound_ref(&tier_filename("jackpot"), sub_opt);
            next_steps.push(
                "In FilterBlade (PoE2), enable Custom Sounds (Overview/Style -> Custom Sounds, or Customize -> Sound -> Custom per tier)."
                    .to_string(),
            );
            next_steps.push(format!(
                "Assign these WAV files from your PoE2 filter folder to your tiers: {} (e.g. CustomAlertSound \"{jackpot_ref}\" 300), then Download or Sync and reload in PoE2.",
                refs.join(", ")
            ));
        }
        WizardFilterAction::Skip => {}
    }

    if let Some(ref fpath) = filter_written {
        let fname = fpath
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("PathOfButtplug2");
        if !plan.uses_staging_fallback {
            next_steps.push(format!(
                "In PoE2: Options -> Game -> Item Filter -> select \"{fname}\" -> Reload."
            ));
        } else {
            next_steps.push(format!(
                "Copy {} (and '{}' folder) into your PoE2 filter folder, then select \"{fname}\" in-game.",
                fpath.display(),
                if clean_sub.is_empty() { "." } else { &clean_sub }
            ));
        }
    }
    match applied_config.server_mode {
        ServerMode::Embedded => {
            next_steps.push(
                "Built-in server active: turn on your toy (blinking LED) and press [d] in TUI or run `pathofbuttplug2 pair`."
                    .to_string(),
            );
        }
        ServerMode::External => {
            next_steps.push(format!(
                "Start Intiface Central ({}) and press 1-6 in the TUI (or [d] Devices / [v] Vibrations) to test.",
                applied_config.intiface_url
            ));
        }
    }

    save_config(&applied_config, config_path)?;

    Ok(WizardExecutionReport {
        config_saved_path: config_path.to_path_buf(),
        applied_config,
        sounds_written,
        watermarked_sounds,
        dsp_verified_count,
        dsp_total_count,
        filter_written,
        patched_blocks,
        warnings,
        next_steps,
    })
}

fn verify_wav_tier(config: &AppConfig, path: &Path, expected_tier: &str) -> Result<bool> {
    let (sr, mut samples) = decode_audio_to_mono_f32(path)?;
    samples.extend(std::iter::repeat_n(0.0_f32, 2048));
    let mut detector = TonePatternDetector::from_config(config, sr);
    let matches = detector.push_with_trace(&samples, |_| {});
    Ok(matches.iter().any(|m| m.tier == expected_tier))
}

/// Plain-terminal interactive setup wizard (`pathofbuttplug2 wizard --classic` or non-TTY fallback).
/// When `accept_defaults` is true (`--yes`), executes immediately using auto-detected choices.
pub fn run_classic_wizard(
    config_path: &Path,
    existing_config: AppConfig,
    accept_defaults: bool,
    poe2_dir_override: Option<PathBuf>,
    mode_override: Option<WizardDetectionChoice>,
    server_mode_override: Option<ServerMode>,
) -> Result<WizardExecutionReport> {
    let env = detect_wizard_environment();
    let mut plan = WizardPlan::from_env_and_config(&env, &existing_config);
    let has_custom_dir = poe2_dir_override.is_some();
    plan.apply_overrides(&WizardStartupOverrides {
        mode: mode_override,
        poe2_dir: poe2_dir_override,
        server_mode: server_mode_override,
    });

    println!("Path of Buttplug 2 — Setup Wizard");
    println!("Config path: {}", config_path.display());
    if plan.uses_staging_fallback {
        println!(
            "PoE2 filter folder: not auto-detected (staging output: {})",
            plan.target_filter_dir.display()
        );
    } else if has_custom_dir {
        println!(
            "PoE2 filter folder: {} (custom; {} .filter)",
            plan.target_filter_dir.display(),
            plan.existing_filters.len(),
        );
    } else {
        println!(
            "PoE2 filter folder: {} ({} .filter, {} custom sound(s))",
            plan.target_filter_dir.display(),
            plan.existing_filters.len(),
            env.existing_custom_sounds.len()
        );
    }
    if let Some(log) = env.client_log_paths.first() {
        println!("PoE2 Client.txt:    {}", log.display());
    } else {
        println!("PoE2 Client.txt:    not auto-detected");
    }
    println!();

    if !accept_defaults {
        let stdin = io::stdin();
        let mut reader = stdin.lock();

        // Step 1: Detection & sound mode
        println!("Step 1/4: Loot detection & sound mode");
        for (idx, choice) in WizardDetectionChoice::ALL.iter().enumerate() {
            let marker = if *choice == plan.detection { "*" } else { " " };
            println!(
                "  [{idx_disp}]{marker} {} — {}",
                choice.label(),
                choice.description(),
                idx_disp = idx + 1
            );
        }
        let default_det_idx = WizardDetectionChoice::ALL
            .iter()
            .position(|&c| c == plan.detection)
            .unwrap_or(0)
            + 1;
        let det_input = prompt_line(
            &mut reader,
            &format!("Choose detection mode [1-4, Enter={default_det_idx}]"),
        )?;
        if let Ok(n) = det_input.parse::<usize>()
            && (1..=WizardDetectionChoice::ALL.len()).contains(&n)
        {
            plan.detection = WizardDetectionChoice::ALL[n - 1];
            plan.ensure_valid_filter_action();
        }

        if plan.detection.uses_audio_cues() {
            let mut sources = env.audio_sources.clone();
            if !plan.audio_source.trim().is_empty()
                && !sources.iter().any(|s| s == &plan.audio_source)
            {
                sources.push(plan.audio_source.clone());
            }
            if !sources.is_empty() {
                println!("  Audio capture sources:");
                for (idx, src) in sources.iter().enumerate() {
                    let marker = if src == &plan.audio_source { "*" } else { " " };
                    println!("    [{}]{marker} {}", idx + 1, src);
                }
                let default_src_idx = sources
                    .iter()
                    .position(|s| s == &plan.audio_source)
                    .unwrap_or(0)
                    + 1;
                let src_in = prompt_line(
                    &mut reader,
                    &format!(
                        "Choose audio source [1-{} or custom name, Enter={default_src_idx}]",
                        sources.len()
                    ),
                )?;
                if !src_in.is_empty() {
                    if let Ok(n) = src_in.parse::<usize>()
                        && (1..=sources.len()).contains(&n)
                    {
                        plan.audio_source = sources[n - 1].clone();
                    } else {
                        plan.audio_source = src_in;
                    }
                }
            }
        }
        println!();

        // Step 2: Loot filter & sound pack setup
        println!("Step 2/4: Loot filter & sound pack setup");
        let dir_input = prompt_line(
            &mut reader,
            &format!(
                "Target PoE2 filter folder [Enter={}]",
                plan.target_filter_dir.display()
            ),
        )?;
        if !dir_input.is_empty() {
            plan.target_filter_dir = expand_tilde_path(&dir_input);
            plan.uses_staging_fallback = false;
            plan.refresh_existing_filters();
        }

        let actions =
            WizardFilterAction::available_for(plan.detection, !plan.existing_filters.is_empty());
        for (idx, action) in actions.iter().enumerate() {
            let marker = if *action == plan.filter_action {
                "*"
            } else {
                " "
            };
            println!("  [{}]{marker} {}", idx + 1, action.label());
        }
        let default_act_idx = actions
            .iter()
            .position(|&a| a == plan.filter_action)
            .unwrap_or(0)
            + 1;
        let act_input = prompt_line(
            &mut reader,
            &format!(
                "Choose filter action [1-{}, Enter={default_act_idx}]",
                actions.len()
            ),
        )?;
        if let Ok(n) = act_input.parse::<usize>()
            && (1..=actions.len()).contains(&n)
        {
            plan.filter_action = actions[n - 1];
        }

        if matches!(
            plan.filter_action,
            WizardFilterAction::PatchExistingFilter | WizardFilterAction::PatchAndWatermarkFilter
        ) && plan.existing_filters.len() > 1
        {
            println!("  Detected .filter files:");
            for (idx, f) in plan.existing_filters.iter().enumerate() {
                println!(
                    "    [{}] {}",
                    idx + 1,
                    f.file_name().and_then(|n| n.to_str()).unwrap_or("?")
                );
            }
            let f_in = prompt_line(
                &mut reader,
                &format!(
                    "Which .filter to clone & patch [1-{}, Enter=1]",
                    plan.existing_filters.len()
                ),
            )?;
            if let Ok(n) = f_in.parse::<usize>()
                && (1..=plan.existing_filters.len()).contains(&n)
            {
                plan.existing_filter_idx = n - 1;
            }
        }

        if plan.detection.uses_audio_cues() && plan.filter_action != WizardFilterAction::Skip {
            let sub_default = if plan.clean_sound_subdir().is_empty() {
                "PoE2 root (FilterBlade default)"
            } else {
                &plan.sound_subdir
            };
            let sub_in = prompt_line(
                &mut reader,
                &format!("Sound subfolder inside filter dir [Enter={sub_default}]"),
            )?;
            if !sub_in.is_empty() {
                plan.sound_subdir = sub_in;
            }
            if plan.filter_action == WizardFilterAction::SoundsOnly {
                println!(
                    "  Tip: In FilterBlade (PoE2), enable Custom Sounds (Overview/Style -> Custom Sounds, or Customize -> Sound -> Custom) and assign 1trash.wav .. 6jackpot.wav."
                );
            }
        }
        println!();

        // Step 3: Vibration feel & haptic server
        println!("Step 3/4: Vibration feel & haptic server");
        println!("  [1] {}", VibrationFeel::Gentle.summary());
        println!("  [2] {}", VibrationFeel::Balanced.summary());
        println!("  [3] {}", VibrationFeel::Intense.summary());
        println!(
            "  [4] Keep current (cap {}%, scale {}%)",
            (plan.max_intensity * 100.0).round() as u32,
            (plan.intensity_scale * 100.0).round() as u32
        );
        let feel_in = prompt_line(&mut reader, "Choose vibration feel [1-4, Enter=4]")?;
        match feel_in.as_str() {
            "1" => {
                plan.feel = VibrationFeel::Gentle;
                plan.max_intensity = 0.55;
                plan.intensity_scale = 0.70;
            }
            "2" => {
                plan.feel = VibrationFeel::Balanced;
                plan.max_intensity = 0.85;
                plan.intensity_scale = 1.00;
            }
            "3" => {
                plan.feel = VibrationFeel::Intense;
                plan.max_intensity = 1.00;
                plan.intensity_scale = 1.25;
            }
            _ => {}
        }

        let emb_mark = if plan.server_mode == ServerMode::Embedded {
            "*"
        } else {
            " "
        };
        let ext_mark = if plan.server_mode == ServerMode::External {
            "*"
        } else {
            " "
        };
        println!("  Haptic device server:");
        println!(
            "    [1]{emb_mark} Built-in Buttplug Server — no Intiface Central needed (direct Bluetooth LE)"
        );
        println!(
            "    [2]{ext_mark} External Intiface Central — connect via WebSocket ({})",
            plan.intiface_url
        );
        let default_srv = if plan.server_mode == ServerMode::Embedded {
            1
        } else {
            2
        };
        let srv_in = prompt_line(
            &mut reader,
            &format!("Choose haptic server [1-2, Enter={default_srv}]"),
        )?;
        match srv_in.as_str() {
            "1" => plan.server_mode = ServerMode::Embedded,
            "2" => plan.server_mode = ServerMode::External,
            _ => {}
        }

        if plan.server_mode == ServerMode::External {
            let url_in = prompt_line(
                &mut reader,
                &format!("Intiface WebSocket URL [Enter={}]", plan.intiface_url),
            )?;
            if !url_in.is_empty() {
                plan.intiface_url = url_in;
            }
        }

        let theme_in = prompt_line(
            &mut reader,
            &format!(
                "TUI theme ({}) [Enter={}]",
                THEME_NAMES.join(", "),
                plan.theme
            ),
        )?;
        if !theme_in.is_empty() {
            if let Some(&matched) = THEME_NAMES
                .iter()
                .find(|&&t| t.eq_ignore_ascii_case(&theme_in))
            {
                plan.theme = matched.to_string();
            } else {
                println!(
                    "  Unknown theme '{theme_in}' (valid: {}); keeping '{}'.",
                    THEME_NAMES.join(", "),
                    plan.theme
                );
            }
        }
        println!();
    }

    println!("Step 4/4: Applying setup...");
    let report = execute_wizard_plan(&plan, &existing_config, config_path)?;

    println!();
    println!("Setup complete!");
    println!("  Config saved: {}", report.config_saved_path.display());
    if !report.sounds_written.is_empty() {
        println!(
            "  WAV cues written: {} file(s) in {}",
            report.sounds_written.len(),
            report.sounds_written[0]
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
    }
    if !report.watermarked_sounds.is_empty() {
        println!(
            "  Watermarked custom sounds: {} file(s)",
            report.watermarked_sounds.len()
        );
    }
    if report.dsp_total_count > 0 {
        println!(
            "  Offline DSP self-test: {}/{} cues verified",
            report.dsp_verified_count, report.dsp_total_count
        );
    }
    if let Some(ref f) = report.filter_written {
        if report.patched_blocks > 0 {
            println!(
                "  Filter written: {} ({} Show blocks patched)",
                f.display(),
                report.patched_blocks
            );
        } else {
            println!("  Filter written: {}", f.display());
        }
    }
    for warn in &report.warnings {
        println!("  Warning: {warn}");
    }
    if !report.next_steps.is_empty() {
        println!();
        println!("Next steps:");
        for step in &report.next_steps {
            println!("  - {step}");
        }
    }

    Ok(report)
}

fn prompt_line<R: BufRead>(reader: &mut R, prompt: &str) -> Result<String> {
    print!("{prompt}: ");
    io::stdout().flush()?;
    let mut line = String::new();
    reader.read_line(&mut line)?;
    Ok(line.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::load_config;
    use crate::sounds::write_mono_wav;
    use std::f32::consts::PI;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn executes_audible_starter_filter_plan_and_dsp_verifies_all_six_cues() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let poe2_dir = dir.path().join("poe2");
        let base = AppConfig::default();

        let env = WizardEnvironment {
            poe2_filter_dirs: vec![poe2_dir.clone()],
            existing_filters: vec![],
            existing_custom_sounds: vec![],
            client_log_paths: vec![],
            audio_sources: vec!["auto".into(), "default".into()],
        };
        let mut plan = WizardPlan::from_env_and_config(&env, &base);
        plan.detection = WizardDetectionChoice::Audible;
        plan.filter_action = WizardFilterAction::StarterFilter;
        plan.max_intensity = 0.75;
        plan.intensity_scale = 0.90;
        plan.theme = "tokyo-night".into();

        let report = execute_wizard_plan(&plan, &base, &cfg_path).unwrap();
        assert_eq!(report.sounds_written.len(), 6);
        assert_eq!(report.dsp_total_count, 6);
        assert_eq!(report.dsp_verified_count, 6);
        assert!(report.warnings.is_empty());

        let filter_path = report.filter_written.unwrap();
        assert_eq!(filter_path, poe2_dir.join("PathOfButtplug2.filter"));
        let filter_text = fs::read_to_string(&filter_path).unwrap();
        assert!(filter_text.contains(r#"CustomAlertSound "6jackpot.wav" 300"#));
        assert!(poe2_dir.join("6jackpot.wav").exists());

        let saved = load_config(&cfg_path).unwrap();
        assert_eq!(saved.theme, "tokyo-night");
        assert!((saved.safety.max_intensity - 0.75).abs() < 1e-6);
        assert!((saved.safety.intensity_scale - 0.90).abs() < 1e-6);
    }

    #[test]
    fn executes_ultrasonic_watermark_and_patch_existing_filter_end_to_end() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let poe2_dir = dir.path().join("poe2");
        fs::create_dir_all(&poe2_dir).unwrap();

        // Create a custom sound and existing FilterBlade-style filter.
        let sr = 48_000_u32;
        let custom_samples: Vec<f32> = (0..(sr as usize / 2))
            .map(|i| {
                let t = i as f32 / sr as f32;
                (-t * 4.0).exp() * 0.45 * (2.0 * PI * 1100.0 * t).sin()
            })
            .collect();
        write_mono_wav(&poe2_dir.join("tink.wav"), sr, &custom_samples).unwrap();

        let existing_filter = poe2_dir.join("NeverSink_Strict.filter");
        fs::write(
            &existing_filter,
            r#"Show
    Class == "Stackable Currency"
    BaseType == "Divine Orb"
    CustomAlertSound "tink.wav" 300

Show
    Rarity == Unique
    PlayAlertSound 3 250
"#,
        )
        .unwrap();

        let base = AppConfig::default();
        let env = WizardEnvironment {
            poe2_filter_dirs: vec![poe2_dir.clone()],
            existing_filters: vec![existing_filter.clone()],
            existing_custom_sounds: vec![poe2_dir.join("tink.wav")],
            client_log_paths: vec![],
            audio_sources: vec!["auto".into()],
        };
        let mut plan = WizardPlan::from_env_and_config(&env, &base);
        plan.detection = WizardDetectionChoice::Ultrasonic;
        plan.filter_action = WizardFilterAction::PatchAndWatermarkFilter;

        let report = execute_wizard_plan(&plan, &base, &cfg_path).unwrap();
        assert_eq!(report.sounds_written.len(), 6);
        assert_eq!(report.watermarked_sounds.len(), 1);
        assert_eq!(report.dsp_total_count, 7);
        assert_eq!(report.dsp_verified_count, 7);
        assert_eq!(report.patched_blocks, 2);
        assert!(report.warnings.is_empty());

        let patched_path = report.filter_written.unwrap();
        assert_eq!(
            patched_path,
            poe2_dir.join("NeverSink_Strict_PathOfButtplug2.filter")
        );
        let patched_txt = fs::read_to_string(&patched_path).unwrap();
        assert!(patched_txt.contains(r#"CustomAlertSound "tink_jackpot_pob2.wav" 300"#));
        assert!(patched_txt.contains(r#"CustomAlertSound "5uniques.wav" 250"#));
        assert!(poe2_dir.join("tink_jackpot_pob2.wav").exists());
        assert!(poe2_dir.join("5uniques.wav").exists());

        let saved = load_config(&cfg_path).unwrap();
        assert_eq!(saved.audio.mode, SoundMode::Ultrasonic);
        assert!(saved.audio.dual_band);
    }

    #[test]
    fn executes_screen_only_and_skip_plans_cleanly() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let poe2_dir = dir.path().join("poe2");
        let base = AppConfig::default();
        let env = WizardEnvironment {
            poe2_filter_dirs: vec![poe2_dir.clone()],
            ..Default::default()
        };

        let mut plan = WizardPlan::from_env_and_config(&env, &base);
        plan.detection = WizardDetectionChoice::ScreenOnly;
        plan.ensure_valid_filter_action();
        assert_eq!(plan.filter_action, WizardFilterAction::StarterFilter);

        let report = execute_wizard_plan(&plan, &base, &cfg_path).unwrap();
        assert!(report.sounds_written.is_empty());
        assert_eq!(report.dsp_total_count, 0);
        let fpath = report.filter_written.unwrap();
        let txt = fs::read_to_string(&fpath).unwrap();
        assert!(txt.contains("SetBorderColor 255 8 96 255"));
        assert!(!txt.contains("    CustomAlertSound "));
        assert!(report.applied_config.screen.enabled);

        // Skip plan writes config only without touching filter or sounds.
        plan.filter_action = WizardFilterAction::Skip;
        let skip_report = execute_wizard_plan(&plan, &base, &cfg_path).unwrap();
        assert!(skip_report.sounds_written.is_empty());
        assert!(skip_report.filter_written.is_none());
    }

    #[test]
    fn classic_wizard_yes_mode_executes_non_interactively() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let poe2_dir = dir.path().join("poe2");

        let report = run_classic_wizard(
            &cfg_path,
            AppConfig::default(),
            true,
            Some(poe2_dir.clone()),
            Some(WizardDetectionChoice::Ultrasonic),
            Some(ServerMode::Embedded),
        )
        .unwrap();
        assert!(cfg_path.exists());
        assert_eq!(report.applied_config.server_mode, ServerMode::Embedded);
        assert!(report.next_steps.iter().any(|s| s.contains("pair")));
        assert_eq!(report.sounds_written.len(), 6);
        assert_eq!(report.dsp_verified_count, 6);
        assert!(poe2_dir.join("PathOfButtplug2.filter").exists());
    }

    #[test]
    fn sanitizes_sound_subdir_and_rejects_non_ws_intiface_url() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let base = AppConfig::default();
        let mut plan = WizardPlan::from_env_and_config(&WizardEnvironment::default(), &base);
        plan.sound_subdir = r"..\pob2\.\custom/".into();
        assert_eq!(plan.clean_sound_subdir(), "pob2/custom");

        plan.intiface_url = "http://127.0.0.1:12345".into();
        let err = execute_wizard_plan(&plan, &base, &cfg_path).unwrap_err();
        assert!(err.to_string().contains("ws://"));
        assert!(!cfg_path.exists());
    }

    #[test]
    fn startup_overrides_preserve_screen_only_and_poe2_dir_and_expand_tilde() {
        let dir = tempdir().unwrap();
        let custom_dir = dir.path().join("MyPoe2");
        fs::create_dir_all(&custom_dir).unwrap();
        let existing = custom_dir.join("NeverSink.filter");
        fs::write(&existing, "Show\n    PlayAlertSound 6 300\n").unwrap();

        let base = AppConfig::default();
        let mut plan = WizardPlan::from_env_and_config(&WizardEnvironment::default(), &base);
        assert!(plan.uses_staging_fallback);

        plan.apply_overrides(&WizardStartupOverrides {
            mode: Some(WizardDetectionChoice::ScreenOnly),
            poe2_dir: Some(custom_dir.clone()),
            server_mode: Some(ServerMode::Embedded),
        });
        assert_eq!(plan.server_mode, ServerMode::Embedded);
        assert_eq!(plan.detection, WizardDetectionChoice::ScreenOnly);
        assert_eq!(plan.target_filter_dir, custom_dir);
        assert!(!plan.uses_staging_fallback);
        assert_eq!(plan.existing_filters, vec![existing]);
        assert_eq!(plan.filter_action, WizardFilterAction::StarterFilter);

        // Effective summary reflects Ultrasonic when PatchAndWatermarkFilter is active even if Step 1 was Audible.
        plan.detection = WizardDetectionChoice::Audible;
        plan.filter_action = WizardFilterAction::PatchAndWatermarkFilter;
        assert_eq!(plan.effective_sound_mode(), SoundMode::Ultrasonic);
        assert!(plan.effective_detection_summary().contains("Ultrasonic"));

        if let Some(home) = dirs::home_dir() {
            assert_eq!(expand_tilde_path("~/PoE2"), home.join("PoE2"));
            assert_eq!(expand_tilde_path("~"), home);
        }
    }

    #[test]
    fn poe2_dir_override_with_existing_filter_upgrades_action_to_patch_and_atomic_save() {
        let dir = tempdir().unwrap();
        let custom_dir = dir.path().join("MyPoe2");
        fs::create_dir_all(&custom_dir).unwrap();
        let existing = custom_dir.join("NeverSink.filter");
        fs::write(&existing, "Show\n    PlayAlertSound 6 300\n").unwrap();

        let base = AppConfig::default();
        let mut plan = WizardPlan::from_env_and_config(&WizardEnvironment::default(), &base);
        assert_eq!(plan.filter_action, WizardFilterAction::StarterFilter);

        plan.apply_overrides(&WizardStartupOverrides {
            mode: Some(WizardDetectionChoice::Ultrasonic),
            poe2_dir: Some(custom_dir.clone()),
            server_mode: Some(ServerMode::Embedded),
        });
        assert_eq!(plan.filter_action, WizardFilterAction::PatchExistingFilter);
        assert_eq!(plan.existing_filters, vec![existing]);

        let cfg_path = dir.path().join("config.toml");
        let report = execute_wizard_plan(&plan, &base, &cfg_path).unwrap();
        assert_eq!(
            report.filter_written,
            Some(custom_dir.join("NeverSink_PathOfButtplug2.filter"))
        );
        assert_eq!(report.patched_blocks, 1);
        assert!(cfg_path.exists());

        // If filter directory creation fails (path points to a regular file), config.toml must NOT be created.
        let blocker = dir.path().join("not_a_dir");
        fs::write(&blocker, "file").unwrap();
        let cfg_path_fail = dir.path().join("should_not_exist.toml");
        let mut bad_plan = WizardPlan::from_env_and_config(&WizardEnvironment::default(), &base);
        bad_plan.target_filter_dir = blocker;
        bad_plan.filter_action = WizardFilterAction::StarterFilter;
        assert!(execute_wizard_plan(&bad_plan, &base, &cfg_path_fail).is_err());
        assert!(!cfg_path_fail.exists());
    }

    #[test]
    fn sounds_only_plan_installs_in_poe2_root_with_filterblade_custom_sound_instructions() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let poe2_dir = dir.path().join("poe2");
        let base = AppConfig::default();

        let env = WizardEnvironment {
            poe2_filter_dirs: vec![poe2_dir.clone()],
            ..Default::default()
        };
        let mut plan = WizardPlan::from_env_and_config(&env, &base);
        plan.detection = WizardDetectionChoice::Audible;
        plan.filter_action = WizardFilterAction::SoundsOnly;

        let report = execute_wizard_plan(&plan, &base, &cfg_path).unwrap();
        assert_eq!(report.sounds_written.len(), 6);
        assert!(report.filter_written.is_none());
        assert!(poe2_dir.join("1trash.wav").exists());
        assert!(poe2_dir.join("6jackpot.wav").exists());
        assert!(
            report
                .next_steps
                .iter()
                .any(|s| s.contains("FilterBlade") && s.contains("Custom Sounds")),
            "expected FilterBlade Custom Sounds instructions in next_steps: {:?}",
            report.next_steps
        );
        assert!(
            report
                .next_steps
                .iter()
                .any(|s| s.contains("1trash.wav") && s.contains("6jackpot.wav")),
            "expected generated WAV filenames in next_steps: {:?}",
            report.next_steps
        );
    }
}
