use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SoundMode {
    #[default]
    Audible,
    Ultrasonic,
    Legacy,
}

impl SoundMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Audible => "audible",
            Self::Ultrasonic => "ultrasonic",
            Self::Legacy => "legacy",
        }
    }

    pub fn cycle_next(self) -> Self {
        match self {
            Self::Audible => Self::Ultrasonic,
            Self::Ultrasonic => Self::Legacy,
            Self::Legacy => Self::Audible,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HapticStep {
    pub intensity: f64,
    pub duration_ms: u64,
    #[serde(default)]
    pub pause_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToneSymbol {
    /// One frequency for legacy single-tone cues, or two simultaneous frequencies for dual-tone cues.
    pub frequencies_hz: Vec<f32>,
    #[serde(default)]
    pub duration_ms: Option<u32>,
}

impl ToneSymbol {
    pub fn single(hz: f32) -> Self {
        Self {
            frequencies_hz: vec![hz],
            duration_ms: None,
        }
    }

    pub fn dual(low_hz: f32, high_hz: f32) -> Self {
        Self {
            frequencies_hz: vec![low_hz, high_hz],
            duration_ms: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioSignature {
    pub tones: Vec<ToneSymbol>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenColorRule {
    pub border_rgb: [u8; 3],
    pub bg_rgb: [u8; 3],
    #[serde(default = "default_color_tolerance")]
    pub tolerance: u8,
    #[serde(default = "default_min_box_width")]
    pub min_width: u32,
    #[serde(default = "default_min_box_height")]
    pub min_height: u32,
}

fn default_color_tolerance() -> u8 {
    14
}

fn default_min_box_width() -> u32 {
    48
}

fn default_min_box_height() -> u32 {
    16
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierProfile {
    pub label: String,
    #[serde(default = "default_priority")]
    pub priority: u8,
    pub cooldown_ms: u64,
    pub steps: Vec<HapticStep>,
    #[serde(default)]
    pub audio: Option<AudioSignature>,
    #[serde(default)]
    pub ultrasonic: Option<AudioSignature>,
    #[serde(default)]
    pub screen_color: Option<ScreenColorRule>,
}

fn default_priority() -> u8 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioConfig {
    /// Capture source: "auto" (prefer PoE2 app stream when supported, else default monitor),
    /// "default" (system default output loopback), "process:<name>", or a specific source name.
    #[serde(default = "default_audio_source")]
    pub source: String,
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
    #[serde(default = "default_min_rms")]
    pub min_rms: f32,
    /// Minimum local peak-to-guard-band SNR power ratio (linear).
    #[serde(default = "default_min_snr_ratio")]
    pub min_snr_ratio: f32,
    /// Active tone detection mode: audible, ultrasonic, or legacy.
    #[serde(default)]
    pub mode: SoundMode,
    /// Also listen for ultrasonic cues while in audible mode (great for mixed filter setups).
    #[serde(default = "default_true")]
    pub dual_band: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            source: default_audio_source(),
            sample_rate: default_sample_rate(),
            min_rms: default_min_rms(),
            min_snr_ratio: default_min_snr_ratio(),
            mode: SoundMode::Audible,
            dual_band: true,
        }
    }
}

fn default_audio_source() -> String {
    "auto".to_string()
}

fn default_sample_rate() -> u32 {
    48_000
}

fn default_min_rms() -> f32 {
    0.0025
}

fn default_min_snr_ratio() -> f32 {
    6.5
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogWatcherConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Explicit path to PoE2 Client.txt. If None, auto-discovered.
    #[serde(default)]
    pub client_log_path: Option<PathBuf>,
    #[serde(default = "default_true")]
    pub on_death: bool,
    #[serde(default = "default_true")]
    pub on_level_up: bool,
    #[serde(default)]
    pub on_whisper: bool,
    #[serde(default)]
    pub on_area_entered: bool,
}

impl Default for LogWatcherConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            client_log_path: None,
            on_death: true,
            on_level_up: true,
            on_whisper: false,
            on_area_entered: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenDetectorConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_screen_interval_ms")]
    pub interval_ms: u64,
}

impl Default for ScreenDetectorConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_ms: default_screen_interval_ms(),
        }
    }
}

fn default_screen_interval_ms() -> u64 {
    250
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafetyConfig {
    #[serde(default = "default_max_intensity")]
    pub max_intensity: f64,
    #[serde(default = "default_intensity_scale")]
    pub intensity_scale: f64,
    #[serde(default = "default_true")]
    pub preempt_higher_priority: bool,
}

impl Default for SafetyConfig {
    fn default() -> Self {
        Self {
            max_intensity: default_max_intensity(),
            intensity_scale: default_intensity_scale(),
            preempt_higher_priority: true,
        }
    }
}

fn default_max_intensity() -> f64 {
    1.0
}

fn default_intensity_scale() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_intiface_url")]
    pub intiface_url: String,
    #[serde(default = "default_http_port")]
    pub http_port: u16,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub safety: SafetyConfig,
    #[serde(default)]
    pub audio: AudioConfig,
    #[serde(default)]
    pub log_watcher: LogWatcherConfig,
    #[serde(default)]
    pub screen: ScreenDetectorConfig,
    #[serde(default = "default_tiers")]
    pub tiers: BTreeMap<String, TierProfile>,
}

fn default_schema_version() -> u32 {
    CONFIG_SCHEMA_VERSION
}

fn default_intiface_url() -> String {
    "ws://127.0.0.1:12345".to_string()
}

fn default_http_port() -> u16 {
    36401
}

fn default_theme() -> String {
    "adaptive".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            intiface_url: default_intiface_url(),
            http_port: default_http_port(),
            device_name: None,
            theme: default_theme(),
            safety: SafetyConfig::default(),
            audio: AudioConfig::default(),
            log_watcher: LogWatcherConfig::default(),
            screen: ScreenDetectorConfig::default(),
            tiers: default_tiers(),
        }
    }
}

/// Audible dual-tone frequency banks: >= 300 Hz spacing, no harmonic collisions.
/// Low row: 1700, 2000, 2300 Hz | High row: 2750, 3100, 3550 Hz.
pub fn default_audible_signature(tier: &str) -> Option<AudioSignature> {
    let a = ToneSymbol::dual(1700.0, 2750.0);
    let b = ToneSymbol::dual(2000.0, 2750.0);
    let c = ToneSymbol::dual(2300.0, 2750.0);
    let d = ToneSymbol::dual(1700.0, 3100.0);
    let e = ToneSymbol::dual(2000.0, 3100.0);
    let f = ToneSymbol::dual(2300.0, 3100.0);
    let g = ToneSymbol::dual(1700.0, 3550.0);
    let h = ToneSymbol::dual(2000.0, 3550.0);
    let i = ToneSymbol::dual(2300.0, 3550.0);

    let tones = match tier {
        "trash" => vec![a, b],
        "normal" => vec![b, e],
        "magic" => vec![c, f],
        "rare" => vec![d, h, f],
        "unique" => vec![e, g, i],
        "jackpot" => vec![d, f, h, i],
        _ => return None,
    };
    Some(AudioSignature { tones })
}

/// Ultrasonic stealth dual-tone bank (16.3 - 19.0 kHz, >= 450 Hz spacing, lossless in WAV).
pub fn default_ultrasonic_signature(tier: &str) -> Option<AudioSignature> {
    let a = ToneSymbol::dual(16300.0, 17900.0);
    let b = ToneSymbol::dual(16750.0, 17900.0);
    let c = ToneSymbol::dual(17200.0, 17900.0);
    let d = ToneSymbol::dual(16300.0, 18450.0);
    let e = ToneSymbol::dual(16750.0, 18450.0);
    let f = ToneSymbol::dual(17200.0, 18450.0);
    let g = ToneSymbol::dual(16300.0, 19000.0);
    let h = ToneSymbol::dual(16750.0, 19000.0);
    let i = ToneSymbol::dual(17200.0, 19000.0);

    let tones = match tier {
        "trash" => vec![a, b],
        "normal" => vec![b, e],
        "magic" => vec![c, f],
        "rare" => vec![d, h, f],
        "unique" => vec![e, g, i],
        "jackpot" => vec![d, f, h, i],
        _ => return None,
    };
    Some(AudioSignature { tones })
}

/// Legacy v0.1 single-tone sequences preserved for backwards compatibility.
pub fn legacy_signature(tier: &str) -> Option<AudioSignature> {
    let freqs: &[f32] = match tier {
        "trash" => &[1800.0, 2000.0, 1800.0],
        "normal" => &[1900.0, 2100.0, 2300.0],
        "magic" => &[2000.0, 2200.0, 2000.0, 2400.0],
        "rare" => &[2100.0, 2400.0, 2100.0],
        "unique" => &[2200.0, 2500.0, 2800.0, 2500.0],
        "jackpot" => &[2200.0, 2500.0, 2800.0, 3100.0],
        _ => return None,
    };
    Some(AudioSignature {
        tones: freqs.iter().copied().map(ToneSymbol::single).collect(),
    })
}

pub fn default_screen_color(tier: &str) -> Option<ScreenColorRule> {
    let (border_rgb, bg_rgb) = match tier {
        "trash" => ([132, 244, 196], [16, 42, 34]),
        "normal" => ([252, 224, 16], [42, 34, 8]),
        "magic" => ([32, 180, 252], [12, 30, 56]),
        "rare" => ([252, 128, 16], [48, 22, 8]),
        "unique" => ([248, 36, 232], [54, 12, 48]),
        "jackpot" => ([255, 8, 96], [250, 248, 244]),
        _ => return None,
    };
    Some(ScreenColorRule {
        border_rgb,
        bg_rgb,
        tolerance: default_color_tolerance(),
        min_width: default_min_box_width(),
        min_height: default_min_box_height(),
    })
}

pub fn default_tiers() -> BTreeMap<String, TierProfile> {
    let mut tiers = BTreeMap::new();
    tiers.insert(
        "trash".into(),
        TierProfile {
            label: "Maybe Valuable".into(),
            priority: 1,
            cooldown_ms: 1600,
            steps: vec![HapticStep {
                intensity: 0.14,
                duration_ms: 100,
                pause_ms: 0,
            }],
            audio: default_audible_signature("trash"),
            ultrasonic: default_ultrasonic_signature("trash"),
            screen_color: default_screen_color("trash"),
        },
    );
    tiers.insert(
        "normal".into(),
        TierProfile {
            label: "Currency".into(),
            priority: 2,
            cooldown_ms: 1400,
            steps: vec![HapticStep {
                intensity: 0.24,
                duration_ms: 115,
                pause_ms: 0,
            }],
            audio: default_audible_signature("normal"),
            ultrasonic: default_ultrasonic_signature("normal"),
            screen_color: default_screen_color("normal"),
        },
    );
    tiers.insert(
        "magic".into(),
        TierProfile {
            label: "Magic".into(),
            priority: 3,
            cooldown_ms: 1200,
            steps: vec![
                HapticStep {
                    intensity: 0.26,
                    duration_ms: 95,
                    pause_ms: 40,
                },
                HapticStep {
                    intensity: 0.34,
                    duration_ms: 90,
                    pause_ms: 0,
                },
            ],
            audio: default_audible_signature("magic"),
            ultrasonic: default_ultrasonic_signature("magic"),
            screen_color: default_screen_color("magic"),
        },
    );
    tiers.insert(
        "rare".into(),
        TierProfile {
            label: "Rare / Maps".into(),
            priority: 4,
            cooldown_ms: 1000,
            steps: vec![
                HapticStep {
                    intensity: 0.34,
                    duration_ms: 95,
                    pause_ms: 35,
                },
                HapticStep {
                    intensity: 0.45,
                    duration_ms: 95,
                    pause_ms: 40,
                },
                HapticStep {
                    intensity: 0.56,
                    duration_ms: 110,
                    pause_ms: 0,
                },
            ],
            audio: default_audible_signature("rare"),
            ultrasonic: default_ultrasonic_signature("rare"),
            screen_color: default_screen_color("rare"),
        },
    );
    tiers.insert(
        "unique".into(),
        TierProfile {
            label: "Unique".into(),
            priority: 6,
            cooldown_ms: 900,
            steps: vec![
                HapticStep {
                    intensity: 0.52,
                    duration_ms: 90,
                    pause_ms: 35,
                },
                HapticStep {
                    intensity: 0.68,
                    duration_ms: 95,
                    pause_ms: 35,
                },
                HapticStep {
                    intensity: 0.84,
                    duration_ms: 105,
                    pause_ms: 45,
                },
                HapticStep {
                    intensity: 0.62,
                    duration_ms: 120,
                    pause_ms: 0,
                },
            ],
            audio: default_audible_signature("unique"),
            ultrasonic: default_ultrasonic_signature("unique"),
            screen_color: default_screen_color("unique"),
        },
    );
    tiers.insert(
        "jackpot".into(),
        TierProfile {
            label: "Jackpot".into(),
            priority: 10,
            cooldown_ms: 800,
            steps: vec![
                HapticStep {
                    intensity: 0.82,
                    duration_ms: 90,
                    pause_ms: 25,
                },
                HapticStep {
                    intensity: 1.0,
                    duration_ms: 95,
                    pause_ms: 25,
                },
                HapticStep {
                    intensity: 1.0,
                    duration_ms: 120,
                    pause_ms: 35,
                },
                HapticStep {
                    intensity: 0.9,
                    duration_ms: 140,
                    pause_ms: 45,
                },
                HapticStep {
                    intensity: 1.0,
                    duration_ms: 180,
                    pause_ms: 0,
                },
            ],
            audio: default_audible_signature("jackpot"),
            ultrasonic: default_ultrasonic_signature("jackpot"),
            screen_color: default_screen_color("jackpot"),
        },
    );
    // Optional Client.txt game event tiers (no audio signature, triggered by Client.txt watcher)
    tiers.insert(
        "death".into(),
        TierProfile {
            label: "Player Death".into(),
            priority: 7,
            cooldown_ms: 2000,
            steps: vec![
                HapticStep {
                    intensity: 0.75,
                    duration_ms: 260,
                    pause_ms: 90,
                },
                HapticStep {
                    intensity: 0.4,
                    duration_ms: 220,
                    pause_ms: 0,
                },
            ],
            audio: None,
            ultrasonic: None,
            screen_color: None,
        },
    );
    tiers.insert(
        "level_up".into(),
        TierProfile {
            label: "Level Up".into(),
            priority: 8,
            cooldown_ms: 2000,
            steps: vec![
                HapticStep {
                    intensity: 0.4,
                    duration_ms: 85,
                    pause_ms: 30,
                },
                HapticStep {
                    intensity: 0.65,
                    duration_ms: 95,
                    pause_ms: 30,
                },
                HapticStep {
                    intensity: 0.9,
                    duration_ms: 150,
                    pause_ms: 0,
                },
            ],
            audio: None,
            ultrasonic: None,
            screen_color: None,
        },
    );
    tiers.insert(
        "whisper".into(),
        TierProfile {
            label: "Whisper".into(),
            priority: 3,
            cooldown_ms: 2500,
            steps: vec![
                HapticStep {
                    intensity: 0.3,
                    duration_ms: 70,
                    pause_ms: 50,
                },
                HapticStep {
                    intensity: 0.3,
                    duration_ms: 70,
                    pause_ms: 0,
                },
            ],
            audio: None,
            ultrasonic: None,
            screen_color: None,
        },
    );
    tiers.insert(
        "area_entered".into(),
        TierProfile {
            label: "Area Entered".into(),
            priority: 1,
            cooldown_ms: 3000,
            steps: vec![HapticStep {
                intensity: 0.18,
                duration_ms: 80,
                pause_ms: 0,
            }],
            audio: None,
            ultrasonic: None,
            screen_color: None,
        },
    );
    tiers
}

pub fn config_dir() -> PathBuf {
    #[cfg(unix)]
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("poe2-buttplug");
    }

    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("poe2-buttplug")
}

pub fn default_config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn legacy_json_config_path() -> PathBuf {
    config_dir().join("config.json")
}

impl AppConfig {
    pub fn normalize(&mut self) -> Result<()> {
        if self.schema_version > CONFIG_SCHEMA_VERSION {
            bail!(
                "Config schema_version {} is newer than supported version {}. Please upgrade poe2-buttplug.",
                self.schema_version,
                CONFIG_SCHEMA_VERSION
            );
        }
        self.schema_version = CONFIG_SCHEMA_VERSION;
        if self.intiface_url.trim().is_empty() {
            self.intiface_url = default_intiface_url();
        }
        if self.http_port == 0 {
            self.http_port = default_http_port();
        }
        if self.audio.source.trim().is_empty() {
            self.audio.source = default_audio_source();
        }
        if self.audio.sample_rate < 8_000 {
            self.audio.sample_rate = default_sample_rate();
        }
        if !self.audio.min_rms.is_finite() {
            self.audio.min_rms = default_min_rms();
        }
        if !self.audio.min_snr_ratio.is_finite() {
            self.audio.min_snr_ratio = default_min_snr_ratio();
        }
        if !self.safety.max_intensity.is_finite() {
            self.safety.max_intensity = default_max_intensity();
        }
        if !self.safety.intensity_scale.is_finite() {
            self.safety.intensity_scale = default_intensity_scale();
        }
        self.audio.min_rms = self.audio.min_rms.clamp(0.0001, 0.5);
        self.audio.min_snr_ratio = self.audio.min_snr_ratio.clamp(1.5, 100.0);
        self.safety.max_intensity = self.safety.max_intensity.clamp(0.05, 1.0);
        self.safety.intensity_scale = self.safety.intensity_scale.clamp(0.05, 2.0);
        self.screen.interval_ms = self.screen.interval_ms.clamp(100, 5_000);

        // Merge any missing default tiers while preserving user overrides.
        let defaults = default_tiers();
        for (name, default_tier) in defaults {
            self.tiers.entry(name).or_insert(default_tier);
        }

        // Clamp step intensities and sanitize durations.
        for tier in self.tiers.values_mut() {
            if tier.cooldown_ms == 0 {
                tier.cooldown_ms = 500;
            }
            for step in &mut tier.steps {
                if !step.intensity.is_finite() {
                    step.intensity = 0.25;
                }
                step.intensity = step.intensity.clamp(0.0, 1.0);
                if step.duration_ms == 0 {
                    step.duration_ms = 50;
                }
            }
        }
        Ok(())
    }

    pub fn loot_tier_names() -> &'static [&'static str] {
        &["trash", "normal", "magic", "rare", "unique", "jackpot"]
    }
}

/// Legacy v0.1 TypeScript JSON config format for transparent migration.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyJsonConfig {
    intiface_url: Option<String>,
    http_port: Option<u16>,
    device_name: Option<String>,
    audio_source: Option<String>,
    tiers: Option<BTreeMap<String, LegacyJsonTier>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyJsonTier {
    label: Option<String>,
    cooldown_ms: Option<u64>,
    steps: Option<Vec<LegacyJsonStep>>,
    audio: Option<LegacyJsonAudio>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyJsonStep {
    intensity: f64,
    duration_ms: u64,
    pause_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyJsonAudio {
    tones: Vec<LegacyJsonTone>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyJsonTone {
    frequency_hz: f32,
    duration_ms: Option<u32>,
}

fn migrate_legacy_json(text: &str) -> Result<AppConfig> {
    let legacy: LegacyJsonConfig =
        serde_json::from_str(text).context("Failed to parse legacy JSON config")?;
    let mut cfg = AppConfig::default();
    if let Some(url) = legacy.intiface_url
        && !url.trim().is_empty()
    {
        cfg.intiface_url = url;
    }
    if let Some(port) = legacy.http_port
        && port > 0
    {
        cfg.http_port = port;
    }
    if let Some(dev) = legacy.device_name
        && !dev.trim().is_empty()
    {
        cfg.device_name = Some(dev);
    }
    if let Some(src) = legacy.audio_source
        && !src.trim().is_empty()
    {
        cfg.audio.source = src;
    }
    if let Some(legacy_tiers) = legacy.tiers {
        let mut saw_custom_legacy_audio = false;
        for (name, lt) in legacy_tiers {
            let key = name.trim().to_lowercase();
            let entry = cfg.tiers.entry(key.clone()).or_insert_with(|| TierProfile {
                label: key.clone(),
                priority: 2,
                cooldown_ms: 1000,
                steps: vec![HapticStep {
                    intensity: 0.3,
                    duration_ms: 100,
                    pause_ms: 0,
                }],
                audio: None,
                ultrasonic: None,
                screen_color: None,
            });
            if let Some(label) = lt.label
                && !label.trim().is_empty()
            {
                entry.label = label;
            }
            if let Some(cd) = lt.cooldown_ms
                && cd > 0
            {
                entry.cooldown_ms = cd;
            }
            if let Some(steps) = lt.steps
                && !steps.is_empty()
            {
                entry.steps = steps
                    .into_iter()
                    .map(|s| HapticStep {
                        intensity: s.intensity.clamp(0.0, 1.0),
                        duration_ms: s.duration_ms.max(10),
                        pause_ms: s.pause_ms.unwrap_or(0),
                    })
                    .collect();
            }
            if let Some(audio) = lt.audio
                && !audio.tones.is_empty()
            {
                saw_custom_legacy_audio = true;
                entry.audio = Some(AudioSignature {
                    tones: audio
                        .tones
                        .into_iter()
                        .filter(|t| t.frequency_hz.is_finite() && t.frequency_hz > 0.0)
                        .map(|t| ToneSymbol {
                            frequencies_hz: vec![t.frequency_hz],
                            duration_ms: t.duration_ms,
                        })
                        .collect(),
                });
            }
        }
        if saw_custom_legacy_audio {
            cfg.audio.mode = SoundMode::Legacy;
        }
    }
    cfg.normalize()?;
    Ok(cfg)
}

fn parse_json_config(text: &str) -> Result<AppConfig> {
    let val: serde_json::Value =
        serde_json::from_str(text).context("Failed to parse JSON config")?;
    let is_v2 = val
        .as_object()
        .map(|obj| {
            obj.contains_key("schema_version")
                || obj.contains_key("intiface_url")
                || obj.contains_key("safety")
                || obj.contains_key("log_watcher")
        })
        .unwrap_or(false);

    if is_v2 {
        let mut cfg: AppConfig =
            serde_json::from_value(val).context("Failed to parse JSON AppConfig")?;
        cfg.normalize()?;
        Ok(cfg)
    } else {
        migrate_legacy_json(text)
    }
}

pub fn load_config(path: &Path) -> Result<AppConfig> {
    if path.exists() {
        let text = fs::read_to_string(path)
            .with_context(|| format!("Failed to read config at {}", path.display()))?;
        let mut cfg = if path.extension().and_then(|e| e.to_str()) == Some("json")
            || text.trim_start().starts_with('{')
        {
            parse_json_config(&text)?
        } else {
            toml::from_str::<AppConfig>(&text)
                .with_context(|| format!("Failed to parse TOML config at {}", path.display()))?
        };
        cfg.normalize()?;
        return Ok(cfg);
    }

    // Transparent migration from default legacy ~/.config/poe2-buttplug/config.json if present.
    if path == default_config_path() {
        let legacy_path = legacy_json_config_path();
        if legacy_path.exists() {
            let text = fs::read_to_string(&legacy_path).with_context(|| {
                format!("Failed to read legacy config at {}", legacy_path.display())
            })?;
            let cfg = migrate_legacy_json(&text)?;
            save_config(&cfg, path)?;
            return Ok(cfg);
        }
    }

    let mut cfg = AppConfig::default();
    cfg.normalize()?;
    save_config(&cfg, path)?;
    Ok(cfg)
}

pub fn save_config(config: &AppConfig, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create config directory {}", parent.display()))?;
    }

    let serialized = if path.extension().and_then(|e| e.to_str()) == Some("json") {
        format!(
            "{}\n",
            serde_json::to_string_pretty(config).context("Failed to serialize config as JSON")?
        )
    } else {
        toml::to_string_pretty(config).context("Failed to serialize config as TOML")?
    };

    // Atomic write via temp file + rename in same directory.
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.toml");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp.{}", std::process::id()));
    fs::write(&tmp_path, serialized)
        .with_context(|| format!("Failed to write temporary config {}", tmp_path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
    }

    // On Windows fs::rename fails if target exists; remove-then-rename fallback handles it cleanly.
    if let Err(rename_err) = fs::rename(&tmp_path, path) {
        #[cfg(windows)]
        {
            let _ = fs::remove_file(path);
            fs::rename(&tmp_path, path).with_context(|| {
                format!(
                    "Failed to replace config {}: {}",
                    path.display(),
                    rename_err
                )
            })?;
        }
        #[cfg(not(windows))]
        {
            let _ = fs::remove_file(&tmp_path);
            return Err(rename_err).with_context(|| {
                format!(
                    "Failed to atomically move {} to {}",
                    tmp_path.display(),
                    path.display()
                )
            });
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn default_config_creates_and_roundtrips_toml() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");

        let cfg = load_config(&path).unwrap();
        assert_eq!(cfg.http_port, 36401);
        assert_eq!(cfg.intiface_url, "ws://127.0.0.1:12345");
        assert!(path.exists());
        assert!(cfg.tiers.contains_key("jackpot"));
        assert!(cfg.tiers.contains_key("unique"));

        let reloaded = load_config(&path).unwrap();
        assert_eq!(cfg, reloaded);
    }

    #[test]
    fn rejects_unknown_future_schema_version() {
        let mut cfg = AppConfig {
            schema_version: CONFIG_SCHEMA_VERSION + 99,
            ..Default::default()
        };
        let err = cfg.normalize().unwrap_err();
        assert!(err.to_string().contains("newer than supported version"));
    }

    #[test]
    fn migrates_legacy_json_and_preserves_audio_source() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(
            &path,
            r#"{
              "intifaceUrl": "ws://127.0.0.1:22222",
              "httpPort": 4000,
              "audioSource": "alsa_output.pci.monitor",
              "deviceName": "Lovense",
              "tiers": {
                "rare": {
                  "label": "Rare+",
                  "cooldownMs": 2222,
                  "steps": [{ "intensity": 0.5, "durationMs": 50 }]
                }
              }
            }"#,
        )
        .unwrap();

        let cfg = load_config(&path).unwrap();
        assert_eq!(cfg.intiface_url, "ws://127.0.0.1:22222");
        assert_eq!(cfg.http_port, 4000);
        assert_eq!(cfg.audio.source, "alsa_output.pci.monitor");
        assert_eq!(cfg.device_name.as_deref(), Some("Lovense"));
        assert_eq!(cfg.tiers["rare"].label, "Rare+");
        assert_eq!(cfg.tiers["rare"].cooldown_ms, 2222);
        assert!(cfg.tiers.contains_key("unique"));
    }

    #[test]
    fn json_config_path_creates_and_reloads_without_bricking() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("custom.json");

        let first = load_config(&path).unwrap();
        assert!(path.exists());
        let second = load_config(&path).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn normalizes_nan_and_infinite_floats_safely() {
        let mut cfg = AppConfig::default();
        cfg.audio.min_rms = f32::NAN;
        cfg.audio.min_snr_ratio = f32::INFINITY;
        cfg.safety.max_intensity = f64::NAN;
        cfg.safety.intensity_scale = f64::NEG_INFINITY;
        cfg.tiers.get_mut("jackpot").unwrap().steps[0].intensity = f64::NAN;

        cfg.normalize().unwrap();
        assert!(cfg.audio.min_rms.is_finite());
        assert!(cfg.audio.min_snr_ratio.is_finite());
        assert!(cfg.safety.max_intensity.is_finite());
        assert!(cfg.safety.intensity_scale.is_finite());
        assert!(cfg.tiers["jackpot"].steps[0].intensity.is_finite());
    }

    #[test]
    fn audible_and_ultrasonic_patterns_have_no_suffix_collisions() {
        let names = AppConfig::loot_tier_names();
        for kind in ["audible", "ultrasonic"] {
            let sigs: Vec<(&str, Vec<Vec<u32>>)> = names
                .iter()
                .map(|&name| {
                    let sig = if kind == "audible" {
                        default_audible_signature(name).unwrap()
                    } else {
                        default_ultrasonic_signature(name).unwrap()
                    };
                    let seq = sig
                        .tones
                        .into_iter()
                        .map(|s| s.frequencies_hz.into_iter().map(|f| f as u32).collect())
                        .collect();
                    (name, seq)
                })
                .collect();

            for (i, (n1, s1)) in sigs.iter().enumerate() {
                for (j, (n2, s2)) in sigs.iter().enumerate() {
                    if i == j {
                        continue;
                    }
                    assert!(
                        !s1.ends_with(s2),
                        "{kind}: pattern {n1} ends with {n2} which causes false collisions"
                    );
                }
            }
        }
    }
}
