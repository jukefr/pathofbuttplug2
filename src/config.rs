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
    #[serde(default = "default_true")]
    pub enabled: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ServerMode {
    /// Connect to an external Intiface Central / Buttplug WebSocket server (ws://...).
    #[default]
    External,
    /// Run a built-in Buttplug v4 server inside pathofbuttplug2 (no external Intiface required).
    Embedded,
}

impl ServerMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::External => "external",
            Self::Embedded => "embedded",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::External => "External Intiface Central",
            Self::Embedded => "Built-in Buttplug Server",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::External => "External Intiface",
            Self::Embedded => "Built-in Server",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::External => Self::Embedded,
            Self::Embedded => Self::External,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddedServerConfig {
    /// Enable Bluetooth LE device discovery & control (BlueZ on Linux, WinRT on Windows).
    #[serde(default = "default_true")]
    pub bluetooth_le: bool,
    /// Enable WebSocket Device Server for WiFi/DIY toys (ESP32/TCode/OSR/etc.).
    #[serde(default)]
    pub websocket_devices: bool,
    /// TCP port for WebSocket Device Server when `websocket_devices` is enabled.
    #[serde(default = "default_device_websocket_port")]
    pub device_websocket_port: u16,
    /// Listen on all interfaces (0.0.0.0) for WebSocket devices instead of localhost (127.0.0.1).
    #[serde(default)]
    pub websocket_listen_all: bool,
    /// Expose a built-in simulated vibrator for offline pipeline testing without physical hardware.
    #[serde(default)]
    pub simulated_device: bool,
    /// Optional custom Buttplug v5 base device-config JSON path (overrides built-in device database).
    #[serde(default)]
    pub device_config_path: Option<PathBuf>,
    /// Optional custom Buttplug user-device-config JSON path (per-device overrides/extensions).
    #[serde(default)]
    pub user_device_config_path: Option<PathBuf>,
}

fn default_device_websocket_port() -> u16 {
    54817
}

impl Default for EmbeddedServerConfig {
    fn default() -> Self {
        Self {
            bluetooth_le: true,
            websocket_devices: false,
            device_websocket_port: default_device_websocket_port(),
            websocket_listen_all: false,
            simulated_device: false,
            device_config_path: None,
            user_device_config_path: None,
        }
    }
}

impl EmbeddedServerConfig {
    pub fn enabled_transports(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.bluetooth_le {
            out.push("bluetooth-le".to_string());
        }
        if self.websocket_devices {
            let bind = if self.websocket_listen_all {
                "0.0.0.0"
            } else {
                "127.0.0.1"
            };
            out.push(format!(
                "websocket-devices({bind}:{})",
                self.device_websocket_port
            ));
        }
        if self.simulated_device {
            out.push("simulated".to_string());
        }
        out
    }

    pub fn has_any_transport(&self) -> bool {
        self.bluetooth_le || self.websocket_devices || self.simulated_device
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopConfig {
    /// Closing the desktop window hides it to the system tray while keeping the daemon running.
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    /// Start hidden in the system tray without immediately opening the dashboard window.
    #[serde(default)]
    pub start_minimized: bool,
    /// Show the taskbar / system tray icon when running the desktop app.
    #[serde(default = "default_true")]
    pub show_tray_icon: bool,
    /// Automatically check GitHub Releases for updates when the desktop app starts.
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            minimize_to_tray: true,
            start_minimized: false,
            show_tray_icon: true,
            check_updates_on_startup: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub server_mode: ServerMode,
    #[serde(default = "default_intiface_url")]
    pub intiface_url: String,
    #[serde(default = "default_http_port")]
    pub http_port: u16,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub embedded: EmbeddedServerConfig,
    #[serde(default)]
    pub desktop: DesktopConfig,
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
            server_mode: ServerMode::External,
            intiface_url: default_intiface_url(),
            http_port: default_http_port(),
            device_name: None,
            theme: default_theme(),
            embedded: EmbeddedServerConfig::default(),
            desktop: DesktopConfig::default(),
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
            enabled: true,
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
            enabled: true,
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
            enabled: true,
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
            enabled: true,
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
            enabled: true,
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
            enabled: true,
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
            enabled: true,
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
            enabled: true,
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
            enabled: true,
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
            enabled: true,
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

fn base_config_root() -> PathBuf {
    #[cfg(unix)]
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg);
    }

    dirs::config_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    base_config_root().join("pathofbuttplug2")
}

pub fn legacy_config_dir() -> PathBuf {
    base_config_root().join("poe2-buttplug")
}

pub fn default_config_path() -> PathBuf {
    config_dir().join("config.toml")
}

fn legacy_migration_candidates() -> Vec<PathBuf> {
    vec![
        config_dir().join("config.json"),
        legacy_config_dir().join("config.toml"),
        legacy_config_dir().join("config.json"),
    ]
}

impl AppConfig {
    pub fn normalize(&mut self) -> Result<()> {
        if self.schema_version > CONFIG_SCHEMA_VERSION {
            bail!(
                "Config schema_version {} is newer than supported version {}. Please upgrade pathofbuttplug2.",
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
        if self.embedded.device_websocket_port == 0 {
            self.embedded.device_websocket_port = default_device_websocket_port();
        }
        if self
            .embedded
            .device_config_path
            .as_ref()
            .is_some_and(|p| p.to_string_lossy().trim().is_empty())
        {
            self.embedded.device_config_path = None;
        }
        if self
            .embedded
            .user_device_config_path
            .as_ref()
            .is_some_and(|p| p.to_string_lossy().trim().is_empty())
        {
            self.embedded.user_device_config_path = None;
        }
        if self
            .device_name
            .as_deref()
            .is_some_and(|s| s.trim().is_empty())
        {
            self.device_name = None;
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

        // Clamp step intensities, sanitize durations, and bound total step count.
        for tier in self.tiers.values_mut() {
            tier.priority = tier.priority.clamp(1, 20);
            if tier.cooldown_ms == 0 {
                tier.cooldown_ms = 500;
            }
            tier.cooldown_ms = tier.cooldown_ms.min(300_000);
            if tier.steps.len() > crate::vibes::MAX_PATTERN_STEPS {
                tier.steps.truncate(crate::vibes::MAX_PATTERN_STEPS);
            }
            for step in &mut tier.steps {
                if !step.intensity.is_finite() {
                    step.intensity = 0.25;
                }
                step.intensity = step.intensity.clamp(0.0, 1.0);
                if step.duration_ms == 0 {
                    step.duration_ms = 50;
                }
                step.duration_ms = step.duration_ms.clamp(10, 10_000);
                step.pause_ms = step.pause_ms.min(10_000);
            }
        }
        Ok(())
    }

    pub fn loot_tier_names() -> &'static [&'static str] {
        &["trash", "normal", "magic", "rare", "unique", "jackpot"]
    }
}

/// Validate that an Intiface Central WebSocket URL is a well-formed `ws://` or `wss://` endpoint.
pub fn validate_intiface_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Intiface URL cannot be empty (expected ws:// or wss://)");
    }
    let parsed = url::Url::parse(trimmed)
        .with_context(|| format!("Invalid Intiface WebSocket URL '{trimmed}'"))?;
    if !matches!(parsed.scheme(), "ws" | "wss") {
        bail!("Intiface URL must start with ws:// or wss:// (got '{trimmed}')");
    }
    if parsed.host_str().is_none() {
        bail!("Intiface URL is missing a host (got '{trimmed}')");
    }
    Ok(trimmed.to_string())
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
                enabled: true,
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
                || obj.contains_key("server_mode")
                || obj.contains_key("embedded")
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

fn read_config_file(path: &Path) -> Result<AppConfig> {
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
    Ok(cfg)
}

fn load_config_with_fallbacks(
    path: &Path,
    fallbacks: &[PathBuf],
    persist_if_missing: bool,
) -> Result<(AppConfig, bool)> {
    if path.exists() {
        return Ok((read_config_file(path)?, true));
    }

    for legacy_path in fallbacks {
        if legacy_path.exists() {
            let cfg = read_config_file(legacy_path)?;
            if persist_if_missing {
                save_config(&cfg, path)?;
            }
            return Ok((cfg, true));
        }
    }

    let mut cfg = AppConfig::default();
    cfg.normalize()?;
    if persist_if_missing {
        save_config(&cfg, path)?;
    }
    Ok((cfg, false))
}

/// Load an existing config (reading legacy `poe2-buttplug` or JSON configs if applicable),
/// or return defaults WITHOUT writing to disk.
pub fn load_config_without_creating(path: &Path) -> Result<(AppConfig, bool)> {
    let fallbacks = if path == default_config_path() {
        legacy_migration_candidates()
    } else {
        Vec::new()
    };
    load_config_with_fallbacks(path, &fallbacks, false)
}

pub fn load_config(path: &Path) -> Result<AppConfig> {
    let fallbacks = if path == default_config_path() {
        legacy_migration_candidates()
    } else {
        Vec::new()
    };
    let (cfg, _) = load_config_with_fallbacks(path, &fallbacks, true)?;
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

    #[test]
    fn existing_v023_toml_without_tier_enabled_defaults_to_enabled_true() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("v023.toml");
        fs::write(
            &path,
            r#"
schema_version = 1
intiface_url = "ws://127.0.0.1:12345"

[tiers.jackpot]
label = "My Jackpot"
priority = 10
cooldown_ms = 700
steps = [{ intensity = 0.9, duration_ms = 120, pause_ms = 20 }]
"#,
        )
        .unwrap();

        let cfg = load_config(&path).unwrap();
        assert!(cfg.tiers["jackpot"].enabled);
        assert_eq!(cfg.tiers["jackpot"].label, "My Jackpot");
        assert_eq!(cfg.tiers["jackpot"].cooldown_ms, 700);
    }

    #[test]
    fn load_config_without_creating_detects_first_launch_cleanly() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("fresh.toml");
        let (cfg, existed) = load_config_without_creating(&path).unwrap();
        assert!(!existed);
        assert!(!path.exists());
        assert!(cfg.tiers["jackpot"].enabled);

        save_config(&cfg, &path).unwrap();
        let (_cfg2, existed2) = load_config_without_creating(&path).unwrap();
        assert!(existed2);
    }

    #[test]
    fn clamps_extreme_priority_duration_and_pause() {
        let mut cfg = AppConfig::default();
        let tier = cfg.tiers.get_mut("rare").unwrap();
        tier.priority = 0;
        tier.cooldown_ms = 999_999;
        tier.steps[0].duration_ms = 999_999;
        tier.steps[0].pause_ms = 999_999;

        cfg.normalize().unwrap();
        let tier = &cfg.tiers["rare"];
        assert_eq!(tier.priority, 1);
        assert_eq!(tier.cooldown_ms, 300_000);
        assert_eq!(tier.steps[0].duration_ms, 10_000);
        assert_eq!(tier.steps[0].pause_ms, 10_000);
    }

    #[test]
    fn validates_intiface_url_and_caps_excessive_pattern_steps() {
        assert!(validate_intiface_url("ws://127.0.0.1:12345").is_ok());
        assert!(validate_intiface_url("wss://example.com:443/buttplug").is_ok());
        assert!(validate_intiface_url("").is_err());
        assert!(validate_intiface_url("http://127.0.0.1:12345").is_err());
        assert!(validate_intiface_url("ws://").is_err());

        let mut cfg = AppConfig::default();
        cfg.tiers.get_mut("rare").unwrap().steps = vec![
            HapticStep {
                intensity: 0.5,
                duration_ms: 100,
                pause_ms: 20,
            };
            40
        ];
        cfg.normalize().unwrap();
        assert_eq!(
            cfg.tiers["rare"].steps.len(),
            crate::vibes::MAX_PATTERN_STEPS
        );
    }

    #[test]
    fn migrates_legacy_poe2_buttplug_config_into_pathofbuttplug2_path() {
        let dir = tempdir().unwrap();
        let new_path = dir.path().join("pathofbuttplug2").join("config.toml");
        let old_toml = dir.path().join("poe2-buttplug").join("config.toml");
        fs::create_dir_all(old_toml.parent().unwrap()).unwrap();
        fs::write(
            &old_toml,
            r#"
schema_version = 1
intiface_url = "ws://127.0.0.1:54321"
theme = "tokyo-night"
"#,
        )
        .unwrap();

        let fallbacks = vec![old_toml.clone()];
        let (cfg_ro, existed_ro) =
            load_config_with_fallbacks(&new_path, &fallbacks, false).unwrap();
        assert!(existed_ro);
        assert_eq!(cfg_ro.intiface_url, "ws://127.0.0.1:54321");
        assert_eq!(cfg_ro.theme, "tokyo-night");
        assert!(!new_path.exists(), "read-only load must not write to disk");

        let (cfg_rw, existed_rw) = load_config_with_fallbacks(&new_path, &fallbacks, true).unwrap();
        assert!(existed_rw);
        assert_eq!(cfg_rw.intiface_url, "ws://127.0.0.1:54321");
        assert!(new_path.exists(), "persisting load migrates to new path");
    }

    #[test]
    fn embedded_server_config_roundtrips_and_normalizes_defaults() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("embedded.toml");

        let mut cfg = AppConfig::default();
        assert_eq!(cfg.server_mode, ServerMode::External);
        assert!(cfg.embedded.bluetooth_le);
        assert!(!cfg.embedded.websocket_devices);
        assert!(!cfg.embedded.simulated_device);
        assert_eq!(cfg.embedded.device_websocket_port, 54817);

        cfg.server_mode = ServerMode::Embedded;
        cfg.embedded.websocket_devices = true;
        cfg.embedded.device_websocket_port = 0;
        cfg.embedded.device_config_path = Some(PathBuf::from(""));
        cfg.device_name = Some("   ".into());
        cfg.normalize().unwrap();

        assert_eq!(cfg.embedded.device_websocket_port, 54817);
        assert!(cfg.embedded.device_config_path.is_none());
        assert!(cfg.device_name.is_none());

        save_config(&cfg, &path).unwrap();
        let reloaded = load_config(&path).unwrap();
        assert_eq!(reloaded.server_mode, ServerMode::Embedded);
        assert!(reloaded.embedded.bluetooth_le);
        assert!(reloaded.embedded.websocket_devices);
        assert_eq!(reloaded.embedded.device_websocket_port, 54817);
    }

    #[test]
    fn desktop_config_defaults_and_roundtrips_cleanly() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.toml");

        // Legacy TOML without [desktop] section gets sensible defaults.
        fs::write(&path, "schema_version = 1\ntheme = \"tokyo-night\"\n").unwrap();
        let loaded = load_config(&path).unwrap();
        assert!(loaded.desktop.minimize_to_tray);
        assert!(!loaded.desktop.start_minimized);
        assert!(loaded.desktop.show_tray_icon);
        assert!(loaded.desktop.check_updates_on_startup);

        let mut updated = loaded;
        updated.desktop.minimize_to_tray = false;
        updated.desktop.start_minimized = true;
        updated.desktop.show_tray_icon = false;
        updated.desktop.check_updates_on_startup = false;
        save_config(&updated, &path).unwrap();

        let reloaded = load_config(&path).unwrap();
        assert_eq!(reloaded.desktop, updated.desktop);
    }
}
