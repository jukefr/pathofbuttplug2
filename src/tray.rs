use crate::config::{ServerMode, SoundMode};
use crate::icon::TrayStatusKind;
use crate::vibes::VibrationFeel;

pub const QUICK_TEST_TIERS: &[(&str, &str)] = &[
    ("trash", "Trash (1)"),
    ("normal", "Currency / Normal (2)"),
    ("magic", "Magic (3)"),
    ("rare", "Rare / Maps (4)"),
    ("unique", "Unique (5)"),
    ("jackpot", "Jackpot (6)"),
    ("death", "Character Death"),
    ("level_up", "Level Up"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraySnapshot {
    pub window_visible: bool,
    pub server_mode: ServerMode,
    pub connected: bool,
    pub scanning: bool,
    pub device_name: Option<String>,
    pub device_count: usize,
    pub bridge_error: Option<String>,
    pub audio_active: bool,
    pub audio_source: String,
    pub audio_mode: SoundMode,
    pub audio_error: Option<String>,
    pub log_enabled: bool,
    pub screen_enabled: bool,
    pub active_tier: Option<String>,
    pub accepted_events: u64,
    pub max_intensity_pct: u32,
    pub intensity_scale_pct: u32,
    pub feel: VibrationFeel,
}

impl Default for TraySnapshot {
    fn default() -> Self {
        Self {
            window_visible: true,
            server_mode: ServerMode::External,
            connected: false,
            scanning: false,
            device_name: None,
            device_count: 0,
            bridge_error: None,
            audio_active: false,
            audio_source: "auto".to_string(),
            audio_mode: SoundMode::Audible,
            audio_error: None,
            log_enabled: true,
            screen_enabled: false,
            active_tier: None,
            accepted_events: 0,
            max_intensity_pct: 100,
            intensity_scale_pct: 100,
            feel: VibrationFeel::Custom,
        }
    }
}

impl TraySnapshot {
    pub fn status_kind(&self) -> TrayStatusKind {
        if self.active_tier.is_some() {
            TrayStatusKind::Vibrating
        } else if self.bridge_error.is_some() || self.audio_error.is_some() {
            TrayStatusKind::Error
        } else if self.connected && self.device_count > 0 {
            TrayStatusKind::Ready
        } else if self.scanning {
            TrayStatusKind::Scanning
        } else {
            TrayStatusKind::Disconnected
        }
    }

    pub fn toy_status_line(&self) -> String {
        if let Some(ref tier) = self.active_tier {
            return format!(
                "Vibrating: {} ({})",
                tier.to_uppercase(),
                self.server_mode.short_label()
            );
        }
        if let Some(ref err) = self.bridge_error {
            let short = truncate_label(err, 44);
            return format!("Server Error: {short}");
        }
        if self.connected && self.device_count > 0 {
            let dev = self.device_name.as_deref().unwrap_or("Haptic Device");
            let suffix = if self.device_count > 1 {
                format!(" (+{} more)", self.device_count - 1)
            } else {
                String::new()
            };
            format!(
                "Toy: {}{} ({})",
                truncate_label(dev, 30),
                suffix,
                self.server_mode.short_label()
            )
        } else if self.scanning {
            format!("Scanning for toys ({})...", self.server_mode.short_label())
        } else if self.connected {
            format!(
                "Connected ({}) — No toy paired",
                self.server_mode.short_label()
            )
        } else {
            format!("Disconnected ({})", self.server_mode.short_label())
        }
    }

    pub fn detector_status_line(&self) -> String {
        let audio = if let Some(ref err) = self.audio_error {
            format!("Audio Err ({})", truncate_label(err, 22))
        } else if self.audio_active {
            format!("Audio: {}", self.audio_mode.as_str())
        } else {
            "Audio: starting".to_string()
        };
        let log = if self.log_enabled {
            "Log: On"
        } else {
            "Log: Off"
        };
        let screen = if self.screen_enabled {
            " · Screen: On"
        } else {
            ""
        };
        format!("{audio} · {log}{screen} · {} drops", self.accepted_events)
    }

    pub fn safety_status_line(&self) -> String {
        format!(
            "Safety: {} · Max {}% · Scale {}%",
            self.feel.label(),
            self.max_intensity_pct,
            self.intensity_scale_pct
        )
    }

    pub fn tooltip_title(&self) -> String {
        format!("Path of Buttplug 2 v{}", env!("CARGO_PKG_VERSION"))
    }

    #[cfg(any(target_os = "linux", test))]
    pub fn tooltip_body(&self) -> String {
        format!(
            "{}\n{}\n{}",
            self.toy_status_line(),
            self.detector_status_line(),
            self.safety_status_line()
        )
    }

    #[cfg(any(target_os = "windows", test))]
    pub fn compact_tooltip(&self) -> String {
        // Windows Shell_NotifyIconW szTip is limited to 127 UTF-16 code units.
        let full = format!(
            "Path of Buttplug 2 — {} | {}",
            self.toy_status_line(),
            self.detector_status_line()
        );
        truncate_label(&full, 120)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    ToggleWindow,
    ShowWindow,
    HideWindow,
    OpenWizard,
    EmergencyStop,
    TestTier(String),
    ToggleScan,
    Reconnect,
    SetServerMode(ServerMode),
    ToggleLogWatcher,
    ToggleScreenDetector,
    SetSoundMode(SoundMode),
    SetFeel(VibrationFeel),
    QuitDaemon,
}

#[allow(dead_code)]
pub fn parse_menu_command(id: &str) -> Option<TrayCommand> {
    if let Some(tier) = id.strip_prefix("test_tier:") {
        if !tier.is_empty() {
            return Some(TrayCommand::TestTier(tier.to_string()));
        }
        return None;
    }
    match id {
        "toggle_window" => Some(TrayCommand::ToggleWindow),
        "show_window" => Some(TrayCommand::ShowWindow),
        "hide_window" => Some(TrayCommand::HideWindow),
        "open_wizard" => Some(TrayCommand::OpenWizard),
        "emergency_stop" => Some(TrayCommand::EmergencyStop),
        "toggle_scan" => Some(TrayCommand::ToggleScan),
        "reconnect" => Some(TrayCommand::Reconnect),
        "mode_embedded" => Some(TrayCommand::SetServerMode(ServerMode::Embedded)),
        "mode_external" => Some(TrayCommand::SetServerMode(ServerMode::External)),
        "toggle_log" => Some(TrayCommand::ToggleLogWatcher),
        "toggle_screen" => Some(TrayCommand::ToggleScreenDetector),
        "sound_audible" => Some(TrayCommand::SetSoundMode(SoundMode::Audible)),
        "sound_ultrasonic" => Some(TrayCommand::SetSoundMode(SoundMode::Ultrasonic)),
        "sound_legacy" => Some(TrayCommand::SetSoundMode(SoundMode::Legacy)),
        "feel_gentle" => Some(TrayCommand::SetFeel(VibrationFeel::Gentle)),
        "feel_balanced" => Some(TrayCommand::SetFeel(VibrationFeel::Balanced)),
        "feel_intense" => Some(TrayCommand::SetFeel(VibrationFeel::Intense)),
        "quit_daemon" => Some(TrayCommand::QuitDaemon),
        _ => None,
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    let trimmed = clean.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(any(target_os = "linux", test))]
fn escape_ksni_label(s: &str) -> String {
    s.replace('_', "__")
}

#[cfg(any(target_os = "windows", test))]
fn escape_win_menu_label(s: &str) -> String {
    s.replace('&', "&&")
}

// ---------------------------------------------------------------------------
// Linux StatusNotifierItem implementation via pure-Rust `ksni` (D-Bus / zbus)
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
pub mod linux_tray {
    use super::*;
    use crate::icon::{render_app_icon_rgba, rgba_to_argb32_be};
    use ksni::menu::{CheckmarkItem, MenuItem, RadioGroup, RadioItem, StandardItem, SubMenu};
    use ksni::{Category, Handle, Icon, Status, ToolTip, Tray, TrayMethods};
    use std::collections::HashMap;
    use std::sync::Arc;

    pub type TrayCallback = Arc<dyn Fn(TrayCommand) + Send + Sync + 'static>;

    pub struct Pob2KsniTray {
        snapshot: TraySnapshot,
        callback: TrayCallback,
        icon_cache: HashMap<TrayStatusKind, Vec<u8>>,
    }

    impl Pob2KsniTray {
        fn new(snapshot: TraySnapshot, callback: TrayCallback) -> Self {
            let mut icon_cache = HashMap::new();
            for kind in [
                TrayStatusKind::Ready,
                TrayStatusKind::Vibrating,
                TrayStatusKind::Scanning,
                TrayStatusKind::Disconnected,
                TrayStatusKind::Error,
            ] {
                let rgba = render_app_icon_rgba(64, kind);
                icon_cache.insert(kind, rgba_to_argb32_be(&rgba));
            }
            Self {
                snapshot,
                callback,
                icon_cache,
            }
        }

        fn emit(&self, cmd: TrayCommand) {
            (self.callback)(cmd);
        }
    }

    impl Tray for Pob2KsniTray {
        fn id(&self) -> String {
            "pathofbuttplug2".to_string()
        }

        fn category(&self) -> Category {
            Category::ApplicationStatus
        }

        fn title(&self) -> String {
            "Path of Buttplug 2".to_string()
        }

        fn status(&self) -> Status {
            match self.snapshot.status_kind() {
                TrayStatusKind::Vibrating | TrayStatusKind::Error => Status::NeedsAttention,
                _ => Status::Active,
            }
        }

        fn icon_pixmap(&self) -> Vec<Icon> {
            let kind = self.snapshot.status_kind();
            let data = self
                .icon_cache
                .get(&kind)
                .cloned()
                .unwrap_or_else(|| rgba_to_argb32_be(&render_app_icon_rgba(64, kind)));
            vec![Icon {
                width: 64,
                height: 64,
                data,
            }]
        }

        fn tool_tip(&self) -> ToolTip {
            ToolTip {
                icon_name: String::new(),
                icon_pixmap: Vec::new(),
                title: self.snapshot.tooltip_title(),
                description: self.snapshot.tooltip_body(),
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            self.emit(TrayCommand::ToggleWindow);
        }

        fn secondary_activate(&mut self, _x: i32, _y: i32) {
            self.emit(TrayCommand::EmergencyStop);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let s = &self.snapshot;
            let show_label = if s.window_visible {
                "Hide Dashboard to Tray"
            } else {
                "Show Dashboard"
            };
            let scan_label = if s.scanning {
                "Stop Device Scan"
            } else {
                "Start Device Scan"
            };

            let tier_items: Vec<MenuItem<Self>> = QUICK_TEST_TIERS
                .iter()
                .map(|&(tier, label)| {
                    let tier_owned = tier.to_string();
                    MenuItem::Standard(StandardItem {
                        label: escape_ksni_label(label),
                        activate: Box::new(move |this: &mut Self| {
                            this.emit(TrayCommand::TestTier(tier_owned.clone()));
                        }),
                        ..Default::default()
                    })
                })
                .collect();

            let mode_idx = match s.server_mode {
                ServerMode::Embedded => 0,
                ServerMode::External => 1,
            };
            let sound_idx = match s.audio_mode {
                SoundMode::Audible => 0,
                SoundMode::Ultrasonic => 1,
                SoundMode::Legacy => 2,
            };
            let feel_idx = match s.feel {
                VibrationFeel::Gentle => 0,
                VibrationFeel::Balanced => 1,
                VibrationFeel::Intense => 2,
                VibrationFeel::Custom => 3,
            };

            vec![
                MenuItem::Standard(StandardItem {
                    label: escape_ksni_label(&s.tooltip_title()),
                    enabled: false,
                    ..Default::default()
                }),
                MenuItem::Standard(StandardItem {
                    label: escape_ksni_label(&s.toy_status_line()),
                    enabled: false,
                    ..Default::default()
                }),
                MenuItem::Standard(StandardItem {
                    label: escape_ksni_label(&s.detector_status_line()),
                    enabled: false,
                    ..Default::default()
                }),
                MenuItem::Standard(StandardItem {
                    label: escape_ksni_label(&s.safety_status_line()),
                    enabled: false,
                    ..Default::default()
                }),
                MenuItem::Separator,
                MenuItem::Standard(StandardItem {
                    label: show_label.to_string(),
                    activate: Box::new(|this: &mut Self| {
                        this.emit(TrayCommand::ToggleWindow);
                    }),
                    ..Default::default()
                }),
                MenuItem::Standard(StandardItem {
                    label: "Emergency Stop All Toys".to_string(),
                    activate: Box::new(|this: &mut Self| {
                        this.emit(TrayCommand::EmergencyStop);
                    }),
                    ..Default::default()
                }),
                MenuItem::SubMenu(SubMenu {
                    label: "Quick Test Tier".to_string(),
                    submenu: tier_items,
                    ..Default::default()
                }),
                MenuItem::SubMenu(SubMenu {
                    label: "Devices & Haptic Server".to_string(),
                    submenu: vec![
                        MenuItem::Standard(StandardItem {
                            label: scan_label.to_string(),
                            activate: Box::new(|this: &mut Self| {
                                this.emit(TrayCommand::ToggleScan);
                            }),
                            ..Default::default()
                        }),
                        MenuItem::Standard(StandardItem {
                            label: "Reconnect Server".to_string(),
                            activate: Box::new(|this: &mut Self| {
                                this.emit(TrayCommand::Reconnect);
                            }),
                            ..Default::default()
                        }),
                        MenuItem::Separator,
                        MenuItem::RadioGroup(RadioGroup {
                            selected: mode_idx,
                            select: Box::new(|this: &mut Self, idx| match idx {
                                0 => this.emit(TrayCommand::SetServerMode(ServerMode::Embedded)),
                                _ => this.emit(TrayCommand::SetServerMode(ServerMode::External)),
                            }),
                            options: vec![
                                RadioItem {
                                    label: "Built-in Buttplug Server".to_string(),
                                    ..Default::default()
                                },
                                RadioItem {
                                    label: "External Intiface Central".to_string(),
                                    ..Default::default()
                                },
                            ],
                        }),
                    ],
                    ..Default::default()
                }),
                MenuItem::SubMenu(SubMenu {
                    label: "Detectors".to_string(),
                    submenu: vec![
                        MenuItem::Checkmark(CheckmarkItem {
                            label: "Client.txt Log Watcher".to_string(),
                            checked: s.log_enabled,
                            activate: Box::new(|this: &mut Self| {
                                this.emit(TrayCommand::ToggleLogWatcher);
                            }),
                            ..Default::default()
                        }),
                        MenuItem::Checkmark(CheckmarkItem {
                            label: "Silent Screen RGB Scanner".to_string(),
                            checked: s.screen_enabled,
                            activate: Box::new(|this: &mut Self| {
                                this.emit(TrayCommand::ToggleScreenDetector);
                            }),
                            ..Default::default()
                        }),
                        MenuItem::Separator,
                        MenuItem::RadioGroup(RadioGroup {
                            selected: sound_idx,
                            select: Box::new(|this: &mut Self, idx| match idx {
                                0 => this.emit(TrayCommand::SetSoundMode(SoundMode::Audible)),
                                1 => this.emit(TrayCommand::SetSoundMode(SoundMode::Ultrasonic)),
                                _ => this.emit(TrayCommand::SetSoundMode(SoundMode::Legacy)),
                            }),
                            options: vec![
                                RadioItem {
                                    label: "Audio Mode: Audible".to_string(),
                                    ..Default::default()
                                },
                                RadioItem {
                                    label: "Audio Mode: Ultrasonic".to_string(),
                                    ..Default::default()
                                },
                                RadioItem {
                                    label: "Audio Mode: Legacy".to_string(),
                                    ..Default::default()
                                },
                            ],
                        }),
                    ],
                    ..Default::default()
                }),
                MenuItem::SubMenu(SubMenu {
                    label: "Safety Feel".to_string(),
                    submenu: vec![MenuItem::RadioGroup(RadioGroup {
                        selected: feel_idx,
                        select: Box::new(|this: &mut Self, idx| match idx {
                            0 => this.emit(TrayCommand::SetFeel(VibrationFeel::Gentle)),
                            1 => this.emit(TrayCommand::SetFeel(VibrationFeel::Balanced)),
                            2 => this.emit(TrayCommand::SetFeel(VibrationFeel::Intense)),
                            _ => {}
                        }),
                        options: vec![
                            RadioItem {
                                label: "Gentle (55% cap, 70% scale)".to_string(),
                                ..Default::default()
                            },
                            RadioItem {
                                label: "Balanced (85% cap, 100% scale)".to_string(),
                                ..Default::default()
                            },
                            RadioItem {
                                label: "Intense (100% cap, 125% scale)".to_string(),
                                ..Default::default()
                            },
                            RadioItem {
                                label: "Custom".to_string(),
                                enabled: false,
                                ..Default::default()
                            },
                        ],
                    })],
                    ..Default::default()
                }),
                MenuItem::Separator,
                MenuItem::Standard(StandardItem {
                    label: "Open Setup Wizard".to_string(),
                    activate: Box::new(|this: &mut Self| {
                        this.emit(TrayCommand::OpenWizard);
                    }),
                    ..Default::default()
                }),
                MenuItem::Standard(StandardItem {
                    label: "Quit Daemon (Stop Toys & Exit)".to_string(),
                    activate: Box::new(|this: &mut Self| {
                        this.emit(TrayCommand::QuitDaemon);
                    }),
                    ..Default::default()
                }),
            ]
        }
    }

    #[derive(Clone)]
    pub struct LinuxTrayHandle {
        inner: Handle<Pob2KsniTray>,
    }

    impl LinuxTrayHandle {
        pub async fn spawn(initial: TraySnapshot, callback: TrayCallback) -> anyhow::Result<Self> {
            let tray = Pob2KsniTray::new(initial, callback);
            let handle = tray
                .assume_sni_available(true)
                .spawn()
                .await
                .map_err(|err| anyhow::anyhow!("Failed to register Linux system tray: {err}"))?;
            Ok(Self { inner: handle })
        }

        pub async fn update(&self, snapshot: TraySnapshot) {
            let _ = self
                .inner
                .update(move |tray| {
                    tray.snapshot = snapshot;
                })
                .await;
        }

        pub async fn shutdown(&self) {
            self.inner.shutdown().await;
        }
    }
}

// ---------------------------------------------------------------------------
// Windows native taskbar tray icon via `tray-icon` + `muda` (Shell_NotifyIconW)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
pub mod windows_tray {
    use super::*;
    use crate::icon::render_app_icon_rgba;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };

    pub type TrayCallback = Arc<dyn Fn(TrayCommand) + Send + Sync + 'static>;

    struct WindowsTrayMenuHandles {
        hdr_toy: MenuItem,
        hdr_det: MenuItem,
        hdr_safe: MenuItem,
        show_item: MenuItem,
        scan_item: MenuItem,
        mode_emb: CheckMenuItem,
        mode_ext: CheckMenuItem,
        log_item: CheckMenuItem,
        screen_item: CheckMenuItem,
        m_aud: CheckMenuItem,
        m_ult: CheckMenuItem,
        m_leg: CheckMenuItem,
        f_gentle: CheckMenuItem,
        f_bal: CheckMenuItem,
        f_int: CheckMenuItem,
    }

    pub struct WindowsTrayHost {
        tray: TrayIcon,
        handles: WindowsTrayMenuHandles,
        last_kind: TrayStatusKind,
        last_snapshot: TraySnapshot,
    }

    impl WindowsTrayHost {
        pub fn new(initial: TraySnapshot, callback: TrayCallback) -> anyhow::Result<Self> {
            let cb_icon = callback.clone();
            let suppress_next_left_up = Arc::new(AtomicBool::new(false));
            TrayIconEvent::set_event_handler(Some(move |event| match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => {
                    if suppress_next_left_up.swap(false, Ordering::SeqCst) {
                        return;
                    }
                    cb_icon(TrayCommand::ToggleWindow);
                }
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    // On Windows, WM_LBUTTONDBLCLK is followed by a trailing WM_LBUTTONUP.
                    // Suppress that trailing Up event so double-clicking reliably focuses
                    // the window instead of opening and immediately hiding it again.
                    suppress_next_left_up.store(true, Ordering::SeqCst);
                    cb_icon(TrayCommand::ShowWindow);
                }
                TrayIconEvent::Click {
                    button: MouseButton::Middle,
                    button_state: MouseButtonState::Up,
                    ..
                } => {
                    cb_icon(TrayCommand::EmergencyStop);
                }
                _ => {}
            }));

            let cb_menu = callback;
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                if let Some(cmd) = parse_menu_command(event.id().as_ref()) {
                    cb_menu(cmd);
                }
            })));

            let kind = initial.status_kind();
            let icon = make_win_icon(kind)?;
            let (menu, handles) = build_win_menu(&initial)?;

            // Intentionally omit `.with_guid(...)`: on unsigned executables, Windows binds
            // NIF_GUID to the exact binary path (breaking moves/reinstalls) and tray-icon 0.28's
            // `set_tooltip` omits NIF_GUID on modify calls.
            let tray = TrayIconBuilder::new()
                .with_id("pathofbuttplug2")
                .with_tooltip(initial.compact_tooltip())
                .with_icon(icon)
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_menu_on_right_click(true)
                .build()
                .map_err(|err| {
                    anyhow::anyhow!("Failed to create Windows taskbar tray icon: {err}")
                })?;

            Ok(Self {
                tray,
                handles,
                last_kind: kind,
                last_snapshot: initial,
            })
        }

        pub fn update(&mut self, snapshot: &TraySnapshot) {
            if self.last_snapshot == *snapshot {
                return;
            }
            let kind = snapshot.status_kind();
            if kind != self.last_kind
                && let Ok(icon) = make_win_icon(kind)
            {
                let _ = self.tray.set_icon(Some(icon));
                self.last_kind = kind;
            }

            let new_tip = snapshot.compact_tooltip();
            if new_tip != self.last_snapshot.compact_tooltip() {
                let _ = self.tray.set_tooltip(Some(new_tip));
            }

            // Update menu items in-place so an actively open right-click tray menu is never
            // destroyed or dismissed when loot drops increment counters in the background.
            let toy_line = escape_win_menu_label(&snapshot.toy_status_line());
            if toy_line != escape_win_menu_label(&self.last_snapshot.toy_status_line()) {
                self.handles.hdr_toy.set_text(toy_line);
            }
            let det_line = escape_win_menu_label(&snapshot.detector_status_line());
            if det_line != escape_win_menu_label(&self.last_snapshot.detector_status_line()) {
                self.handles.hdr_det.set_text(det_line);
            }
            let safe_line = escape_win_menu_label(&snapshot.safety_status_line());
            if safe_line != escape_win_menu_label(&self.last_snapshot.safety_status_line()) {
                self.handles.hdr_safe.set_text(safe_line);
            }

            if snapshot.window_visible != self.last_snapshot.window_visible {
                self.handles.show_item.set_text(if snapshot.window_visible {
                    "Hide Dashboard to Tray"
                } else {
                    "Show Dashboard"
                });
            }
            if snapshot.scanning != self.last_snapshot.scanning {
                self.handles.scan_item.set_text(if snapshot.scanning {
                    "Stop Device Scan"
                } else {
                    "Start Device Scan"
                });
            }
            if snapshot.server_mode != self.last_snapshot.server_mode {
                self.handles
                    .mode_emb
                    .set_checked(snapshot.server_mode == ServerMode::Embedded);
                self.handles
                    .mode_ext
                    .set_checked(snapshot.server_mode == ServerMode::External);
            }
            if snapshot.log_enabled != self.last_snapshot.log_enabled {
                self.handles.log_item.set_checked(snapshot.log_enabled);
            }
            if snapshot.screen_enabled != self.last_snapshot.screen_enabled {
                self.handles
                    .screen_item
                    .set_checked(snapshot.screen_enabled);
            }
            if snapshot.audio_mode != self.last_snapshot.audio_mode {
                self.handles
                    .m_aud
                    .set_checked(snapshot.audio_mode == SoundMode::Audible);
                self.handles
                    .m_ult
                    .set_checked(snapshot.audio_mode == SoundMode::Ultrasonic);
                self.handles
                    .m_leg
                    .set_checked(snapshot.audio_mode == SoundMode::Legacy);
            }
            if snapshot.feel != self.last_snapshot.feel {
                self.handles
                    .f_gentle
                    .set_checked(snapshot.feel == VibrationFeel::Gentle);
                self.handles
                    .f_bal
                    .set_checked(snapshot.feel == VibrationFeel::Balanced);
                self.handles
                    .f_int
                    .set_checked(snapshot.feel == VibrationFeel::Intense);
            }

            self.last_snapshot = snapshot.clone();
        }
    }

    fn make_win_icon(kind: TrayStatusKind) -> anyhow::Result<Icon> {
        let rgba = render_app_icon_rgba(32, kind);
        Icon::from_rgba(rgba, 32, 32)
            .map_err(|err| anyhow::anyhow!("Failed to build Windows tray icon bitmap: {err}"))
    }

    fn build_win_menu(s: &TraySnapshot) -> anyhow::Result<(Menu, WindowsTrayMenuHandles)> {
        let menu = Menu::new();

        let hdr_title = MenuItem::with_id(
            "info_title",
            escape_win_menu_label(&s.tooltip_title()),
            false,
            None,
        );
        let hdr_toy = MenuItem::with_id(
            "info_toy",
            escape_win_menu_label(&s.toy_status_line()),
            false,
            None,
        );
        let hdr_det = MenuItem::with_id(
            "info_det",
            escape_win_menu_label(&s.detector_status_line()),
            false,
            None,
        );
        let hdr_safe = MenuItem::with_id(
            "info_safe",
            escape_win_menu_label(&s.safety_status_line()),
            false,
            None,
        );

        let show_label = if s.window_visible {
            "Hide Dashboard to Tray"
        } else {
            "Show Dashboard"
        };
        let show_item = MenuItem::with_id("toggle_window", show_label, true, None);
        let stop_item = MenuItem::with_id("emergency_stop", "Emergency Stop All Toys", true, None);

        let test_sub = Submenu::new("Quick Test Tier", true);
        for &(tier, label) in QUICK_TEST_TIERS {
            let item = MenuItem::with_id(
                format!("test_tier:{tier}"),
                escape_win_menu_label(label),
                true,
                None,
            );
            test_sub.append(&item)?;
        }

        let server_sub = Submenu::new("Devices & Haptic Server", true);
        let scan_label = if s.scanning {
            "Stop Device Scan"
        } else {
            "Start Device Scan"
        };
        let scan_item = MenuItem::with_id("toggle_scan", scan_label, true, None);
        let reconn_item = MenuItem::with_id("reconnect", "Reconnect Server", true, None);
        let mode_emb = CheckMenuItem::with_id(
            "mode_embedded",
            "Built-in Buttplug Server",
            true,
            s.server_mode == ServerMode::Embedded,
            None,
        );
        let mode_ext = CheckMenuItem::with_id(
            "mode_external",
            "External Intiface Central",
            true,
            s.server_mode == ServerMode::External,
            None,
        );
        server_sub.append_items(&[
            &scan_item,
            &reconn_item,
            &PredefinedMenuItem::separator(),
            &mode_emb,
            &mode_ext,
        ])?;

        let det_sub = Submenu::new("Detectors", true);
        let log_item = CheckMenuItem::with_id(
            "toggle_log",
            "Client.txt Log Watcher",
            true,
            s.log_enabled,
            None,
        );
        let screen_item = CheckMenuItem::with_id(
            "toggle_screen",
            "Silent Screen RGB Scanner",
            true,
            s.screen_enabled,
            None,
        );
        let m_aud = CheckMenuItem::with_id(
            "sound_audible",
            "Audio Mode: Audible",
            true,
            s.audio_mode == SoundMode::Audible,
            None,
        );
        let m_ult = CheckMenuItem::with_id(
            "sound_ultrasonic",
            "Audio Mode: Ultrasonic",
            true,
            s.audio_mode == SoundMode::Ultrasonic,
            None,
        );
        let m_leg = CheckMenuItem::with_id(
            "sound_legacy",
            "Audio Mode: Legacy",
            true,
            s.audio_mode == SoundMode::Legacy,
            None,
        );
        det_sub.append_items(&[
            &log_item,
            &screen_item,
            &PredefinedMenuItem::separator(),
            &m_aud,
            &m_ult,
            &m_leg,
        ])?;

        let feel_sub = Submenu::new("Safety Feel", true);
        let f_gentle = CheckMenuItem::with_id(
            "feel_gentle",
            "Gentle (55% cap, 70% scale)",
            true,
            s.feel == VibrationFeel::Gentle,
            None,
        );
        let f_bal = CheckMenuItem::with_id(
            "feel_balanced",
            "Balanced (85% cap, 100% scale)",
            true,
            s.feel == VibrationFeel::Balanced,
            None,
        );
        let f_int = CheckMenuItem::with_id(
            "feel_intense",
            "Intense (100% cap, 125% scale)",
            true,
            s.feel == VibrationFeel::Intense,
            None,
        );
        feel_sub.append_items(&[&f_gentle, &f_bal, &f_int])?;

        let wizard_item = MenuItem::with_id("open_wizard", "Open Setup Wizard", true, None);
        let quit_item =
            MenuItem::with_id("quit_daemon", "Quit Daemon (Stop Toys & Exit)", true, None);

        menu.append_items(&[
            &hdr_title,
            &hdr_toy,
            &hdr_det,
            &hdr_safe,
            &PredefinedMenuItem::separator(),
            &show_item,
            &stop_item,
            &test_sub,
            &server_sub,
            &det_sub,
            &feel_sub,
            &PredefinedMenuItem::separator(),
            &wizard_item,
            &quit_item,
        ])?;

        let handles = WindowsTrayMenuHandles {
            hdr_toy,
            hdr_det,
            hdr_safe,
            show_item,
            scan_item,
            mode_emb,
            mode_ext,
            log_item,
            screen_item,
            m_aud,
            m_ult,
            m_leg,
            f_gentle,
            f_bal,
            f_int,
        };

        Ok((menu, handles))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_snapshot_status_kind_and_labels_reflect_live_state() {
        let mut snap = TraySnapshot::default();
        assert_eq!(snap.status_kind(), TrayStatusKind::Disconnected);
        assert!(snap.toy_status_line().contains("Disconnected"));

        snap.scanning = true;
        assert_eq!(snap.status_kind(), TrayStatusKind::Scanning);
        assert!(snap.toy_status_line().contains("Scanning"));

        snap.connected = true;
        snap.device_count = 1;
        snap.device_name = Some("Lovense Lush 3".into());
        assert_eq!(snap.status_kind(), TrayStatusKind::Ready);
        assert!(snap.toy_status_line().contains("Lovense Lush 3"));

        snap.active_tier = Some("jackpot".into());
        assert_eq!(snap.status_kind(), TrayStatusKind::Vibrating);
        assert!(snap.toy_status_line().contains("JACKPOT"));

        snap.active_tier = None;
        snap.bridge_error = Some("Bluetooth adapter powered off".into());
        assert_eq!(snap.status_kind(), TrayStatusKind::Error);
        assert!(snap.compact_tooltip().chars().count() <= 120);
        let body = snap.tooltip_body();
        assert!(body.contains("Bluetooth adapter powered off"));
        assert!(body.contains("Safety:"));
    }

    #[test]
    fn menu_command_parsing_and_mnemonic_escaping_work() {
        assert_eq!(
            parse_menu_command("toggle_window"),
            Some(TrayCommand::ToggleWindow)
        );
        assert_eq!(
            parse_menu_command("quit_daemon"),
            Some(TrayCommand::QuitDaemon)
        );
        assert_eq!(
            parse_menu_command("test_tier:jackpot"),
            Some(TrayCommand::TestTier("jackpot".into()))
        );
        assert_eq!(parse_menu_command("test_tier:"), None);
        assert_eq!(parse_menu_command("unknown"), None);

        assert_eq!(escape_ksni_label("level_up"), "level__up");
        assert_eq!(escape_win_menu_label("Audio & Screen"), "Audio && Screen");
    }
}
