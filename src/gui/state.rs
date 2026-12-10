use crate::audio_capture::{AudioSourceInfo, CaptureStatus, list_audio_sources};
use crate::config::{
    AppConfig, HapticStep, ServerMode, SoundMode, load_config_without_creating, save_config,
    validate_intiface_url,
};
use crate::desktop_entry::{
    DesktopIntegrationStatus, desktop_integration_status, install_desktop_entry, set_autostart,
    uninstall_desktop_entry,
};
use crate::dsp::{SignalTelemetry, ToneMatch, TonePatternDetector};
use crate::filter::{
    FilterMode, discover_poe2_filter_dirs, patch_filter_file, sanitize_sound_subdir,
    suggested_patched_filter_path, write_filter_file,
};
use crate::intiface::{
    BluetoothAdapterProbe, BridgeStatus, HapticBridge, probe_bluetooth_adapters,
    validate_embedded_device_configs,
};
use crate::service::{HistoryEntry, LootEvent, LootHapticsService, LootHapticsState};
use crate::sounds::{decode_audio_to_mono_f32, embed_watermark, write_sound_pack};
use crate::tray::{TrayCommand, TraySnapshot};
use crate::updater::{UpdateInfo, check_for_update, install_update};
use crate::vibes::VibrationFeel;
use crate::wizard::{
    WizardEnvironment, WizardExecutionReport, WizardPlan, WizardStartupOverrides,
    detect_wizard_environment, execute_wizard_plan,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::{mpsc, watch};

pub const RMS_HISTORY_LEN: usize = 96;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Dashboard,
    Devices,
    Vibrations,
    FilterStudio,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventFilter {
    All,
    Accepted,
    Rejected,
    Audio,
    Log,
    Screen,
    Manual,
}

impl EventFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Accepted => "Accepted",
            Self::Rejected => "Rejected",
            Self::Audio => "Audio",
            Self::Log => "Log",
            Self::Screen => "Screen",
            Self::Manual => "Manual",
        }
    }

    pub fn matches(self, entry: &HistoryEntry) -> bool {
        match self {
            Self::All => true,
            Self::Accepted => entry.accepted,
            Self::Rejected => !entry.accepted,
            Self::Audio => entry.source == "audio",
            Self::Log => entry.source == "log",
            Self::Screen => entry.source == "screen",
            Self::Manual => {
                entry.source != "audio" && entry.source != "log" && entry.source != "screen"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastMessage {
    pub kind: ToastKind,
    pub text: String,
    pub created_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePickTarget {
    WizardFilterDir,
    SoundPackOutDir,
    FilterPatchInput,
    FilterPatchOutput,
    EmbedInputAudio,
    EmbedOutputWav,
    TestAudioFile,
    ClientLogPath,
    EmbeddedBaseDeviceConfig,
    EmbeddedUserDeviceConfig,
}

#[derive(Debug, Clone)]
pub struct PendingConfigSave {
    pub message: String,
    pub ready_at: Instant,
    pub active_drag: bool,
}

#[derive(Debug, Default)]
struct ConfigApplyQueue {
    latest: Option<(u64, AppConfig)>,
}

#[derive(Clone)]
struct ConfigApplyCoordinator {
    config_gen: Arc<AtomicU64>,
    applied_gen: Arc<AtomicU64>,
    io_lock: Arc<std::sync::Mutex<()>>,
    apply_lock: Arc<tokio::sync::Mutex<()>>,
    connect_lock: Arc<tokio::sync::Mutex<()>>,
    queue: Arc<std::sync::Mutex<ConfigApplyQueue>>,
    reconnect_needed_gen: Arc<AtomicU64>,
    connected_gen: Arc<AtomicU64>,
}

impl ConfigApplyCoordinator {
    fn new(config_gen: Arc<AtomicU64>, applied_gen: Arc<AtomicU64>) -> Self {
        Self {
            config_gen,
            applied_gen,
            io_lock: Arc::new(std::sync::Mutex::new(())),
            apply_lock: Arc::new(tokio::sync::Mutex::new(())),
            connect_lock: Arc::new(tokio::sync::Mutex::new(())),
            queue: Arc::new(std::sync::Mutex::new(ConfigApplyQueue::default())),
            reconnect_needed_gen: Arc::new(AtomicU64::new(0)),
            connected_gen: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Atomically write config to disk and enqueue the corresponding generation under a single
    /// I/O lock so on-disk order always matches `ConfigApplyQueue` generation order.
    fn persist_and_enqueue(
        &self,
        config_path: &std::path::Path,
        config_reload_tx: &watch::Sender<AppConfig>,
        next: AppConfig,
        bridge_changed: bool,
    ) -> anyhow::Result<u64> {
        let _io_guard = self.io_lock.lock().unwrap_or_else(|e| e.into_inner());
        save_config(&next, config_path)?;
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let generation = self.config_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = config_reload_tx.send(next.clone());
        q.latest = Some((generation, next));
        if bridge_changed {
            self.reconnect_needed_gen
                .fetch_max(generation, Ordering::SeqCst);
        }
        Ok(generation)
    }

    /// Fast serialized apply phase: updates `service.config` and `bridge.set_target` in strict
    /// generation order without ever blocking behind a slow network `bridge.connect()`.
    async fn drain_updates_only(&self, service: &LootHapticsService) {
        let _guard = self.apply_lock.lock().await;
        loop {
            let next = {
                let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.latest.take()
            };
            let Some((gen_to_apply, cfg_to_apply)) = next else {
                break;
            };
            service.update_config(cfg_to_apply).await;
            self.applied_gen.fetch_max(gen_to_apply, Ordering::SeqCst);
        }
    }

    /// Serialized bridge reconnect phase: guarantees any bridge change's `bridge.connect()` runs
    /// after its corresponding `service.update_config` / `bridge.set_target` has settled, even
    /// when non-bridge saves coalesce on top or a previous connect timed out slowly.
    async fn drain_reconnect(&self, service: &LootHapticsService, bridge: &dyn HapticBridge) {
        let _connect_guard = self.connect_lock.lock().await;
        loop {
            let needed = self.reconnect_needed_gen.load(Ordering::SeqCst);
            if needed == 0 || self.connected_gen.load(Ordering::SeqCst) >= needed {
                break;
            }
            if self.applied_gen.load(Ordering::SeqCst) < needed {
                self.drain_updates_only(service).await;
            }
            let target_applied = self.applied_gen.load(Ordering::SeqCst);
            let _ = bridge.connect().await;
            self.connected_gen
                .fetch_max(target_applied, Ordering::SeqCst);
        }
    }

    async fn drain_all(&self, service: &LootHapticsService, bridge: &dyn HapticBridge) {
        self.drain_updates_only(service).await;
        if self.reconnect_needed_gen.load(Ordering::SeqCst)
            > self.connected_gen.load(Ordering::SeqCst)
        {
            self.drain_reconnect(service, bridge).await;
        }
    }

    #[cfg(test)]
    fn is_reconnect_settled(&self) -> bool {
        self.connected_gen.load(Ordering::SeqCst)
            >= self.reconnect_needed_gen.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone)]
pub struct AudioTestReport {
    pub file: PathBuf,
    pub sample_rate: u32,
    pub duration_ms: u64,
    pub noise_amplitude: f32,
    pub active_bands: Vec<String>,
    pub matches: Vec<ToneMatch>,
}

#[derive(Debug)]
pub enum BgUpdate {
    Snapshot {
        bridge: BridgeStatus,
        service: LootHapticsState,
        history: Vec<HistoryEntry>,
        config: Option<AppConfig>,
    },
    ExternalConfig(AppConfig),
    BluetoothProbe(BluetoothAdapterProbe),
    EnvironmentRefreshed {
        env: WizardEnvironment,
        audio_sources: Vec<AudioSourceInfo>,
        desktop_status: DesktopIntegrationStatus,
    },
    WizardDone {
        result: Result<WizardExecutionReport, String>,
        applied_gen: Option<u64>,
    },
    SoundPackDone(Result<String, String>),
    FilterPatchDone(Result<String, String>),
    WatermarkDone(Result<String, String>),
    AudioTestDone(Result<AudioTestReport, String>),
    UpdateChecked(Result<Option<UpdateInfo>, String>),
    UpdateInstalled(Result<PathBuf, String>),
    DesktopStatusChanged(Result<(DesktopIntegrationStatus, String), String>),
    FilePicked {
        target: FilePickTarget,
        path: PathBuf,
    },
    Toast {
        kind: ToastKind,
        text: String,
    },
}

/// Runtime dependencies passed into the Desktop App from `main.rs`.
pub struct DesktopLaunchContext {
    pub tokio: TokioHandle,
    pub config_path: PathBuf,
    pub initial_config: AppConfig,
    pub bridge: Arc<dyn HapticBridge>,
    pub service: Arc<LootHapticsService>,
    pub capture_status_rx: watch::Receiver<CaptureStatus>,
    pub telemetry_rx: watch::Receiver<SignalTelemetry>,
    pub log_display_rx: watch::Receiver<Option<String>>,
    pub screen_err_rx: watch::Receiver<Option<String>>,
    pub config_reload_tx: watch::Sender<AppConfig>,
    pub active_http_port: Option<u16>,
    pub http_bind_error: Option<String>,
    pub open_wizard_on_start: bool,
    pub is_first_run: bool,
    pub start_minimized: bool,
    pub enable_tray: bool,
    pub wizard_overrides: WizardStartupOverrides,
    pub shutdown_tx: watch::Sender<bool>,
}

pub struct DesktopAppState {
    pub tokio: TokioHandle,
    pub config_path: PathBuf,
    pub config: AppConfig,
    pub bridge: Arc<dyn HapticBridge>,
    pub service: Arc<LootHapticsService>,
    pub capture_status_rx: watch::Receiver<CaptureStatus>,
    pub telemetry_rx: watch::Receiver<SignalTelemetry>,
    pub log_display_rx: watch::Receiver<Option<String>>,
    pub screen_err_rx: watch::Receiver<Option<String>>,
    pub config_reload_tx: watch::Sender<AppConfig>,
    pub shutdown_tx: watch::Sender<bool>,
    pub active_http_port: Option<u16>,
    pub http_bind_error: Option<String>,

    // Live snapshots updated from background poll + watch channels
    pub bridge_status: BridgeStatus,
    pub service_state: LootHapticsState,
    pub history: Vec<HistoryEntry>,
    pub capture_status: CaptureStatus,
    pub telemetry: SignalTelemetry,
    pub rms_history: VecDeque<f32>,
    pub resolved_log_display: Option<String>,
    pub screen_error: Option<String>,

    // Navigation & UI state
    pub active_tab: NavTab,
    pub show_first_run_banner: bool,
    pub event_filter: EventFilter,
    pub event_search: String,
    pub show_event_filters: bool,
    pub toasts: Vec<ToastMessage>,
    pub pending_minimize_to_tray: bool,
    pub pending_quit_daemon: bool,

    // Devices tab
    pub bt_probe: Option<BluetoothAdapterProbe>,
    pub bt_probing: bool,
    pub intiface_url_input: String,
    pub ws_port_input: String,
    pub base_dev_cfg_input: String,
    pub user_dev_cfg_input: String,
    pub manual_device_input: String,

    // Vibrations tab
    pub selected_tier: String,
    pub tier_label_input: String,
    pub tier_label_for_key: String,
    pub new_tier_key_input: String,
    pub new_tier_label_input: String,

    // Filter & Setup Studio tab
    pub wizard_env: WizardEnvironment,
    pub wizard_plan: WizardPlan,
    pub wizard_step: usize,
    pub wizard_running: bool,
    pub wizard_report: Option<WizardExecutionReport>,
    pub wizard_error: Option<String>,
    pub wizard_dir_input: String,

    pub sound_pack_dir_input: String,
    pub sound_pack_mode: SoundMode,
    pub sound_pack_rate: u32,
    pub sound_pack_install_poe2: bool,
    pub sound_pack_subdir: String,
    pub sound_pack_busy: bool,

    pub filter_patch_input: String,
    pub filter_patch_output: String,
    pub filter_patch_subdir: String,
    pub filter_patch_watermark: bool,
    pub filter_patch_busy: bool,
    pub filter_patch_result: Option<String>,

    pub embed_input_path: String,
    pub embed_output_path: String,
    pub embed_tier: String,
    pub embed_mode: SoundMode,
    pub embed_amplitude: f32,
    pub embed_busy: bool,

    pub test_audio_path: String,
    pub test_audio_noise: f32,
    pub test_audio_busy: bool,
    pub test_audio_report: Option<AudioTestReport>,
    pub test_audio_error: Option<String>,

    // Settings tab
    pub audio_sources: Vec<AudioSourceInfo>,
    pub custom_audio_source_input: String,
    pub client_log_input: String,
    pub http_port_input: String,
    pub desktop_status: DesktopIntegrationStatus,
    pub show_toml_preview: bool,

    // Config save synchronization & slider debouncing
    pub config_gen: Arc<AtomicU64>,
    pub applied_config_gen: Arc<AtomicU64>,
    config_apply: ConfigApplyCoordinator,
    pub pending_save: Option<PendingConfigSave>,
    pub draft_drag_this_frame: bool,
    pub draft_commit_requested_this_frame: bool,
    pub color_picker_dragging: bool,

    // Updater
    pub update_checking: bool,
    pub update_installing: bool,
    pub update_info: Option<UpdateInfo>,
    pub update_status_note: Option<String>,

    // Background update channel + window wake callback
    pub bg_tx: mpsc::UnboundedSender<BgUpdate>,
    pub bg_rx: mpsc::UnboundedReceiver<BgUpdate>,
    pub wake_ui: Arc<dyn Fn() + Send + Sync>,
}

impl DesktopAppState {
    pub fn new(ctx: DesktopLaunchContext, wake_ui: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (bg_tx, bg_rx) = mpsc::unbounded_channel();
        let initial_capture = ctx.capture_status_rx.borrow().clone();
        let initial_telemetry = *ctx.telemetry_rx.borrow();
        let initial_log = ctx.log_display_rx.borrow().clone();
        let initial_screen_err = ctx.screen_err_rx.borrow().clone();

        let wizard_env = WizardEnvironment::default();
        let mut wizard_plan = WizardPlan::from_env_and_config(&wizard_env, &ctx.initial_config);
        wizard_plan.apply_overrides(&ctx.wizard_overrides);
        let wizard_dir_input = wizard_plan.target_filter_dir.display().to_string();

        let intiface_url_input = ctx.initial_config.intiface_url.clone();
        let ws_port_input = ctx
            .initial_config
            .embedded
            .device_websocket_port
            .to_string();
        let base_dev_cfg_input = ctx
            .initial_config
            .embedded
            .device_config_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let user_dev_cfg_input = ctx
            .initial_config
            .embedded
            .user_device_config_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let manual_device_input = ctx.initial_config.device_name.clone().unwrap_or_default();
        let custom_audio_source_input = ctx.initial_config.audio.source.clone();
        let client_log_input = ctx
            .initial_config
            .log_watcher
            .client_log_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let http_port_input = ctx.initial_config.http_port.to_string();
        let sound_pack_mode = ctx.initial_config.audio.mode;
        let sound_pack_rate = ctx.initial_config.audio.sample_rate;
        let initial_tier_label = ctx
            .initial_config
            .tiers
            .get("rare")
            .map(|p| p.label.clone())
            .unwrap_or_else(|| "Rare / Maps".to_string());

        let active_tab = if ctx.open_wizard_on_start {
            NavTab::FilterStudio
        } else {
            NavTab::Dashboard
        };

        let mut rms_history = VecDeque::with_capacity(RMS_HISTORY_LEN);
        for _ in 0..RMS_HISTORY_LEN {
            rms_history.push_back(0.0);
        }

        let config_gen = Arc::new(AtomicU64::new(0));
        let applied_config_gen = Arc::new(AtomicU64::new(0));
        let config_apply =
            ConfigApplyCoordinator::new(config_gen.clone(), applied_config_gen.clone());

        let mut state = Self {
            tokio: ctx.tokio,
            config_path: ctx.config_path,
            config: ctx.initial_config,
            bridge: ctx.bridge,
            service: ctx.service,
            capture_status_rx: ctx.capture_status_rx,
            telemetry_rx: ctx.telemetry_rx,
            log_display_rx: ctx.log_display_rx,
            screen_err_rx: ctx.screen_err_rx,
            config_reload_tx: ctx.config_reload_tx,
            shutdown_tx: ctx.shutdown_tx,
            active_http_port: ctx.active_http_port,
            http_bind_error: ctx.http_bind_error,

            bridge_status: BridgeStatus::default(),
            service_state: LootHapticsState::default(),
            history: Vec::new(),
            capture_status: initial_capture,
            telemetry: initial_telemetry,
            rms_history,
            resolved_log_display: initial_log,
            screen_error: initial_screen_err,

            active_tab,
            show_first_run_banner: ctx.is_first_run,
            event_filter: EventFilter::All,
            event_search: String::new(),
            show_event_filters: false,
            toasts: Vec::new(),
            pending_minimize_to_tray: false,
            pending_quit_daemon: false,

            bt_probe: None,
            bt_probing: false,
            intiface_url_input,
            ws_port_input,
            base_dev_cfg_input,
            user_dev_cfg_input,
            manual_device_input,

            selected_tier: "rare".to_string(),
            tier_label_input: initial_tier_label,
            tier_label_for_key: "rare".to_string(),
            new_tier_key_input: String::new(),
            new_tier_label_input: String::new(),

            wizard_env,
            wizard_plan,
            wizard_step: 0,
            wizard_running: false,
            wizard_report: None,
            wizard_error: None,
            wizard_dir_input,

            sound_pack_dir_input: "./sounds".to_string(),
            sound_pack_mode,
            sound_pack_rate,
            sound_pack_install_poe2: true,
            sound_pack_subdir: String::new(),
            sound_pack_busy: false,

            filter_patch_input: String::new(),
            filter_patch_output: String::new(),
            filter_patch_subdir: String::new(),
            filter_patch_watermark: true,
            filter_patch_busy: false,
            filter_patch_result: None,

            embed_input_path: String::new(),
            embed_output_path: "./watermarked.wav".to_string(),
            embed_tier: "jackpot".to_string(),
            embed_mode: SoundMode::Ultrasonic,
            embed_amplitude: 0.22,
            embed_busy: false,

            test_audio_path: String::new(),
            test_audio_noise: 0.15,
            test_audio_busy: false,
            test_audio_report: None,
            test_audio_error: None,

            audio_sources: Vec::new(),
            custom_audio_source_input,
            client_log_input,
            http_port_input,
            desktop_status: desktop_integration_status(),
            show_toml_preview: false,

            config_gen,
            applied_config_gen,
            config_apply,
            pending_save: None,
            draft_drag_this_frame: false,
            draft_commit_requested_this_frame: false,
            color_picker_dragging: false,

            update_checking: false,
            update_installing: false,
            update_info: None,
            update_status_note: None,

            bg_tx,
            bg_rx,
            wake_ui,
        };

        // Kick off initial background probes so startup never stutters.
        state.refresh_environment_async();
        state.probe_bluetooth_async();
        if state.config.desktop.check_updates_on_startup {
            state.check_updates_async(true);
        }

        state
    }

    pub fn push_toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.toasts.push(ToastMessage {
            kind,
            text: text.into(),
            created_at: Instant::now(),
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    pub fn prune_toasts(&mut self) {
        let now = Instant::now();
        self.toasts
            .retain(|t| now.duration_since(t.created_at) < Duration::from_secs(6));
    }

    pub fn build_tray_snapshot(&self, window_visible: bool) -> TraySnapshot {
        TraySnapshot {
            window_visible,
            server_mode: self.config.server_mode,
            connected: self.bridge_status.connected,
            scanning: self.bridge_status.scanning,
            device_name: self.bridge_status.device_name.clone(),
            device_count: self.bridge_status.device_details.len(),
            bridge_error: self.bridge_status.last_error.clone(),
            audio_active: self.capture_status.active,
            audio_source: self.capture_status.source.clone(),
            audio_mode: self.config.audio.mode,
            audio_error: self.capture_status.last_error.clone(),
            log_enabled: self.config.log_watcher.enabled,
            screen_enabled: self.config.screen.enabled,
            active_tier: self.service_state.active_tier.clone(),
            accepted_events: self.service_state.accepted_events,
            max_intensity_pct: (self.config.safety.max_intensity * 100.0).round() as u32,
            intensity_scale_pct: (self.config.safety.intensity_scale * 100.0).round() as u32,
            feel: VibrationFeel::detect(&self.config.safety),
        }
    }

    pub fn switch_tab(&mut self, tab: NavTab) {
        if self.active_tab != tab {
            self.flush_pending_save_now();
            self.active_tab = tab;
        }
    }

    pub fn sync_selected_tier_label(&mut self) {
        if self.tier_label_for_key != self.selected_tier {
            self.tier_label_for_key = self.selected_tier.clone();
            self.tier_label_input = self
                .config
                .tiers
                .get(&self.selected_tier)
                .map(|p| p.label.clone())
                .unwrap_or_default();
        }
    }

    pub fn begin_draft_frame(&mut self) {
        self.draft_drag_this_frame = false;
        self.draft_commit_requested_this_frame = false;
    }

    pub fn request_draft_commit(&mut self) {
        self.draft_commit_requested_this_frame = true;
    }

    pub fn note_draft_drag_active(&mut self) {
        self.draft_drag_this_frame = true;
        if let Some(ref mut pending) = self.pending_save {
            pending.active_drag = true;
        }
    }

    pub fn mark_draft_config_change(
        &mut self,
        message: impl Into<String>,
        dragging: bool,
        commit_now: bool,
    ) {
        let msg = message.into();
        if commit_now {
            self.pending_save = None;
            self.color_picker_dragging = false;
            let next = self.config.clone();
            self.save_and_apply_config(next, &msg);
        } else {
            if dragging {
                self.draft_drag_this_frame = true;
            }
            self.pending_save = Some(PendingConfigSave {
                message: msg,
                ready_at: Instant::now() + Duration::from_millis(350),
                active_drag: dragging,
            });
        }
    }

    /// Reconcile per-frame drag tracking once all UI sections have rendered, then flush any
    /// debounced config draft whose drag has ended and whose idle timer has expired.
    pub fn finish_draft_frame(&mut self, pointer_or_focus_allows_drag: bool) -> Option<Duration> {
        let drag_still_active = self.draft_drag_this_frame && pointer_or_focus_allows_drag;
        if !drag_still_active {
            self.color_picker_dragging = false;
        }
        if let Some(ref mut pending) = self.pending_save {
            pending.active_drag = drag_still_active;
        }
        if !drag_still_active
            && self.draft_commit_requested_this_frame
            && self.pending_save.is_some()
        {
            self.flush_pending_save_now();
            return None;
        }
        self.maybe_flush_pending_save()
    }

    /// Flush any debounced slider/DragValue edit once the drag ends and the idle timer expires.
    /// Returns the remaining wait duration if another timed repaint is needed.
    pub fn maybe_flush_pending_save(&mut self) -> Option<Duration> {
        let (active_drag, ready_at) = {
            let pending = self.pending_save.as_ref()?;
            (pending.active_drag, pending.ready_at)
        };
        if active_drag {
            return Some(Duration::from_millis(120));
        }
        let now = Instant::now();
        if now >= ready_at {
            if let Some(pending) = self.pending_save.take() {
                self.color_picker_dragging = false;
                let next = self.config.clone();
                self.save_and_apply_config(next, &pending.message);
            }
            None
        } else {
            Some(ready_at.saturating_duration_since(now))
        }
    }

    pub fn flush_pending_save_now(&mut self) {
        self.color_picker_dragging = false;
        self.draft_commit_requested_this_frame = false;
        if let Some(pending) = self.pending_save.take() {
            let next = self.config.clone();
            self.save_and_apply_config(next, &pending.message);
        }
    }

    pub fn can_accept_external_config(&self) -> bool {
        self.pending_save.is_none()
            && self.config_gen.load(Ordering::SeqCst)
                == self.applied_config_gen.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub fn is_bridge_reconnect_settled(&self) -> bool {
        self.config_apply.is_reconnect_settled()
    }

    /// Pull latest watch-channel updates and drain all completed background task messages.
    pub fn poll_updates(&mut self) {
        self.prune_toasts();

        if self.capture_status_rx.has_changed().unwrap_or(false) {
            self.capture_status = self.capture_status_rx.borrow_and_update().clone();
        }
        if self.telemetry_rx.has_changed().unwrap_or(false) {
            self.telemetry = *self.telemetry_rx.borrow_and_update();
            if self.rms_history.len() >= RMS_HISTORY_LEN {
                self.rms_history.pop_front();
            }
            self.rms_history.push_back(self.telemetry.rms);
        }
        if self.log_display_rx.has_changed().unwrap_or(false) {
            self.resolved_log_display = self.log_display_rx.borrow_and_update().clone();
        }
        if self.screen_err_rx.has_changed().unwrap_or(false) {
            self.screen_error = self.screen_err_rx.borrow_and_update().clone();
        }

        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgUpdate::Snapshot {
                    bridge,
                    service,
                    history,
                    config,
                } => {
                    self.bridge_status = bridge;
                    self.service_state = service;
                    self.history = history;
                    if let Some(cfg) = config
                        && self.can_accept_external_config()
                        && cfg != self.config
                    {
                        self.sync_inputs_from_config(&cfg);
                        self.config = cfg;
                    }
                }
                BgUpdate::ExternalConfig(cfg) => {
                    if self.can_accept_external_config() && cfg != self.config {
                        self.sync_inputs_from_config(&cfg);
                        self.config = cfg;
                    }
                }
                BgUpdate::BluetoothProbe(probe) => {
                    self.bt_probing = false;
                    self.bt_probe = Some(probe);
                }
                BgUpdate::EnvironmentRefreshed {
                    env,
                    audio_sources,
                    desktop_status,
                } => {
                    self.audio_sources = audio_sources;
                    self.desktop_status = desktop_status;
                    // Refresh wizard targets cleanly if user hasn't customized path yet.
                    let had_fallback = self.wizard_plan.uses_staging_fallback;
                    if had_fallback && let Some(first) = env.poe2_filter_dirs.first() {
                        self.wizard_plan.target_filter_dir = first.clone();
                        self.wizard_plan.uses_staging_fallback = false;
                        self.wizard_dir_input = first.display().to_string();
                    }
                    if self.sound_pack_dir_input == "./sounds"
                        && let Some(first) = env.poe2_filter_dirs.first()
                    {
                        self.sound_pack_dir_input = first.display().to_string();
                    }
                    self.wizard_env = env;
                    self.wizard_plan.refresh_existing_filters();
                }
                BgUpdate::WizardDone {
                    result,
                    applied_gen,
                } => {
                    self.wizard_running = false;
                    match result {
                        Ok(report) => {
                            let is_latest = applied_gen
                                .is_some_and(|g| g == self.config_gen.load(Ordering::SeqCst))
                                && self.pending_save.is_none();
                            if is_latest {
                                let cfg = report.applied_config.clone();
                                self.sync_inputs_from_config(&cfg);
                                self.config = cfg;
                            }
                            self.show_first_run_banner = false;
                            self.wizard_error = None;
                            self.wizard_report = Some(report);
                            self.push_toast(
                                ToastKind::Success,
                                "Setup Wizard complete! Config & PoE2 filter files updated live.",
                            );
                        }
                        Err(err) => {
                            self.wizard_error = Some(err.clone());
                            self.push_toast(ToastKind::Error, format!("Wizard failed: {err}"));
                        }
                    }
                }
                BgUpdate::SoundPackDone(res) => {
                    self.sound_pack_busy = false;
                    match res {
                        Ok(msg) => self.push_toast(ToastKind::Success, msg),
                        Err(err) => self.push_toast(ToastKind::Error, err),
                    }
                }
                BgUpdate::FilterPatchDone(res) => {
                    self.filter_patch_busy = false;
                    match res {
                        Ok(msg) => {
                            self.filter_patch_result = Some(msg.clone());
                            self.push_toast(ToastKind::Success, msg);
                        }
                        Err(err) => {
                            self.filter_patch_result = Some(format!("Error: {err}"));
                            self.push_toast(ToastKind::Error, err);
                        }
                    }
                }
                BgUpdate::WatermarkDone(res) => {
                    self.embed_busy = false;
                    match res {
                        Ok(msg) => self.push_toast(ToastKind::Success, msg),
                        Err(err) => self.push_toast(ToastKind::Error, err),
                    }
                }
                BgUpdate::AudioTestDone(res) => {
                    self.test_audio_busy = false;
                    match res {
                        Ok(report) => {
                            self.test_audio_error = None;
                            let count = report.matches.len();
                            self.test_audio_report = Some(report);
                            if count > 0 {
                                self.push_toast(
                                    ToastKind::Success,
                                    format!("DSP detected {count} loot cue match(es)!"),
                                );
                            } else {
                                self.push_toast(
                                    ToastKind::Warn,
                                    "No loot cues matched in this file under current settings.",
                                );
                            }
                        }
                        Err(err) => {
                            self.test_audio_error = Some(err.clone());
                            self.push_toast(ToastKind::Error, format!("Audio test failed: {err}"));
                        }
                    }
                }
                BgUpdate::UpdateChecked(res) => {
                    self.update_checking = false;
                    match res {
                        Ok(Some(info)) => {
                            self.update_status_note = Some(format!(
                                "Update available: v{} -> {}",
                                info.current_version, info.latest_tag
                            ));
                            self.update_info = Some(info);
                        }
                        Ok(None) => {
                            self.update_info = None;
                            self.update_status_note =
                                Some(format!("Up to date (v{})", env!("CARGO_PKG_VERSION")));
                        }
                        Err(err) => {
                            self.update_status_note = Some(format!("Update check failed: {err}"));
                        }
                    }
                }
                BgUpdate::UpdateInstalled(res) => {
                    self.update_installing = false;
                    match res {
                        Ok(path) => {
                            self.update_status_note = Some(format!(
                                "Updated {} (SHA-256 verified). Restart to run the new version!",
                                path.display()
                            ));
                            self.push_toast(
                                ToastKind::Success,
                                "Update installed (SHA-256 verified)! Restart the app to finish.",
                            );
                            self.update_info = None;
                        }
                        Err(err) => {
                            self.update_status_note = Some(format!("Update failed: {err}"));
                            self.push_toast(ToastKind::Error, format!("Update failed: {err}"));
                        }
                    }
                }
                BgUpdate::DesktopStatusChanged(res) => match res {
                    Ok((status, msg)) => {
                        self.desktop_status = status;
                        self.push_toast(ToastKind::Success, msg);
                    }
                    Err(err) => self.push_toast(ToastKind::Error, err),
                },
                BgUpdate::FilePicked { target, path } => {
                    let s = path.display().to_string();
                    match target {
                        FilePickTarget::WizardFilterDir => {
                            self.wizard_dir_input = s;
                            self.wizard_plan.target_filter_dir = path;
                            self.wizard_plan.uses_staging_fallback = false;
                            self.wizard_plan.refresh_existing_filters();
                        }
                        FilePickTarget::SoundPackOutDir => {
                            self.sound_pack_dir_input = s;
                        }
                        FilePickTarget::FilterPatchInput => {
                            let suggested = suggested_patched_filter_path(&path);
                            self.filter_patch_input = s;
                            self.filter_patch_output = suggested.display().to_string();
                        }
                        FilePickTarget::FilterPatchOutput => {
                            self.filter_patch_output = s;
                        }
                        FilePickTarget::EmbedInputAudio => {
                            let stem = path
                                .file_stem()
                                .and_then(|n| n.to_str())
                                .unwrap_or("watermarked");
                            let out = path
                                .parent()
                                .unwrap_or_else(|| std::path::Path::new("."))
                                .join(format!("{stem}_pob2.wav"));
                            self.embed_input_path = s;
                            self.embed_output_path = out.display().to_string();
                        }
                        FilePickTarget::EmbedOutputWav => {
                            self.embed_output_path = s;
                        }
                        FilePickTarget::TestAudioFile => {
                            self.test_audio_path = s;
                        }
                        FilePickTarget::ClientLogPath => {
                            self.client_log_input = s;
                            let mut next = self.config.clone();
                            next.log_watcher.client_log_path = Some(path);
                            next.log_watcher.enabled = true;
                            self.save_and_apply_config(next, "Updated PoE2 Client.txt path");
                        }
                        FilePickTarget::EmbeddedBaseDeviceConfig => {
                            self.base_dev_cfg_input = s;
                            let mut next = self.config.clone();
                            next.embedded.device_config_path = Some(path);
                            self.save_and_apply_config(
                                next,
                                "Updated custom base device config path",
                            );
                        }
                        FilePickTarget::EmbeddedUserDeviceConfig => {
                            self.user_dev_cfg_input = s;
                            let mut next = self.config.clone();
                            next.embedded.user_device_config_path = Some(path);
                            self.save_and_apply_config(
                                next,
                                "Updated custom user device config path",
                            );
                        }
                    }
                }
                BgUpdate::Toast { kind, text } => {
                    self.push_toast(kind, text);
                }
            }
        }
    }

    pub fn sync_inputs_from_config(&mut self, cfg: &AppConfig) {
        self.intiface_url_input = cfg.intiface_url.clone();
        self.ws_port_input = cfg.embedded.device_websocket_port.to_string();
        self.base_dev_cfg_input = cfg
            .embedded
            .device_config_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        self.user_dev_cfg_input = cfg
            .embedded
            .user_device_config_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        self.manual_device_input = cfg.device_name.clone().unwrap_or_default();
        self.custom_audio_source_input = cfg.audio.source.clone();
        self.client_log_input = cfg
            .log_watcher
            .client_log_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        self.http_port_input = cfg.http_port.to_string();
        if let Some(p) = cfg.tiers.get(&self.selected_tier) {
            self.tier_label_input = p.label.clone();
            self.tier_label_for_key = self.selected_tier.clone();
        }
    }

    /// Normalize, validate, save atomically to disk, and hot-reload live across bridge + detectors.
    pub fn save_and_apply_config(&mut self, mut next: AppConfig, success_msg: &str) {
        if next.server_mode == ServerMode::External {
            match validate_intiface_url(&next.intiface_url) {
                Ok(valid) => next.intiface_url = valid,
                Err(err) => {
                    self.push_toast(ToastKind::Error, err.to_string());
                    return;
                }
            }
        } else if !next.embedded.has_any_transport() {
            self.push_toast(
                ToastKind::Error,
                "Enable at least one Built-in Server transport (Bluetooth LE, WebSocket, or Simulated).",
            );
            return;
        }

        if (next.embedded.device_config_path.is_some()
            || next.embedded.user_device_config_path.is_some())
            && let Err(err) = validate_embedded_device_configs(&next.embedded)
        {
            self.push_toast(ToastKind::Error, format!("Device config invalid: {err}"));
            return;
        }

        if let Err(err) = next.normalize() {
            self.push_toast(ToastKind::Error, format!("Invalid config: {err}"));
            return;
        }

        let bridge_changed = next.server_mode != self.config.server_mode
            || next.intiface_url != self.config.intiface_url
            || next.embedded != self.config.embedded;

        if let Err(err) = self.config_apply.persist_and_enqueue(
            &self.config_path,
            &self.config_reload_tx,
            next.clone(),
            bridge_changed,
        ) {
            self.push_toast(ToastKind::Error, format!("Failed to save config: {err}"));
            return;
        }

        self.pending_save = None;
        self.draft_commit_requested_this_frame = false;
        self.color_picker_dragging = false;
        self.sync_inputs_from_config(&next);
        self.config = next;

        let service = self.service.clone();
        let bridge = self.bridge.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        let config_apply = self.config_apply.clone();
        let msg = success_msg.to_string();
        self.tokio.spawn(async move {
            config_apply
                .drain_all(service.as_ref(), bridge.as_ref())
                .await;
            let _ = tx.send(BgUpdate::Toast {
                kind: ToastKind::Success,
                text: msg,
            });
            wake();
        });
    }

    pub fn reload_config_from_disk(&mut self) {
        match load_config_without_creating(&self.config_path) {
            Ok((reloaded, true)) => {
                self.save_and_apply_config(reloaded, "Reloaded configuration from disk");
            }
            Ok((_, false)) => {
                self.push_toast(
                    ToastKind::Warn,
                    format!(
                        "No config file on disk yet at {}",
                        self.config_path.display()
                    ),
                );
            }
            Err(err) => {
                self.push_toast(ToastKind::Error, format!("Failed to read config: {err}"));
            }
        }
    }

    pub fn trigger_tier_async(&self, tier: String, preview: bool) {
        let service = self.service.clone();
        let config_apply = self.config_apply.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            // Ensure any just-saved pattern edit or device selection is applied before previewing.
            config_apply.drain_updates_only(service.as_ref()).await;
            let cfg = service.config().await;
            let res = if preview {
                if let Some(profile) = cfg.tiers.get(&tier) {
                    service
                        .preview_pattern(
                            &tier,
                            &format!("Desktop Preview ({})", profile.label),
                            &profile.steps,
                            &cfg.safety,
                        )
                        .await
                } else {
                    service
                        .trigger(LootEvent {
                            tier: tier.clone(),
                            label: Some(format!("Desktop Test ({tier})")),
                            source: Some("desktop".into()),
                            confidence: None,
                        })
                        .await
                }
            } else {
                service
                    .trigger(LootEvent {
                        tier: tier.clone(),
                        label: None,
                        source: Some("desktop".into()),
                        confidence: None,
                    })
                    .await
            };
            if res.accepted {
                let _ = tx.send(BgUpdate::Toast {
                    kind: ToastKind::Info,
                    text: format!("Triggered tier '{tier}'"),
                });
            } else if let Some(reason) = res.reason {
                let _ = tx.send(BgUpdate::Toast {
                    kind: ToastKind::Warn,
                    text: reason,
                });
            }
            wake();
        });
    }

    pub fn send_test_pulse_async(&self) {
        let service = self.service.clone();
        let config_apply = self.config_apply.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            // Ensure any just-saved device selection or safety cap edit is applied before pulsing.
            config_apply.drain_updates_only(service.as_ref()).await;
            let cfg = service.config().await;
            let steps = [HapticStep {
                intensity: 0.35,
                duration_ms: 240,
                pause_ms: 0,
            }];
            let res = service
                .preview_pattern("pair_test", "Desktop Test Pulse", &steps, &cfg.safety)
                .await;
            if res.accepted {
                let _ = tx.send(BgUpdate::Toast {
                    kind: ToastKind::Success,
                    text: "Sent gentle confirmation pulse!".into(),
                });
            } else {
                let _ = tx.send(BgUpdate::Toast {
                    kind: ToastKind::Warn,
                    text: res
                        .reason
                        .unwrap_or_else(|| "No haptic toy connected".into()),
                });
            }
            wake();
        });
    }

    pub fn emergency_stop_async(&self) {
        let service = self.service.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            match service.emergency_stop().await {
                Ok(()) => {
                    let _ = tx.send(BgUpdate::Toast {
                        kind: ToastKind::Warn,
                        text: "EMERGENCY STOP sent to all devices.".into(),
                    });
                }
                Err(err) => {
                    let _ = tx.send(BgUpdate::Toast {
                        kind: ToastKind::Error,
                        text: format!("Emergency stop error: {err}"),
                    });
                }
            }
            wake();
        });
    }

    pub fn connect_bridge_async(&self) {
        let bridge = self.bridge.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            match bridge.connect().await {
                Ok(()) => {
                    let _ = tx.send(BgUpdate::Toast {
                        kind: ToastKind::Success,
                        text: "Connected to haptic server.".into(),
                    });
                }
                Err(err) => {
                    let _ = tx.send(BgUpdate::Toast {
                        kind: ToastKind::Error,
                        text: format!("Connect failed: {err}"),
                    });
                }
            }
            wake();
        });
    }

    pub fn disconnect_bridge_async(&self) {
        let bridge = self.bridge.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            let _ = bridge.disconnect().await;
            let _ = tx.send(BgUpdate::Toast {
                kind: ToastKind::Info,
                text: "Disconnected from haptic server.".into(),
            });
            wake();
        });
    }

    pub fn toggle_scan_async(&self) {
        let bridge = self.bridge.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            let currently_scanning = bridge.status().await.scanning;
            let res = if currently_scanning {
                bridge.stop_scanning().await
            } else {
                bridge.start_scanning().await
            };
            match res {
                Ok(()) => {
                    let _ = tx.send(BgUpdate::Toast {
                        kind: ToastKind::Info,
                        text: if currently_scanning {
                            "Stopped scanning for devices.".into()
                        } else {
                            "Scanning for haptic devices… turn your toy ON!".into()
                        },
                    });
                }
                Err(err) => {
                    let _ = tx.send(BgUpdate::Toast {
                        kind: ToastKind::Error,
                        text: format!("Scan error: {err}"),
                    });
                }
            }
            wake();
        });
    }

    pub fn probe_bluetooth_async(&mut self) {
        if self.bt_probing {
            return;
        }
        self.bt_probing = true;
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            let probe = probe_bluetooth_adapters().await;
            let _ = tx.send(BgUpdate::BluetoothProbe(probe));
            wake();
        });
    }

    pub fn refresh_environment_async(&self) {
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn_blocking(move || {
            let env = detect_wizard_environment();
            let audio_sources = list_audio_sources();
            let desktop_status = desktop_integration_status();
            let _ = tx.send(BgUpdate::EnvironmentRefreshed {
                env,
                audio_sources,
                desktop_status,
            });
            wake();
        });
    }

    pub fn run_wizard_async(&mut self) {
        if self.wizard_running {
            return;
        }
        // Sync any typed directory path even if the user clicked Apply before defocusing.
        let trimmed_dir = self.wizard_dir_input.trim();
        if !trimmed_dir.is_empty() {
            let typed = crate::wizard::expand_tilde_path(trimmed_dir);
            if typed != self.wizard_plan.target_filter_dir {
                self.wizard_plan.target_filter_dir = typed;
                self.wizard_plan.uses_staging_fallback = false;
                self.wizard_plan.refresh_existing_filters();
            }
        }
        self.flush_pending_save_now();
        self.wizard_running = true;
        self.wizard_error = None;
        let plan = self.wizard_plan.clone();
        let base_cfg = self.config.clone();
        let cfg_path = self.config_path.clone();
        let service = self.service.clone();
        let bridge = self.bridge.clone();
        let reload_tx = self.config_reload_tx.clone();
        let config_apply = self.config_apply.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();

        self.tokio.spawn(async move {
            let cfg_path_for_exec = cfg_path.clone();
            let result = tokio::task::spawn_blocking(move || {
                execute_wizard_plan(&plan, &base_cfg, &cfg_path_for_exec)
            })
            .await;

            match result {
                Ok(Ok(report)) => {
                    match config_apply.persist_and_enqueue(
                        &cfg_path,
                        &reload_tx,
                        report.applied_config.clone(),
                        true,
                    ) {
                        Ok(wizard_gen) => {
                            // Apply config to service immediately and notify the UI before slow
                            // bridge.connect() so follow-up tray/UI edits see the wizard config.
                            config_apply.drain_updates_only(service.as_ref()).await;
                            let _ = tx.send(BgUpdate::WizardDone {
                                result: Ok(report),
                                applied_gen: Some(wizard_gen),
                            });
                            wake();
                            config_apply
                                .drain_reconnect(service.as_ref(), bridge.as_ref())
                                .await;
                        }
                        Err(err) => {
                            let _ = tx.send(BgUpdate::WizardDone {
                                result: Err(format!("Failed to persist wizard config: {err:#}")),
                                applied_gen: None,
                            });
                        }
                    }
                }
                Ok(Err(err)) => {
                    let _ = tx.send(BgUpdate::WizardDone {
                        result: Err(format!("{err:#}")),
                        applied_gen: None,
                    });
                }
                Err(join_err) => {
                    let _ = tx.send(BgUpdate::WizardDone {
                        result: Err(join_err.to_string()),
                        applied_gen: None,
                    });
                }
            }
            wake();
        });
    }

    pub fn run_filter_patch_async(&mut self) {
        if self.filter_patch_busy {
            return;
        }
        let raw_in = self.filter_patch_input.trim();
        if raw_in.is_empty() {
            self.push_toast(
                ToastKind::Error,
                "Choose an existing PoE2 .filter file to clone & patch first.",
            );
            return;
        }
        let input = crate::wizard::expand_tilde_path(raw_in);
        let output = if self.filter_patch_output.trim().is_empty() {
            suggested_patched_filter_path(&input)
        } else {
            crate::wizard::expand_tilde_path(self.filter_patch_output.trim())
        };
        let subdir = sanitize_sound_subdir(&self.filter_patch_subdir);
        let watermark = self.filter_patch_watermark;
        let cfg = self.config.clone();
        self.filter_patch_busy = true;
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();

        self.tokio.spawn_blocking(move || {
            let sub_opt = (!subdir.is_empty()).then_some(subdir.as_str());
            let res = patch_filter_file(&input, &output, &cfg, sub_opt, watermark).map(|rep| {
                format!(
                    "Patched {} block(s) -> {} (watermarked {} custom sound(s))",
                    rep.patched_blocks,
                    rep.output_path.display(),
                    rep.watermarked_files.len()
                )
            });
            let _ = tx.send(BgUpdate::FilterPatchDone(
                res.map_err(|e| format!("Filter patch failed: {e:#}")),
            ));
            wake();
        });
    }

    pub fn install_starter_filter_async(&mut self, mode: FilterMode) {
        if self.filter_patch_busy {
            return;
        }
        let subdir = sanitize_sound_subdir(&self.filter_patch_subdir);
        let cfg = self.config.clone();
        self.filter_patch_busy = true;
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();

        self.tokio.spawn_blocking(move || {
            let res = (|| -> anyhow::Result<String> {
                let dirs = discover_poe2_filter_dirs();
                if dirs.is_empty() {
                    anyhow::bail!(
                        "Could not auto-detect PoE2 filter folder. Use the Setup Wizard above to pick a folder."
                    );
                }
                let sub_opt = (!subdir.is_empty()).then_some(subdir.as_str());
                let mut written = Vec::new();
                for dir in dirs {
                    let target = dir.join("PathOfButtplug2.filter");
                    write_filter_file(&cfg, &target, mode, sub_opt)?;
                    written.push(target.display().to_string());
                }
                Ok(format!(
                    "Installed PathOfButtplug2.filter into {}",
                    written.join(", ")
                ))
            })();
            let _ = tx.send(BgUpdate::FilterPatchDone(
                res.map_err(|e| format!("Filter install failed: {e:#}")),
            ));
            wake();
        });
    }

    pub fn generate_sound_pack_async(&mut self) {
        if self.sound_pack_busy {
            return;
        }
        self.sound_pack_busy = true;
        let cfg = self.config.clone();
        let out_dir = PathBuf::from(self.sound_pack_dir_input.trim());
        let mode = self.sound_pack_mode;
        let rate = self.sound_pack_rate;
        let install_poe2 = self.sound_pack_install_poe2;
        let subdir = sanitize_sound_subdir(&self.sound_pack_subdir);
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();

        self.tokio.spawn_blocking(move || {
            let res = (|| -> anyhow::Result<String> {
                let mut count = 0usize;
                if install_poe2 {
                    let dirs = discover_poe2_filter_dirs();
                    if dirs.is_empty() {
                        anyhow::bail!(
                            "Could not auto-detect PoE2 filter folder. Uncheck 'Install into PoE2' to write into a custom folder."
                        );
                    }
                    for dir in dirs {
                        let target = if subdir.is_empty() {
                            dir
                        } else {
                            dir.join(&subdir)
                        };
                        let (_m, files) = write_sound_pack(&cfg, &target, rate, mode)?;
                        count += files.len();
                    }
                    Ok(format!(
                        "Installed {count} {} WAV cue file(s) directly into PoE2!",
                        mode.as_str()
                    ))
                } else {
                    let (_m, files) = write_sound_pack(&cfg, &out_dir, rate, mode)?;
                    Ok(format!(
                        "Generated {} {} WAV file(s) in {}",
                        files.len(),
                        mode.as_str(),
                        out_dir.display()
                    ))
                }
            })();

            let _ = tx.send(BgUpdate::SoundPackDone(
                res.map_err(|e| format!("Sound generation failed: {e:#}")),
            ));
            wake();
        });
    }

    pub fn run_watermark_async(&mut self) {
        if self.embed_busy {
            return;
        }
        let input = PathBuf::from(self.embed_input_path.trim());
        let output = PathBuf::from(self.embed_output_path.trim());
        if self.embed_input_path.trim().is_empty() || self.embed_output_path.trim().is_empty() {
            self.push_toast(
                ToastKind::Error,
                "Choose both an input audio file and output WAV path.",
            );
            return;
        }
        self.embed_busy = true;
        let cfg = self.config.clone();
        let tier = self.embed_tier.clone();
        let mode = self.embed_mode;
        let amp = self.embed_amplitude;
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();

        self.tokio.spawn_blocking(move || {
            let res = embed_watermark(&cfg, &input, &tier, mode, &output, amp).map(|bytes| {
                format!(
                    "Embedded {} '{tier}' signature -> {} ({} KB)",
                    mode.as_str(),
                    output.display(),
                    bytes / 1024
                )
            });
            let _ = tx.send(BgUpdate::WatermarkDone(
                res.map_err(|e| format!("Watermark failed: {e:#}")),
            ));
            wake();
        });
    }

    pub fn run_audio_test_async(&mut self) {
        if self.test_audio_busy {
            return;
        }
        if self.test_audio_path.trim().is_empty() {
            self.push_toast(
                ToastKind::Error,
                "Choose a WAV, MP3, or OGG file to test first.",
            );
            return;
        }
        self.test_audio_busy = true;
        self.test_audio_error = None;
        let file = PathBuf::from(self.test_audio_path.trim());
        let noise_amplitude = self.test_audio_noise;
        let cfg = self.config.clone();
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();

        self.tokio.spawn_blocking(move || {
            let res = (|| -> anyhow::Result<AudioTestReport> {
                let (sample_rate, mut samples) = decode_audio_to_mono_f32(&file)?;
                if noise_amplitude > 0.0 {
                    let mut seed = 0x5EED_CAFE_1234_5678_u64;
                    for sample in &mut samples {
                        seed ^= seed >> 12;
                        seed ^= seed << 25;
                        seed ^= seed >> 27;
                        let val = seed.wrapping_mul(0x2545F4914F6CDD1D);
                        let unit = ((val >> 40) as f32 / ((1u32 << 24) as f32)) * 2.0 - 1.0;
                        *sample = (*sample + unit * noise_amplitude).clamp(-1.0, 1.0);
                    }
                }
                samples.extend(std::iter::repeat_n(0.0_f32, 2048));
                let mut detector = TonePatternDetector::from_config(&cfg, sample_rate);
                let matches = detector.push_with_trace(&samples, |_| {});
                Ok(AudioTestReport {
                    file,
                    sample_rate,
                    duration_ms: (samples.len() as u64 * 1000) / (sample_rate.max(1) as u64),
                    noise_amplitude,
                    active_bands: detector
                        .active_bands()
                        .into_iter()
                        .map(|b| b.as_str().to_string())
                        .collect(),
                    matches,
                })
            })();
            let _ = tx.send(BgUpdate::AudioTestDone(res.map_err(|e| format!("{e:#}"))));
            wake();
        });
    }

    pub fn check_updates_async(&mut self, silent_if_current: bool) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            let res = check_for_update().await;
            match res {
                Ok(info) => {
                    if !silent_if_current && info.is_none() {
                        let _ = tx.send(BgUpdate::Toast {
                            kind: ToastKind::Success,
                            text: format!(
                                "Path of Buttplug 2 v{} is up to date!",
                                env!("CARGO_PKG_VERSION")
                            ),
                        });
                    }
                    let _ = tx.send(BgUpdate::UpdateChecked(Ok(info)));
                }
                Err(err) => {
                    if !silent_if_current {
                        let _ = tx.send(BgUpdate::Toast {
                            kind: ToastKind::Warn,
                            text: format!("Update check failed: {err}"),
                        });
                    }
                    let _ = tx.send(BgUpdate::UpdateChecked(Err(err.to_string())));
                }
            }
            wake();
        });
    }

    pub fn install_update_async(&mut self) {
        if self.update_installing {
            return;
        }
        let Some(info) = self.update_info.clone() else {
            return;
        };
        self.update_installing = true;
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn(async move {
            let res = install_update(&info).await.map_err(|e| format!("{e:#}"));
            let _ = tx.send(BgUpdate::UpdateInstalled(res));
            wake();
        });
    }

    pub fn install_desktop_shortcut_async(&self, autostart: bool) {
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn_blocking(move || {
            let res = install_desktop_entry(autostart)
                .map(|st| {
                    (
                        st,
                        "Installed desktop application launcher shortcut!".to_string(),
                    )
                })
                .map_err(|e| format!("Failed to install shortcut: {e:#}"));
            let _ = tx.send(BgUpdate::DesktopStatusChanged(res));
            wake();
        });
    }

    pub fn uninstall_desktop_shortcut_async(&self) {
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn_blocking(move || {
            let res = uninstall_desktop_entry()
                .map(|st| {
                    (
                        st,
                        "Removed desktop launcher & autostart entries.".to_string(),
                    )
                })
                .map_err(|e| format!("Failed to uninstall shortcut: {e:#}"));
            let _ = tx.send(BgUpdate::DesktopStatusChanged(res));
            wake();
        });
    }

    pub fn toggle_autostart_async(&self, enabled: bool) {
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        self.tokio.spawn_blocking(move || {
            let msg = if enabled {
                "Enabled launch at login (starts minimized in tray)."
            } else {
                "Disabled launch at login."
            };
            let res = set_autostart(enabled)
                .map(|st| (st, msg.to_string()))
                .map_err(|e| format!("Failed to update autostart: {e:#}"));
            let _ = tx.send(BgUpdate::DesktopStatusChanged(res));
            wake();
        });
    }

    /// Spawn a non-blocking native file/folder picker dialog via `rfd`.
    pub fn spawn_file_picker(&self, target: FilePickTarget) {
        let tx = self.bg_tx.clone();
        let wake = self.wake_ui.clone();
        std::thread::spawn(move || {
            let picked = match target {
                FilePickTarget::WizardFilterDir | FilePickTarget::SoundPackOutDir => {
                    rfd::FileDialog::new()
                        .set_title("Choose Folder")
                        .pick_folder()
                }
                FilePickTarget::FilterPatchInput => rfd::FileDialog::new()
                    .set_title("Select PoE2 .filter File to Clone & Patch")
                    .add_filter("PoE2 Loot Filter", &["filter"])
                    .pick_file(),
                FilePickTarget::FilterPatchOutput => rfd::FileDialog::new()
                    .set_title("Save Patched PoE2 .filter File")
                    .add_filter("PoE2 Loot Filter", &["filter"])
                    .set_file_name("PathOfButtplug2_Patched.filter")
                    .save_file(),
                FilePickTarget::EmbedInputAudio | FilePickTarget::TestAudioFile => {
                    rfd::FileDialog::new()
                        .set_title("Choose Audio File")
                        .add_filter("Audio (WAV, MP3, OGG)", &["wav", "mp3", "ogg"])
                        .pick_file()
                }
                FilePickTarget::EmbedOutputWav => rfd::FileDialog::new()
                    .set_title("Save Watermarked WAV")
                    .add_filter("WAV Audio", &["wav"])
                    .set_file_name("watermarked.wav")
                    .save_file(),
                FilePickTarget::ClientLogPath => rfd::FileDialog::new()
                    .set_title("Select PoE2 Client.txt")
                    .add_filter("Log File", &["txt", "log"])
                    .pick_file(),
                FilePickTarget::EmbeddedBaseDeviceConfig
                | FilePickTarget::EmbeddedUserDeviceConfig => rfd::FileDialog::new()
                    .set_title("Select Buttplug Device Config JSON")
                    .add_filter("JSON", &["json"])
                    .pick_file(),
            };
            if let Some(path) = picked {
                let _ = tx.send(BgUpdate::FilePicked { target, path });
                wake();
            }
        });
    }

    /// Execute a command received from the system tray icon / taskbar menu.
    pub fn handle_tray_command(&mut self, cmd: TrayCommand) {
        // Always drain any pending external config updates before applying tray config mutations
        // so CLI/HTTP config reloads made while hidden in tray are never overwritten.
        self.poll_updates();
        match cmd {
            TrayCommand::ToggleWindow | TrayCommand::ShowWindow | TrayCommand::HideWindow => {}
            TrayCommand::OpenWizard => {
                self.switch_tab(NavTab::FilterStudio);
                self.wizard_step = 0;
            }
            TrayCommand::EmergencyStop => {
                self.emergency_stop_async();
            }
            TrayCommand::TestTier(tier) => {
                self.trigger_tier_async(tier, true);
            }
            TrayCommand::ToggleScan => {
                self.toggle_scan_async();
            }
            TrayCommand::Reconnect => {
                self.connect_bridge_async();
            }
            TrayCommand::SetServerMode(mode) => {
                let mut next = self.config.clone();
                next.server_mode = mode;
                if mode == ServerMode::Embedded && !next.embedded.has_any_transport() {
                    next.embedded.bluetooth_le = true;
                }
                self.save_and_apply_config(
                    next,
                    &format!("Switched haptic server to {}", mode.label()),
                );
            }
            TrayCommand::ToggleLogWatcher => {
                let mut next = self.config.clone();
                next.log_watcher.enabled = !next.log_watcher.enabled;
                let msg = if next.log_watcher.enabled {
                    "Enabled Client.txt Log Watcher"
                } else {
                    "Paused Client.txt Log Watcher"
                };
                self.save_and_apply_config(next, msg);
            }
            TrayCommand::ToggleScreenDetector => {
                let mut next = self.config.clone();
                next.screen.enabled = !next.screen.enabled;
                let msg = if next.screen.enabled {
                    "Enabled Screen RGB Scanner"
                } else {
                    "Disabled Screen RGB Scanner"
                };
                self.save_and_apply_config(next, msg);
            }
            TrayCommand::SetSoundMode(mode) => {
                let mut next = self.config.clone();
                next.audio.mode = mode;
                self.save_and_apply_config(
                    next,
                    &format!("Audio detection mode -> {}", mode.as_str()),
                );
            }
            TrayCommand::SetFeel(feel) => {
                let mut next = self.config.clone();
                feel.apply(&mut next.safety);
                self.save_and_apply_config(next, &format!("Applied {} safety feel", feel.label()));
            }
            TrayCommand::QuitDaemon => {
                self.pending_quit_daemon = true;
            }
        }
    }
}
