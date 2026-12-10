use crate::audio_capture::CaptureStatus;
use crate::config::{
    AppConfig, HapticStep, SafetyConfig, ServerMode, save_config, validate_intiface_url,
};
use crate::dsp::SignalTelemetry;
use crate::intiface::{
    BluetoothAdapterProbe, BridgeStatus, HapticBridge, probe_bluetooth_adapters,
};
use crate::service::{HistoryEntry, LootEvent, LootHapticsService, LootHapticsState};
use crate::theme::{THEME_NAMES, Theme, next_theme, resolve_theme};
use crate::updater::{UpdateInfo, parse_changelog_bullets, truncate_end};
use crate::vibes::{
    MAX_PATTERN_STEPS, VIBRATION_PRESETS, VibrationFeel, format_pattern_sparkline,
    matching_preset_index, ordered_tier_keys, parse_intensity_value, pattern_effective_peak,
    pattern_total_ms, reset_tier_to_default,
};
use crate::wizard::{
    WizardEnvironment, WizardExecutionReport, WizardFilterAction, WizardPlan,
    WizardStartupOverrides, detect_wizard_environment, execute_wizard_plan, expand_tilde_path,
};
use anyhow::Result;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, EventStream, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, KeyboardEnhancementFlags, MouseEventKind, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures_util::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use std::io::{self, Stdout};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::watch;
use tokio::time::{Duration, interval};

static FULLSCREEN_ACTIVE: AtomicBool = AtomicBool::new(false);
static KITTY_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn is_fullscreen_active() -> bool {
    FULLSCREEN_ACTIVE.load(Ordering::Relaxed)
}

struct TerminalGuard {
    kitty_pushed: bool,
}

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let kitty_pushed = should_enable_kitty_protocol()
            && execute!(
                stdout,
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )
            .is_ok();
        KITTY_ACTIVE.store(kitty_pushed, Ordering::Relaxed);
        FULLSCREEN_ACTIVE.store(true, Ordering::Relaxed);
        Ok(Self { kitty_pushed })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        FULLSCREEN_ACTIVE.store(false, Ordering::Relaxed);
        let mut stdout = io::stdout();
        if self.kitty_pushed {
            KITTY_ACTIVE.store(false, Ordering::Relaxed);
            let _ = execute!(stdout, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(stdout, DisableMouseCapture, LeaveAlternateScreen);
        let _ = disable_raw_mode();
    }
}

fn should_enable_kitty_protocol() -> bool {
    #[cfg(windows)]
    {
        false
    }
    #[cfg(not(windows))]
    {
        let term = std::env::var("TERM").unwrap_or_default();
        !matches!(term.as_str(), "" | "dumb" | "linux" | "vt100")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModalState {
    None,
    Config,
    Devices,
    Wizard,
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    Vibrations,
    Detectors,
}

impl SettingsTab {
    fn next(self) -> Self {
        match self {
            Self::General => Self::Vibrations,
            Self::Vibrations => Self::Detectors,
            Self::Detectors => Self::General,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::General => Self::Detectors,
            Self::Vibrations => Self::General,
            Self::Detectors => Self::Vibrations,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GeneralField {
    Theme,
    ServerMode,
    IntifaceUrl,
    DeviceName,
    EmbeddedBluetooth,
    EmbeddedWebsocket,
    EmbeddedSimulated,
    AudioSource,
    AudioMode,
    DualBand,
    VibrationFeel,
    MaxIntensity,
    IntensityScale,
    PreemptHigher,
}

const GENERAL_FIELDS: &[GeneralField] = &[
    GeneralField::Theme,
    GeneralField::ServerMode,
    GeneralField::IntifaceUrl,
    GeneralField::DeviceName,
    GeneralField::EmbeddedBluetooth,
    GeneralField::EmbeddedWebsocket,
    GeneralField::EmbeddedSimulated,
    GeneralField::AudioSource,
    GeneralField::AudioMode,
    GeneralField::DualBand,
    GeneralField::VibrationFeel,
    GeneralField::MaxIntensity,
    GeneralField::IntensityScale,
    GeneralField::PreemptHigher,
];

impl GeneralField {
    fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::ServerMode => "Haptic Server Mode",
            Self::IntifaceUrl => "Intiface URL",
            Self::DeviceName => "Preferred Device",
            Self::EmbeddedBluetooth => "Built-in: Bluetooth LE",
            Self::EmbeddedWebsocket => "Built-in: WiFi/WS Devices",
            Self::EmbeddedSimulated => "Built-in: Simulated Toy",
            Self::AudioSource => "Audio Source",
            Self::AudioMode => "Audio Mode",
            Self::DualBand => "Dual-Band (Audible + Ultra)",
            Self::VibrationFeel => "Vibration Feel",
            Self::MaxIntensity => "Max Intensity Cap",
            Self::IntensityScale => "Intensity Scale",
            Self::PreemptHigher => "Preempt Higher Priority",
        }
    }

    fn is_text(self) -> bool {
        matches!(
            self,
            Self::IntifaceUrl | Self::DeviceName | Self::AudioSource
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetectorField {
    LogWatcher,
    ClientLogPath,
    OnDeath,
    OnLevelUp,
    OnWhisper,
    OnAreaEntered,
    ScreenDetector,
    ScreenInterval,
    MinRms,
    MinSnr,
}

const DETECTOR_FIELDS: &[DetectorField] = &[
    DetectorField::LogWatcher,
    DetectorField::ClientLogPath,
    DetectorField::OnDeath,
    DetectorField::OnLevelUp,
    DetectorField::OnWhisper,
    DetectorField::OnAreaEntered,
    DetectorField::ScreenDetector,
    DetectorField::ScreenInterval,
    DetectorField::MinRms,
    DetectorField::MinSnr,
];

impl DetectorField {
    fn label(self) -> &'static str {
        match self {
            Self::LogWatcher => "Client.txt Log Watcher",
            Self::ClientLogPath => "Client.txt Path",
            Self::OnDeath => "Log: Player Death",
            Self::OnLevelUp => "Log: Level Up",
            Self::OnWhisper => "Log: Whisper",
            Self::OnAreaEntered => "Log: Area Entered",
            Self::ScreenDetector => "Screen Label Detector",
            Self::ScreenInterval => "Screen Poll Interval",
            Self::MinRms => "Audio Min RMS",
            Self::MinSnr => "Audio Min SNR Ratio",
        }
    }

    fn is_text(self) -> bool {
        matches!(
            self,
            Self::ClientLogPath | Self::ScreenInterval | Self::MinRms | Self::MinSnr
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepColumn {
    Intensity,
    Duration,
    Pause,
}

impl StepColumn {
    fn next(self) -> Self {
        match self {
            Self::Intensity => Self::Duration,
            Self::Duration => Self::Pause,
            Self::Pause => Self::Intensity,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::Intensity => Self::Pause,
            Self::Duration => Self::Intensity,
            Self::Pause => Self::Duration,
        }
    }
}

/// Interactive state for editing per-tier vibration patterns inside Settings -> Vibrations.
#[derive(Debug, Clone)]
struct VibrationEditorState {
    tier_selected: usize,
    editing_tier: Option<String>,
    detail_row: usize, // 0=Enabled, 1=Priority, 2=Cooldown, 3=Preset, 4..=Steps
    step_col: StepColumn,
    preset_idx: usize,
}

impl Default for VibrationEditorState {
    fn default() -> Self {
        Self {
            tier_selected: 0,
            editing_tier: None,
            detail_row: 0,
            step_col: StepColumn::Intensity,
            preset_idx: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardStep {
    Detection,
    FilterSounds,
    Vibrations,
    Review,
    Running,
    Complete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardRow {
    DetectionMode,
    AudioSource,
    LogWatcher,
    FilterAction,
    FilterDir,
    ExistingFilter,
    SoundSubdir,
    VerifyDsp,
    Feel,
    MaxIntensity,
    IntensityScale,
    PreemptHigher,
    ServerMode,
    IntifaceUrl,
    Theme,
}

impl WizardRow {
    fn is_text(self) -> bool {
        matches!(
            self,
            Self::FilterDir | Self::SoundSubdir | Self::IntifaceUrl
        )
    }
}

#[derive(Debug, Clone)]
struct WizardModalState {
    step: WizardStep,
    selected_row: usize,
    env: WizardEnvironment,
    plan: WizardPlan,
    editing_text: bool,
    edit_buffer: String,
    report: Option<WizardExecutionReport>,
    error: Option<String>,
}

impl WizardModalState {
    fn new_with_overrides(
        mut env: WizardEnvironment,
        config: &AppConfig,
        overrides: &WizardStartupOverrides,
    ) -> Self {
        // Ensure any custom configured audio source stays reachable when cycling Step 1.
        let cur_src = config.audio.source.trim();
        if !cur_src.is_empty() && !env.audio_sources.iter().any(|s| s == cur_src) {
            env.audio_sources.push(cur_src.to_string());
        }
        let mut plan = WizardPlan::from_env_and_config(&env, config);
        plan.apply_overrides(overrides);
        Self {
            step: WizardStep::Detection,
            selected_row: 0,
            env,
            plan,
            editing_text: false,
            edit_buffer: String::new(),
            report: None,
            error: None,
        }
    }

    fn rows_for_step(&self) -> Vec<WizardRow> {
        match self.step {
            WizardStep::Detection => vec![
                WizardRow::DetectionMode,
                WizardRow::AudioSource,
                WizardRow::LogWatcher,
            ],
            WizardStep::FilterSounds => {
                let mut rows = vec![WizardRow::FilterAction, WizardRow::FilterDir];
                if matches!(
                    self.plan.filter_action,
                    WizardFilterAction::PatchExistingFilter
                        | WizardFilterAction::PatchAndWatermarkFilter
                ) && !self.plan.existing_filters.is_empty()
                {
                    rows.push(WizardRow::ExistingFilter);
                }
                if self.plan.detection.uses_audio_cues()
                    && self.plan.filter_action != WizardFilterAction::Skip
                {
                    rows.push(WizardRow::SoundSubdir);
                    rows.push(WizardRow::VerifyDsp);
                }
                rows
            }
            WizardStep::Vibrations => {
                let mut rows = vec![
                    WizardRow::Feel,
                    WizardRow::MaxIntensity,
                    WizardRow::IntensityScale,
                    WizardRow::PreemptHigher,
                    WizardRow::ServerMode,
                    WizardRow::Theme,
                ];
                if self.plan.server_mode == ServerMode::External {
                    rows.push(WizardRow::IntifaceUrl);
                }
                rows
            }
            WizardStep::Review | WizardStep::Running | WizardStep::Complete => Vec::new(),
        }
    }

    fn clamp_selection(&mut self) {
        let len = self.rows_for_step().len();
        if len == 0 {
            self.selected_row = 0;
        } else if self.selected_row >= len {
            self.selected_row = len - 1;
        }
    }
}

pub struct TuiState {
    pub config: AppConfig,
    pub original_config: AppConfig,
    pub bridge_status: BridgeStatus,
    pub service_state: LootHapticsState,
    pub capture_status: CaptureStatus,
    pub telemetry: SignalTelemetry,
    pub log_watcher_path: Option<String>,
    pub screen_error: Option<String>,
    pub http_port: Option<u16>,
    pub history: Vec<HistoryEntry>,
    pub scroll_from_bottom: usize,
    pub status_notice: Option<String>,
    pub modal_notice: Option<(String, bool)>, // (message, is_error) shown inside active modal
    pub update_info: Option<UpdateInfo>,
    pub update_installing: bool,
    pub is_first_run: bool,
    wizard_loading: bool,
    modal: ModalState,
    settings_tab: SettingsTab,
    general_selected: usize,
    detector_selected: usize,
    device_selected: usize,
    bt_probe: Option<BluetoothAdapterProbe>,
    vibe_editor: VibrationEditorState,
    wizard: Option<WizardModalState>,
    editing_text: bool,
    edit_buffer: String,
    update_button_idx: usize, // 0 = Update now, 1 = Later
}

impl TuiState {
    pub fn new(
        config: AppConfig,
        capture_status: CaptureStatus,
        log_watcher_path: Option<String>,
        http_port: Option<u16>,
        initial_notice: Option<String>,
    ) -> Self {
        Self {
            original_config: config.clone(),
            config,
            bridge_status: BridgeStatus::default(),
            service_state: LootHapticsState::default(),
            capture_status,
            telemetry: SignalTelemetry::default(),
            log_watcher_path,
            screen_error: None,
            http_port,
            history: Vec::new(),
            scroll_from_bottom: 0,
            status_notice: initial_notice,
            modal_notice: None,
            update_info: None,
            update_installing: false,
            is_first_run: false,
            wizard_loading: false,
            modal: ModalState::None,
            settings_tab: SettingsTab::General,
            general_selected: 0,
            detector_selected: 0,
            device_selected: 0,
            bt_probe: None,
            vibe_editor: VibrationEditorState::default(),
            wizard: None,
            editing_text: false,
            edit_buffer: String::new(),
            update_button_idx: 0,
        }
    }

    fn set_modal_notice(&mut self, msg: impl Into<String>, is_error: bool) {
        let text = msg.into();
        self.status_notice = Some(text.clone());
        self.modal_notice = Some((text, is_error));
    }

    fn open_settings(&mut self, tab: SettingsTab) {
        self.original_config = self.config.clone();
        self.settings_tab = tab;
        self.vibe_editor.editing_tier = None;
        self.editing_text = false;
        self.edit_buffer.clear();
        self.modal_notice = None;
        self.modal = ModalState::Config;
    }

    fn open_devices_modal(&mut self) {
        self.editing_text = false;
        self.edit_buffer.clear();
        self.modal_notice = None;
        self.device_selected = self
            .bridge_status
            .device_details
            .iter()
            .position(|d| d.selected)
            .unwrap_or(0);
        self.modal = ModalState::Devices;
    }

    pub fn open_wizard_with_env(&mut self, env: WizardEnvironment) {
        self.open_wizard_with_env_and_overrides(env, &WizardStartupOverrides::default());
    }

    pub fn open_wizard_with_env_and_overrides(
        &mut self,
        env: WizardEnvironment,
        overrides: &WizardStartupOverrides,
    ) {
        self.original_config = self.config.clone();
        self.editing_text = false;
        self.edit_buffer.clear();
        self.modal_notice = None;
        self.wizard = Some(WizardModalState::new_with_overrides(
            env,
            &self.config,
            overrides,
        ));
        self.modal = ModalState::Wizard;
    }

    fn theme(&self) -> Theme {
        resolve_theme(&self.config.theme)
    }

    fn general_field_value(&self, field: GeneralField) -> String {
        match field {
            GeneralField::Theme => self.config.theme.clone(),
            GeneralField::ServerMode => self.config.server_mode.label().to_string(),
            GeneralField::IntifaceUrl => self.config.intiface_url.clone(),
            GeneralField::DeviceName => self
                .config
                .device_name
                .clone()
                .unwrap_or_else(|| "(first available)".into()),
            GeneralField::EmbeddedBluetooth => bool_label(self.config.embedded.bluetooth_le).into(),
            GeneralField::EmbeddedWebsocket => {
                if self.config.embedded.websocket_devices {
                    format!("on (:{})", self.config.embedded.device_websocket_port)
                } else {
                    "off".into()
                }
            }
            GeneralField::EmbeddedSimulated => {
                bool_label(self.config.embedded.simulated_device).into()
            }
            GeneralField::AudioSource => self.config.audio.source.clone(),
            GeneralField::AudioMode => self.config.audio.mode.as_str().to_string(),
            GeneralField::DualBand => bool_label(self.config.audio.dual_band).into(),
            GeneralField::VibrationFeel => VibrationFeel::detect(&self.config.safety)
                .label()
                .to_string(),
            GeneralField::MaxIntensity => format!(
                "{}%",
                (self.config.safety.max_intensity * 100.0).round() as u32
            ),
            GeneralField::IntensityScale => format!(
                "{}%",
                (self.config.safety.intensity_scale * 100.0).round() as u32
            ),
            GeneralField::PreemptHigher => {
                bool_label(self.config.safety.preempt_higher_priority).into()
            }
        }
    }

    fn cycle_general_field(&mut self, field: GeneralField, forward: bool) {
        match field {
            GeneralField::Theme => {
                self.config.theme = cycle_theme_name(&self.config.theme, forward).to_string();
            }
            GeneralField::ServerMode => {
                self.config.server_mode = self.config.server_mode.toggle();
            }
            GeneralField::EmbeddedBluetooth => {
                self.config.embedded.bluetooth_le = !self.config.embedded.bluetooth_le;
            }
            GeneralField::EmbeddedWebsocket => {
                self.config.embedded.websocket_devices = !self.config.embedded.websocket_devices;
            }
            GeneralField::EmbeddedSimulated => {
                self.config.embedded.simulated_device = !self.config.embedded.simulated_device;
            }
            GeneralField::AudioMode => {
                self.config.audio.mode = if forward {
                    self.config.audio.mode.cycle_next()
                } else {
                    self.config.audio.mode.cycle_next().cycle_next()
                };
            }
            GeneralField::DualBand => {
                self.config.audio.dual_band = !self.config.audio.dual_band;
            }
            GeneralField::VibrationFeel => {
                let cur = VibrationFeel::detect(&self.config.safety);
                let next = if forward {
                    cur.cycle_next()
                } else {
                    cur.cycle_prev()
                };
                next.apply(&mut self.config.safety);
            }
            GeneralField::MaxIntensity => {
                let delta = if forward { 0.05 } else { -0.05 };
                self.config.safety.max_intensity =
                    (((self.config.safety.max_intensity + delta) * 20.0).round() / 20.0)
                        .clamp(0.05, 1.0);
            }
            GeneralField::IntensityScale => {
                let delta = if forward { 0.05 } else { -0.05 };
                self.config.safety.intensity_scale =
                    (((self.config.safety.intensity_scale + delta) * 20.0).round() / 20.0)
                        .clamp(0.10, 2.0);
            }
            GeneralField::PreemptHigher => {
                self.config.safety.preempt_higher_priority =
                    !self.config.safety.preempt_higher_priority;
            }
            _ => {}
        }
    }

    fn begin_general_text_edit(&mut self, field: GeneralField) {
        self.edit_buffer = match field {
            GeneralField::IntifaceUrl => self.config.intiface_url.clone(),
            GeneralField::DeviceName => self.config.device_name.clone().unwrap_or_default(),
            GeneralField::AudioSource => self.config.audio.source.clone(),
            _ => String::new(),
        };
        self.editing_text = true;
    }

    fn commit_general_text_edit(&mut self, field: GeneralField) {
        let trimmed = self.edit_buffer.trim().to_string();
        match field {
            GeneralField::IntifaceUrl if !trimmed.is_empty() => {
                self.config.intiface_url = trimmed;
            }
            GeneralField::DeviceName => {
                self.config.device_name = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
            }
            GeneralField::AudioSource if !trimmed.is_empty() => {
                self.config.audio.source = trimmed;
            }
            _ => {}
        }
        self.editing_text = false;
        self.edit_buffer.clear();
    }

    fn detector_field_value(&self, field: DetectorField) -> String {
        match field {
            DetectorField::LogWatcher => bool_label(self.config.log_watcher.enabled).into(),
            DetectorField::ClientLogPath => self
                .config
                .log_watcher
                .client_log_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(auto-detect)".into()),
            DetectorField::OnDeath => bool_label(self.config.log_watcher.on_death).into(),
            DetectorField::OnLevelUp => bool_label(self.config.log_watcher.on_level_up).into(),
            DetectorField::OnWhisper => bool_label(self.config.log_watcher.on_whisper).into(),
            DetectorField::OnAreaEntered => {
                bool_label(self.config.log_watcher.on_area_entered).into()
            }
            DetectorField::ScreenDetector => bool_label(self.config.screen.enabled).into(),
            DetectorField::ScreenInterval => format!("{} ms", self.config.screen.interval_ms),
            DetectorField::MinRms => format!("{:.4}", self.config.audio.min_rms),
            DetectorField::MinSnr => format!("{:.1}x", self.config.audio.min_snr_ratio),
        }
    }

    fn cycle_detector_field(&mut self, field: DetectorField, forward: bool) {
        match field {
            DetectorField::LogWatcher => {
                self.config.log_watcher.enabled = !self.config.log_watcher.enabled;
            }
            DetectorField::OnDeath => {
                self.config.log_watcher.on_death = !self.config.log_watcher.on_death;
            }
            DetectorField::OnLevelUp => {
                self.config.log_watcher.on_level_up = !self.config.log_watcher.on_level_up;
            }
            DetectorField::OnWhisper => {
                self.config.log_watcher.on_whisper = !self.config.log_watcher.on_whisper;
            }
            DetectorField::OnAreaEntered => {
                self.config.log_watcher.on_area_entered = !self.config.log_watcher.on_area_entered;
            }
            DetectorField::ScreenDetector => {
                self.config.screen.enabled = !self.config.screen.enabled;
            }
            DetectorField::ScreenInterval => {
                let delta: i64 = if forward { 50 } else { -50 };
                self.config.screen.interval_ms =
                    (self.config.screen.interval_ms as i64 + delta).clamp(100, 5_000) as u64;
            }
            DetectorField::MinRms => {
                let delta = if forward { 0.0005 } else { -0.0005 };
                self.config.audio.min_rms =
                    (((self.config.audio.min_rms + delta) * 10_000.0).round() / 10_000.0)
                        .clamp(0.0001, 0.5);
            }
            DetectorField::MinSnr => {
                let delta = if forward { 0.5 } else { -0.5 };
                self.config.audio.min_snr_ratio =
                    (((self.config.audio.min_snr_ratio + delta) * 10.0).round() / 10.0)
                        .clamp(1.5, 100.0);
            }
            DetectorField::ClientLogPath => {}
        }
    }

    fn begin_detector_text_edit(&mut self, field: DetectorField) {
        self.edit_buffer = match field {
            DetectorField::ClientLogPath => self
                .config
                .log_watcher
                .client_log_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            DetectorField::ScreenInterval => self.config.screen.interval_ms.to_string(),
            DetectorField::MinRms => format!("{:.4}", self.config.audio.min_rms),
            DetectorField::MinSnr => format!("{:.1}", self.config.audio.min_snr_ratio),
            _ => String::new(),
        };
        self.editing_text = true;
    }

    fn commit_detector_text_edit(&mut self, field: DetectorField) {
        let trimmed = self.edit_buffer.trim();
        match field {
            DetectorField::ClientLogPath => {
                self.config.log_watcher.client_log_path = if trimmed.is_empty() {
                    None
                } else {
                    Some(expand_tilde_path(trimmed))
                };
            }
            DetectorField::ScreenInterval => {
                if let Ok(v) = trimmed
                    .strip_suffix("ms")
                    .unwrap_or(trimmed)
                    .trim()
                    .parse::<u64>()
                {
                    self.config.screen.interval_ms = v.clamp(100, 5_000);
                }
            }
            DetectorField::MinRms => {
                if let Ok(v) = trimmed.parse::<f32>()
                    && v.is_finite()
                {
                    self.config.audio.min_rms = v.clamp(0.0001, 0.5);
                }
            }
            DetectorField::MinSnr => {
                if let Ok(v) = trimmed
                    .strip_suffix('x')
                    .unwrap_or(trimmed)
                    .trim()
                    .parse::<f32>()
                    && v.is_finite()
                {
                    self.config.audio.min_snr_ratio = v.clamp(1.5, 100.0);
                }
            }
            _ => {}
        }
        self.editing_text = false;
        self.edit_buffer.clear();
    }

    fn selected_tier_key(&self) -> Option<String> {
        let keys = ordered_tier_keys(&self.config);
        if keys.is_empty() {
            return None;
        }
        Some(keys[self.vibe_editor.tier_selected.min(keys.len() - 1)].clone())
    }

    fn apply_current_preset_to_editing_tier(&mut self) {
        let Some(tier_key) = self.vibe_editor.editing_tier.clone() else {
            return;
        };
        let preset = &VIBRATION_PRESETS[self.vibe_editor.preset_idx % VIBRATION_PRESETS.len()];
        if let Some(profile) = self.config.tiers.get_mut(&tier_key) {
            profile.steps = preset.to_steps();
        }
        self.set_modal_notice(
            format!(
                "Applied '{}' to {tier_key} ([t] test · [s] save).",
                preset.name
            ),
            false,
        );
    }

    fn adjust_tier_detail(&mut self, forward: bool) {
        let Some(tier_key) = self.vibe_editor.editing_tier.clone() else {
            return;
        };
        let row = self.vibe_editor.detail_row;
        let col = self.vibe_editor.step_col;

        if row == 3 {
            let count = VIBRATION_PRESETS.len();
            self.vibe_editor.preset_idx = if forward {
                (self.vibe_editor.preset_idx + 1) % count
            } else {
                (self.vibe_editor.preset_idx + count - 1) % count
            };
            self.apply_current_preset_to_editing_tier();
            return;
        }

        let Some(profile) = self.config.tiers.get_mut(&tier_key) else {
            return;
        };
        match row {
            0 => profile.enabled = !profile.enabled,
            1 => {
                let next = if forward {
                    profile.priority.saturating_add(1)
                } else {
                    profile.priority.saturating_sub(1)
                };
                profile.priority = next.clamp(1, 20);
            }
            2 => {
                let delta: i64 = if forward { 100 } else { -100 };
                profile.cooldown_ms =
                    (profile.cooldown_ms as i64 + delta).clamp(50, 300_000) as u64;
            }
            r if r >= 4 => {
                let step_idx = r - 4;
                if let Some(step) = profile.steps.get_mut(step_idx) {
                    match col {
                        StepColumn::Intensity => {
                            let delta = if forward { 0.05 } else { -0.05 };
                            step.intensity =
                                (((step.intensity + delta) * 20.0).round() / 20.0).clamp(0.0, 1.0);
                        }
                        StepColumn::Duration => {
                            let step_sz: i64 = if step.duration_ms >= 200 { 25 } else { 10 };
                            let delta = if forward { step_sz } else { -step_sz };
                            step.duration_ms =
                                (step.duration_ms as i64 + delta).clamp(10, 10_000) as u64;
                        }
                        StepColumn::Pause => {
                            let step_sz: i64 = if step.pause_ms >= 200 { 25 } else { 10 };
                            let delta = if forward { step_sz } else { -step_sz };
                            step.pause_ms = (step.pause_ms as i64 + delta).clamp(0, 10_000) as u64;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn begin_tier_detail_text_edit(&mut self) -> bool {
        let Some(tier_key) = self.vibe_editor.editing_tier.clone() else {
            return false;
        };
        let Some(profile) = self.config.tiers.get(&tier_key) else {
            return false;
        };
        let row = self.vibe_editor.detail_row;
        let col = self.vibe_editor.step_col;
        match row {
            1 => {
                self.edit_buffer = profile.priority.to_string();
                self.editing_text = true;
                true
            }
            2 => {
                self.edit_buffer = profile.cooldown_ms.to_string();
                self.editing_text = true;
                true
            }
            r if r >= 4 => {
                let idx = r - 4;
                if let Some(step) = profile.steps.get(idx) {
                    self.edit_buffer = match col {
                        StepColumn::Intensity => {
                            format!("{}", (step.intensity * 100.0).round() as u32)
                        }
                        StepColumn::Duration => step.duration_ms.to_string(),
                        StepColumn::Pause => step.pause_ms.to_string(),
                    };
                    self.editing_text = true;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn commit_tier_detail_text_edit(&mut self) {
        let Some(tier_key) = self.vibe_editor.editing_tier.clone() else {
            self.editing_text = false;
            self.edit_buffer.clear();
            return;
        };
        let trimmed = self.edit_buffer.trim().to_string();
        let row = self.vibe_editor.detail_row;
        let col = self.vibe_editor.step_col;
        let mut validation_error: Option<String> = None;
        if let Some(profile) = self.config.tiers.get_mut(&tier_key) {
            match row {
                1 => {
                    if let Ok(v) = trimmed.parse::<u8>()
                        && (1..=20).contains(&v)
                    {
                        profile.priority = v;
                    } else {
                        validation_error =
                            Some(format!("Invalid priority '{trimmed}' (use 1-20)."));
                    }
                }
                2 => {
                    if let Ok(v) = trimmed
                        .strip_suffix("ms")
                        .unwrap_or(&trimmed)
                        .trim()
                        .parse::<u64>()
                        && (50..=300_000).contains(&v)
                    {
                        profile.cooldown_ms = v;
                    } else {
                        validation_error =
                            Some(format!("Invalid cooldown '{trimmed}' (use 50-300000 ms)."));
                    }
                }
                r if r >= 4 => {
                    let idx = r - 4;
                    if let Some(step) = profile.steps.get_mut(idx) {
                        match col {
                            StepColumn::Intensity => {
                                // Accept 0..=100 integer percent, "75%", or 0.0..=1.0 decimal (containing '.').
                                let parsed = if trimmed.contains('.') || trimmed.ends_with('%') {
                                    parse_intensity_value(&trimmed, 1.0).ok()
                                } else if let Ok(pct) = trimmed.parse::<f64>()
                                    && pct.is_finite()
                                    && (0.0..=100.0).contains(&pct)
                                {
                                    let val = (pct / 100.0 * 1000.0).round() / 1000.0;
                                    Some(if val == 0.0 { 0.0 } else { val })
                                } else {
                                    None
                                };
                                if let Some(val) = parsed {
                                    step.intensity = val.clamp(0.0, 1.0);
                                } else {
                                    validation_error = Some(format!(
                                        "Invalid intensity '{trimmed}' (use 0-100, 75%, or 0.0-1.0)."
                                    ));
                                }
                            }
                            StepColumn::Duration => {
                                if let Ok(v) = trimmed
                                    .strip_suffix("ms")
                                    .unwrap_or(&trimmed)
                                    .trim()
                                    .parse::<u64>()
                                    && (10..=10_000).contains(&v)
                                {
                                    step.duration_ms = v;
                                } else {
                                    validation_error = Some(format!(
                                        "Invalid duration '{trimmed}' (use 10-10000 ms)."
                                    ));
                                }
                            }
                            StepColumn::Pause => {
                                if let Ok(v) = trimmed
                                    .strip_suffix("ms")
                                    .unwrap_or(&trimmed)
                                    .trim()
                                    .parse::<u64>()
                                    && v <= 10_000
                                {
                                    step.pause_ms = v;
                                } else {
                                    validation_error = Some(format!(
                                        "Invalid pause '{trimmed}' (use 0-10000 ms)."
                                    ));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(err) = validation_error {
            self.set_modal_notice(err, true);
        } else {
            self.modal_notice = None;
        }
        self.editing_text = false;
        self.edit_buffer.clear();
    }

    fn add_step_to_editing_tier(&mut self) {
        let Some(tier_key) = self.vibe_editor.editing_tier.clone() else {
            return;
        };
        let Some(profile) = self.config.tiers.get_mut(&tier_key) else {
            return;
        };
        if profile.steps.len() >= MAX_PATTERN_STEPS {
            self.set_modal_notice(format!("Maximum {MAX_PATTERN_STEPS} steps per tier."), true);
            return;
        }
        let insert_idx = if self.vibe_editor.detail_row >= 4 {
            ((self.vibe_editor.detail_row - 4) + 1).min(profile.steps.len())
        } else {
            profile.steps.len()
        };
        let template = profile
            .steps
            .get(insert_idx.saturating_sub(1))
            .cloned()
            .unwrap_or(HapticStep {
                intensity: 0.5,
                duration_ms: 100,
                pause_ms: 35,
            });
        // Give previous step a sensible pause if it had 0ms so pulses feel distinct.
        if insert_idx > 0
            && let Some(prev) = profile.steps.get_mut(insert_idx - 1)
            && prev.pause_ms == 0
        {
            prev.pause_ms = 35;
        }
        let new_step = HapticStep {
            intensity: template.intensity,
            duration_ms: template.duration_ms,
            pause_ms: if insert_idx == profile.steps.len() {
                0
            } else {
                35
            },
        };
        profile.steps.insert(insert_idx, new_step);
        self.vibe_editor.detail_row = 4 + insert_idx;
    }

    fn delete_step_from_editing_tier(&mut self) {
        let Some(tier_key) = self.vibe_editor.editing_tier.clone() else {
            return;
        };
        if self.vibe_editor.detail_row < 4 {
            return;
        }
        let Some(profile) = self.config.tiers.get_mut(&tier_key) else {
            return;
        };
        if profile.steps.len() <= 1 {
            self.set_modal_notice(
                "A tier needs at least 1 step (disable the tier instead to mute it).",
                true,
            );
            return;
        }
        let idx = (self.vibe_editor.detail_row - 4).min(profile.steps.len() - 1);
        profile.steps.remove(idx);
        let new_max = 4 + profile.steps.len() - 1;
        self.vibe_editor.detail_row = self.vibe_editor.detail_row.min(new_max);
    }
}

fn cycle_theme_name(current: &str, forward: bool) -> &'static str {
    if forward {
        next_theme(current)
    } else {
        let idx = THEME_NAMES
            .iter()
            .position(|&n| n.eq_ignore_ascii_case(current))
            .unwrap_or(0);
        THEME_NAMES[(idx + THEME_NAMES.len() - 1) % THEME_NAMES.len()]
    }
}

fn bool_label(val: bool) -> &'static str {
    if val { "enabled" } else { "disabled" }
}

pub fn render_tui(frame: &mut Frame<'_>, state: &TuiState) {
    let theme = state.theme();
    let area = frame.area();

    // Base canvas background
    let bg_block = Block::default().style(Style::default().bg(theme.bg).fg(theme.fg));
    frame.render_widget(bg_block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Calm header
            Constraint::Length(2), // Live signal & detector bar
            Constraint::Min(5),    // Scrolling event feed
            Constraint::Length(2), // Hairline + responsive footer
        ])
        .split(area);

    render_header(frame, chunks[0], state, theme);
    render_telemetry_bar(frame, chunks[1], state, theme);
    render_feed(frame, chunks[2], state, theme);
    render_footer(frame, chunks[3], state, theme);

    match state.modal {
        ModalState::None => {}
        ModalState::Config => render_config_modal(frame, area, state, theme),
        ModalState::Devices => render_devices_modal(frame, area, state, theme),
        ModalState::Wizard => render_wizard_modal(frame, area, state, theme),
        ModalState::Update => render_update_modal(frame, area, state, theme),
    }
}

fn render_header(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let srv_tag = match state.config.server_mode {
        ServerMode::Embedded => "Built-in",
        ServerMode::External => "Intiface",
    };
    let conn_span =
        if state.bridge_status.connected {
            let dev = state.bridge_status.device_name.as_deref().unwrap_or(
                if state.bridge_status.scanning {
                    "scanning..."
                } else {
                    "no device"
                },
            );
            Span::styled(
                format!("● {srv_tag} ({dev})"),
                Style::default().fg(theme.ok).add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(
                format!("○ {srv_tag} disconnected"),
                Style::default().fg(theme.warn),
            )
        };

    let mut top_spans = vec![
        Span::styled(
            format!(" Path of Buttplug 2 v{} ", env!("CARGO_PKG_VERSION")),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" · ", Style::default().fg(theme.muted)),
        conn_span,
    ];

    if let Some(upd) = &state.update_info {
        top_spans.push(Span::styled("  ", Style::default()));
        top_spans.push(Span::styled(
            format!("↑ {} · Ctrl+U", upd.latest_tag),
            Style::default().fg(theme.warn).add_modifier(Modifier::BOLD),
        ));
    }

    let sub_line = {
        let mut parts = Vec::new();
        parts.push(format!(
            "audio: {} ({})",
            state.capture_status.backend,
            if state.capture_status.active {
                state.capture_status.source.as_str()
            } else {
                "offline"
            }
        ));
        if let Some(log) = &state.log_watcher_path {
            parts.push(format!("log: {}", truncate_end(log, 28)));
        }
        if state.config.screen.enabled {
            if state.screen_error.is_some() {
                parts.push("screen: error".into());
            } else {
                parts.push("screen: active".into());
            }
        }
        if let Some(port) = state.http_port {
            parts.push(format!("http: 127.0.0.1:{port}"));
        }
        Line::from(Span::styled(
            format!(" {}", parts.join("  |  ")),
            Style::default().fg(theme.muted),
        ))
    };

    let divider = Line::from(Span::styled(
        "─".repeat(area.width as usize),
        Style::default().fg(theme.border),
    ));

    let header = Paragraph::new(vec![Line::from(top_spans), sub_line, divider]);
    frame.render_widget(header, area);
}

fn render_telemetry_bar(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let rms_norm = (state.telemetry.rms * 4.0).clamp(0.0, 1.0);
    let bar_width = 16usize;
    let filled = (rms_norm * (bar_width as f32)).round() as usize;
    let meter = format!(
        "[{}{}]",
        "█".repeat(filled),
        "░".repeat(bar_width.saturating_sub(filled))
    );

    let peak_info = match state.telemetry.peak_freq_hz {
        Some(hz) if state.telemetry.peak_snr > 1.2 => {
            format!("{hz:.0} Hz (SNR {:.1}x)", state.telemetry.peak_snr)
        }
        _ => "idle".to_string(),
    };

    let active_pill = match &state.service_state.active_tier {
        Some(tier) => Span::styled(
            format!("  ▶ VIBRATING: {tier}"),
            Style::default().fg(theme.ok).add_modifier(Modifier::BOLD),
        ),
        None => Span::styled(
            format!(
                "  cap {}%  scale {}%  ok:{} skip:{}",
                (state.config.safety.max_intensity * 100.0).round() as u32,
                (state.config.safety.intensity_scale * 100.0).round() as u32,
                state.service_state.accepted_events,
                state.service_state.rejected_events,
            ),
            Style::default().fg(theme.muted),
        ),
    };

    let line = Line::from(vec![
        Span::styled(" Signal ", Style::default().fg(theme.muted)),
        Span::styled(meter, Style::default().fg(theme.accent)),
        Span::styled(format!(" {peak_info}"), Style::default().fg(theme.fg)),
        active_pill,
    ]);

    let notice_line = if let Some(msg) = &state.status_notice {
        Line::from(Span::styled(
            format!(
                " {}",
                truncate_end(msg, area.width.saturating_sub(2) as usize)
            ),
            Style::default().fg(theme.warn),
        ))
    } else if let Some(err) = &state.capture_status.last_error {
        Line::from(Span::styled(
            format!(
                " audio note: {}",
                truncate_end(err, area.width.saturating_sub(14) as usize)
            ),
            Style::default().fg(theme.warn),
        ))
    } else if state.config.screen.enabled
        && let Some(err) = &state.screen_error
    {
        Line::from(Span::styled(
            format!(
                " screen note: {}",
                truncate_end(err, area.width.saturating_sub(15) as usize)
            ),
            Style::default().fg(theme.warn),
        ))
    } else {
        Line::from(Span::styled(
            " Test: [1-6]tiers · [d]Devices/Pair · [v]Vibes · [w]Wizard · [Space]STOP",
            Style::default().fg(theme.muted),
        ))
    };

    frame.render_widget(Paragraph::new(vec![line, notice_line]), area);
}

fn render_feed(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let visible_rows = area.height as usize;
    if state.history.is_empty() {
        let empty = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "  Waiting for Path of Exile 2 loot drops or game events...",
                Style::default().fg(theme.muted),
            )),
            Line::from(Span::styled(
                "  Press [d] to Pair/Configure Devices (Built-in Server or Intiface),",
                Style::default().fg(theme.muted),
            )),
            Line::from(Span::styled(
                "  [w] for Setup Wizard (loot filter & sounds), [v] for Vibration Editor,",
                Style::default().fg(theme.muted),
            )),
            Line::from(Span::styled(
                "  [1-6] to test tiers, [Ctrl+, / F2] for Settings, [Space] for Emergency Stop.",
                Style::default().fg(theme.muted),
            )),
        ]);
        frame.render_widget(empty, area);
        return;
    }

    let total = state.history.len();
    let max_scroll = total.saturating_sub(visible_rows);
    let offset_from_bottom = state.scroll_from_bottom.min(max_scroll);
    let end = total.saturating_sub(offset_from_bottom);
    let start = end.saturating_sub(visible_rows);

    let lines: Vec<Line<'_>> = state.history[start..end]
        .iter()
        .map(|entry| {
            let ts = entry.timestamp.format("%H:%M:%S");
            let (badge, color) = if entry.accepted {
                if entry.preempted {
                    ("⚡", theme.warn)
                } else {
                    ("▎", theme.ok)
                }
            } else {
                ("·", theme.muted)
            };
            let conf = entry
                .confidence
                .map(|c| format!(" snr:{c:.1}x"))
                .unwrap_or_default();
            let tail = match &entry.reason {
                Some(r) => format!(" ({r})"),
                None => String::new(),
            };
            Line::from(vec![
                Span::styled(format!(" {badge} "), Style::default().fg(color)),
                Span::styled(format!("{ts} "), Style::default().fg(theme.muted)),
                Span::styled(
                    format!("{:<10} ", entry.tier),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("[{:<7}] ", entry.source),
                    Style::default().fg(theme.accent),
                ),
                Span::styled(
                    format!("{}{conf}{tail}", entry.label),
                    Style::default().fg(theme.fg),
                ),
            ])
        })
        .collect();

    frame.render_widget(Paragraph::new(lines), area);
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let divider = Line::from(Span::styled(
        "─".repeat(area.width as usize),
        Style::default().fg(theme.border),
    ));

    let scroll_tag = if state.scroll_from_bottom > 0 {
        format!(" ↑{} ", state.scroll_from_bottom)
    } else {
        String::new()
    };

    let hints = if area.width >= 104 {
        format!(
            " d Devices · v Vibrations · w Wizard · Ctrl+, / F2 Settings · 1-6 Test · Space Stop · r Reconnect · q Quit{scroll_tag}"
        )
    } else if area.width >= 76 {
        format!(
            " d Pair · v Vibes · w Wizard · F2 Settings · 1-6 Test · Space Stop · q Quit{scroll_tag}"
        )
    } else {
        format!(" d Pair · v Vib · w Wiz · F2 Cfg · Spc Stop · q Quit{scroll_tag}")
    };

    let footer = Paragraph::new(vec![
        divider,
        Line::from(Span::styled(hints, Style::default().fg(theme.muted))),
    ]);
    frame.render_widget(footer, area);
}

fn render_config_modal(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let width = area.width.saturating_sub(4).clamp(44, 76).min(area.width);
    let height = area.height.saturating_sub(2).clamp(12, 21).min(area.height);
    let modal_rect = centered_rect(width, height, area);

    frame.render_widget(Clear, modal_rect);

    let title = if state.settings_tab == SettingsTab::Vibrations
        && let Some(ref tier_key) = state.vibe_editor.editing_tier
    {
        let label = state
            .config
            .tiers
            .get(tier_key)
            .map(|t| t.label.as_str())
            .unwrap_or("");
        format!(" Settings · Vibrations: {tier_key} ({label}) ")
    } else {
        " Settings (live preview) ".to_string()
    };

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(Style::default().bg(theme.bg).fg(theme.fg));
    let inner = block.inner(modal_rect);
    frame.render_widget(block, modal_rect);

    if inner.height < 5 || inner.width < 16 {
        return;
    }

    let has_notice = state.modal_notice.is_some();
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints(if has_notice {
            vec![
                Constraint::Length(1), // Tabs bar
                Constraint::Length(1), // Hairline
                Constraint::Min(3),    // Main scrollable content
                Constraint::Length(1), // Inline modal status / error notice
                Constraint::Length(1), // Hairline
                Constraint::Length(1), // Pinned footer help (always visible!)
            ]
        } else {
            vec![
                Constraint::Length(1), // Tabs bar
                Constraint::Length(1), // Hairline
                Constraint::Min(3),    // Main scrollable content
                Constraint::Length(1), // Hairline
                Constraint::Length(1), // Pinned footer help (always visible!)
            ]
        })
        .split(inner);
    let bottom_hairline_idx = if has_notice { 4 } else { 3 };
    let footer_idx = if has_notice { 5 } else { 4 };

    // Tab bar
    let tab_span = |tab: SettingsTab, text: &str| {
        if state.settings_tab == tab {
            Span::styled(
                format!(" {text} "),
                Style::default()
                    .bg(theme.selected_bg)
                    .fg(theme.selected_accent)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(format!(" {text} "), Style::default().fg(theme.muted))
        }
    };
    let tabs_line = Line::from(vec![
        Span::raw(" "),
        tab_span(SettingsTab::General, "General"),
        Span::raw(" "),
        tab_span(SettingsTab::Vibrations, "Vibrations"),
        Span::raw(" "),
        tab_span(SettingsTab::Detectors, "Detectors"),
        Span::styled("  (Tab)", Style::default().fg(theme.muted)),
    ]);
    frame.render_widget(Paragraph::new(tabs_line), sections[0]);

    let hairline = Line::from(Span::styled(
        "─".repeat(inner.width as usize),
        Style::default().fg(theme.border),
    ));
    frame.render_widget(Paragraph::new(hairline.clone()), sections[1]);
    frame.render_widget(Paragraph::new(hairline), sections[bottom_hairline_idx]);

    let inner_w = sections[2].width as usize;
    let list_h = sections[2].height as usize;

    match state.settings_tab {
        SettingsTab::General => {
            render_general_settings_body(frame, sections[2], state, theme, inner_w, list_h);
        }
        SettingsTab::Vibrations => {
            if let Some(ref tier_key) = state.vibe_editor.editing_tier {
                render_tier_detail_editor(
                    frame,
                    sections[2],
                    state,
                    tier_key,
                    theme,
                    inner_w,
                    list_h,
                );
            } else {
                render_tier_list_body(frame, sections[2], state, theme, inner_w, list_h);
            }
        }
        SettingsTab::Detectors => {
            render_detector_settings_body(frame, sections[2], state, theme, inner_w, list_h);
        }
    }

    if let Some((ref msg, is_err)) = state.modal_notice {
        let color = if is_err { theme.err } else { theme.ok };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!(
                    " {}",
                    truncate_end(msg, inner.width.saturating_sub(2) as usize)
                ),
                Style::default().fg(color),
            ))),
            sections[3],
        );
    }

    let help = if state.editing_text {
        " Enter confirm · Esc cancel edit"
    } else if state.settings_tab == SettingsTab::Vibrations {
        if state.vibe_editor.editing_tier.is_some() {
            if inner_w >= 66 {
                " ←/→ adj · Tab col · Enter type · a add · d del · t test · s save · Esc back"
            } else {
                " ←/→ Tab · a/d step · t test · s save · Esc"
            }
        } else if inner_w >= 66 {
            " ↑/↓ sel · Enter edit · Space toggle · p preset · t test · r rst · s save · Esc"
        } else {
            " Enter edit · Spc on/off · t test · s save"
        }
    } else if inner_w >= 64 {
        " ↑/↓ move · ←/→/Space cycle · Enter edit · Tab switch · s save · Esc cancel"
    } else {
        " ↑/↓ ←/→ edit · Tab · s save · Esc"
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            truncate_end(help, inner.width as usize),
            Style::default().fg(theme.muted),
        ))),
        sections[footer_idx],
    );
}

fn render_general_settings_body(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &TuiState,
    theme: Theme,
    inner_w: usize,
    list_h: usize,
) {
    let label_w = inner_w.saturating_sub(22).clamp(16, 30);
    let val_w = inner_w.saturating_sub(label_w + 2);
    let (start, end) = scroll_window(GENERAL_FIELDS.len(), state.general_selected, list_h);

    let mut lines = Vec::new();
    for (idx, &field) in GENERAL_FIELDS.iter().enumerate().take(end).skip(start) {
        let selected = idx == state.general_selected;
        let raw_val = if selected && state.editing_text {
            format!("{}▏", state.edit_buffer)
        } else {
            state.general_field_value(field)
        };
        lines.push(render_kv_row(
            field.label(),
            &raw_val,
            label_w,
            val_w,
            selected,
            theme,
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_detector_settings_body(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &TuiState,
    theme: Theme,
    inner_w: usize,
    list_h: usize,
) {
    let label_w = inner_w.saturating_sub(22).clamp(16, 28);
    let val_w = inner_w.saturating_sub(label_w + 2);
    let (start, end) = scroll_window(DETECTOR_FIELDS.len(), state.detector_selected, list_h);

    let mut lines = Vec::new();
    for (idx, &field) in DETECTOR_FIELDS.iter().enumerate().take(end).skip(start) {
        let selected = idx == state.detector_selected;
        let raw_val = if selected && state.editing_text {
            format!("{}▏", state.edit_buffer)
        } else {
            state.detector_field_value(field)
        };
        lines.push(render_kv_row(
            field.label(),
            &raw_val,
            label_w,
            val_w,
            selected,
            theme,
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_tier_list_body(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &TuiState,
    theme: Theme,
    inner_w: usize,
    list_h: usize,
) {
    let keys = ordered_tier_keys(&state.config);
    if keys.is_empty() {
        return;
    }
    let selected_idx = state.vibe_editor.tier_selected.min(keys.len() - 1);
    let (start, end) = scroll_window(keys.len(), selected_idx, list_h);

    let mut lines = Vec::new();
    for (idx, key) in keys.iter().enumerate().take(end).skip(start) {
        let Some(profile) = state.config.tiers.get(key) else {
            continue;
        };
        let selected = idx == selected_idx;
        let dot = if profile.enabled { "●" } else { "○" };
        let spark = if profile.enabled {
            format_pattern_sparkline(&profile.steps, &state.config.safety)
        } else {
            "off".to_string()
        };
        let total_ms = pattern_total_ms(&profile.steps);
        let peak_pct =
            (pattern_effective_peak(&profile.steps, &state.config.safety) * 100.0).round() as u32;

        let name_col = format!(" {dot} {:<12}", truncate_end(key, 12));
        let summary = if !profile.enabled {
            format!("disabled (cd {}ms)", profile.cooldown_ms)
        } else if inner_w >= 60 {
            format!(
                "{:<8} {:>2}st {:>4}ms peak {:>3}% cd {}ms",
                truncate_end(&spark, 8),
                profile.steps.len(),
                total_ms,
                peak_pct,
                profile.cooldown_ms
            )
        } else {
            format!(
                "{:<6} {}st {}ms {}%",
                truncate_end(&spark, 6),
                profile.steps.len(),
                total_ms,
                peak_pct
            )
        };
        let rem_w = inner_w.saturating_sub(15);
        let summary_padded = format!("{:<rem_w$}", truncate_end(&summary, rem_w));

        let (left_style, right_style) = if selected {
            (
                Style::default()
                    .bg(theme.selected_bg)
                    .fg(theme.selected_fg)
                    .add_modifier(Modifier::BOLD),
                Style::default()
                    .bg(theme.selected_bg)
                    .fg(theme.selected_accent),
            )
        } else {
            let dot_color = if profile.enabled {
                theme.fg
            } else {
                theme.muted
            };
            (
                Style::default().fg(dot_color),
                Style::default().fg(if profile.enabled {
                    theme.accent
                } else {
                    theme.muted
                }),
            )
        };

        lines.push(Line::from(vec![
            Span::styled(name_col, left_style),
            Span::styled(summary_padded, right_style),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_tier_detail_editor(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &TuiState,
    tier_key: &str,
    theme: Theme,
    inner_w: usize,
    list_h: usize,
) {
    let Some(profile) = state.config.tiers.get(tier_key) else {
        return;
    };

    let spark = format_pattern_sparkline(&profile.steps, &state.config.safety);
    let total_ms = pattern_total_ms(&profile.steps);
    let peak_pct =
        (pattern_effective_peak(&profile.steps, &state.config.safety) * 100.0).round() as u32;
    let cap_pct = (state.config.safety.max_intensity * 100.0).round() as u32;

    let preview_line = Line::from(vec![
        Span::styled(" Pattern ", Style::default().fg(theme.muted)),
        Span::styled(
            format!("{spark} "),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            truncate_end(
                &format!(
                    "{} step(s) · {total_ms}ms · eff peak {peak_pct}% (cap {cap_pct}%)",
                    profile.steps.len()
                ),
                inner_w.saturating_sub(spark.chars().count() + 11),
            ),
            Style::default().fg(theme.fg),
        ),
    ]);

    let total_rows = 4 + profile.steps.len();
    let visible_rows = list_h.saturating_sub(1).max(1);
    let selected = state
        .vibe_editor
        .detail_row
        .min(total_rows.saturating_sub(1));
    let (start, end) = scroll_window(total_rows, selected, visible_rows);

    let label_w = inner_w.saturating_sub(24).clamp(12, 22);
    let val_w = inner_w.saturating_sub(label_w + 2);

    let mut lines = vec![preview_line];
    for row_idx in start..end {
        let is_sel = row_idx == selected;
        match row_idx {
            0 => {
                lines.push(render_kv_row(
                    "Enabled",
                    bool_label(profile.enabled),
                    label_w,
                    val_w,
                    is_sel,
                    theme,
                ));
            }
            1 => {
                let val = if is_sel && state.editing_text {
                    format!("{}▏", state.edit_buffer)
                } else {
                    format!("{} (higher preempts lower)", profile.priority)
                };
                lines.push(render_kv_row(
                    "Priority", &val, label_w, val_w, is_sel, theme,
                ));
            }
            2 => {
                let val = if is_sel && state.editing_text {
                    format!("{}▏ ms", state.edit_buffer)
                } else {
                    format!("{} ms", profile.cooldown_ms)
                };
                lines.push(render_kv_row(
                    "Cooldown", &val, label_w, val_w, is_sel, theme,
                ));
            }
            3 => {
                let preset =
                    &VIBRATION_PRESETS[state.vibe_editor.preset_idx % VIBRATION_PRESETS.len()];
                let val = format!("< {} >", preset.name);
                lines.push(render_kv_row(
                    "Apply Preset",
                    &val,
                    label_w,
                    val_w,
                    is_sel,
                    theme,
                ));
            }
            r => {
                let step_idx = r - 4;
                if let Some(step) = profile.steps.get(step_idx) {
                    lines.push(render_step_row(
                        step_idx,
                        step,
                        is_sel,
                        state.vibe_editor.step_col,
                        state.editing_text,
                        &state.edit_buffer,
                        inner_w,
                        theme,
                    ));
                }
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), area);
}

#[allow(clippy::too_many_arguments)]
fn render_step_row(
    idx: usize,
    step: &HapticStep,
    selected: bool,
    active_col: StepColumn,
    editing_text: bool,
    edit_buffer: &str,
    inner_w: usize,
    theme: Theme,
) -> Line<'static> {
    let int_txt = if selected && editing_text && active_col == StepColumn::Intensity {
        format!("{edit_buffer}▏%")
    } else {
        format!("{}%", (step.intensity * 100.0).round() as u32)
    };
    let dur_txt = if selected && editing_text && active_col == StepColumn::Duration {
        format!("{edit_buffer}▏ms")
    } else {
        format!("{}ms", step.duration_ms)
    };
    let pause_txt = if selected && editing_text && active_col == StepColumn::Pause {
        format!("{edit_buffer}▏ms")
    } else {
        format!("{}ms", step.pause_ms)
    };

    let fmt_col = |label: &str, val: &str, focused: bool| {
        if selected && focused {
            format!("[{label}:{val}]")
        } else {
            format!(" {label}:{val} ")
        }
    };

    let c1 = fmt_col("Int", &int_txt, active_col == StepColumn::Intensity);
    let c2 = fmt_col("Dur", &dur_txt, active_col == StepColumn::Duration);
    let c3 = fmt_col("Gap", &pause_txt, active_col == StepColumn::Pause);

    let prefix = if inner_w < 50 {
        format!(" #{:<2} ", idx + 1)
    } else {
        format!(" Step {:<2} ", idx + 1)
    };
    let sep = if inner_w < 50 { "" } else { " " };
    let used = prefix.chars().count()
        + c1.chars().count()
        + sep.len()
        + c2.chars().count()
        + sep.len()
        + c3.chars().count();
    let pad = " ".repeat(inner_w.saturating_sub(used));

    if selected {
        let base = Style::default().bg(theme.selected_bg).fg(theme.selected_fg);
        let hi = Style::default()
            .bg(theme.selected_bg)
            .fg(theme.selected_accent)
            .add_modifier(Modifier::BOLD);
        Line::from(vec![
            Span::styled(prefix, base.add_modifier(Modifier::BOLD)),
            Span::styled(
                c1,
                if active_col == StepColumn::Intensity {
                    hi
                } else {
                    base
                },
            ),
            Span::styled(sep, base),
            Span::styled(
                c2,
                if active_col == StepColumn::Duration {
                    hi
                } else {
                    base
                },
            ),
            Span::styled(sep, base),
            Span::styled(
                c3,
                if active_col == StepColumn::Pause {
                    hi
                } else {
                    base
                },
            ),
            Span::styled(pad, base),
        ])
    } else {
        Line::from(vec![
            Span::styled(prefix, Style::default().fg(theme.fg)),
            Span::styled(c1, Style::default().fg(theme.accent)),
            Span::raw(sep),
            Span::styled(c2, Style::default().fg(theme.muted)),
            Span::raw(sep),
            Span::styled(c3, Style::default().fg(theme.muted)),
        ])
    }
}

fn render_kv_row(
    label: &str,
    value: &str,
    label_w: usize,
    val_w: usize,
    selected: bool,
    theme: Theme,
) -> Line<'static> {
    let label_txt = truncate_end(label, label_w);
    let label_padded = format!(" {label_txt:<label_w$} ");
    let val_txt = truncate_end(value, val_w);
    let val_padded = format!("{val_txt:<val_w$}");
    let (row_style, val_style) = if selected {
        (
            Style::default().bg(theme.selected_bg).fg(theme.selected_fg),
            Style::default()
                .bg(theme.selected_bg)
                .fg(theme.selected_accent)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        (
            Style::default().fg(theme.fg),
            Style::default().fg(theme.muted),
        )
    };
    Line::from(vec![
        Span::styled(label_padded, row_style),
        Span::styled(val_padded, val_style),
    ])
}

fn scroll_window(total: usize, selected: usize, visible: usize) -> (usize, usize) {
    if total <= visible || visible == 0 {
        return (0, total);
    }
    let half = visible / 2;
    let mut start = selected.saturating_sub(half);
    if start + visible > total {
        start = total - visible;
    }
    (start, (start + visible).min(total))
}

fn render_devices_modal(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let width = area.width.saturating_sub(4).clamp(48, 76).min(area.width);
    let height = area.height.saturating_sub(2).clamp(14, 21).min(area.height);
    let modal_rect = centered_rect(width, height, area);

    frame.render_widget(Clear, modal_rect);
    let block = Block::default()
        .title(" Devices & Pairing — Built-in Server / Intiface ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(Style::default().bg(theme.bg).fg(theme.fg));
    let inner = block.inner(modal_rect);
    frame.render_widget(block, modal_rect);

    if inner.height < 8 || inner.width < 24 {
        return;
    }

    let has_notice = state.modal_notice.is_some();
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints(if has_notice {
            vec![
                Constraint::Length(3), // Mode, endpoint/transports, Bluetooth/error note
                Constraint::Length(1), // Hairline
                Constraint::Min(3),    // Discovered devices list
                Constraint::Length(1), // Inline notice
                Constraint::Length(1), // Hairline
                Constraint::Length(1), // Action footer
            ]
        } else {
            vec![
                Constraint::Length(3), // Mode, endpoint/transports, Bluetooth/error note
                Constraint::Length(1), // Hairline
                Constraint::Min(3),    // Discovered devices list
                Constraint::Length(1), // Hairline
                Constraint::Length(1), // Action footer
            ]
        })
        .split(inner);
    let bottom_hairline_idx = if has_notice { 4 } else { 3 };
    let footer_idx = if has_notice { 5 } else { 4 };
    let inner_w = inner.width as usize;

    let status_pill = if state.bridge_status.connected {
        if state.bridge_status.scanning {
            Span::styled(
                "● Connected · Scanning...",
                Style::default().fg(theme.ok).add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(
                "● Connected",
                Style::default().fg(theme.ok).add_modifier(Modifier::BOLD),
            )
        }
    } else {
        Span::styled("○ Disconnected", Style::default().fg(theme.warn))
    };

    let mode_line = Line::from(vec![
        Span::styled(" Server: ", Style::default().fg(theme.muted)),
        Span::styled(
            state.config.server_mode.label(),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ", Style::default()),
        status_pill,
    ]);

    let endpoint = match state.config.server_mode {
        ServerMode::Embedded => {
            let transports = state.config.embedded.enabled_transports();
            if transports.is_empty() {
                "none (enable BLE in Settings)".to_string()
            } else {
                transports.join(", ")
            }
        }
        ServerMode::External => state.config.intiface_url.clone(),
    };
    let pref = state
        .config
        .device_name
        .as_deref()
        .unwrap_or("(auto: first available)");
    let info_line = Line::from(Span::styled(
        truncate_end(&format!(" Endpoint: {endpoint}  |  Saved: {pref}"), inner_w),
        Style::default().fg(theme.muted),
    ));

    let note_line = if let Some(ref err) = state.bridge_status.last_error {
        Line::from(Span::styled(
            truncate_end(&format!(" Error: {err}"), inner_w),
            Style::default().fg(theme.err),
        ))
    } else if state.config.server_mode == ServerMode::Embedded {
        if let Some(ref probe) = state.bt_probe {
            let color = if probe.available {
                theme.ok
            } else {
                theme.warn
            };
            Line::from(Span::styled(
                truncate_end(&format!(" Bluetooth: {}", probe.note), inner_w),
                Style::default().fg(color),
            ))
        } else {
            Line::from(Span::styled(
                truncate_end(
                    " Bluetooth: probing adapters... (turn toy ON, blinking LED)",
                    inner_w,
                ),
                Style::default().fg(theme.muted),
            ))
        }
    } else {
        Line::from(Span::styled(
            truncate_end(
                " Press [m] anytime to switch to Built-in Server (no Intiface Central needed).",
                inner_w,
            ),
            Style::default().fg(theme.muted),
        ))
    };

    frame.render_widget(
        Paragraph::new(vec![mode_line, info_line, note_line]),
        sections[0],
    );

    let hairline = Line::from(Span::styled(
        "─".repeat(inner_w),
        Style::default().fg(theme.border),
    ));
    frame.render_widget(Paragraph::new(hairline.clone()), sections[1]);
    frame.render_widget(Paragraph::new(hairline), sections[bottom_hairline_idx]);

    let devices = &state.bridge_status.device_details;
    let list_h = sections[2].height as usize;
    if devices.is_empty() {
        let empty_lines = match state.config.server_mode {
            ServerMode::Embedded => vec![
                Line::from(""),
                Line::from(Span::styled(
                    truncate_end("  No haptic devices paired yet.", inner_w),
                    Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    truncate_end(
                        "  1. Power on your toy so its Bluetooth LED blinks.",
                        inner_w,
                    ),
                    Style::default().fg(theme.muted),
                )),
                Line::from(Span::styled(
                    truncate_end(
                        "  2. Do NOT pair it in OS Bluetooth settings — press [s] to scan.",
                        inner_w,
                    ),
                    Style::default().fg(theme.muted),
                )),
            ],
            ServerMode::External => vec![
                Line::from(""),
                Line::from(Span::styled(
                    truncate_end("  No devices connected on Intiface Central.", inner_w),
                    Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    truncate_end(
                        "  Start Intiface Central and press [s] to scan, or press [m] for Built-in Server.",
                        inner_w,
                    ),
                    Style::default().fg(theme.muted),
                )),
            ],
        };
        frame.render_widget(
            Paragraph::new(empty_lines).wrap(Wrap { trim: false }),
            sections[2],
        );
    } else {
        let sel_idx = state.device_selected.min(devices.len().saturating_sub(1));
        let (start, end) = scroll_window(devices.len(), sel_idx, list_h.max(1));
        let mut lines = Vec::new();
        for (idx, dev) in devices.iter().enumerate().take(end).skip(start) {
            let is_cur = idx == sel_idx;
            let active_mark = if dev.selected { "✓" } else { " " };
            let outs = if dev.outputs.is_empty() {
                String::new()
            } else {
                format!(" [{}]", dev.outputs.join(", "))
            };
            let row_text = truncate_end(
                &format!(
                    " {active_mark} {} (#{}){outs}",
                    dev.effective_name(),
                    dev.index
                ),
                inner_w,
            );
            let style = if is_cur {
                Style::default()
                    .bg(theme.selected_bg)
                    .fg(theme.selected_fg)
                    .add_modifier(Modifier::BOLD)
            } else if dev.selected {
                Style::default().fg(theme.ok)
            } else {
                Style::default().fg(theme.fg)
            };
            let pad = inner_w.saturating_sub(row_text.chars().count());
            lines.push(Line::from(Span::styled(
                format!("{row_text}{}", " ".repeat(pad)),
                style,
            )));
        }
        frame.render_widget(Paragraph::new(lines), sections[2]);
    }

    if let Some((ref msg, is_err)) = state.modal_notice {
        let color = if is_err { theme.err } else { theme.ok };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_end(&format!(" {msg}"), inner_w),
                Style::default().fg(color),
            ))),
            sections[3],
        );
    }

    let help = if inner_w >= 69 {
        " Enter Pick · s Scan · m Mode · t Test · c Auto · x Stop · Esc Close"
    } else if inner_w >= 48 {
        " Ent Pick · s Scan · m Mode · t Test · Esc Close"
    } else {
        " Ent Pick · s Scan · m Mode · Esc Close"
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            truncate_end(help, inner_w),
            Style::default().fg(theme.muted),
        ))),
        sections[footer_idx],
    );
}

fn render_wizard_modal(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let Some(ref wiz) = state.wizard else {
        return;
    };

    // Stationary centered overlay so top edge never jumps across steps.
    let width = area.width.saturating_sub(4).clamp(48, 76).min(area.width);
    let height = area.height.saturating_sub(2).clamp(15, 21).min(area.height);
    let modal_rect = centered_rect(width, height, area);

    frame.render_widget(Clear, modal_rect);
    let block = Block::default()
        .title(" Setup Wizard — Path of Buttplug 2 ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(Style::default().bg(theme.bg).fg(theme.fg));
    let inner = block.inner(modal_rect);
    frame.render_widget(block, modal_rect);

    if inner.height < 8 || inner.width < 24 {
        return;
    }

    let has_notice = state.modal_notice.is_some();
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints(if has_notice {
            vec![
                Constraint::Length(1), // Step progress title
                Constraint::Length(1), // Hairline
                Constraint::Min(4),    // Body
                Constraint::Length(1), // Inline modal status / preview / error notice
                Constraint::Length(1), // Hairline
                Constraint::Length(1), // Action buttons (always visible!)
            ]
        } else {
            vec![
                Constraint::Length(1), // Step progress title
                Constraint::Length(1), // Hairline
                Constraint::Min(4),    // Body
                Constraint::Length(1), // Hairline
                Constraint::Length(1), // Action buttons (always visible!)
            ]
        })
        .split(inner);
    let bottom_hairline_idx = if has_notice { 4 } else { 3 };
    let footer_idx = if has_notice { 5 } else { 4 };

    let (step_title, step_num) = match wiz.step {
        WizardStep::Detection => ("Step 1/4: Loot Detection & Sound Mode", 1usize),
        WizardStep::FilterSounds => ("Step 2/4: Loot Filter & Sound Pack", 2),
        WizardStep::Vibrations => ("Step 3/4: Vibrations, Safety & Server", 3),
        WizardStep::Review => ("Step 4/4: Review & Apply Setup", 4),
        WizardStep::Running => ("Applying Setup...", 4),
        WizardStep::Complete => ("Setup Complete!", 4),
    };
    let dots: String = (1..=4)
        .map(|i| if i <= step_num { '●' } else { '○' })
        .collect::<Vec<_>>()
        .iter()
        .map(|c| format!("{c} "))
        .collect();
    let header_w = inner.width as usize;
    let title_trunc = truncate_end(step_title, header_w.saturating_sub(11));
    let gap = header_w.saturating_sub(title_trunc.chars().count() + dots.chars().count() + 1);
    let header_line = Line::from(vec![
        Span::styled(
            format!(" {title_trunc}"),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(gap)),
        Span::styled(dots, Style::default().fg(theme.ok)),
    ]);
    frame.render_widget(Paragraph::new(header_line), sections[0]);

    let hairline = Line::from(Span::styled(
        "─".repeat(inner.width as usize),
        Style::default().fg(theme.border),
    ));
    frame.render_widget(Paragraph::new(hairline.clone()), sections[1]);
    frame.render_widget(Paragraph::new(hairline), sections[bottom_hairline_idx]);

    let body_w = sections[2].width as usize;
    let body_lines = build_wizard_body_lines(wiz, state, theme, body_w);
    frame.render_widget(
        Paragraph::new(body_lines).wrap(Wrap { trim: false }),
        sections[2],
    );

    if let Some((ref msg, is_err)) = state.modal_notice {
        let color = if is_err { theme.err } else { theme.ok };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!(
                    " {}",
                    truncate_end(msg, inner.width.saturating_sub(2) as usize)
                ),
                Style::default().fg(color),
            ))),
            sections[3],
        );
    }

    let footer_line = build_wizard_footer_line(wiz, theme, inner.width as usize);
    frame.render_widget(Paragraph::new(footer_line), sections[footer_idx]);
}

fn build_wizard_body_lines(
    wiz: &WizardModalState,
    state: &TuiState,
    theme: Theme,
    inner_w: usize,
) -> Vec<Line<'static>> {
    let label_w = inner_w.saturating_sub(24).clamp(14, 24);
    let val_w = inner_w.saturating_sub(label_w + 2);
    let mut lines = Vec::new();

    match wiz.step {
        WizardStep::Detection => {
            let poe2_found = if wiz.env.poe2_filter_dirs.is_empty() {
                "PoE2 dir: manual"
            } else {
                "PoE2 dir: detected ✓"
            };
            let log_found = if wiz.env.client_log_paths.is_empty() {
                "Client.txt: not found"
            } else {
                "Client.txt: detected ✓"
            };
            let sound_note = if wiz.env.existing_custom_sounds.is_empty() {
                String::new()
            } else {
                format!(
                    " · {} custom sound(s)",
                    wiz.env.existing_custom_sounds.len()
                )
            };
            lines.push(Line::from(Span::styled(
                truncate_end(
                    &format!(" Auto-detected: {poe2_found} · {log_found}{sound_note}"),
                    inner_w,
                ),
                Style::default().fg(theme.muted),
            )));
            lines.push(Line::from(""));

            let rows = wiz.rows_for_step();
            for (idx, row) in rows.iter().enumerate() {
                let sel = idx == wiz.selected_row;
                let (lbl, val) = match row {
                    WizardRow::DetectionMode => (
                        "Detection Mode",
                        format!("< {} >", wiz.plan.detection.short_label()),
                    ),
                    WizardRow::AudioSource => {
                        ("Audio Source", format!("< {} >", wiz.plan.audio_source))
                    }
                    WizardRow::LogWatcher => (
                        "Client.txt Events",
                        format!("< {} >", bool_label(wiz.plan.log_watcher_enabled)),
                    ),
                    _ => continue,
                };
                lines.push(render_kv_row(lbl, &val, label_w, val_w, sel, theme));
            }

            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                format!(" {}", wiz.plan.detection.description()),
                Style::default().fg(theme.fg),
            )));
        }
        WizardStep::FilterSounds => {
            let rows = wiz.rows_for_step();
            for (idx, row) in rows.iter().enumerate() {
                let sel = idx == wiz.selected_row;
                let (lbl, val) = match row {
                    WizardRow::FilterAction => (
                        "Filter Action",
                        format!("< {} >", wiz.plan.filter_action.short_label()),
                    ),
                    WizardRow::FilterDir => {
                        let v = if sel && wiz.editing_text {
                            format!("{}▏", wiz.edit_buffer)
                        } else {
                            wiz.plan.target_filter_dir.display().to_string()
                        };
                        ("PoE2 Filter Dir", v)
                    }
                    WizardRow::ExistingFilter => {
                        let fname = wiz
                            .plan
                            .selected_existing_filter()
                            .and_then(|p| p.file_name())
                            .and_then(|n| n.to_str())
                            .unwrap_or("(none)");
                        ("Source .filter", format!("< {fname} >"))
                    }
                    WizardRow::SoundSubdir => {
                        let v = if sel && wiz.editing_text {
                            format!("{}▏", wiz.edit_buffer)
                        } else if wiz.plan.clean_sound_subdir().is_empty() {
                            "(PoE2 root, FilterBlade default)".into()
                        } else {
                            wiz.plan.sound_subdir.clone()
                        };
                        ("Sound Subfolder", v)
                    }
                    WizardRow::VerifyDsp => (
                        "DSP Self-Test",
                        format!(
                            "< {} >",
                            if wiz.plan.verify_sounds_dsp {
                                "verify WAV cues offline"
                            } else {
                                "skip"
                            }
                        ),
                    ),
                    _ => continue,
                };
                lines.push(render_kv_row(lbl, &val, label_w, val_w, sel, theme));
            }
            lines.push(Line::from(""));
            let filter_count_note = if wiz.plan.existing_filters.is_empty() {
                String::new()
            } else {
                format!(
                    " ({} existing .filter found)",
                    wiz.plan.existing_filters.len()
                )
            };
            let note = match wiz.plan.filter_action {
                WizardFilterAction::PatchExistingFilter => {
                    format!(
                        "Clones your .filter into *_PathOfButtplug2.filter (original untouched){filter_count_note}."
                    )
                }
                WizardFilterAction::PatchAndWatermarkFilter => {
                    format!(
                        "Watermarks custom sounds + clones .filter (enable Custom Sounds in FilterBlade){filter_count_note}."
                    )
                }
                WizardFilterAction::StarterFilter => {
                    format!(
                        "Generates ready-to-use PathOfButtplug2.filter + lossless WAV cues{filter_count_note}."
                    )
                }
                WizardFilterAction::SoundsOnly => {
                    "Installs 6 WAV cues in PoE2 root. In FilterBlade: enable Custom Sounds -> 1trash..6jackpot.wav."
                        .to_string()
                }
                WizardFilterAction::Skip => {
                    "Only saves config.toml; you can run [w] Wizard or `sounds`/`filter` later."
                        .to_string()
                }
            };
            lines.push(Line::from(Span::styled(
                format!(" {note}"),
                Style::default().fg(theme.muted),
            )));
        }
        WizardStep::Vibrations => {
            let rows = wiz.rows_for_step();
            for (idx, row) in rows.iter().enumerate() {
                let sel = idx == wiz.selected_row;
                let (lbl, val) = match row {
                    WizardRow::Feel => {
                        ("Vibration Feel", format!("< {} >", wiz.plan.feel.summary()))
                    }
                    WizardRow::MaxIntensity => (
                        "Max Intensity Cap",
                        format!("< {}% >", (wiz.plan.max_intensity * 100.0).round() as u32),
                    ),
                    WizardRow::IntensityScale => (
                        "Intensity Scale",
                        format!("< {}% >", (wiz.plan.intensity_scale * 100.0).round() as u32),
                    ),
                    WizardRow::PreemptHigher => (
                        "Preempt Higher Tier",
                        format!("< {} >", bool_label(wiz.plan.preempt_higher_priority)),
                    ),
                    WizardRow::ServerMode => (
                        "Haptic Server",
                        format!("< {} >", wiz.plan.server_mode.label()),
                    ),
                    WizardRow::IntifaceUrl => {
                        let v = if sel && wiz.editing_text {
                            format!("{}▏", wiz.edit_buffer)
                        } else {
                            let badge = if state.bridge_status.connected {
                                " ●"
                            } else {
                                " ○"
                            };
                            format!("{}{badge}", wiz.plan.intiface_url)
                        };
                        ("Intiface URL", v)
                    }
                    WizardRow::Theme => ("TUI Theme", format!("< {} >", wiz.plan.theme)),
                    _ => continue,
                };
                lines.push(render_kv_row(lbl, &val, label_w, val_w, sel, theme));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                " Press [1-6] or [t] to live-test vibrations now · [x] Emergency Stop",
                Style::default().fg(theme.ok),
            )));
        }
        WizardStep::Review => {
            let sub = wiz.plan.clean_sound_subdir();
            let sub_disp = if sub.is_empty() { "." } else { &sub };
            let rows = [
                (
                    "Detection",
                    format!(
                        "{} (audio: {})",
                        wiz.plan.effective_detection_summary(),
                        wiz.plan.audio_source
                    ),
                ),
                (
                    "Client.txt Log",
                    bool_label(wiz.plan.log_watcher_enabled).to_string(),
                ),
                (
                    "Filter Action",
                    wiz.plan.filter_action.short_label().to_string(),
                ),
                (
                    "Target Folder",
                    format!(
                        "{} (sounds: {sub_disp})",
                        wiz.plan.target_filter_dir.display()
                    ),
                ),
                (
                    "Vibrations",
                    format!(
                        "{} · cap {}% · scale {}% · preempt {}",
                        wiz.plan.feel.label(),
                        (wiz.plan.max_intensity * 100.0).round() as u32,
                        (wiz.plan.intensity_scale * 100.0).round() as u32,
                        bool_label(wiz.plan.preempt_higher_priority)
                    ),
                ),
                (
                    "Server / Theme",
                    match wiz.plan.server_mode {
                        ServerMode::Embedded => {
                            format!("Built-in Server (BLE) · {}", wiz.plan.theme)
                        }
                        ServerMode::External => {
                            format!("{} · {}", wiz.plan.intiface_url, wiz.plan.theme)
                        }
                    },
                ),
            ];
            for (k, v) in rows {
                lines.push(Line::from(vec![
                    Span::styled(format!(" {:<16} ", k), Style::default().fg(theme.muted)),
                    Span::styled(
                        truncate_end(&v, inner_w.saturating_sub(18)),
                        Style::default().fg(theme.fg),
                    ),
                ]));
            }
            if let Some(ref err) = wiz.error {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    format!(" Error: {err}"),
                    Style::default().fg(theme.err),
                )));
            }
        }
        WizardStep::Running => {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "  Saving config, generating WAV cues, and running DSP self-test...",
                Style::default().fg(theme.warn).add_modifier(Modifier::BOLD),
            )));
        }
        WizardStep::Complete => {
            if let Some(ref rep) = wiz.report {
                lines.push(Line::from(Span::styled(
                    truncate_end(
                        &format!(
                            " ✓ Config saved & applied live ({})",
                            rep.config_saved_path.display()
                        ),
                        inner_w,
                    ),
                    Style::default().fg(theme.ok),
                )));
                if !rep.sounds_written.is_empty() {
                    let dsp_note = if rep.dsp_total_count > 0 {
                        format!(
                            " · DSP self-test {}/{} verified",
                            rep.dsp_verified_count, rep.dsp_total_count
                        )
                    } else {
                        String::new()
                    };
                    lines.push(Line::from(Span::styled(
                        truncate_end(
                            &format!(
                                " ✓ Installed {} WAV cues{dsp_note}",
                                rep.sounds_written.len()
                            ),
                            inner_w,
                        ),
                        Style::default().fg(theme.ok),
                    )));
                }
                if !rep.watermarked_sounds.is_empty() {
                    lines.push(Line::from(Span::styled(
                        truncate_end(
                            &format!(
                                " ✓ Watermarked {} custom filter sound(s)",
                                rep.watermarked_sounds.len()
                            ),
                            inner_w,
                        ),
                        Style::default().fg(theme.ok),
                    )));
                }
                if let Some(ref fpath) = rep.filter_written {
                    let fname = fpath
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("filter");
                    let detail = if rep.patched_blocks > 0 {
                        format!(" ({} blocks patched)", rep.patched_blocks)
                    } else {
                        String::new()
                    };
                    lines.push(Line::from(Span::styled(
                        truncate_end(&format!(" ✓ Filter written: {fname}{detail}"), inner_w),
                        Style::default().fg(theme.ok),
                    )));
                }
                for warn in rep.warnings.iter().take(2) {
                    lines.push(Line::from(Span::styled(
                        format!(" ! {}", truncate_end(warn, inner_w.saturating_sub(4))),
                        Style::default().fg(theme.warn),
                    )));
                }
                if !rep.next_steps.is_empty() {
                    lines.push(Line::from(""));
                    for step in rep.next_steps.iter().take(2) {
                        lines.push(Line::from(Span::styled(
                            format!(" → {}", truncate_end(step, inner_w.saturating_sub(4))),
                            Style::default().fg(theme.fg),
                        )));
                    }
                }
            }
        }
    }

    lines
}

fn build_wizard_footer_line(wiz: &WizardModalState, theme: Theme, width: usize) -> Line<'static> {
    if wiz.editing_text {
        return Line::from(Span::styled(
            " Enter confirm edit · Esc cancel edit",
            Style::default().fg(theme.muted),
        ));
    }
    let primary = Style::default()
        .bg(theme.selected_bg)
        .fg(theme.selected_accent)
        .add_modifier(Modifier::BOLD);
    let secondary = Style::default().fg(theme.muted);

    match wiz.step {
        WizardStep::Detection => {
            let mut spans = vec![
                Span::raw(" "),
                Span::styled("[ Enter: Next → ]", primary),
                Span::raw("  "),
                Span::styled("[ Esc: Skip ]", secondary),
            ];
            if width >= 58 {
                spans.push(Span::styled("   ↑/↓ move · ←/→ change", secondary));
            }
            Line::from(spans)
        }
        WizardStep::FilterSounds => {
            if width < 52 {
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled("[b:Back]", secondary),
                    Span::raw(" "),
                    Span::styled("[Enter:Next →]", primary),
                    Span::raw(" "),
                    Span::styled("[Esc:Skip]", secondary),
                ])
            } else {
                let mut spans = vec![
                    Span::raw(" "),
                    Span::styled("[ b: Back ]", secondary),
                    Span::raw(" "),
                    Span::styled("[ n/Enter: Next → ]", primary),
                    Span::raw(" "),
                    Span::styled("[ Esc: Skip ]", secondary),
                ];
                if width >= 62 {
                    spans.push(Span::styled("  e edit path", secondary));
                }
                Line::from(spans)
            }
        }
        WizardStep::Vibrations => {
            if width < 52 {
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled("[b:Back]", secondary),
                    Span::raw(" "),
                    Span::styled("[Enter:Review →]", primary),
                    Span::raw(" "),
                    Span::styled("[Esc:Skip]", secondary),
                ])
            } else {
                let mut spans = vec![
                    Span::raw(" "),
                    Span::styled("[ b: Back ]", secondary),
                    Span::raw(" "),
                    Span::styled("[ n/Enter: Review → ]", primary),
                    Span::raw(" "),
                    Span::styled("[ Esc: Skip ]", secondary),
                ];
                if width >= 64 {
                    spans.push(Span::styled("  t test · x stop", secondary));
                }
                Line::from(spans)
            }
        }
        WizardStep::Review => {
            if width < 54 {
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled("[b:Back]", secondary),
                    Span::raw(" "),
                    Span::styled("[Enter:Apply Setup]", primary),
                    Span::raw(" "),
                    Span::styled("[Esc:Skip]", secondary),
                ])
            } else {
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled("[ b: Back ]", secondary),
                    Span::raw("  "),
                    Span::styled("[ Enter: Apply Setup ]", primary),
                    Span::raw("  "),
                    Span::styled("[ Esc: Skip ]", secondary),
                ])
            }
        }
        WizardStep::Running => Line::from(Span::styled(
            " Working... please wait",
            Style::default().fg(theme.warn),
        )),
        WizardStep::Complete => {
            if width < 58 {
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled("[Enter:Done]", primary),
                    Span::raw(" "),
                    Span::styled("[d:Pair]", Style::default().fg(theme.ok)),
                    Span::raw(" "),
                    Span::styled("[v:Customize]", Style::default().fg(theme.accent)),
                ])
            } else {
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled("[ Enter: Done ]", primary),
                    Span::raw("  "),
                    Span::styled("[ d: Pair Device ]", Style::default().fg(theme.ok)),
                    Span::raw("  "),
                    Span::styled("[ v: Customize Vibes ]", Style::default().fg(theme.accent)),
                ])
            }
        }
    }
}

fn render_update_modal(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let Some(upd) = &state.update_info else {
        return;
    };

    let width = area.width.saturating_sub(4).clamp(44, 68).min(area.width);
    let inner_w = width.saturating_sub(4) as usize;
    // Bound changelog bullets so buttons ALWAYS fit even on 80x24 terminals.
    let max_bullets = area.height.saturating_sub(11).clamp(2, 5) as usize;
    let bullets = parse_changelog_bullets(&upd.release_body, max_bullets, inner_w);
    let content_lines = 3 + bullets.len() + 2; // title + blank + bullets + blank + buttons
    let height = ((content_lines as u16) + 2).min(area.height.saturating_sub(2));
    let modal_rect = centered_rect(width, height, area);

    frame.render_widget(Clear, modal_rect);
    let block = Block::default()
        .title(" Update Available ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.warn))
        .style(Style::default().bg(theme.bg).fg(theme.fg));
    let inner = block.inner(modal_rect);
    frame.render_widget(block, modal_rect);

    let mut lines = Vec::new();
    lines.push(Line::from(vec![Span::styled(
        format!(" v{} -> {}", upd.current_version, upd.latest_tag),
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD),
    )]));
    lines.push(Line::from(""));
    for b in bullets {
        lines.push(Line::from(Span::styled(
            format!(" {b}"),
            Style::default().fg(theme.fg),
        )));
    }
    lines.push(Line::from(""));

    let update_style = if state.update_button_idx == 0 {
        Style::default()
            .bg(theme.selected_bg)
            .fg(theme.selected_accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.muted)
    };
    let later_style = if state.update_button_idx == 1 {
        Style::default()
            .bg(theme.selected_bg)
            .fg(theme.selected_fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.muted)
    };

    let status_span = if state.update_installing {
        Span::styled(" Installing update...", Style::default().fg(theme.warn))
    } else {
        Span::styled("", Style::default())
    };

    lines.push(Line::from(vec![
        Span::raw(" "),
        Span::styled("[ Update now ]", update_style),
        Span::raw("   "),
        Span::styled("[ Later ]", later_style),
        status_span,
    ]));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    Rect::new(x, y, w, h)
}

fn is_settings_shortcut(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::F(2))
        || (matches!(key.code, KeyCode::Char(',') | KeyCode::Char('<'))
            && (key.modifiers.contains(KeyModifiers::CONTROL)
                || key.modifiers.contains(KeyModifiers::ALT)))
}

#[allow(clippy::too_many_arguments)]
pub async fn run_fullscreen_tui(
    config_path: PathBuf,
    initial_config: AppConfig,
    bridge: Arc<dyn HapticBridge>,
    service: Arc<LootHapticsService>,
    capture_status_rx: watch::Receiver<CaptureStatus>,
    telemetry_rx: watch::Receiver<SignalTelemetry>,
    log_display_rx: watch::Receiver<Option<String>>,
    screen_err_rx: watch::Receiver<Option<String>>,
    config_reload_tx: watch::Sender<AppConfig>,
    http_port: Option<u16>,
    initial_notice: Option<String>,
    open_wizard_on_start: bool,
    is_first_run: bool,
    wizard_overrides: WizardStartupOverrides,
    shutdown_tx: watch::Sender<bool>,
) -> Result<()> {
    // Install panic hook restoring terminal cleanly if a panic occurs while in fullscreen.
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if is_fullscreen_active() {
            FULLSCREEN_ACTIVE.store(false, Ordering::Relaxed);
            let mut stdout = io::stdout();
            if KITTY_ACTIVE.swap(false, Ordering::Relaxed) {
                let _ = execute!(stdout, PopKeyboardEnhancementFlags);
            }
            let _ = execute!(stdout, DisableMouseCapture, LeaveAlternateScreen);
            let _ = disable_raw_mode();
        }
        prev_hook(info);
    }));

    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal: Terminal<CrosstermBackend<Stdout>> = Terminal::new(backend)?;
    terminal.clear()?;

    let mut state = TuiState::new(
        initial_config.clone(),
        capture_status_rx.borrow().clone(),
        log_display_rx.borrow().clone(),
        http_port,
        initial_notice,
    );
    state.is_first_run = is_first_run;
    state.history = service.history().await;

    if open_wizard_on_start {
        let env = tokio::task::spawn_blocking(detect_wizard_environment)
            .await
            .unwrap_or_default();
        state.open_wizard_with_env_and_overrides(env, &wizard_overrides);
    }

    let mut history_rx = service.subscribe();
    let mut events = EventStream::new();
    let mut tick = interval(Duration::from_millis(80));

    // Non-blocking background update check on startup.
    let (upd_tx, mut upd_rx) = tokio::sync::mpsc::channel::<Option<UpdateInfo>>(2);
    tokio::spawn(async move {
        let found = crate::updater::check_for_update().await.ok().flatten();
        let _ = upd_tx.send(found).await;
    });

    let (install_tx, mut install_rx) = tokio::sync::mpsc::channel::<Result<PathBuf, String>>(2);
    let (wizard_tx, mut wizard_rx) =
        tokio::sync::mpsc::channel::<Result<WizardExecutionReport, String>>(2);
    let (wiz_env_tx, mut wiz_env_rx) = tokio::sync::mpsc::channel::<WizardEnvironment>(2);
    let (preview_tx, mut preview_rx) = tokio::sync::mpsc::channel::<(String, bool)>(8);
    let (bt_probe_tx, mut bt_probe_rx) = tokio::sync::mpsc::channel::<BluetoothAdapterProbe>(4);

    loop {
        state.capture_status = capture_status_rx.borrow().clone();
        state.telemetry = *telemetry_rx.borrow();
        state.log_watcher_path = log_display_rx.borrow().clone();
        state.screen_error = screen_err_rx.borrow().clone();
        state.bridge_status = bridge.status().await;
        state.service_state = service.state().await;
        // Keep TUI state in sync when CLI commands update config via the local HTTP API
        // (`/bridge/select` or `/config/reload`) without clobbering active modal drafts.
        if matches!(state.modal, ModalState::None | ModalState::Devices) {
            let live_cfg = service.config().await;
            if live_cfg != state.original_config {
                state.config = live_cfg.clone();
                state.original_config = live_cfg;
            }
        }

        terminal.draw(|f| render_tui(f, &state))?;

        tokio::select! {
            _ = tick.tick() => {}
            hist_res = history_rx.recv() => {
                match hist_res {
                    Ok(entry) => {
                        state.history.push(entry);
                        if state.history.len() > 400 {
                            state.history.remove(0);
                        }
                        // Preserve scroll position when user is scrolled up (non-yanking scroll).
                        if state.scroll_from_bottom > 0 {
                            state.scroll_from_bottom = state.scroll_from_bottom.saturating_add(1);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        state.history = service.history().await;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            Some(found) = upd_rx.recv() => {
                if found.is_some() {
                    state.update_info = found;
                }
            }
            Some(env) = wiz_env_rx.recv() => {
                state.wizard_loading = false;
                if state.modal == ModalState::None {
                    state.open_wizard_with_env(env);
                }
            }
            Some((msg, is_err)) = preview_rx.recv() => {
                if state.modal != ModalState::None {
                    state.set_modal_notice(msg, is_err);
                } else {
                    state.status_notice = Some(msg);
                }
            }
            Some(probe) = bt_probe_rx.recv() => {
                state.bt_probe = Some(probe);
            }
            Some(wiz_res) = wizard_rx.recv() => {
                match wiz_res {
                    Ok(report) => {
                        let applied = report.applied_config.clone();
                        let bridge_changed = applied.server_mode != state.original_config.server_mode
                            || applied.intiface_url != state.original_config.intiface_url
                            || applied.device_name != state.original_config.device_name
                            || applied.embedded != state.original_config.embedded;
                        state.config = applied.clone();
                        state.original_config = applied.clone();
                        state.is_first_run = false;
                        state.modal_notice = None;
                        service.update_config(applied.clone()).await;
                        if bridge_changed {
                            let br = bridge.clone();
                            tokio::spawn(async move {
                                let _ = br.connect().await;
                            });
                        }
                        let _ = config_reload_tx.send(applied);
                        state.status_notice = Some("Setup Wizard applied & detectors reloaded live.".into());
                        if let Some(ref mut wiz) = state.wizard {
                            wiz.report = Some(report);
                            wiz.error = None;
                            wiz.step = WizardStep::Complete;
                        }
                    }
                    Err(err) => {
                        if let Some(ref mut wiz) = state.wizard {
                            wiz.error = Some(err);
                            wiz.step = WizardStep::Review;
                        }
                    }
                }
            }
            Some(install_res) = install_rx.recv() => {
                state.update_installing = false;
                state.modal = ModalState::None;
                match install_res {
                    Ok(path) => {
                        state.status_notice = Some(format!(
                            "Updated {}! Restart pathofbuttplug2 to run the new version.",
                            path.display()
                        ));
                    }
                    Err(err) => {
                        state.status_notice = Some(format!("Update failed: {err}"));
                    }
                }
            }
            maybe_ev = events.next() => {
                let Some(Ok(ev)) = maybe_ev else {
                    break;
                };
                match ev {
                    Event::Mouse(mouse) => {
                        if state.modal == ModalState::None {
                            match mouse.kind {
                                MouseEventKind::ScrollUp => {
                                    state.scroll_from_bottom = state.scroll_from_bottom.saturating_add(3);
                                }
                                MouseEventKind::ScrollDown => {
                                    state.scroll_from_bottom = state.scroll_from_bottom.saturating_sub(3);
                                }
                                _ => {}
                            }
                        }
                    }
                    Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                            break;
                        }
                        if handle_key(
                            key,
                            &mut state,
                            &config_path,
                            &bridge,
                            &service,
                            &config_reload_tx,
                            &install_tx,
                            &wizard_tx,
                            &wiz_env_tx,
                            &preview_tx,
                            &bt_probe_tx,
                        ).await {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let _ = shutdown_tx.send(true);
    let _ = service.emergency_stop().await;
    let _ = bridge.disconnect().await;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn handle_key(
    key: KeyEvent,
    state: &mut TuiState,
    config_path: &Path,
    bridge: &Arc<dyn HapticBridge>,
    service: &Arc<LootHapticsService>,
    config_reload_tx: &watch::Sender<AppConfig>,
    install_tx: &tokio::sync::mpsc::Sender<Result<PathBuf, String>>,
    wizard_tx: &tokio::sync::mpsc::Sender<Result<WizardExecutionReport, String>>,
    wiz_env_tx: &tokio::sync::mpsc::Sender<WizardEnvironment>,
    preview_tx: &tokio::sync::mpsc::Sender<(String, bool)>,
    bt_probe_tx: &tokio::sync::mpsc::Sender<BluetoothAdapterProbe>,
) -> bool {
    match state.modal {
        ModalState::Config => {
            handle_config_modal_key(
                key,
                state,
                config_path,
                bridge,
                service,
                config_reload_tx,
                preview_tx,
            )
            .await;
            false
        }
        ModalState::Devices => {
            handle_devices_modal_key(
                key,
                state,
                config_path,
                bridge,
                service,
                config_reload_tx,
                preview_tx,
                bt_probe_tx,
            )
            .await;
            false
        }
        ModalState::Wizard => {
            handle_wizard_modal_key(
                key,
                state,
                config_path,
                service,
                wizard_tx,
                preview_tx,
                bt_probe_tx,
            );
            false
        }
        ModalState::Update => {
            if state.update_installing {
                return false;
            }
            match key.code {
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('q') => {
                    state.modal = ModalState::None;
                }
                KeyCode::Left | KeyCode::Right | KeyCode::Tab => {
                    state.update_button_idx = 1 - state.update_button_idx;
                }
                KeyCode::Char('y') => {
                    start_update_install(state, install_tx);
                }
                KeyCode::Enter => {
                    if state.update_button_idx == 0 {
                        start_update_install(state, install_tx);
                    } else {
                        state.modal = ModalState::None;
                    }
                }
                _ => {}
            }
            false
        }
        ModalState::None => {
            if is_settings_shortcut(key) {
                state.open_settings(SettingsTab::General);
                return false;
            }
            if key.code == KeyCode::Char('u')
                && key.modifiers.contains(KeyModifiers::CONTROL)
                && state.update_info.is_some()
            {
                state.update_button_idx = 0;
                state.modal = ModalState::Update;
                return false;
            }
            match key.code {
                KeyCode::Char('q') => return true,
                KeyCode::Char('d') | KeyCode::F(4) => {
                    state.open_devices_modal();
                    spawn_bt_probe(bt_probe_tx);
                }
                KeyCode::Char('v') => {
                    state.open_settings(SettingsTab::Vibrations);
                }
                KeyCode::Char('w') | KeyCode::F(3) => {
                    if !state.wizard_loading {
                        state.wizard_loading = true;
                        state.status_notice =
                            Some("Detecting PoE2 paths & audio sources...".into());
                        let tx = wiz_env_tx.clone();
                        tokio::spawn(async move {
                            let env = tokio::task::spawn_blocking(detect_wizard_environment)
                                .await
                                .unwrap_or_default();
                            let _ = tx.send(env).await;
                        });
                    }
                }
                KeyCode::Char(' ') | KeyCode::Char('x') => {
                    let svc = service.clone();
                    tokio::spawn(async move {
                        let _ = svc.emergency_stop().await;
                    });
                    state.status_notice = Some("Emergency stop sent to all devices.".into());
                }
                KeyCode::Char('r') => {
                    let br = bridge.clone();
                    tokio::spawn(async move {
                        let _ = br.disconnect().await;
                        let _ = br.connect().await;
                    });
                    state.status_notice = Some(match state.config.server_mode {
                        ServerMode::Embedded => "Restarting built-in Buttplug server...".into(),
                        ServerMode::External => "Reconnecting to Intiface Central...".into(),
                    });
                }
                KeyCode::PageUp | KeyCode::Up => {
                    state.scroll_from_bottom = state.scroll_from_bottom.saturating_add(5);
                }
                KeyCode::PageDown | KeyCode::Down => {
                    state.scroll_from_bottom = state.scroll_from_bottom.saturating_sub(5);
                }
                KeyCode::End => {
                    state.scroll_from_bottom = 0;
                }
                KeyCode::Char(d @ '1'..='6') => {
                    let tier = digit_to_tier(d);
                    let svc = service.clone();
                    let tier_owned = tier.to_string();
                    tokio::spawn(async move {
                        let _ = svc
                            .trigger(LootEvent {
                                tier: tier_owned,
                                label: Some("TUI Test".into()),
                                source: Some("tui".into()),
                                confidence: None,
                            })
                            .await;
                    });
                }
                _ => {}
            }
            false
        }
    }
}

fn spawn_bt_probe(bt_probe_tx: &tokio::sync::mpsc::Sender<BluetoothAdapterProbe>) {
    let tx = bt_probe_tx.clone();
    tokio::spawn(async move {
        let probe = probe_bluetooth_adapters().await;
        let _ = tx.send(probe).await;
    });
}

#[allow(clippy::too_many_arguments)]
async fn handle_devices_modal_key(
    key: KeyEvent,
    state: &mut TuiState,
    config_path: &Path,
    bridge: &Arc<dyn HapticBridge>,
    service: &Arc<LootHapticsService>,
    config_reload_tx: &watch::Sender<AppConfig>,
    preview_tx: &tokio::sync::mpsc::Sender<(String, bool)>,
    bt_probe_tx: &tokio::sync::mpsc::Sender<BluetoothAdapterProbe>,
) {
    let dev_count = state.bridge_status.device_details.len();
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('d') => {
            state.modal_notice = None;
            state.modal = ModalState::None;
        }
        KeyCode::Up | KeyCode::Char('k') => {
            if dev_count > 0 {
                let cur = state.device_selected.min(dev_count - 1);
                state.device_selected = (cur + dev_count - 1) % dev_count;
            }
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if dev_count > 0 {
                let cur = state.device_selected.min(dev_count - 1);
                state.device_selected = (cur + 1) % dev_count;
            }
        }
        KeyCode::Char(' ') | KeyCode::Char('x') => {
            let svc = service.clone();
            tokio::spawn(async move {
                let _ = svc.emergency_stop().await;
            });
            state.set_modal_notice("Emergency stop sent to all devices.", false);
        }
        KeyCode::Char('s') => {
            let br = bridge.clone();
            let tx = preview_tx.clone();
            tokio::spawn(async move {
                let note = match br.start_scanning().await {
                    Ok(()) => ("Scanning for haptic devices...".to_string(), false),
                    Err(err) => (format!("Scan failed: {err}"), true),
                };
                let _ = tx.send(note).await;
            });
            state.set_modal_notice("Starting device scan...", false);
        }
        KeyCode::Char('m') => {
            let mut updated = state.config.clone();
            updated.server_mode = updated.server_mode.toggle();
            if updated.server_mode == ServerMode::Embedded && !updated.embedded.has_any_transport()
            {
                updated.embedded.bluetooth_le = true;
            }
            match updated
                .normalize()
                .and_then(|_| save_config(&updated, config_path))
            {
                Ok(()) => {
                    let mode_label = updated.server_mode.label();
                    state.config = updated.clone();
                    state.original_config = updated.clone();
                    state.device_selected = 0;
                    service.update_config(updated.clone()).await;
                    let _ = config_reload_tx.send(updated.clone());
                    let br = bridge.clone();
                    let tx = preview_tx.clone();
                    tokio::spawn(async move {
                        if let Err(err) = br.connect().await {
                            let _ = tx.send((format!("Server error: {err}"), true)).await;
                        }
                    });
                    if updated.server_mode == ServerMode::Embedded {
                        spawn_bt_probe(bt_probe_tx);
                    }
                    state.set_modal_notice(format!("Switched to {mode_label} (saved)."), false);
                }
                Err(err) => {
                    state.set_modal_notice(format!("Failed to switch mode: {err}"), true);
                }
            }
        }
        KeyCode::Enter => {
            if dev_count == 0 {
                state.set_modal_notice("No devices found yet — press [s] to scan.", true);
                return;
            }
            let idx = state.device_selected.min(dev_count - 1);
            let chosen = state.bridge_status.device_details[idx]
                .effective_name()
                .to_string();
            let mut updated = state.config.clone();
            updated.device_name = Some(chosen.clone());
            match updated
                .normalize()
                .and_then(|_| save_config(&updated, config_path))
            {
                Ok(()) => {
                    state.config = updated.clone();
                    state.original_config = updated.clone();
                    service.update_config(updated.clone()).await;
                    let _ = config_reload_tx.send(updated);
                    state.set_modal_notice(format!("Paired & saved device: {chosen}"), false);
                }
                Err(err) => {
                    state.set_modal_notice(format!("Failed to save device: {err}"), true);
                }
            }
        }
        KeyCode::Char('c') => {
            let mut updated = state.config.clone();
            updated.device_name = None;
            match updated
                .normalize()
                .and_then(|_| save_config(&updated, config_path))
            {
                Ok(()) => {
                    state.config = updated.clone();
                    state.original_config = updated.clone();
                    service.update_config(updated.clone()).await;
                    let _ = config_reload_tx.send(updated);
                    state.set_modal_notice(
                        "Cleared preferred device (auto-pick first available).",
                        false,
                    );
                }
                Err(err) => {
                    state.set_modal_notice(format!("Failed to clear device: {err}"), true);
                }
            }
        }
        KeyCode::Char('t') => {
            let safety = state.config.safety.clone();
            let steps = vec![HapticStep {
                intensity: 0.35,
                duration_ms: 240,
                pause_ms: 0,
            }];
            let svc = service.clone();
            let tx = preview_tx.clone();
            tokio::spawn(async move {
                let res = svc
                    .preview_pattern("pair_test", "Device Pair Test", &steps, &safety)
                    .await;
                let note = if res.accepted {
                    ("Sent gentle test pulse!".to_string(), false)
                } else {
                    (
                        format!(
                            "Test pulse failed: {}",
                            res.reason.unwrap_or_else(|| "no device".into())
                        ),
                        true,
                    )
                };
                let _ = tx.send(note).await;
            });
            state.set_modal_notice("Sending gentle test pulse ([x] stop)...", false);
        }
        _ => {}
    }
}

async fn handle_config_modal_key(
    key: KeyEvent,
    state: &mut TuiState,
    config_path: &Path,
    bridge: &Arc<dyn HapticBridge>,
    service: &Arc<LootHapticsService>,
    config_reload_tx: &watch::Sender<AppConfig>,
    preview_tx: &tokio::sync::mpsc::Sender<(String, bool)>,
) {
    if state.editing_text {
        match key.code {
            KeyCode::Esc => {
                state.editing_text = false;
                state.edit_buffer.clear();
            }
            KeyCode::Enter => match state.settings_tab {
                SettingsTab::General => {
                    let field = GENERAL_FIELDS[state.general_selected];
                    state.commit_general_text_edit(field);
                }
                SettingsTab::Detectors => {
                    let field = DETECTOR_FIELDS[state.detector_selected];
                    state.commit_detector_text_edit(field);
                }
                SettingsTab::Vibrations => {
                    state.commit_tier_detail_text_edit();
                }
            },
            KeyCode::Backspace => {
                state.edit_buffer.pop();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                state.edit_buffer.push(c);
            }
            _ => {}
        }
        return;
    }

    // Save works consistently across all tabs & vibration sub-view!
    if key.code == KeyCode::Char('s') {
        let mut to_save = state.config.clone();
        let save_res = to_save.normalize().and_then(|_| {
            if to_save.server_mode == ServerMode::External {
                to_save.intiface_url = validate_intiface_url(&to_save.intiface_url)?;
            } else {
                if !to_save.embedded.has_any_transport() {
                    anyhow::bail!(
                        "Built-in server needs at least one transport enabled (Bluetooth LE, WiFi/WS, or Simulated)."
                    );
                }
                if validate_intiface_url(&to_save.intiface_url).is_err() {
                    to_save.intiface_url = AppConfig::default().intiface_url;
                }
            }
            save_config(&to_save, config_path)
        });
        if let Err(err) = save_res {
            state.set_modal_notice(format!("Save failed: {err}"), true);
        } else {
            let bridge_changed = to_save.server_mode != state.original_config.server_mode
                || to_save.intiface_url != state.original_config.intiface_url
                || to_save.device_name != state.original_config.device_name
                || to_save.embedded != state.original_config.embedded;
            state.config = to_save.clone();
            state.original_config = to_save.clone();
            service.update_config(to_save.clone()).await;
            if bridge_changed {
                let br = bridge.clone();
                tokio::spawn(async move {
                    let _ = br.connect().await;
                });
            }
            let _ = config_reload_tx.send(to_save);
            state.status_notice = Some(format!("Saved & applied live ({})", config_path.display()));
            state.modal_notice = None;
            state.vibe_editor.editing_tier = None;
            state.modal = ModalState::None;
        }
        return;
    }

    // Emergency stop always works from Settings/Vibrations!
    if key.code == KeyCode::Char('x') {
        let svc = service.clone();
        tokio::spawn(async move {
            let _ = svc.emergency_stop().await;
        });
        state.set_modal_notice("Emergency stop sent to all devices.", false);
        return;
    }

    // Inside Tier Detail Editor: Tab cycles step columns, Esc goes back to Tier List!
    if state.settings_tab == SettingsTab::Vibrations
        && let Some(tier_key) = state.vibe_editor.editing_tier.clone()
    {
        let total_rows = state
            .config
            .tiers
            .get(&tier_key)
            .map(|p| 4 + p.steps.len())
            .unwrap_or(4);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                state.vibe_editor.editing_tier = None;
                state.modal_notice = None;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                state.vibe_editor.detail_row =
                    (state.vibe_editor.detail_row + total_rows - 1) % total_rows;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                state.vibe_editor.detail_row = (state.vibe_editor.detail_row + 1) % total_rows;
            }
            KeyCode::Tab => {
                state.vibe_editor.step_col = state.vibe_editor.step_col.next();
            }
            KeyCode::BackTab => {
                state.vibe_editor.step_col = state.vibe_editor.step_col.prev();
            }
            KeyCode::Right | KeyCode::Char('l') => {
                state.adjust_tier_detail(true);
            }
            KeyCode::Left | KeyCode::Char('h') => {
                state.adjust_tier_detail(false);
            }
            KeyCode::Char(' ') => {
                if state.vibe_editor.detail_row == 0 || state.vibe_editor.detail_row == 3 {
                    state.adjust_tier_detail(true);
                } else {
                    state.vibe_editor.step_col = state.vibe_editor.step_col.next();
                }
            }
            KeyCode::Enter => {
                if state.vibe_editor.detail_row == 3 {
                    state.apply_current_preset_to_editing_tier();
                } else if !state.begin_tier_detail_text_edit() {
                    state.adjust_tier_detail(true);
                }
            }
            KeyCode::Char('a') | KeyCode::Char('+') => {
                state.add_step_to_editing_tier();
            }
            KeyCode::Char('d') | KeyCode::Delete | KeyCode::Backspace => {
                state.delete_step_from_editing_tier();
            }
            KeyCode::Char('r') => {
                if reset_tier_to_default(&mut state.config, &tier_key) {
                    let new_total = state
                        .config
                        .tiers
                        .get(&tier_key)
                        .map(|p| 4 + p.steps.len())
                        .unwrap_or(4);
                    state.vibe_editor.detail_row = state
                        .vibe_editor
                        .detail_row
                        .min(new_total.saturating_sub(1));
                    state.set_modal_notice(
                        format!("Reset '{tier_key}' to default pattern ([s] to save)."),
                        false,
                    );
                }
            }
            KeyCode::Char('t') => {
                spawn_tier_preview(state, &tier_key, service, preview_tx);
            }
            _ => {}
        }
        return;
    }

    // Tab switching & cancel across top-level Settings tabs
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => {
            state.config = state.original_config.clone();
            state.vibe_editor.editing_tier = None;
            state.modal_notice = None;
            state.modal = ModalState::None;
            return;
        }
        KeyCode::Tab => {
            state.settings_tab = state.settings_tab.next();
            state.modal_notice = None;
            return;
        }
        KeyCode::BackTab => {
            state.settings_tab = state.settings_tab.prev();
            state.modal_notice = None;
            return;
        }
        _ => {}
    }

    match state.settings_tab {
        SettingsTab::General => {
            let field = GENERAL_FIELDS[state.general_selected];
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    state.general_selected =
                        (state.general_selected + GENERAL_FIELDS.len() - 1) % GENERAL_FIELDS.len();
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    state.general_selected = (state.general_selected + 1) % GENERAL_FIELDS.len();
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                    if !field.is_text() {
                        state.cycle_general_field(field, true);
                    }
                }
                KeyCode::Left | KeyCode::Char('h') => {
                    if !field.is_text() {
                        state.cycle_general_field(field, false);
                    }
                }
                KeyCode::Enter => {
                    if field.is_text() {
                        state.begin_general_text_edit(field);
                    } else {
                        state.cycle_general_field(field, true);
                    }
                }
                _ => {}
            }
        }
        SettingsTab::Vibrations => {
            let keys = ordered_tier_keys(&state.config);
            if keys.is_empty() {
                return;
            }
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    state.vibe_editor.tier_selected =
                        (state.vibe_editor.tier_selected + keys.len() - 1) % keys.len();
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    state.vibe_editor.tier_selected =
                        (state.vibe_editor.tier_selected + 1) % keys.len();
                }
                KeyCode::Enter | KeyCode::Char('e') | KeyCode::Right | KeyCode::Char('l') => {
                    if let Some(key_name) = state.selected_tier_key() {
                        let matched = state
                            .config
                            .tiers
                            .get(&key_name)
                            .and_then(|p| matching_preset_index(&p.steps))
                            .unwrap_or(0);
                        state.vibe_editor.preset_idx = matched;
                        state.vibe_editor.editing_tier = Some(key_name);
                        state.vibe_editor.detail_row = 0;
                        state.vibe_editor.step_col = StepColumn::Intensity;
                        state.modal_notice = None;
                    }
                }
                KeyCode::Char(' ') => {
                    if let Some(key_name) = state.selected_tier_key()
                        && let Some(profile) = state.config.tiers.get_mut(&key_name)
                    {
                        profile.enabled = !profile.enabled;
                    }
                }
                KeyCode::Char('p') => {
                    if let Some(key_name) = state.selected_tier_key() {
                        let next_idx = state
                            .config
                            .tiers
                            .get(&key_name)
                            .and_then(|p| matching_preset_index(&p.steps))
                            .map(|idx| (idx + 1) % VIBRATION_PRESETS.len())
                            .unwrap_or(0);
                        state.vibe_editor.preset_idx = next_idx;
                        let preset = &VIBRATION_PRESETS[next_idx];
                        if let Some(profile) = state.config.tiers.get_mut(&key_name) {
                            profile.steps = preset.to_steps();
                        }
                        state.set_modal_notice(
                            format!(
                                "Applied '{}' to {key_name} ([t] test · [s] save).",
                                preset.name
                            ),
                            false,
                        );
                    }
                }
                KeyCode::Char('t') => {
                    if let Some(key_name) = state.selected_tier_key() {
                        spawn_tier_preview(state, &key_name, service, preview_tx);
                    }
                }
                KeyCode::Char('r') => {
                    if let Some(key_name) = state.selected_tier_key()
                        && reset_tier_to_default(&mut state.config, &key_name)
                    {
                        state.set_modal_notice(
                            format!("Reset '{key_name}' to default pattern ([s] to save)."),
                            false,
                        );
                    }
                }
                _ => {}
            }
        }
        SettingsTab::Detectors => {
            let field = DETECTOR_FIELDS[state.detector_selected];
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    state.detector_selected = (state.detector_selected + DETECTOR_FIELDS.len() - 1)
                        % DETECTOR_FIELDS.len();
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    state.detector_selected = (state.detector_selected + 1) % DETECTOR_FIELDS.len();
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                    if field != DetectorField::ClientLogPath {
                        state.cycle_detector_field(field, true);
                    }
                }
                KeyCode::Left | KeyCode::Char('h') => {
                    if field != DetectorField::ClientLogPath {
                        state.cycle_detector_field(field, false);
                    }
                }
                KeyCode::Enter => {
                    if field.is_text() {
                        state.begin_detector_text_edit(field);
                    } else {
                        state.cycle_detector_field(field, true);
                    }
                }
                _ => {}
            }
        }
    }
}

fn handle_wizard_modal_key(
    key: KeyEvent,
    state: &mut TuiState,
    config_path: &Path,
    service: &Arc<LootHapticsService>,
    wizard_tx: &tokio::sync::mpsc::Sender<Result<WizardExecutionReport, String>>,
    preview_tx: &tokio::sync::mpsc::Sender<(String, bool)>,
    bt_probe_tx: &tokio::sync::mpsc::Sender<BluetoothAdapterProbe>,
) {
    let Some(mut wiz) = state.wizard.take() else {
        state.modal = ModalState::None;
        return;
    };

    if wiz.step == WizardStep::Running {
        state.wizard = Some(wiz);
        return;
    }

    if wiz.editing_text {
        let rows = wiz.rows_for_step();
        let active_row = rows.get(wiz.selected_row).copied();
        match key.code {
            KeyCode::Esc => {
                wiz.editing_text = false;
                wiz.edit_buffer.clear();
            }
            KeyCode::Enter => {
                let trimmed = wiz.edit_buffer.trim().to_string();
                match active_row {
                    Some(WizardRow::FilterDir) if !trimmed.is_empty() => {
                        wiz.plan.target_filter_dir = expand_tilde_path(&trimmed);
                        wiz.plan.uses_staging_fallback = false;
                        wiz.plan.refresh_existing_filters();
                    }
                    Some(WizardRow::SoundSubdir) => {
                        wiz.plan.sound_subdir = trimmed;
                    }
                    Some(WizardRow::IntifaceUrl) if !trimmed.is_empty() => {
                        wiz.plan.intiface_url = trimmed;
                    }
                    _ => {}
                }
                wiz.editing_text = false;
                wiz.edit_buffer.clear();
                wiz.clamp_selection();
            }
            KeyCode::Backspace => {
                wiz.edit_buffer.pop();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                wiz.edit_buffer.push(c);
            }
            _ => {}
        }
        state.wizard = Some(wiz);
        return;
    }

    // Complete screen
    if wiz.step == WizardStep::Complete {
        match key.code {
            KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => {
                state.modal_notice = None;
                state.modal = ModalState::None;
                return;
            }
            KeyCode::Char('d') => {
                state.open_devices_modal();
                spawn_bt_probe(bt_probe_tx);
                return;
            }
            KeyCode::Char('v') => {
                state.open_settings(SettingsTab::Vibrations);
                return;
            }
            _ => {
                state.wizard = Some(wiz);
                return;
            }
        }
    }

    // Emergency stop always available in wizard (especially Step 3 live-testing)
    if key.code == KeyCode::Char('x') {
        let svc = service.clone();
        tokio::spawn(async move {
            let _ = svc.emergency_stop().await;
        });
        state.set_modal_notice("Emergency stop sent to all devices.", false);
        state.wizard = Some(wiz);
        return;
    }

    // Skip / Cancel
    if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
        state.config = state.original_config.clone();
        state.modal_notice = None;
        if state.is_first_run {
            let mut defaults = state.config.clone();
            let _ = defaults
                .normalize()
                .and_then(|_| save_config(&defaults, config_path));
            state.is_first_run = false;
            state.status_notice =
                Some("Setup skipped (defaults saved). Press [w] anytime for Setup Wizard.".into());
        }
        state.modal = ModalState::None;
        return;
    }

    // Step 3 live vibration testing (`1`-`6` or `t`)
    if wiz.step == WizardStep::Vibrations {
        let preview_tier = match key.code {
            KeyCode::Char(d @ '1'..='6') => Some(digit_to_tier(d)),
            KeyCode::Char('t') => Some("rare"),
            _ => None,
        };
        if let Some(tier_name) = preview_tier {
            let draft_safety = SafetyConfig {
                max_intensity: wiz.plan.max_intensity,
                intensity_scale: wiz.plan.intensity_scale,
                preempt_higher_priority: wiz.plan.preempt_higher_priority,
            };
            if let Some(profile) = state.config.tiers.get(tier_name) {
                let steps = profile.steps.clone();
                let label = format!("Wizard Test ({})", profile.label);
                let tier_owned = tier_name.to_string();
                let svc = service.clone();
                let tx = preview_tx.clone();
                let cap_pct = (draft_safety.max_intensity * 100.0).round() as u32;
                let scale_pct = (draft_safety.intensity_scale * 100.0).round() as u32;
                tokio::spawn(async move {
                    let res = svc
                        .preview_pattern(&tier_owned, &label, &steps, &draft_safety)
                        .await;
                    let note = if res.accepted {
                        (
                            format!(
                                "Tested '{tier_owned}' at cap {cap_pct}% / scale {scale_pct}%."
                            ),
                            false,
                        )
                    } else {
                        (
                            format!(
                                "Test '{tier_owned}' failed: {}",
                                res.reason.unwrap_or_else(|| "unavailable".into())
                            ),
                            true,
                        )
                    };
                    let _ = tx.send(note).await;
                });
                state.set_modal_notice(
                    format!(
                        "Testing {tier_name} at cap {cap_pct}% / scale {scale_pct}% ([x] stop)..."
                    ),
                    false,
                );
            }
            state.wizard = Some(wiz);
            return;
        }
    }

    // Step Back
    if matches!(key.code, KeyCode::Char('b') | KeyCode::Backspace) {
        wiz.step = match wiz.step {
            WizardStep::Detection => WizardStep::Detection,
            WizardStep::FilterSounds => WizardStep::Detection,
            WizardStep::Vibrations => WizardStep::FilterSounds,
            WizardStep::Review => WizardStep::Vibrations,
            other => other,
        };
        wiz.selected_row = 0;
        state.modal_notice = None;
        state.wizard = Some(wiz);
        return;
    }

    // Review screen Apply
    if wiz.step == WizardStep::Review {
        if matches!(key.code, KeyCode::Enter | KeyCode::Char('y')) {
            wiz.step = WizardStep::Running;
            wiz.error = None;
            let plan_clone = wiz.plan.clone();
            let base_cfg = state.original_config.clone();
            let path_clone = config_path.to_path_buf();
            let tx = wizard_tx.clone();
            tokio::spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    execute_wizard_plan(&plan_clone, &base_cfg, &path_clone)
                })
                .await
                .map_err(|e| format!("Setup worker panicked: {e}"))
                .and_then(|inner| inner.map_err(|e| format!("{e:#}")));
                let _ = tx.send(res).await;
            });
        }
        state.wizard = Some(wiz);
        return;
    }

    let rows = wiz.rows_for_step();
    let current_row = rows.get(wiz.selected_row).copied();

    match key.code {
        KeyCode::Up | KeyCode::Char('k') if !rows.is_empty() => {
            wiz.selected_row = (wiz.selected_row + rows.len() - 1) % rows.len();
        }
        KeyCode::Down | KeyCode::Char('j') if !rows.is_empty() => {
            wiz.selected_row = (wiz.selected_row + 1) % rows.len();
        }
        KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
            if let Some(row) = current_row {
                cycle_wizard_row(&mut wiz, state, row, true);
            }
        }
        KeyCode::Left | KeyCode::Char('h') => {
            if let Some(row) = current_row {
                cycle_wizard_row(&mut wiz, state, row, false);
            }
        }
        KeyCode::Char('e') => {
            if let Some(row) = current_row
                && row.is_text()
            {
                begin_wizard_text_edit(&mut wiz, row);
            }
        }
        KeyCode::Char('n') => {
            advance_wizard_step(&mut wiz);
        }
        KeyCode::Enter => {
            if let Some(row) = current_row
                && row.is_text()
            {
                begin_wizard_text_edit(&mut wiz, row);
            } else {
                advance_wizard_step(&mut wiz);
            }
        }
        _ => {}
    }

    wiz.clamp_selection();
    state.wizard = Some(wiz);
}

fn advance_wizard_step(wiz: &mut WizardModalState) {
    wiz.step = match wiz.step {
        WizardStep::Detection => WizardStep::FilterSounds,
        WizardStep::FilterSounds => WizardStep::Vibrations,
        WizardStep::Vibrations => WizardStep::Review,
        other => other,
    };
    wiz.selected_row = 0;
}

fn begin_wizard_text_edit(wiz: &mut WizardModalState, row: WizardRow) {
    wiz.edit_buffer = match row {
        WizardRow::FilterDir => wiz.plan.target_filter_dir.display().to_string(),
        WizardRow::SoundSubdir => wiz.plan.sound_subdir.clone(),
        WizardRow::IntifaceUrl => wiz.plan.intiface_url.clone(),
        _ => String::new(),
    };
    wiz.editing_text = true;
}

fn cycle_wizard_row(
    wiz: &mut WizardModalState,
    state: &mut TuiState,
    row: WizardRow,
    forward: bool,
) {
    match row {
        WizardRow::DetectionMode => {
            wiz.plan.detection = if forward {
                wiz.plan.detection.cycle_next()
            } else {
                wiz.plan.detection.cycle_prev()
            };
            wiz.plan.ensure_valid_filter_action();
        }
        WizardRow::AudioSource => {
            let sources = &wiz.env.audio_sources;
            if !sources.is_empty() {
                let idx = sources
                    .iter()
                    .position(|s| s == &wiz.plan.audio_source)
                    .unwrap_or(0);
                let next_idx = if forward {
                    (idx + 1) % sources.len()
                } else {
                    (idx + sources.len() - 1) % sources.len()
                };
                wiz.plan.audio_source = sources[next_idx].clone();
            }
        }
        WizardRow::LogWatcher => {
            wiz.plan.log_watcher_enabled = !wiz.plan.log_watcher_enabled;
        }
        WizardRow::FilterAction => {
            let valid = WizardFilterAction::available_for(
                wiz.plan.detection,
                !wiz.plan.existing_filters.is_empty(),
            );
            let idx = valid
                .iter()
                .position(|&a| a == wiz.plan.filter_action)
                .unwrap_or(0);
            let next_idx = if forward {
                (idx + 1) % valid.len()
            } else {
                (idx + valid.len() - 1) % valid.len()
            };
            wiz.plan.filter_action = valid[next_idx];
        }
        WizardRow::ExistingFilter => {
            let len = wiz.plan.existing_filters.len();
            if len > 0 {
                wiz.plan.existing_filter_idx = if forward {
                    (wiz.plan.existing_filter_idx + 1) % len
                } else {
                    (wiz.plan.existing_filter_idx + len - 1) % len
                };
            }
        }
        WizardRow::VerifyDsp => {
            wiz.plan.verify_sounds_dsp = !wiz.plan.verify_sounds_dsp;
        }
        WizardRow::Feel => {
            let next = if forward {
                wiz.plan.feel.cycle_next()
            } else {
                wiz.plan.feel.cycle_prev()
            };
            wiz.plan.feel = next;
            let mut tmp = SafetyConfig {
                max_intensity: wiz.plan.max_intensity,
                intensity_scale: wiz.plan.intensity_scale,
                preempt_higher_priority: wiz.plan.preempt_higher_priority,
            };
            next.apply(&mut tmp);
            wiz.plan.max_intensity = tmp.max_intensity;
            wiz.plan.intensity_scale = tmp.intensity_scale;
        }
        WizardRow::MaxIntensity => {
            let delta = if forward { 0.05 } else { -0.05 };
            wiz.plan.max_intensity =
                (((wiz.plan.max_intensity + delta) * 20.0).round() / 20.0).clamp(0.05, 1.0);
            wiz.plan.feel = VibrationFeel::detect(&SafetyConfig {
                max_intensity: wiz.plan.max_intensity,
                intensity_scale: wiz.plan.intensity_scale,
                preempt_higher_priority: wiz.plan.preempt_higher_priority,
            });
        }
        WizardRow::IntensityScale => {
            let delta = if forward { 0.05 } else { -0.05 };
            wiz.plan.intensity_scale =
                (((wiz.plan.intensity_scale + delta) * 20.0).round() / 20.0).clamp(0.10, 2.0);
            wiz.plan.feel = VibrationFeel::detect(&SafetyConfig {
                max_intensity: wiz.plan.max_intensity,
                intensity_scale: wiz.plan.intensity_scale,
                preempt_higher_priority: wiz.plan.preempt_higher_priority,
            });
        }
        WizardRow::PreemptHigher => {
            wiz.plan.preempt_higher_priority = !wiz.plan.preempt_higher_priority;
        }
        WizardRow::ServerMode => {
            wiz.plan.server_mode = wiz.plan.server_mode.toggle();
        }
        WizardRow::Theme => {
            let next = cycle_theme_name(&wiz.plan.theme, forward).to_string();
            wiz.plan.theme = next.clone();
            // Live-preview theme immediately (rolled back on Skip)!
            state.config.theme = next;
        }
        WizardRow::FilterDir | WizardRow::SoundSubdir | WizardRow::IntifaceUrl => {}
    }
}

fn spawn_tier_preview(
    state: &mut TuiState,
    tier_key: &str,
    service: &Arc<LootHapticsService>,
    preview_tx: &tokio::sync::mpsc::Sender<(String, bool)>,
) {
    let Some(profile) = state.config.tiers.get(tier_key) else {
        return;
    };
    let steps = profile.steps.clone();
    let label = format!("Preview ({})", profile.label);
    let safety = state.config.safety.clone();
    let tier_owned = tier_key.to_string();
    let svc = service.clone();
    let tx = preview_tx.clone();
    tokio::spawn(async move {
        let res = svc
            .preview_pattern(&tier_owned, &label, &steps, &safety)
            .await;
        let note = if res.accepted {
            (format!("Previewed '{tier_owned}' pattern."), false)
        } else {
            (
                format!(
                    "Preview '{tier_owned}' failed: {}",
                    res.reason.unwrap_or_else(|| "unavailable".into())
                ),
                true,
            )
        };
        let _ = tx.send(note).await;
    });
    state.set_modal_notice(
        format!("Previewing '{tier_key}' pattern ([x] stop)..."),
        false,
    );
}

fn digit_to_tier(d: char) -> &'static str {
    match d {
        '1' => "trash",
        '2' => "normal",
        '3' => "magic",
        '4' => "rare",
        '5' => "unique",
        _ => "jackpot",
    }
}

fn start_update_install(
    state: &mut TuiState,
    install_tx: &tokio::sync::mpsc::Sender<Result<PathBuf, String>>,
) {
    let Some(info) = state.update_info.clone() else {
        return;
    };
    state.update_installing = true;
    let tx = install_tx.clone();
    tokio::spawn(async move {
        let res = crate::updater::install_update(&info)
            .await
            .map_err(|e| e.to_string());
        let _ = tx.send(res).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn sample_tui_state() -> TuiState {
        TuiState::new(
            AppConfig::default(),
            CaptureStatus {
                active: true,
                backend: "pipewire-pulse".into(),
                source: "@DEFAULT_MONITOR@".into(),
                sample_rate: 48_000,
                last_error: None,
            },
            None,
            Some(36401),
            None,
        )
    }

    fn render_to_string(state: &TuiState, w: u16, h: u16) -> String {
        let backend = TestBackend::new(w, h);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render_tui(f, state)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn update_modal_keeps_action_buttons_visible_on_80x24_with_long_release_notes() {
        let mut state = sample_tui_state();
        let huge_markdown = (0..40)
            .map(|i| {
                format!(
                    "- Release item #{i}: extremely long markdown bullet text describing changes across audio DSP, WASAPI loopback, Intiface reconnect, and filter automation"
                )
            })
            .collect::<Vec<_>>()
            .join("\n");

        state.update_info = Some(UpdateInfo {
            current_version: "0.2.0".into(),
            latest_tag: "v0.3.0".into(),
            latest_version: semver::Version::new(0, 3, 0),
            asset_name: "pathofbuttplug2-v0.3.0-x86_64-unknown-linux-musl.tar.gz".into(),
            asset_url: "https://example.invalid/a.tar.gz".into(),
            sums_url: "https://example.invalid/SHA256SUMS.txt".into(),
            release_body: huge_markdown,
        });
        state.modal = ModalState::Update;

        let rendered = render_to_string(&state, 80, 24);
        assert!(
            rendered.contains("[ Update now ]"),
            "Update button was clipped on 80x24 terminal!"
        );
        assert!(
            rendered.contains("[ Later ]"),
            "Later button was clipped on 80x24 terminal!"
        );
    }

    #[test]
    fn config_modal_renders_cleanly_on_80x24_and_narrow_terminals() {
        for (w, h) in [(80u16, 24u16), (52u16, 20u16)] {
            let mut state = sample_tui_state();
            state.modal = ModalState::Config;
            let rendered = render_to_string(&state, w, h);
            assert!(
                rendered.contains("Settings"),
                "Settings title missing on {w}x{h}"
            );
            assert!(
                rendered.contains("s save"),
                "Settings save hint clipped on {w}x{h}"
            );
        }
    }

    #[test]
    fn vibration_editor_tier_list_and_detail_view_render_cleanly_on_80x24_and_narrow() {
        for (w, h) in [(80u16, 24u16), (52u16, 20u16)] {
            let mut state = sample_tui_state();
            state.open_settings(SettingsTab::Vibrations);
            state.set_modal_notice("Inline feedback must be visible", false);
            let list_view = render_to_string(&state, w, h);
            assert!(
                list_view.contains("Vibrations"),
                "Vibrations tab missing on {w}x{h}"
            );
            assert!(
                list_view.contains("jackpot"),
                "jackpot tier missing on {w}x{h}"
            );
            assert!(
                list_view.contains("Inline feedback"),
                "modal_notice missing inside Config modal on {w}x{h}"
            );
            assert!(list_view.contains("s save"), "save hint clipped on {w}x{h}");

            // Drill into jackpot detail editor with extreme 5-digit step values!
            state.config.tiers.get_mut("jackpot").unwrap().steps[0] = HapticStep {
                intensity: 1.0,
                duration_ms: 10_000,
                pause_ms: 10_000,
            };
            state.vibe_editor.editing_tier = Some("jackpot".into());
            state.vibe_editor.detail_row = 4; // Step 1
            state.vibe_editor.step_col = StepColumn::Pause;
            let detail_view = render_to_string(&state, w, h);
            assert!(
                detail_view.contains("jackpot"),
                "tier title missing in detail view on {w}x{h}"
            );
            assert!(
                detail_view.contains("[Gap:10000ms]"),
                "5-digit pause column clipped on {w}x{h}: {detail_view}"
            );
            assert!(
                detail_view.contains("s save"),
                "save hint clipped in detail view on {w}x{h}"
            );
        }
    }

    #[test]
    fn wizard_modal_keeps_action_buttons_visible_across_all_steps_on_80x24_and_narrow() {
        let env = WizardEnvironment {
            poe2_filter_dirs: vec![PathBuf::from("/tmp/poe2")],
            existing_filters: vec![PathBuf::from("/tmp/poe2/NeverSink.filter")],
            existing_custom_sounds: vec![],
            client_log_paths: vec![PathBuf::from("/tmp/poe2/Client.txt")],
            audio_sources: vec!["auto".into(), "default".into()],
        };
        for (w, h) in [(80u16, 24u16), (60u16, 20u16), (52u16, 20u16)] {
            let mut state = sample_tui_state();
            state.open_wizard_with_env(env.clone());
            state.set_modal_notice("Testing rare at cap 85%...", false);

            for (step, expected_btns) in [
                (WizardStep::Detection, vec!["Next", "Skip"]),
                (WizardStep::FilterSounds, vec!["Back", "Next", "Skip"]),
                (WizardStep::Vibrations, vec!["Back", "Review", "Skip"]),
                (WizardStep::Review, vec!["Back", "Apply Setup", "Skip"]),
                (WizardStep::Complete, vec!["Done", "Customize"]),
            ] {
                {
                    let wiz = state.wizard.as_mut().unwrap();
                    wiz.step = step;
                    if step == WizardStep::Complete {
                        wiz.report = Some(WizardExecutionReport {
                            config_saved_path: PathBuf::from("/tmp/config.toml"),
                            applied_config: AppConfig::default(),
                            sounds_written: vec![PathBuf::from("/tmp/poe2/pob2/6jackpot.wav")],
                            watermarked_sounds: vec![],
                            dsp_verified_count: 6,
                            dsp_total_count: 6,
                            filter_written: Some(PathBuf::from(
                                "/tmp/poe2/NeverSink_UberPlusStrict_PathOfButtplug2.filter",
                            )),
                            patched_blocks: 142,
                            warnings: vec![],
                            next_steps: vec![
                                "In PoE2: Options -> Game -> Item Filter -> Reload.".into(),
                            ],
                        });
                    }
                }
                let rendered = render_to_string(&state, w, h);
                assert!(
                    rendered.contains("Setup Wizard"),
                    "Wizard title missing on step {step:?} at {w}x{h}"
                );
                assert!(
                    rendered.contains("Testing rare"),
                    "modal_notice missing inside Wizard modal on step {step:?} at {w}x{h}"
                );
                for expected_btn in expected_btns {
                    assert!(
                        rendered.contains(expected_btn),
                        "Action button '{expected_btn}' clipped on step {step:?} at {w}x{h}"
                    );
                }
            }
        }
    }

    #[test]
    fn vibration_editor_edits_steps_adds_deletes_and_enforces_at_least_one_step() {
        let mut state = sample_tui_state();
        state.open_settings(SettingsTab::Vibrations);
        state.vibe_editor.editing_tier = Some("trash".into());
        assert_eq!(state.config.tiers["trash"].steps.len(), 1);

        // Cannot delete the last remaining step
        state.vibe_editor.detail_row = 4;
        state.delete_step_from_editing_tier();
        assert_eq!(state.config.tiers["trash"].steps.len(), 1);

        // Add a second step and adjust its intensity & duration
        state.add_step_to_editing_tier();
        assert_eq!(state.config.tiers["trash"].steps.len(), 2);
        assert_eq!(state.vibe_editor.detail_row, 5);
        let initial_int = state.config.tiers["trash"].steps[1].intensity;
        state.vibe_editor.step_col = StepColumn::Intensity;
        state.adjust_tier_detail(true);
        assert!(state.config.tiers["trash"].steps[1].intensity > initial_int);

        // Delete the added step
        state.delete_step_from_editing_tier();
        assert_eq!(state.config.tiers["trash"].steps.len(), 1);
    }

    #[test]
    fn wizard_theme_preview_rolls_back_when_skipped() {
        let mut state = sample_tui_state();
        assert_eq!(state.config.theme, "adaptive");
        state.open_wizard_with_env(WizardEnvironment::default());
        {
            let mut wiz = state.wizard.take().unwrap();
            cycle_wizard_row(&mut wiz, &mut state, WizardRow::Theme, true);
            assert_ne!(state.config.theme, "adaptive");
            state.wizard = Some(wiz);
        }
        // Rollback on skip
        state.config = state.original_config.clone();
        assert_eq!(state.config.theme, "adaptive");
    }

    #[test]
    fn step_text_edit_ignores_nan_and_inf_and_accepts_percent_and_decimals() {
        let mut state = sample_tui_state();
        state.open_settings(SettingsTab::Vibrations);
        state.vibe_editor.editing_tier = Some("trash".into());
        state.vibe_editor.detail_row = 4;
        state.vibe_editor.step_col = StepColumn::Intensity;
        let orig = state.config.tiers["trash"].steps[0].intensity;

        for bad in ["NaN", "inf", "-inf", "abc", "-50", "150"] {
            state.edit_buffer = bad.into();
            state.editing_text = true;
            state.commit_tier_detail_text_edit();
            assert!(
                (state.config.tiers["trash"].steps[0].intensity - orig).abs() < 1e-6,
                "invalid input '{bad}' must not alter intensity"
            );
            assert!(
                state.modal_notice.as_ref().is_some_and(|(_, err)| *err),
                "invalid input '{bad}' should surface inline error notice"
            );
        }

        // Regression test: "01" must parse as 1% (0.01), NEVER 100% (1.0)!
        state.edit_buffer = "01".into();
        state.editing_text = true;
        state.commit_tier_detail_text_edit();
        assert!((state.config.tiers["trash"].steps[0].intensity - 0.01).abs() < 1e-6);

        state.edit_buffer = "75".into();
        state.editing_text = true;
        state.commit_tier_detail_text_edit();
        assert!((state.config.tiers["trash"].steps[0].intensity - 0.75).abs() < 1e-6);

        state.edit_buffer = "0.4".into();
        state.editing_text = true;
        state.commit_tier_detail_text_edit();
        assert!((state.config.tiers["trash"].steps[0].intensity - 0.4).abs() < 1e-6);
    }

    #[tokio::test]
    async fn keyboard_config_vibrations_save_and_esc_rollback_work_end_to_end() {
        use crate::config::load_config;
        use crate::intiface::IntifaceBridge;
        use tempfile::tempdir;

        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = sample_tui_state();
        let bridge: Arc<dyn HapticBridge> =
            Arc::new(IntifaceBridge::new("ws://127.0.0.1:12345", None));
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            state.config.clone(),
        ));
        let (reload_tx, reload_rx) = watch::channel(state.config.clone());
        let (preview_tx, _preview_rx) = tokio::sync::mpsc::channel(4);

        // Open Vibrations tab, disable trash, add a step to rare, and save with 's'.
        state.open_settings(SettingsTab::Vibrations);
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        // Toggle trash (row 0) disabled
        handle_config_modal_key(
            key(KeyCode::Char(' ')),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert!(!state.config.tiers["trash"].enabled);

        // Pressing 'p' on a custom tier applies preset 0 (Gentle Tap) first, not skipping it!
        handle_config_modal_key(
            key(KeyCode::Char('p')),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert_eq!(
            matching_preset_index(&state.config.tiers["trash"].steps),
            Some(0)
        );

        // Move down to rare (index 3), enter detail view, add a step, press 's' to save
        for _ in 0..3 {
            handle_config_modal_key(
                key(KeyCode::Down),
                &mut state,
                &cfg_path,
                &bridge,
                &service,
                &reload_tx,
                &preview_tx,
            )
            .await;
        }
        handle_config_modal_key(
            key(KeyCode::Enter),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert_eq!(state.vibe_editor.editing_tier.as_deref(), Some("rare"));
        let before_steps = state.config.tiers["rare"].steps.len();
        handle_config_modal_key(
            key(KeyCode::Char('a')),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert_eq!(state.config.tiers["rare"].steps.len(), before_steps + 1);

        handle_config_modal_key(
            key(KeyCode::Char('s')),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert_eq!(state.modal, ModalState::None);
        assert!(cfg_path.exists());
        let saved = load_config(&cfg_path).unwrap();
        assert!(!saved.tiers["trash"].enabled);
        assert_eq!(saved.tiers["rare"].steps.len(), before_steps + 1);
        assert_eq!(
            reload_rx.borrow().tiers["rare"].steps.len(),
            before_steps + 1
        );

        // Saving an invalid non-ws Intiface URL must fail cleanly inside the modal without closing!
        state.open_settings(SettingsTab::General);
        state.config.intiface_url = "http://invalid-scheme:12345".into();
        handle_config_modal_key(
            key(KeyCode::Char('s')),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert_eq!(state.modal, ModalState::Config);
        assert!(
            state
                .modal_notice
                .as_ref()
                .is_some_and(|(m, is_err)| *is_err && m.contains("ws://"))
        );
        // Esc rolls back the invalid URL too!
        handle_config_modal_key(
            key(KeyCode::Esc),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert_eq!(state.modal, ModalState::None);
        assert_eq!(state.config.intiface_url, "ws://127.0.0.1:12345");

        // Re-open, toggle trash back on, then press Esc -> must roll back!
        state.open_settings(SettingsTab::Vibrations);
        state.vibe_editor.tier_selected = 0;
        handle_config_modal_key(
            key(KeyCode::Char(' ')),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert!(state.config.tiers["trash"].enabled);
        handle_config_modal_key(
            key(KeyCode::Esc),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;
        assert_eq!(state.modal, ModalState::None);
        assert!(!state.config.tiers["trash"].enabled);
    }

    #[tokio::test]
    async fn keyboard_wizard_steps_forward_back_and_first_run_skip_saves_defaults() {
        use crate::intiface::IntifaceBridge;
        use tempfile::tempdir;

        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = sample_tui_state();
        state.is_first_run = true;
        state.open_wizard_with_env(WizardEnvironment::default());

        let bridge: Arc<dyn HapticBridge> =
            Arc::new(IntifaceBridge::new("ws://127.0.0.1:12345", None));
        let service = Arc::new(LootHapticsService::new(bridge, state.config.clone()));
        let (wiz_tx, _wiz_rx) = tokio::sync::mpsc::channel(2);
        let (preview_tx, _preview_rx) = tokio::sync::mpsc::channel(4);
        let (bt_tx, _bt_rx) = tokio::sync::mpsc::channel(4);
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        // Step 1 -> Step 2 -> Step 3 -> Step 4 via Enter
        handle_wizard_modal_key(
            key(KeyCode::Enter),
            &mut state,
            &cfg_path,
            &service,
            &wiz_tx,
            &preview_tx,
            &bt_tx,
        );
        assert_eq!(
            state.wizard.as_ref().unwrap().step,
            WizardStep::FilterSounds
        );
        handle_wizard_modal_key(
            key(KeyCode::Enter),
            &mut state,
            &cfg_path,
            &service,
            &wiz_tx,
            &preview_tx,
            &bt_tx,
        );
        assert_eq!(state.wizard.as_ref().unwrap().step, WizardStep::Vibrations);
        handle_wizard_modal_key(
            key(KeyCode::Enter),
            &mut state,
            &cfg_path,
            &service,
            &wiz_tx,
            &preview_tx,
            &bt_tx,
        );
        assert_eq!(state.wizard.as_ref().unwrap().step, WizardStep::Review);

        // Step back with 'b' -> Step 3, cycle theme (row 5), then Esc skips & rolls back theme + saves defaults
        handle_wizard_modal_key(
            key(KeyCode::Char('b')),
            &mut state,
            &cfg_path,
            &service,
            &wiz_tx,
            &preview_tx,
            &bt_tx,
        );
        assert_eq!(state.wizard.as_ref().unwrap().step, WizardStep::Vibrations);
        state.wizard.as_mut().unwrap().selected_row = 5;
        handle_wizard_modal_key(
            key(KeyCode::Right),
            &mut state,
            &cfg_path,
            &service,
            &wiz_tx,
            &preview_tx,
            &bt_tx,
        );
        assert_ne!(state.config.theme, "adaptive");

        handle_wizard_modal_key(
            key(KeyCode::Esc),
            &mut state,
            &cfg_path,
            &service,
            &wiz_tx,
            &preview_tx,
            &bt_tx,
        );
        assert_eq!(state.modal, ModalState::None);
        assert_eq!(state.config.theme, "adaptive");
        assert!(!state.is_first_run);
        assert!(cfg_path.exists());
    }

    #[test]
    fn wizard_overrides_preserve_screen_only_poe2_dir_and_custom_audio_source() {
        let mut state = sample_tui_state();
        state.config.audio.source = "my-custom-dac-monitor".into();
        let env = WizardEnvironment {
            audio_sources: vec!["auto".into(), "default".into()],
            ..Default::default()
        };
        let overrides = WizardStartupOverrides {
            mode: Some(crate::wizard::WizardDetectionChoice::ScreenOnly),
            poe2_dir: Some(PathBuf::from("/tmp/custom_poe2")),
            server_mode: Some(ServerMode::Embedded),
        };
        state.open_wizard_with_env_and_overrides(env, &overrides);
        let wiz = state.wizard.as_ref().unwrap();
        assert_eq!(wiz.plan.server_mode, ServerMode::Embedded);
        assert_eq!(
            wiz.plan.detection,
            crate::wizard::WizardDetectionChoice::ScreenOnly
        );
        assert_eq!(
            wiz.plan.target_filter_dir,
            PathBuf::from("/tmp/custom_poe2")
        );
        assert!(
            wiz.env
                .audio_sources
                .iter()
                .any(|s| s == "my-custom-dac-monitor"),
            "custom configured audio source must stay in cycle list"
        );
    }

    #[tokio::test]
    async fn devices_modal_renders_switches_mode_and_pairs_selected_device() {
        use crate::config::load_config;
        use crate::intiface::{BridgeDeviceInfo, IntifaceBridge};
        use tempfile::tempdir;

        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = sample_tui_state();
        state.bridge_status = BridgeStatus {
            mode: ServerMode::Embedded,
            connected: true,
            scanning: false,
            url: "embedded://bluetooth-le".into(),
            server_name: Some("Path of Buttplug 2 (Built-in Server)".into()),
            device_name: Some("Lovense Lush 3".into()),
            device_index: Some(0),
            devices: vec!["Lovense Lush 3".into(), "WeVibe Pivot".into()],
            device_details: vec![
                BridgeDeviceInfo {
                    index: 0,
                    name: "Lovense Lush 3".into(),
                    display_name: None,
                    outputs: vec!["Vibrate".into()],
                    selected: true,
                },
                BridgeDeviceInfo {
                    index: 1,
                    name: "WeVibe Pivot".into(),
                    display_name: None,
                    outputs: vec!["Vibrate".into()],
                    selected: false,
                },
            ],
            enabled_transports: vec!["bluetooth-le".into()],
            last_error: None,
        };
        state.open_devices_modal();

        // Renders cleanly on both 80x24 and narrow 58x18 terminals without panic or missing footer.
        for (w, h) in [(80, 24), (58, 18)] {
            let rendered = render_to_string(&state, w, h);
            assert!(rendered.contains("Devices & Pairing"));
            assert!(rendered.contains("Lovense Lush 3"));
            assert!(rendered.contains("Scan"));
            assert!(rendered.contains("Esc Close"));
        }

        let bridge: Arc<dyn HapticBridge> =
            Arc::new(IntifaceBridge::new_from_config(&state.config));
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            state.config.clone(),
        ));
        let (reload_tx, _reload_rx) = watch::channel(state.config.clone());
        let (preview_tx, _preview_rx) = tokio::sync::mpsc::channel(4);
        let (bt_tx, _bt_rx) = tokio::sync::mpsc::channel(4);
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        // Press 'm' -> toggles External -> Embedded and saves immediately.
        handle_devices_modal_key(
            key(KeyCode::Char('m')),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
            &bt_tx,
        )
        .await;
        assert_eq!(state.config.server_mode, ServerMode::Embedded);
        assert_eq!(
            load_config(&cfg_path).unwrap().server_mode,
            ServerMode::Embedded
        );

        // Navigate down to second device ("WeVibe Pivot") and press Enter -> saves preferred device!
        handle_devices_modal_key(
            key(KeyCode::Down),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
            &bt_tx,
        )
        .await;
        handle_devices_modal_key(
            key(KeyCode::Enter),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
            &bt_tx,
        )
        .await;
        assert_eq!(state.config.device_name.as_deref(), Some("WeVibe Pivot"));
        assert_eq!(
            load_config(&cfg_path).unwrap().device_name.as_deref(),
            Some("WeVibe Pivot")
        );

        // Press 'c' -> clears preferred device back to auto-pick.
        handle_devices_modal_key(
            key(KeyCode::Char('c')),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
            &bt_tx,
        )
        .await;
        assert!(state.config.device_name.is_none());
        assert!(load_config(&cfg_path).unwrap().device_name.is_none());

        // Press Esc -> closes Devices modal cleanly.
        handle_devices_modal_key(
            key(KeyCode::Esc),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
            &bt_tx,
        )
        .await;
        assert_eq!(state.modal, ModalState::None);
    }

    #[tokio::test]
    async fn settings_modal_rejects_embedded_mode_with_zero_transports() {
        use crate::intiface::IntifaceBridge;
        use tempfile::tempdir;

        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = sample_tui_state();
        state.open_settings(SettingsTab::General);
        state.config.server_mode = ServerMode::Embedded;
        state.config.embedded.bluetooth_le = false;
        state.config.embedded.websocket_devices = false;
        state.config.embedded.simulated_device = false;

        let bridge: Arc<dyn HapticBridge> =
            Arc::new(IntifaceBridge::new_from_config(&state.original_config));
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            state.original_config.clone(),
        ));
        let (reload_tx, _reload_rx) = watch::channel(state.original_config.clone());
        let (preview_tx, _preview_rx) = tokio::sync::mpsc::channel(4);

        handle_config_modal_key(
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
            &mut state,
            &cfg_path,
            &bridge,
            &service,
            &reload_tx,
            &preview_tx,
        )
        .await;

        assert_eq!(state.modal, ModalState::Config);
        let (msg, is_err) = state.modal_notice.as_ref().expect("expected error notice");
        assert!(*is_err);
        assert!(msg.contains("at least one transport"));
        assert!(!cfg_path.exists());
    }
}
