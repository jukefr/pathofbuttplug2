use crate::audio_capture::CaptureStatus;
use crate::config::{AppConfig, save_config};
use crate::dsp::SignalTelemetry;
use crate::intiface::{BridgeStatus, HapticBridge};
use crate::service::{HistoryEntry, LootEvent, LootHapticsService, LootHapticsState};
use crate::theme::{Theme, next_theme, resolve_theme};
use crate::updater::{UpdateInfo, parse_changelog_bullets, truncate_end};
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
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigField {
    Theme,
    IntifaceUrl,
    DeviceName,
    AudioSource,
    AudioMode,
    DualBand,
    MaxIntensity,
    IntensityScale,
    LogWatcher,
    ScreenDetector,
}

const CONFIG_FIELDS: &[ConfigField] = &[
    ConfigField::Theme,
    ConfigField::IntifaceUrl,
    ConfigField::DeviceName,
    ConfigField::AudioSource,
    ConfigField::AudioMode,
    ConfigField::DualBand,
    ConfigField::MaxIntensity,
    ConfigField::IntensityScale,
    ConfigField::LogWatcher,
    ConfigField::ScreenDetector,
];

impl ConfigField {
    fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::IntifaceUrl => "Intiface URL",
            Self::DeviceName => "Preferred Device",
            Self::AudioSource => "Audio Source",
            Self::AudioMode => "Audio Mode",
            Self::DualBand => "Dual-Band (Audible + Ultrasonic)",
            Self::MaxIntensity => "Max Intensity Cap",
            Self::IntensityScale => "Intensity Scale",
            Self::LogWatcher => "Client.txt Log Watcher",
            Self::ScreenDetector => "Screen Label Detector (Silent)",
        }
    }

    fn is_text(self) -> bool {
        matches!(
            self,
            Self::IntifaceUrl | Self::DeviceName | Self::AudioSource
        )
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
    pub update_info: Option<UpdateInfo>,
    pub update_installing: bool,
    modal: ModalState,
    config_selected: usize,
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
            update_info: None,
            update_installing: false,
            modal: ModalState::None,
            config_selected: 0,
            editing_text: false,
            edit_buffer: String::new(),
            update_button_idx: 0,
        }
    }

    fn theme(&self) -> Theme {
        resolve_theme(&self.config.theme)
    }

    fn field_value(&self, field: ConfigField) -> String {
        match field {
            ConfigField::Theme => self.config.theme.clone(),
            ConfigField::IntifaceUrl => self.config.intiface_url.clone(),
            ConfigField::DeviceName => self
                .config
                .device_name
                .clone()
                .unwrap_or_else(|| "(first available)".into()),
            ConfigField::AudioSource => self.config.audio.source.clone(),
            ConfigField::AudioMode => self.config.audio.mode.as_str().to_string(),
            ConfigField::DualBand => bool_label(self.config.audio.dual_band).into(),
            ConfigField::MaxIntensity => format!(
                "{}%",
                (self.config.safety.max_intensity * 100.0).round() as u32
            ),
            ConfigField::IntensityScale => format!(
                "{}%",
                (self.config.safety.intensity_scale * 100.0).round() as u32
            ),
            ConfigField::LogWatcher => bool_label(self.config.log_watcher.enabled).into(),
            ConfigField::ScreenDetector => bool_label(self.config.screen.enabled).into(),
        }
    }

    fn cycle_field(&mut self, field: ConfigField, forward: bool) {
        match field {
            ConfigField::Theme => {
                if forward {
                    self.config.theme = next_theme(&self.config.theme).to_string();
                } else {
                    let all = crate::theme::THEME_NAMES;
                    let idx = all
                        .iter()
                        .position(|&n| n.eq_ignore_ascii_case(&self.config.theme))
                        .unwrap_or(0);
                    self.config.theme = all[(idx + all.len() - 1) % all.len()].to_string();
                }
            }
            ConfigField::AudioMode => {
                self.config.audio.mode = self.config.audio.mode.cycle_next();
            }
            ConfigField::DualBand => {
                self.config.audio.dual_band = !self.config.audio.dual_band;
            }
            ConfigField::MaxIntensity => {
                let delta = if forward { 0.05 } else { -0.05 };
                self.config.safety.max_intensity =
                    ((self.config.safety.max_intensity + delta) * 20.0).round() / 20.0;
                self.config.safety.max_intensity = self.config.safety.max_intensity.clamp(0.1, 1.0);
            }
            ConfigField::IntensityScale => {
                let delta = if forward { 0.05 } else { -0.05 };
                self.config.safety.intensity_scale =
                    ((self.config.safety.intensity_scale + delta) * 20.0).round() / 20.0;
                self.config.safety.intensity_scale =
                    self.config.safety.intensity_scale.clamp(0.1, 1.5);
            }
            ConfigField::LogWatcher => {
                self.config.log_watcher.enabled = !self.config.log_watcher.enabled;
            }
            ConfigField::ScreenDetector => {
                self.config.screen.enabled = !self.config.screen.enabled;
            }
            _ => {}
        }
    }

    fn begin_text_edit(&mut self, field: ConfigField) {
        self.edit_buffer = match field {
            ConfigField::IntifaceUrl => self.config.intiface_url.clone(),
            ConfigField::DeviceName => self.config.device_name.clone().unwrap_or_default(),
            ConfigField::AudioSource => self.config.audio.source.clone(),
            _ => String::new(),
        };
        self.editing_text = true;
    }

    fn commit_text_edit(&mut self, field: ConfigField) {
        let trimmed = self.edit_buffer.trim().to_string();
        match field {
            ConfigField::IntifaceUrl if !trimmed.is_empty() => {
                self.config.intiface_url = trimmed;
            }
            ConfigField::DeviceName => {
                self.config.device_name = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
            }
            ConfigField::AudioSource if !trimmed.is_empty() => {
                self.config.audio.source = trimmed;
            }
            _ => {}
        }
        self.editing_text = false;
        self.edit_buffer.clear();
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
        ModalState::Update => render_update_modal(frame, area, state, theme),
    }
}

fn render_header(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let conn_span = if state.bridge_status.connected {
        let dev = state
            .bridge_status
            .device_name
            .as_deref()
            .unwrap_or("scanning...");
        Span::styled(
            format!("● Intiface ({dev})"),
            Style::default().fg(theme.ok).add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled("○ Intiface disconnected", Style::default().fg(theme.warn))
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
                "  cap {}%  ok:{} skip:{}",
                (state.config.safety.max_intensity * 100.0).round() as u32,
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
            format!(" {msg}"),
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
            " Test tiers: [1]trash [2]currency [3]magic [4]rare [5]unique [6]jackpot  [Space]STOP",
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
                "  Press 1-6 to test haptic tiers, Ctrl+, or F2 for Settings, Space to Emergency Stop.",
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
                    format!("[{:<6}] ", entry.source),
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

    let hints = if area.width >= 88 {
        format!(" Ctrl+, / F2 Settings · 1-6 Test · Space Stop · r Reconnect · q Quit{scroll_tag}")
    } else {
        format!(" F2 Cfg · 1-6 Test · Spc Stop · q Quit{scroll_tag}")
    };

    let footer = Paragraph::new(vec![
        divider,
        Line::from(Span::styled(hints, Style::default().fg(theme.muted))),
    ]);
    frame.render_widget(footer, area);
}

fn render_config_modal(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let width = area.width.saturating_sub(4).clamp(40, 72).min(area.width);
    let height = (CONFIG_FIELDS.len() as u16 + 6).min(area.height.saturating_sub(2).max(8));
    let modal_rect = centered_rect(width, height, area);

    frame.render_widget(Clear, modal_rect);
    let block = Block::default()
        .title(" Settings (live preview) ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(Style::default().bg(theme.bg).fg(theme.fg));
    let inner = block.inner(modal_rect);
    frame.render_widget(block, modal_rect);

    let inner_w = inner.width as usize;
    let label_w = inner_w.saturating_sub(22).clamp(18, 33);
    let val_w = inner_w.saturating_sub(label_w + 2);

    let mut lines = Vec::new();
    for (idx, &field) in CONFIG_FIELDS.iter().enumerate() {
        let selected = idx == state.config_selected;
        let raw_val = if selected && state.editing_text {
            format!("{}▏", state.edit_buffer)
        } else {
            state.field_value(field)
        };
        let label_txt = truncate_end(field.label(), label_w);
        let label_padded = format!(" {label_txt:<label_w$} ");
        let val_txt = truncate_end(&raw_val, val_w);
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
        lines.push(Line::from(vec![
            Span::styled(label_padded, row_style),
            Span::styled(val_padded, val_style),
        ]));
    }

    lines.push(Line::from(""));
    let help = if state.editing_text {
        " Enter confirm · Esc cancel edit"
    } else if inner_w >= 62 {
        " ↑/↓ move · ←/→/Space cycle · Enter edit · s save · Esc cancel"
    } else {
        " ↑/↓ move · ←/→ cycle · Enter edit · s save · Esc"
    };
    lines.push(Line::from(Span::styled(
        help,
        Style::default().fg(theme.muted),
    )));

    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_update_modal(frame: &mut Frame<'_>, area: Rect, state: &TuiState, theme: Theme) {
    let Some(upd) = &state.update_info else {
        return;
    };

    let width = area.width.saturating_sub(4).clamp(44, 68);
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
    state.history = service.history().await;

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

    loop {
        state.capture_status = capture_status_rx.borrow().clone();
        state.telemetry = *telemetry_rx.borrow();
        state.log_watcher_path = log_display_rx.borrow().clone();
        state.screen_error = screen_err_rx.borrow().clone();
        state.bridge_status = bridge.status().await;
        state.service_state = service.state().await;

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
            Some(install_res) = install_rx.recv() => {
                state.update_installing = false;
                state.modal = ModalState::None;
                match install_res {
                    Ok(path) => {
                        state.status_notice = Some(format!(
                            "Updated {}! Restart poe2-buttplug to run the new version.",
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

async fn handle_key(
    key: KeyEvent,
    state: &mut TuiState,
    config_path: &Path,
    bridge: &Arc<dyn HapticBridge>,
    service: &Arc<LootHapticsService>,
    config_reload_tx: &watch::Sender<AppConfig>,
    install_tx: &tokio::sync::mpsc::Sender<Result<PathBuf, String>>,
) -> bool {
    match state.modal {
        ModalState::Config => {
            let field = CONFIG_FIELDS[state.config_selected];
            if state.editing_text {
                match key.code {
                    KeyCode::Esc => {
                        state.editing_text = false;
                        state.edit_buffer.clear();
                    }
                    KeyCode::Enter => state.commit_text_edit(field),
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
                return false;
            }
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    // Roll back live preview on cancel!
                    state.config = state.original_config.clone();
                    state.modal = ModalState::None;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    state.config_selected =
                        (state.config_selected + CONFIG_FIELDS.len() - 1) % CONFIG_FIELDS.len();
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    state.config_selected = (state.config_selected + 1) % CONFIG_FIELDS.len();
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                    if !field.is_text() {
                        state.cycle_field(field, true);
                    }
                }
                KeyCode::Left | KeyCode::Char('h') => {
                    if !field.is_text() {
                        state.cycle_field(field, false);
                    }
                }
                KeyCode::Enter => {
                    if field.is_text() {
                        state.begin_text_edit(field);
                    } else {
                        state.cycle_field(field, true);
                    }
                }
                KeyCode::Char('s') => {
                    let mut to_save = state.config.clone();
                    if let Err(err) = to_save
                        .normalize()
                        .and_then(|_| save_config(&to_save, config_path))
                    {
                        state.status_notice = Some(format!("Failed to save config: {err}"));
                    } else {
                        state.config = to_save.clone();
                        state.original_config = to_save.clone();
                        service.update_config(to_save.clone()).await;
                        let _ = config_reload_tx.send(to_save);
                        state.status_notice =
                            Some(format!("Saved & applied live ({})", config_path.display()));
                        state.modal = ModalState::None;
                    }
                }
                _ => {}
            }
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
                state.original_config = state.config.clone();
                state.modal = ModalState::Config;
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
                    state.status_notice = Some("Reconnecting to Intiface Central...".into());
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
                    let tier = match d {
                        '1' => "trash",
                        '2' => "normal",
                        '3' => "magic",
                        '4' => "rare",
                        '5' => "unique",
                        _ => "jackpot",
                    };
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

    #[test]
    fn update_modal_keeps_action_buttons_visible_on_80x24_with_long_release_notes() {
        let mut state = TuiState::new(
            AppConfig::default(),
            CaptureStatus {
                active: true,
                backend: "parec".into(),
                source: "@DEFAULT_MONITOR@".into(),
                sample_rate: 48_000,
                last_error: None,
            },
            None,
            Some(36401),
            None,
        );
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
            asset_name: "poe2-buttplug-v0.3.0-x86_64-unknown-linux-musl.tar.gz".into(),
            asset_url: "https://example.invalid/a.tar.gz".into(),
            sums_url: "https://example.invalid/SHA256SUMS.txt".into(),
            release_body: huge_markdown,
        });
        state.modal = ModalState::Update;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render_tui(f, &state)).unwrap();

        let rendered: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();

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
            let mut state = TuiState::new(
                AppConfig::default(),
                CaptureStatus {
                    active: true,
                    backend: "parec".into(),
                    source: "@DEFAULT_MONITOR@".into(),
                    sample_rate: 48_000,
                    last_error: None,
                },
                None,
                Some(36401),
                None,
            );
            state.modal = ModalState::Config;
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|f| render_tui(f, &state)).unwrap();

            let rendered: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect();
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
}
