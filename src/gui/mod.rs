mod dashboard;
mod devices;
mod filter_studio;
mod settings;
pub mod state;
mod theme_egui;
mod vibrations;

use crate::gui::state::{BgUpdate, DesktopAppState, DesktopLaunchContext, NavTab, ToastKind};
use crate::gui::theme_egui::{
    DesktopPalette, KOFI_URL, apply_desktop_theme, danger_button, human_tier_name,
    open_external_url, secondary_button, status_indicator, text_display, text_semibold,
    vertical_hairline,
};
use crate::icon::{TrayStatusKind, render_app_icon_rgba};
use crate::tray::{TrayCommand, TraySnapshot};
use anyhow::{Context, Result};
use egui::{Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use glow::HasContext;
use glutin::config::ConfigTemplateBuilder;
use glutin::context::{ContextApi, ContextAttributesBuilder, PossiblyCurrentContext, Version};
use glutin::display::GetGlDisplay;
use glutin::prelude::*;
use glutin::surface::{Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use raw_window_handle::HasWindowHandle;
use std::ffi::CString;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Icon, Window, WindowAttributes, WindowId};

#[cfg(target_os = "linux")]
use crate::tray::linux_tray::LinuxTrayHandle;
#[cfg(target_os = "windows")]
use crate::tray::windows_tray::WindowsTrayHost;

/// Events delivered to the native `winit` event loop from background tasks, the HTTP API, and the system tray.
#[derive(Debug, Clone)]
pub enum DesktopEvent {
    WakeUi,
    RequestRepaint(Duration),
    SyncHiddenState,
    ShowWindow {
        open_wizard: bool,
    },
    TrayCommand(TrayCommand),
    #[cfg(target_os = "windows")]
    TraySync(TraySnapshot),
    Shutdown,
}

/// Callback factory passed into `HttpAppState.ui_show_cb` so launching a second instance or
/// calling `POST /ui/show` brings the existing desktop window straight to the front.
#[derive(Clone)]
pub struct DesktopShowHandle {
    inner: Arc<std::sync::Mutex<Option<EventLoopProxy<DesktopEvent>>>>,
}

impl DesktopShowHandle {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub fn bind(&self, proxy: EventLoopProxy<DesktopEvent>) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = Some(proxy);
        }
    }

    pub fn show_window(&self, tab: Option<String>) {
        let open_wizard = tab.as_deref() == Some("wizard");
        if let Ok(guard) = self.inner.lock()
            && let Some(ref proxy) = *guard
        {
            let _ = proxy.send_event(DesktopEvent::ShowWindow { open_wizard });
        }
    }
}

/// On Windows, when double-clicked from Explorer (no parent PowerShell/cmd), detach the blank
/// console window so beginners see only the clean desktop app & taskbar icon.
#[cfg(windows)]
pub fn detach_console_if_standalone() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut pids = [0u32; 4];
    let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) };
    if count <= 1 {
        unsafe {
            let _ = FreeConsole();
        }
    }
}

#[cfg(not(windows))]
pub fn detach_console_if_standalone() {}

/// Detect whether the current environment has a graphical desktop display available.
pub fn has_desktop_display() -> bool {
    #[cfg(windows)]
    {
        true
    }
    #[cfg(target_os = "linux")]
    {
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        // If connected over SSH without X11/Wayland forwarding, stay in terminal mode.
        let is_ssh_without_display =
            std::env::var_os("SSH_CONNECTION").is_some() && !has_wayland && !has_x11;
        (has_wayland || has_x11) && !is_ssh_without_display
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

struct ActiveWindow {
    window: Window,
    gl_surface: Surface<WindowSurface>,
    gl_context: PossiblyCurrentContext,
    gl: Arc<glow::Context>,
    egui_glow: egui_glow::EguiGlow,
    applied_theme: String,
    palette: DesktopPalette,
}

impl ActiveWindow {
    fn create(
        event_loop: &ActiveEventLoop,
        proxy: EventLoopProxy<DesktopEvent>,
        theme_name: &str,
    ) -> Result<Self> {
        let icon_rgba = render_app_icon_rgba(64, TrayStatusKind::Ready);
        let window_icon = Icon::from_rgba(icon_rgba, 64, 64).ok();

        let mut attrs = WindowAttributes::default()
            .with_title(format!(
                "Path of Buttplug 2  v{}",
                env!("CARGO_PKG_VERSION")
            ))
            .with_inner_size(LogicalSize::new(1140.0_f64, 760.0_f64))
            .with_min_inner_size(LogicalSize::new(820.0_f64, 560.0_f64))
            .with_visible(true);
        if let Some(icon) = window_icon {
            attrs = attrs.with_window_icon(Some(icon));
        }

        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            attrs =
                WindowAttributesExtWayland::with_name(attrs, "pathofbuttplug2", "pathofbuttplug2");
            attrs = WindowAttributesExtX11::with_name(attrs, "pathofbuttplug2", "pathofbuttplug2");
        }

        let template = ConfigTemplateBuilder::new()
            .prefer_hardware_accelerated(None)
            .with_depth_size(0)
            .with_stencil_size(0)
            .with_transparency(false);

        let (window_opt, gl_config) = DisplayBuilder::new()
            .with_preference(glutin_winit::ApiPreference::FallbackEgl)
            .with_window_attributes(Some(attrs))
            .build(event_loop, template, |configs| {
                configs
                    .reduce(|accum, cfg| {
                        let better_samples = cfg.num_samples() < accum.num_samples();
                        if better_samples { cfg } else { accum }
                    })
                    .expect("no compatible OpenGL framebuffer config found")
            })
            .map_err(|err| anyhow::anyhow!("Failed to initialize OpenGL window: {err}"))?;

        let window = window_opt.context("DisplayBuilder did not return a window")?;
        let raw_handle = window
            .window_handle()
            .map_err(|err| anyhow::anyhow!("Failed to query native window handle: {err}"))?
            .as_raw();
        let gl_display = gl_config.display();

        let context_attrs = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 2))))
            .build(Some(raw_handle));
        let fallback_gles3 = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(Some(Version::new(3, 0))))
            .build(Some(raw_handle));
        let fallback_any = ContextAttributesBuilder::new().build(Some(raw_handle));

        let not_current = unsafe {
            gl_display
                .create_context(&gl_config, &context_attrs)
                .or_else(|_| gl_display.create_context(&gl_config, &fallback_gles3))
                .or_else(|_| gl_display.create_context(&gl_config, &fallback_any))
        }
        .map_err(|err| anyhow::anyhow!("Failed to create OpenGL context: {err}"))?;

        let surface_attrs = window
            .build_surface_attributes(Default::default())
            .map_err(|err| anyhow::anyhow!("Failed to build GL surface attributes: {err}"))?;
        let gl_surface = unsafe {
            gl_display
                .create_window_surface(&gl_config, &surface_attrs)
                .map_err(|err| anyhow::anyhow!("Failed to create GL window surface: {err}"))?
        };
        let gl_context = not_current
            .make_current(&gl_surface)
            .map_err(|err| anyhow::anyhow!("Failed to make GL context current: {err}"))?;

        // Best-effort vsync
        let _ = gl_surface.set_swap_interval(
            &gl_context,
            SwapInterval::Wait(NonZeroU32::new(1).expect("1 is non-zero")),
        );

        let gl = Arc::new(unsafe {
            glow::Context::from_loader_function(|symbol| {
                CString::new(symbol)
                    .ok()
                    .map(|c| gl_display.get_proc_address(c.as_c_str()))
                    .unwrap_or(std::ptr::null())
            })
        });

        let egui_glow = egui_glow::EguiGlow::new(
            event_loop,
            gl.clone(),
            None,
            Some(window.scale_factor() as f32),
            true,
        );

        let wake_proxy = proxy;
        egui_glow
            .egui_ctx
            .set_request_repaint_callback(move |info| {
                let _ = wake_proxy.send_event(DesktopEvent::RequestRepaint(info.delay));
            });

        let palette = apply_desktop_theme(&egui_glow.egui_ctx, theme_name);

        Ok(Self {
            window,
            gl_surface,
            gl_context,
            gl,
            egui_glow,
            applied_theme: theme_name.to_string(),
            palette,
        })
    }

    fn resize(&self, width: u32, height: u32) {
        if let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
            let _ = self.gl_context.make_current(&self.gl_surface);
            self.gl_surface.resize(&self.gl_context, w, h);
        }
    }

    fn render(&mut self, state: &mut DesktopAppState, tray_enabled: bool) {
        if self.gl_context.make_current(&self.gl_surface).is_err() {
            return;
        }

        if !self.applied_theme.eq_ignore_ascii_case(&state.config.theme) {
            self.palette = apply_desktop_theme(&self.egui_glow.egui_ctx, &state.config.theme);
            self.applied_theme = state.config.theme.clone();
        }

        let pal = self.palette;
        self.egui_glow.run(&self.window, |ui| {
            render_desktop_shell(ui, state, &pal, tray_enabled);
        });

        unsafe {
            let bg = pal.bg;
            self.gl.clear_color(
                bg.r() as f32 / 255.0,
                bg.g() as f32 / 255.0,
                bg.b() as f32 / 255.0,
                1.0,
            );
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }

        self.egui_glow.paint(&self.window);
        let _ = self.gl_surface.swap_buffers(&self.gl_context);
    }

    fn destroy(mut self) {
        let _ = self.gl_context.make_current(&self.gl_surface);
        self.egui_glow.destroy();
    }
}

struct DesktopRunner {
    state: DesktopAppState,
    proxy: EventLoopProxy<DesktopEvent>,
    active_window: Option<ActiveWindow>,
    window_visible_flag: Arc<AtomicBool>,
    tray_enabled: bool,
    start_minimized: bool,
    initialized: bool,
    shutting_down: bool,
    next_repaint_at: Option<Instant>,
    startup_error: Option<String>,
    #[cfg(target_os = "linux")]
    linux_tray: Option<LinuxTrayHandle>,
    #[cfg(target_os = "windows")]
    windows_tray: Option<WindowsTrayHost>,
}

impl DesktopRunner {
    fn open_window(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        if let Some(ref active) = self.active_window {
            active.window.set_minimized(false);
            active.window.focus_window();
            active.window.request_redraw();
            return Ok(());
        }
        match ActiveWindow::create(event_loop, self.proxy.clone(), &self.state.config.theme) {
            Ok(win) => {
                win.window.request_redraw();
                self.active_window = Some(win);
                self.next_repaint_at = None;
                self.window_visible_flag.store(true, Ordering::Relaxed);
                self.push_tray_snapshot_now();
                Ok(())
            }
            Err(err) => {
                let msg = format!("Could not open desktop window: {err:#}");
                self.state.push_toast(ToastKind::Error, msg.clone());
                eprintln!("warning: {msg}");
                Err(msg)
            }
        }
    }

    fn close_window_to_tray(&mut self) {
        self.state.flush_pending_save_now();
        if let Some(win) = self.active_window.take() {
            win.destroy();
        }
        self.next_repaint_at = None;
        self.window_visible_flag.store(false, Ordering::Relaxed);
        self.push_tray_snapshot_now();
    }

    fn push_tray_snapshot_now(&mut self) {
        let snap = self.state.build_tray_snapshot(self.active_window.is_some());

        #[cfg(target_os = "linux")]
        if let Some(ref handle) = self.linux_tray {
            let h = handle.clone();
            self.state.tokio.spawn(async move {
                h.update(snap).await;
            });
        }

        #[cfg(target_os = "windows")]
        if let Some(ref mut host) = self.windows_tray {
            host.update(&snap);
        }
    }

    fn begin_shutdown(&mut self, event_loop: &ActiveEventLoop) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.state.flush_pending_save_now();
        let _ = self.state.shutdown_tx.send(true);

        if let Some(win) = self.active_window.take() {
            win.destroy();
        }
        self.next_repaint_at = None;
        self.window_visible_flag.store(false, Ordering::Relaxed);

        #[cfg(target_os = "linux")]
        if let Some(handle) = self.linux_tray.take() {
            let _ = self.state.tokio.block_on(async move {
                tokio::time::timeout(Duration::from_millis(600), handle.shutdown()).await
            });
        }

        #[cfg(target_os = "windows")]
        {
            self.windows_tray = None;
        }

        // Guarantee emergency stop & clean Buttplug disconnect before exiting.
        let service = self.state.service.clone();
        let bridge = self.state.bridge.clone();
        self.state.tokio.block_on(async move {
            let _ = tokio::time::timeout(Duration::from_secs(2), service.emergency_stop()).await;
            let _ = tokio::time::timeout(Duration::from_secs(2), bridge.disconnect()).await;
        });

        event_loop.exit();
    }
}

impl ApplicationHandler<DesktopEvent> for DesktopRunner {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::Init) && !self.initialized {
            self.initialized = true;
            event_loop.set_control_flow(ControlFlow::Wait);

            // On Windows, create native tray icon inside the active Win32 message loop.
            #[cfg(target_os = "windows")]
            if self.tray_enabled {
                let init_snap = self.state.build_tray_snapshot(!self.start_minimized);
                let proxy = self.proxy.clone();
                match WindowsTrayHost::new(
                    init_snap,
                    Arc::new(move |cmd| {
                        let _ = proxy.send_event(DesktopEvent::TrayCommand(cmd));
                    }),
                ) {
                    Ok(host) => self.windows_tray = Some(host),
                    Err(err) => {
                        eprintln!("warning: Windows tray icon unavailable: {err:#}");
                        self.tray_enabled = false;
                    }
                }
            }

            if (!self.start_minimized || !self.tray_enabled)
                && let Err(err) = self.open_window(event_loop)
                && !self.tray_enabled
            {
                self.startup_error = Some(err);
                self.begin_shutdown(event_loop);
            }
        } else if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.next_repaint_at = None;
            if let Some(ref win) = self.active_window {
                win.window.request_redraw();
            }
        }
    }

    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {}

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.active_window.is_none() {
            self.next_repaint_at = None;
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        if let Some(deadline) = self.next_repaint_at {
            if Instant::now() >= deadline {
                self.next_repaint_at = None;
                if let Some(ref win) = self.active_window {
                    win.window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            }
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: DesktopEvent) {
        match event {
            DesktopEvent::WakeUi => {
                self.state.poll_updates();
                if let Some(ref win) = self.active_window {
                    win.window.request_redraw();
                }
            }
            DesktopEvent::RequestRepaint(delay) => {
                let Some(ref win) = self.active_window else {
                    self.next_repaint_at = None;
                    return;
                };
                if delay.is_zero() {
                    self.next_repaint_at = None;
                    win.window.request_redraw();
                } else if let Some(deadline) = Instant::now().checked_add(delay) {
                    self.next_repaint_at = Some(match self.next_repaint_at {
                        Some(existing) if existing < deadline => existing,
                        _ => deadline,
                    });
                }
            }
            DesktopEvent::SyncHiddenState => {
                self.state.poll_updates();
            }
            DesktopEvent::ShowWindow { open_wizard } => {
                if open_wizard {
                    self.state.switch_tab(NavTab::FilterStudio);
                    self.state.wizard_step = 0;
                }
                let _ = self.open_window(event_loop);
            }
            DesktopEvent::TrayCommand(cmd) => match &cmd {
                TrayCommand::ToggleWindow => {
                    if self.active_window.is_some() {
                        self.close_window_to_tray();
                    } else {
                        let _ = self.open_window(event_loop);
                    }
                }
                TrayCommand::ShowWindow => {
                    let _ = self.open_window(event_loop);
                }
                TrayCommand::HideWindow => {
                    self.close_window_to_tray();
                }
                TrayCommand::OpenWizard => {
                    self.state.handle_tray_command(cmd);
                    let _ = self.open_window(event_loop);
                }
                TrayCommand::QuitDaemon => {
                    self.begin_shutdown(event_loop);
                }
                _ => {
                    self.state.handle_tray_command(cmd);
                    if let Some(ref win) = self.active_window {
                        win.window.request_redraw();
                    }
                }
            },
            #[cfg(target_os = "windows")]
            DesktopEvent::TraySync(snap) => {
                if let Some(ref mut host) = self.windows_tray {
                    host.update(&snap);
                }
            }
            DesktopEvent::Shutdown => {
                self.begin_shutdown(event_loop);
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(active) = self.active_window.as_mut() else {
            return;
        };
        if active.window.id() != window_id {
            return;
        }

        let response = active.egui_glow.on_window_event(&active.window, &event);
        if response.repaint {
            active.window.request_redraw();
        }

        match event {
            WindowEvent::CloseRequested => {
                if self.state.config.desktop.minimize_to_tray && self.tray_enabled {
                    self.close_window_to_tray();
                } else {
                    self.begin_shutdown(event_loop);
                }
            }
            WindowEvent::Resized(size) => {
                active.resize(size.width, size.height);
                active.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let sz = active.window.inner_size();
                active.resize(sz.width, sz.height);
                active.window.request_redraw();
            }
            WindowEvent::Focused(false) => {
                active.egui_glow.egui_ctx.stop_dragging();
                self.state.flush_pending_save_now();
            }
            WindowEvent::RedrawRequested => {
                self.state.poll_updates();
                if let Some(active) = self.active_window.as_mut() {
                    active.render(&mut self.state, self.tray_enabled);
                }
                if self.state.pending_quit_daemon {
                    self.state.pending_quit_daemon = false;
                    self.begin_shutdown(event_loop);
                } else if self.state.pending_minimize_to_tray {
                    self.state.pending_minimize_to_tray = false;
                    if self.tray_enabled {
                        self.close_window_to_tray();
                    }
                }
            }
            _ => {}
        }
    }
}

/// Launch the native Desktop App (winit + OpenGL egui + taskbar/system tray icon) on the current thread.
pub fn run_desktop_app(
    ctx: DesktopLaunchContext,
    show_handle: DesktopShowHandle,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<()> {
    let event_loop = EventLoop::<DesktopEvent>::with_user_event()
        .build()
        .context("Failed to initialize native desktop window event loop")?;
    let proxy = event_loop.create_proxy();
    show_handle.bind(proxy.clone());

    let tokio = ctx.tokio.clone();
    let bridge = ctx.bridge.clone();
    let service = ctx.service.clone();
    let capture_rx_bg = ctx.capture_status_rx.clone();
    let start_minimized = !ctx.open_wizard_on_start
        && (ctx.start_minimized || ctx.initial_config.desktop.start_minimized);
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut tray_enabled = ctx.enable_tray && ctx.initial_config.desktop.show_tray_icon;

    let wake_proxy = proxy.clone();
    let wake_ui: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = wake_proxy.send_event(DesktopEvent::WakeUi);
    });

    let state = DesktopAppState::new(ctx, wake_ui);
    let bg_tx = state.bg_tx.clone();
    let poll_config_gen = state.config_gen.clone();
    let poll_applied_gen = state.applied_config_gen.clone();
    let window_visible_flag = Arc::new(AtomicBool::new(!start_minimized));

    // Spawn Linux StatusNotifierItem system tray on tokio runtime.
    #[cfg(target_os = "linux")]
    let linux_tray: Option<LinuxTrayHandle> = if tray_enabled {
        let init_snap = state.build_tray_snapshot(!start_minimized);
        let tray_proxy = proxy.clone();
        match tokio.block_on(LinuxTrayHandle::spawn(
            init_snap,
            Arc::new(move |cmd| {
                let _ = tray_proxy.send_event(DesktopEvent::TrayCommand(cmd));
            }),
        )) {
            Ok(handle) => Some(handle),
            Err(err) => {
                eprintln!("warning: Linux StatusNotifierItem tray unavailable: {err:#}");
                tray_enabled = false;
                None
            }
        }
    } else {
        None
    };

    // Background daemon state poller + tray synchronizer + shutdown forwarder.
    let poll_proxy = proxy.clone();
    let poll_visible = window_visible_flag.clone();
    #[cfg(target_os = "linux")]
    let poll_linux_tray = linux_tray.clone();
    tokio.spawn(async move {
        let mut events_rx = service.subscribe();
        let mut last_tray_snap: Option<TraySnapshot> = None;
        let mut last_polled_cfg: Option<crate::config::AppConfig> = None;

        loop {
            let visible = poll_visible.load(Ordering::Relaxed);
            let interval = if visible {
                Duration::from_millis(160)
            } else {
                Duration::from_millis(450)
            };

            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = events_rx.recv() => {}
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        let _ = poll_proxy.send_event(DesktopEvent::Shutdown);
                        break;
                    }
                }
            }

            if *shutdown_rx.borrow() {
                let _ = poll_proxy.send_event(DesktopEvent::Shutdown);
                break;
            }

            let gen_before = poll_config_gen.load(Ordering::SeqCst);
            let br_st = bridge.status().await;
            let svc_st = service.state().await;
            let cfg = service.config().await;
            let gen_after = poll_config_gen.load(Ordering::SeqCst);
            let applied_gen = poll_applied_gen.load(Ordering::SeqCst);
            let settled_cfg =
                (gen_before == gen_after && applied_gen == gen_after).then(|| cfg.clone());
            let cap = capture_rx_bg.borrow().clone();

            let tray_snap = TraySnapshot {
                window_visible: poll_visible.load(Ordering::Relaxed),
                server_mode: cfg.server_mode,
                connected: br_st.connected,
                scanning: br_st.scanning,
                device_name: br_st.device_name.clone(),
                device_count: br_st.device_details.len(),
                bridge_error: br_st.last_error.clone(),
                audio_active: cap.active,
                audio_source: cap.source.clone(),
                audio_mode: cfg.audio.mode,
                audio_error: cap.last_error.clone(),
                log_enabled: cfg.log_watcher.enabled,
                screen_enabled: cfg.screen.enabled,
                active_tier: svc_st.active_tier.clone(),
                accepted_events: svc_st.accepted_events,
                max_intensity_pct: (cfg.safety.max_intensity * 100.0).round() as u32,
                intensity_scale_pct: (cfg.safety.intensity_scale * 100.0).round() as u32,
                feel: crate::vibes::VibrationFeel::detect(&cfg.safety),
            };

            if last_tray_snap.as_ref() != Some(&tray_snap) {
                last_tray_snap = Some(tray_snap.clone());
                #[cfg(target_os = "linux")]
                if let Some(ref handle) = poll_linux_tray {
                    handle.update(tray_snap).await;
                }
                #[cfg(target_os = "windows")]
                {
                    let _ = poll_proxy.send_event(DesktopEvent::TraySync(tray_snap));
                }
            }

            if poll_visible.load(Ordering::Relaxed) {
                if let Some(ref scfg) = settled_cfg {
                    last_polled_cfg = Some(scfg.clone());
                }
                let hist = service.history().await;
                let _ = bg_tx.send(BgUpdate::Snapshot {
                    bridge: br_st,
                    service: svc_st,
                    history: hist,
                    config: settled_cfg,
                });
                let _ = poll_proxy.send_event(DesktopEvent::WakeUi);
            } else if let Some(scfg) = settled_cfg
                && last_polled_cfg.as_ref() != Some(&scfg)
            {
                // Keep DesktopAppState.config synchronized even while minimized in tray so
                // tray toggles never overwrite external CLI/HTTP `/config/reload` changes!
                last_polled_cfg = Some(scfg.clone());
                let _ = bg_tx.send(BgUpdate::ExternalConfig(scfg));
                let _ = poll_proxy.send_event(DesktopEvent::SyncHiddenState);
            }
        }
    });

    // Forward OS Ctrl+C / SIGTERM cleanly into the desktop event loop.
    let sig_proxy = proxy.clone();
    tokio.spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let mut sigterm = signal(SignalKind::terminate()).ok();
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = async {
                    if let Some(ref mut s) = sigterm {
                        s.recv().await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => {}
            }
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
        let _ = sig_proxy.send_event(DesktopEvent::Shutdown);
    });

    let mut runner = DesktopRunner {
        state,
        proxy,
        active_window: None,
        window_visible_flag,
        tray_enabled,
        start_minimized,
        initialized: false,
        shutting_down: false,
        next_repaint_at: None,
        startup_error: None,
        #[cfg(target_os = "linux")]
        linux_tray,
        #[cfg(target_os = "windows")]
        windows_tray: None,
    };

    event_loop
        .run_app(&mut runner)
        .map_err(|err| anyhow::anyhow!("Desktop window loop error: {err}"))?;
    if let Some(err) = runner.startup_error {
        anyhow::bail!("{err}");
    }
    Ok(())
}

fn render_desktop_shell(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    pal: &DesktopPalette,
    tray_enabled: bool,
) {
    state.begin_draft_frame();

    // Global keyboard shortcuts (Ctrl+Shift+S = Emergency Stop, Ctrl+Q = Quit Daemon)
    ui.ctx().input(|inp| {
        if inp.modifiers.ctrl && inp.modifiers.shift && inp.key_pressed(egui::Key::S) {
            state.emergency_stop_async();
        }
        if inp.modifiers.ctrl && inp.key_pressed(egui::Key::Q) {
            state.pending_quit_daemon = true;
        }
    });

    // Overprint Top Header Bar (4px heavy ink bottom rule, Pass-1 brand stamp, inverted active nav,
    // Pass-2 safety cap code-chip, and 1-click cotton-white / midnight-stock toggle inspired by Jukebox)
    egui::Panel::top("desktop_top_bar")
        .exact_size(60.0)
        .frame(
            egui::Frame::new()
                .fill(pal.chrome_bg)
                .stroke(Stroke::NONE)
                .inner_margin(Margin::symmetric(14, 8)),
        )
        .show(ui, |ui| {
            let bar_rect = ui.max_rect();
            let bar_w = bar_rect.width();
            // Heavy 4px solid ink structural bar across full window width (--rule-bar)
            let rule_rect = egui::Rect::from_min_max(
                egui::pos2(bar_rect.left() - 14.0, bar_rect.bottom() + 4.0),
                egui::pos2(bar_rect.right() + 14.0, bar_rect.bottom() + 8.0),
            );
            ui.painter()
                .rect_filled(rule_rect, CornerRadius::ZERO, pal.ink);

            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;

                // Pass-1 Trans Sky Blue brand stamp (snaps to Pass-2 Bubblegum Pink on hover, like Jukebox .brand)
                let brand_label = if bar_w >= 960.0 {
                    "PATH OF BUTTPLUG 2"
                } else {
                    "POB2"
                };
                let brand_measure =
                    egui::WidgetText::from(text_display(brand_label, 11.5, pal.accent_fg))
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Body,
                        );
                let brand_size = Vec2::new(brand_measure.size().x + 18.0, 32.0);
                let (brand_rect, brand_resp) =
                    ui.allocate_exact_size(brand_size, egui::Sense::click());
                if ui.is_rect_visible(brand_rect) {
                    let hovered = brand_resp.hovered();
                    let (fill, fg) = if hovered {
                        (pal.pass2, pal.pass2_fg)
                    } else {
                        (pal.accent, pal.accent_fg)
                    };
                    let p = ui.painter();
                    p.rect_filled(brand_rect, CornerRadius::ZERO, fill);
                    p.rect_stroke(
                        brand_rect,
                        CornerRadius::ZERO,
                        Stroke::new(2.0, pal.ink),
                        egui::StrokeKind::Inside,
                    );
                    let g = egui::WidgetText::from(text_display(brand_label, 11.5, fg))
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Body,
                        );
                    p.galley(brand_rect.center() - g.size() * 0.5, g, fg);
                }
                if brand_resp.clicked() {
                    state.switch_tab(NavTab::Dashboard);
                }
                ui.add_space(6.0);

                // 5 Plain-English Square Navigation Tabs (active = inverted ink block; hover = Pass-2 pink snap)
                let nav_items = [
                    (NavTab::Dashboard, "Home"),
                    (NavTab::Devices, "My Toy"),
                    (NavTab::Vibrations, "Vibrations"),
                    (NavTab::FilterStudio, "PoE2 Setup"),
                    (NavTab::Settings, "Settings"),
                ];
                for (tab, label) in nav_items {
                    let selected = state.active_tab == tab;
                    let measure = egui::WidgetText::from(text_semibold(label, 12.5, pal.fg))
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Body,
                        );
                    let desired = Vec2::new(measure.size().x + 16.0, 32.0);
                    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
                    if ui.is_rect_visible(rect) {
                        let painter = ui.painter();
                        let (fill, text_col) = if selected {
                            (pal.ink, pal.bg)
                        } else if resp.hovered() {
                            (pal.pass2, pal.pass2_fg)
                        } else {
                            (Color32::TRANSPARENT, pal.fg)
                        };
                        if fill != Color32::TRANSPARENT {
                            painter.rect_filled(rect, CornerRadius::ZERO, fill);
                        }
                        let g = egui::WidgetText::from(text_semibold(label, 12.5, text_col))
                            .into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                f32::INFINITY,
                                egui::TextStyle::Body,
                            );
                        painter.galley(rect.center() - g.size() * 0.5, g, text_col);
                    }
                    if resp.clicked() {
                        state.switch_tab(tab);
                    }
                }

                // Right-aligned safety, stock toggle & tray controls (all 0px square, 2px ink edges)
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add(danger_button("Stop", pal).min_size(Vec2::new(56.0, 30.0)))
                        .on_hover_text("Emergency stop all connected haptic devices (Ctrl+Shift+S)")
                        .clicked()
                    {
                        state.emergency_stop_async();
                    }

                    if tray_enabled
                        && ui
                            .add(secondary_button("Hide to Tray", pal).min_size(Vec2::new(0.0, 30.0)))
                            .on_hover_text(
                                "Hide window while keeping detectors and haptics running in the system tray",
                            )
                            .clicked()
                    {
                        state.pending_minimize_to_tray = true;
                    }

                    // 1-click Overprint Stock Switcher (cotton-white light <-> midnight-stock dark, like Jukebox .theme-toggle)
                    let (tog_rect, tog_resp) =
                        ui.allocate_exact_size(Vec2::new(30.0, 30.0), egui::Sense::click());
                    if ui.is_rect_visible(tog_rect) {
                        let hovered = tog_resp.hovered();
                        let (bg, fg) = if hovered {
                            if pal.dark {
                                (pal.accent, pal.accent_fg)
                            } else {
                                (pal.pass2, pal.pass2_fg)
                            }
                        } else {
                            (pal.surface, pal.fg)
                        };
                        let p = ui.painter();
                        p.rect_filled(tog_rect, CornerRadius::ZERO, bg);
                        p.rect_stroke(
                            tog_rect,
                            CornerRadius::ZERO,
                            Stroke::new(2.0, pal.ink),
                            egui::StrokeKind::Inside,
                        );
                        let c = tog_rect.center();
                        if pal.dark {
                            // Crisp geometric sun square + 4 cardinal ray bars -> switch to Light theme
                            p.rect_filled(
                                egui::Rect::from_center_size(c, Vec2::splat(7.0)),
                                CornerRadius::ZERO,
                                fg,
                            );
                            for (dx, dy, sz) in [
                                (0.0, -7.5, Vec2::new(2.0, 3.6)),
                                (0.0, 7.5, Vec2::new(2.0, 3.6)),
                                (-7.5, 0.0, Vec2::new(3.6, 2.0)),
                                (7.5, 0.0, Vec2::new(3.6, 2.0)),
                            ] {
                                p.rect_filled(
                                    egui::Rect::from_center_size(c + Vec2::new(dx, dy), sz),
                                    CornerRadius::ZERO,
                                    fg,
                                );
                            }
                        } else {
                            // Crisp split dark-stock square -> switch to Dark theme
                            let box_r = egui::Rect::from_center_size(c, Vec2::splat(11.0));
                            p.rect_stroke(
                                box_r,
                                CornerRadius::ZERO,
                                Stroke::new(1.8, fg),
                                egui::StrokeKind::Inside,
                            );
                            let left_half = egui::Rect::from_min_max(
                                box_r.min,
                                egui::pos2(box_r.center().x, box_r.max.y),
                            );
                            p.rect_filled(left_half, CornerRadius::ZERO, fg);
                        }
                    }
                    if tog_resp
                        .on_hover_text(if pal.dark {
                            "Switch to Light theme (Overprint Light)"
                        } else {
                            "Switch to Dark theme (Overprint Dark)"
                        })
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        let mut next = state.config.clone();
                        next.theme = if pal.dark {
                            "light".to_string()
                        } else {
                            "adaptive".to_string()
                        };
                        let msg = if pal.dark {
                            "Switched to Overprint Light"
                        } else {
                            "Switched to Overprint Dark"
                        };
                        state.save_and_apply_config(next, msg);
                    }

                    // Pass-2 Bubblegum Pink Safety Cap chip (snaps to Pass-1 Sky Blue on hover, like Jukebox .code-chip)
                    let cap_txt = format!(
                        "Cap {}%",
                        (state.config.safety.max_intensity * 100.0).round() as u32
                    );
                    let cap_measure =
                        egui::WidgetText::from(text_semibold(&cap_txt, 12.0, pal.pass2_fg))
                            .into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                f32::INFINITY,
                                egui::TextStyle::Body,
                            );
                    let cap_size = Vec2::new(cap_measure.size().x + 16.0, 30.0);
                    let (cap_rect, cap_resp) =
                        ui.allocate_exact_size(cap_size, egui::Sense::click());
                    if ui.is_rect_visible(cap_rect) {
                        let hovered = cap_resp.hovered();
                        let (fill, fg) = if hovered {
                            (pal.accent, pal.accent_fg)
                        } else {
                            (pal.pass2, pal.pass2_fg)
                        };
                        let p = ui.painter();
                        p.rect_filled(cap_rect, CornerRadius::ZERO, fill);
                        p.rect_stroke(
                            cap_rect,
                            CornerRadius::ZERO,
                            Stroke::new(2.0, pal.ink),
                            egui::StrokeKind::Inside,
                        );
                        let g = egui::WidgetText::from(text_semibold(&cap_txt, 12.0, fg))
                            .into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                f32::INFINITY,
                                egui::TextStyle::Body,
                            );
                        p.galley(cap_rect.center() - g.size() * 0.5, g, fg);
                    }
                    if cap_resp
                        .on_hover_text("Maximum vibration strength — click to adjust in Vibrations")
                        .clicked()
                    {
                        state.switch_tab(NavTab::Vibrations);
                    }
                });
            });
        });

    // Crisp 36px Bottom Status Footer Strip (2px ink top rule, square status chips, Quit daemon)
    egui::Panel::bottom("desktop_status_footer")
        .exact_size(36.0)
        .frame(
            egui::Frame::new()
                .fill(pal.chrome_bg)
                .stroke(Stroke::NONE)
                .inner_margin(Margin::symmetric(16, 6)),
        )
        .show(ui, |ui| {
            let bar_rect = ui.max_rect();
            let top_rule = egui::Rect::from_min_max(
                egui::pos2(bar_rect.left() - 16.0, bar_rect.top() - 6.0),
                egui::pos2(bar_rect.right() + 16.0, bar_rect.top() - 4.0),
            );
            ui.painter()
                .rect_filled(top_rule, CornerRadius::ZERO, pal.ink);

            ui.horizontal_centered(|ui| {
                // Live toy state
                let (toy_text, toy_col) = if let Some(ref tier) = state.service_state.active_tier {
                    (format!("Vibrating: {}", human_tier_name(tier)), pal.pass2)
                } else if let Some(ref dev) = state.bridge_status.device_name {
                    (format!("Toy: {dev}"), pal.ok)
                } else if state.bridge_status.scanning {
                    ("Scanning for toys...".to_string(), pal.accent)
                } else {
                    ("No toy connected".to_string(), pal.muted)
                };
                status_indicator(ui, &toy_text, toy_col, pal);

                vertical_hairline(ui, 16.0, pal);

                // Live game audio state (plain English; technical port info lives in Settings -> Developer tools)
                let (aud_text, aud_col) = if state.capture_status.last_error.is_some() {
                    ("Audio issue", pal.err)
                } else if state.capture_status.active {
                    ("Listening to PoE2", pal.ok)
                } else {
                    ("Starting audio...", pal.warn)
                };
                status_indicator(ui, aud_text, aud_col, pal);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let quit_resp = ui
                        .add(
                            egui::Button::new(text_semibold("Quit", 11.5, pal.err))
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                        )
                        .on_hover_text(
                            "Stop your toy and completely close Path of Buttplug 2 (Ctrl+Q)",
                        );
                    if quit_resp.clicked() {
                        state.pending_quit_daemon = true;
                    }
                    vertical_hairline(ui, 14.0, pal);
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .monospace()
                            .size(11.0)
                            .color(pal.muted),
                    );
                    vertical_hairline(ui, 14.0, pal);
                    // Subtle Overprint Ko-fi link with 2px Pass-2 pink underline (snaps to Pass-2 fill on hover)
                    let kofi_galley = egui::WidgetText::from(text_semibold("Ko-fi", 11.5, pal.fg))
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Body,
                        );
                    let kofi_desired = Vec2::new(kofi_galley.size().x + 10.0, 22.0);
                    let (kofi_rect, kofi_resp) =
                        ui.allocate_exact_size(kofi_desired, egui::Sense::click());
                    if ui.is_rect_visible(kofi_rect) {
                        let p = ui.painter();
                        let fg = if kofi_resp.hovered() {
                            p.rect_filled(kofi_rect, CornerRadius::ZERO, pal.pass2);
                            pal.pass2_fg
                        } else {
                            p.line_segment(
                                [
                                    egui::pos2(kofi_rect.left() + 4.0, kofi_rect.bottom() - 2.0),
                                    egui::pos2(kofi_rect.right() - 4.0, kofi_rect.bottom() - 2.0),
                                ],
                                Stroke::new(2.0, pal.pass2),
                            );
                            pal.muted
                        };
                        let g = egui::WidgetText::from(text_semibold("Ko-fi", 11.5, fg))
                            .into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                f32::INFINITY,
                                egui::TextStyle::Body,
                            );
                        p.galley(kofi_rect.center() - g.size() * 0.5, g, fg);
                    }
                    if kofi_resp
                        .on_hover_text("Support Path of Buttplug 2 on Ko-fi (ko-fi.com/cmoswipe)")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_external_url(KOFI_URL);
                    }
                });
            });
        });

    // Main Content Area (capped & centered at 1040px so wide monitors breathe gracefully)
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(pal.bg)
                .inner_margin(Margin::symmetric(24, 16)),
        )
        .show(ui, |ui| {
            let full_w = ui.available_width();
            let content_w = full_w.min(1040.0);
            let side_pad = ((full_w - content_w) * 0.5).max(0.0);

            egui::ScrollArea::vertical()
                .id_salt("desktop_main_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if side_pad > 0.0 {
                            ui.add_space(side_pad);
                        }
                        ui.allocate_ui_with_layout(
                            Vec2::new(content_w, 0.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_min_width(content_w);
                                ui.set_max_width(content_w);

                                // Optional update-available notification bar (square Overprint banner)
                                if let Some(ref info) = state.update_info.clone() {
                                    egui::Frame::new()
                                        .fill(pal.accent)
                                        .stroke(Stroke::new(2.0, pal.ink))
                                        .corner_radius(CornerRadius::ZERO)
                                        .inner_margin(Margin::symmetric(16, 10))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(text_semibold(
                                                    format!(
                                                        "Update available: {} (current v{})",
                                                        info.latest_tag, info.current_version
                                                    ),
                                                    13.0,
                                                    pal.accent_fg,
                                                ));
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if ui
                                                            .add(secondary_button(
                                                                "Review update",
                                                                pal,
                                                            ))
                                                            .clicked()
                                                        {
                                                            state.switch_tab(NavTab::Settings);
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(14.0);
                                }

                                match state.active_tab {
                                    NavTab::Dashboard => {
                                        dashboard::render_dashboard(ui, state, pal)
                                    }
                                    NavTab::Devices => devices::render_devices(ui, state, pal),
                                    NavTab::Vibrations => {
                                        vibrations::render_vibrations(ui, state, pal)
                                    }
                                    NavTab::FilterStudio => {
                                        filter_studio::render_filter_studio(ui, state, pal)
                                    }
                                    NavTab::Settings => settings::render_settings(ui, state, pal),
                                }
                                ui.add_space(28.0);
                            },
                        );
                    });
                });
        });

    // Reconcile per-frame drag tracking, flush debounced edits cleanly, and schedule toast expiry.
    let pointer_allows_drag = ui.ctx().input(|i| {
        i.focused && ((i.pointer.any_down() && i.pointer.latest_pos().is_some()) || i.any_touches())
    });
    if let Some(wait) = state.finish_draft_frame(pointer_allows_drag) {
        ui.ctx().request_repaint_after(wait);
    }
    if !state.toasts.is_empty() {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }

    // Floating Toast Notifications (bottom-right, above status strip)
    if !state.toasts.is_empty() {
        let toasts = state.toasts.clone();
        egui::Area::new(egui::Id::unique("desktop_toast_area"))
            .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-20.0, -44.0))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                ui.vertical(|ui| {
                    for toast in toasts.iter().rev() {
                        let accent = match toast.kind {
                            ToastKind::Info => pal.accent,
                            ToastKind::Success => pal.ok,
                            ToastKind::Warn => pal.warn,
                            ToastKind::Error => pal.err,
                        };
                        egui::Frame::new()
                            .fill(pal.surface)
                            .stroke(Stroke::new(2.0, pal.ink))
                            .corner_radius(CornerRadius::ZERO)
                            .inner_margin(Margin::symmetric(14, 9))
                            .show(ui, |ui| {
                                ui.set_max_width(360.0);
                                ui.horizontal(|ui| {
                                    let (sq, _) = ui.allocate_exact_size(
                                        Vec2::new(8.0, 8.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(sq, CornerRadius::ZERO, accent);
                                    ui.label(text_semibold(&toast.text, 12.5, pal.fg));
                                });
                            });
                        ui.add_space(6.0);
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_capture::CaptureStatus;
    use crate::config::{AppConfig, HapticStep, ServerMode, SoundMode, load_config};
    use crate::dsp::SignalTelemetry;
    use crate::intiface::{BridgeStatus, BridgeTarget, HapticBridge};
    use crate::service::LootHapticsService;
    use crate::theme::THEME_NAMES;
    use crate::vibes::VibrationFeel;
    use crate::wizard::WizardStartupOverrides;
    use async_trait::async_trait;
    use tempfile::tempdir;

    struct DummyBridge;

    #[async_trait]
    impl HapticBridge for DummyBridge {
        async fn status(&self) -> BridgeStatus {
            BridgeStatus::default()
        }
        async fn connected(&self) -> bool {
            false
        }
        async fn set_target(&self, _target: BridgeTarget) {}
        async fn connect(&self) -> Result<()> {
            Ok(())
        }
        async fn disconnect(&self) -> Result<()> {
            Ok(())
        }
        async fn start_scanning(&self) -> Result<()> {
            Ok(())
        }
        async fn stop_scanning(&self) -> Result<()> {
            Ok(())
        }
        async fn stop_all(&self) -> Result<()> {
            Ok(())
        }
        async fn play_pattern(
            &self,
            _steps: &[HapticStep],
            _cancel: watch::Receiver<bool>,
        ) -> Result<bool> {
            Ok(true)
        }
    }

    fn make_test_state_with_bridge(
        rt: &tokio::runtime::Runtime,
        cfg_path: std::path::PathBuf,
        bridge: Arc<dyn HapticBridge>,
    ) -> DesktopAppState {
        let mut cfg = AppConfig::default();
        cfg.desktop.check_updates_on_startup = false;
        let service = Arc::new(LootHapticsService::new(bridge.clone(), cfg.clone()));
        let (_cap_tx, cap_rx) = watch::channel(CaptureStatus {
            active: true,
            backend: "test".into(),
            source: "auto".into(),
            sample_rate: 48_000,
            last_error: None,
        });
        let (_tel_tx, tel_rx) = watch::channel(SignalTelemetry {
            rms: 0.04,
            peak_snr: 9.2,
            peak_freq_hz: Some(2750.0),
            active_band: Some(crate::dsp::DetectionBand::Audible),
        });
        let (_log_tx, log_rx) = watch::channel(Some("/tmp/Client.txt".to_string()));
        let (_scr_tx, scr_rx) = watch::channel(None);
        let (reload_tx, _reload_rx) = watch::channel(cfg.clone());
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);

        DesktopAppState::new(
            DesktopLaunchContext {
                tokio: rt.handle().clone(),
                config_path: cfg_path,
                initial_config: cfg,
                bridge,
                service,
                capture_status_rx: cap_rx,
                telemetry_rx: tel_rx,
                log_display_rx: log_rx,
                screen_err_rx: scr_rx,
                config_reload_tx: reload_tx,
                active_http_port: Some(36401),
                http_bind_error: None,
                open_wizard_on_start: false,
                is_first_run: true,
                start_minimized: false,
                enable_tray: true,
                wizard_overrides: WizardStartupOverrides::default(),
                shutdown_tx,
            },
            Arc::new(|| {}),
        )
    }

    fn make_test_state(
        rt: &tokio::runtime::Runtime,
        cfg_path: std::path::PathBuf,
    ) -> DesktopAppState {
        make_test_state_with_bridge(rt, cfg_path, Arc::new(DummyBridge))
    }

    #[test]
    fn renders_all_desktop_tabs_and_themes_headless_without_panics() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path);
        let ctx = egui::Context::default();

        for &theme in THEME_NAMES {
            state.config.theme = theme.to_string();
            let pal = apply_desktop_theme(&ctx, theme);
            for tab in [
                NavTab::Dashboard,
                NavTab::Devices,
                NavTab::Vibrations,
                NavTab::FilterStudio,
                NavTab::Settings,
            ] {
                state.active_tab = tab;
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::Vec2::new(1140.0, 760.0),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    render_desktop_shell(ui, &mut state, &pal, true);
                });
                assert!(
                    !out.shapes.is_empty(),
                    "tab {tab:?} under theme {theme} must emit painted shapes"
                );
                out.textures_delta.clear();
            }
        }
    }

    #[test]
    fn tray_commands_and_config_validation_persist_atomically() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path.clone());

        // Tray commands mutate and save config atomically.
        state.handle_tray_command(TrayCommand::SetServerMode(ServerMode::Embedded));
        state.handle_tray_command(TrayCommand::SetSoundMode(SoundMode::Ultrasonic));
        state.handle_tray_command(TrayCommand::SetFeel(VibrationFeel::Gentle));
        state.handle_tray_command(TrayCommand::ToggleScreenDetector);
        state.handle_tray_command(TrayCommand::OpenWizard);
        assert_eq!(state.active_tab, NavTab::FilterStudio);

        let on_disk = load_config(&cfg_path).unwrap();
        assert_eq!(on_disk.server_mode, ServerMode::Embedded);
        assert!(on_disk.embedded.bluetooth_le);
        assert_eq!(on_disk.audio.mode, SoundMode::Ultrasonic);
        assert!(on_disk.screen.enabled);
        assert!((on_disk.safety.max_intensity - 0.55).abs() < 1e-6);

        // Reject invalid embedded config with zero transports without corrupting disk config.
        let mut bad = state.config.clone();
        bad.embedded.bluetooth_le = false;
        bad.embedded.websocket_devices = false;
        bad.embedded.simulated_device = false;
        state.save_and_apply_config(bad, "should fail");
        assert!(
            state
                .toasts
                .iter()
                .any(|t| t.kind == ToastKind::Error && t.text.contains("transport")),
            "expected error toast when saving zero embedded transports"
        );
        assert!(load_config(&cfg_path).unwrap().embedded.bluetooth_le);

        state.handle_tray_command(TrayCommand::QuitDaemon);
        assert!(state.pending_quit_daemon);
    }

    #[test]
    fn external_config_sync_and_debounced_drafts_never_clobber_safety_or_edits() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path.clone());

        // 1) Stale Snapshot must NOT revert an active debounced slider draft.
        let stale_cfg = state.config.clone();
        state.config.safety.max_intensity = 0.65;
        state.mark_draft_config_change("Updated safety", true, false);
        assert!(
            !cfg_path.exists(),
            "active drag should defer disk write until drag stops"
        );
        let _ = state.bg_tx.send(BgUpdate::Snapshot {
            bridge: BridgeStatus::default(),
            service: crate::service::LootHapticsState::default(),
            history: Vec::new(),
            config: Some(stale_cfg),
        });
        state.poll_updates();
        assert!(
            (state.config.safety.max_intensity - 0.65).abs() < 1e-6,
            "stale snapshot must not overwrite active drag draft"
        );

        // Flush draft -> persists atomically once.
        state.flush_pending_save_now();
        assert!((load_config(&cfg_path).unwrap().safety.max_intensity - 0.65).abs() < 1e-6);

        // Wait briefly for spawned async service.update_config to settle applied_config_gen.
        for _ in 0..30 {
            if state.can_accept_external_config() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(state.can_accept_external_config());

        // 2) External CLI/HTTP config reload while hidden in tray must be preserved by tray toggle.
        let mut cli_cfg = state.config.clone();
        cli_cfg.safety.max_intensity = 0.42;
        let _ = state.bg_tx.send(BgUpdate::ExternalConfig(cli_cfg));
        state.handle_tray_command(TrayCommand::ToggleLogWatcher);

        let after_tray = load_config(&cfg_path).unwrap();
        assert!(
            (after_tray.safety.max_intensity - 0.42).abs() < 1e-6,
            "tray toggle must preserve external safety cap instead of reverting to stale config"
        );
        assert!(!after_tray.log_watcher.enabled);
    }

    #[test]
    fn tier_label_input_persists_across_vibrations_render_frames() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path);
        state.active_tab = NavTab::Vibrations;
        state.selected_tier = "rare".to_string();
        state.sync_selected_tier_label();

        // Simulate user typing into the label input across multiple rendered frames.
        state.tier_label_input = "Big Rare Drop".to_string();
        let ctx = egui::Context::default();
        let pal = apply_desktop_theme(&ctx, "adaptive");
        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1140.0, 760.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                render_desktop_shell(ui, &mut state, &pal, true);
            });
            out.textures_delta.clear();
            assert_eq!(
                state.tier_label_input, "Big Rare Drop",
                "typed tier label must survive across render frames"
            );
        }
    }

    fn run_shell_frame(
        ctx: &egui::Context,
        state: &mut DesktopAppState,
        pal: &DesktopPalette,
        size: egui::Vec2,
        events: Vec<egui::Event>,
        focused: bool,
    ) -> egui::FullOutput {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            focused,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            render_desktop_shell(ui, state, pal, true);
        });
        out.textures_delta.clear();
        out
    }

    fn find_text_rect_in_shapes(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<egui::Rect> {
        fn visit(shape: &egui::Shape, needle: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Text(ts) => {
                    if ts.galley.text().contains(needle) {
                        Some(egui::Rect::from_min_size(ts.pos, ts.galley.size()))
                    } else {
                        None
                    }
                }
                egui::Shape::Vec(children) => children.iter().find_map(|c| visit(c, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| visit(&cs.shape, needle))
    }

    fn find_large_textured_rect(shapes: &[egui::epaint::ClippedShape]) -> Option<egui::Rect> {
        fn visit(shape: &egui::Shape) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Rect(rs)
                    if rs.fill_texture_id() != egui::TextureId::default()
                        && rs.rect.width() >= 100.0
                        && rs.rect.height() >= 100.0 =>
                {
                    Some(rs.rect)
                }
                egui::Shape::Vec(children) => children.iter().find_map(visit),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| visit(&cs.shape))
    }

    fn wait_for_config_settled(state: &DesktopAppState) {
        for _ in 0..100 {
            if state.can_accept_external_config() && state.is_bridge_reconnect_settled() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for async config apply & bridge reconnect to settle");
    }

    fn wait_for_config_apply_only(state: &DesktopAppState) {
        for _ in 0..100 {
            if state.can_accept_external_config() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for async service.update_config to settle");
    }

    #[test]
    fn vibrations_section2_drag_pause_does_not_save_mid_drag_and_commits_on_release() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path.clone());
        state.active_tab = NavTab::Vibrations;
        state.selected_tier = "rare".to_string();
        state.sync_selected_tier_label();

        let ctx = egui::Context::default();
        let pal = apply_desktop_theme(&ctx, "adaptive");
        let size = egui::Vec2::new(1140.0, 1400.0);

        // Initial layout pass to locate Section 2's Step #1 "Power:" slider.
        let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let power_lbl = find_text_rect_in_shapes(&out.shapes, "Power:")
            .expect("Power: label must be rendered on Vibrations tab");
        let start_pos = egui::pos2(power_lbl.right() + 50.0, power_lbl.center().y);
        let drag_pos = egui::pos2(power_lbl.right() + 115.0, power_lbl.center().y);
        let initial_intensity = state.config.tiers["rare"].steps[0].intensity;

        // Press and drag the Step #1 Power slider in Section 2 while Section 1 is idle.
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(start_pos),
                egui::Event::PointerButton {
                    pos: start_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(drag_pos)],
            true,
        );

        let dragged_intensity = state.config.tiers["rare"].steps[0].intensity;
        assert!(
            (dragged_intensity - initial_intensity).abs() > 1e-4,
            "dragging Section 2 Power slider must update draft intensity (before={initial_intensity}, after={dragged_intensity})"
        );
        assert!(
            state.pending_save.as_ref().is_some_and(|p| p.active_drag),
            "Section 2 drag must keep pending_save.active_drag == true"
        );
        assert!(
            !cfg_path.exists(),
            "Section 2 drag must not save to disk mid-drag"
        );

        // Expire ready_at and render several paused frames (no pointer movement, button still held).
        // Previously Section 1 unconditionally cleared pending.active_drag = false and triggered a mid-drag save.
        state.pending_save.as_mut().unwrap().ready_at = Instant::now() - Duration::from_secs(1);
        for _ in 0..3 {
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            assert!(
                state.pending_save.as_ref().is_some_and(|p| p.active_drag),
                "pausing mouse mid-drag in Section 2 must keep active_drag == true"
            );
            assert!(
                !cfg_path.exists(),
                "pausing mouse mid-drag in Section 2 must not flush prematurely"
            );
        }

        // Release pointer -> must commit immediately and persist to disk.
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerButton {
                pos: drag_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(state.pending_save.is_none());
        let saved = load_config(&cfg_path).unwrap();
        assert!(
            (saved.tiers["rare"].steps[0].intensity - dragged_intensity).abs() < 1e-6,
            "releasing Section 2 slider must persist dragged intensity"
        );

        // Also test a Section 2 DragValue ("Priority:") while pausing mouse mid-drag.
        let pri_lbl = find_text_rect_in_shapes(&out.shapes, "Priority:")
            .expect("Priority: label must be rendered on Vibrations tab");
        let pri_start = egui::pos2(pri_lbl.right() + 18.0, pri_lbl.center().y);
        let pri_drag = egui::pos2(pri_start.x + 48.0, pri_start.y);
        let initial_pri = state.config.tiers["rare"].priority;

        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(pri_start),
                egui::Event::PointerButton {
                    pos: pri_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(pri_drag)],
            true,
        );
        let dragged_pri = state.config.tiers["rare"].priority;
        assert_ne!(
            dragged_pri, initial_pri,
            "dragging Priority must update draft"
        );
        assert!(state.pending_save.as_ref().is_some_and(|p| p.active_drag));
        assert_eq!(
            load_config(&cfg_path).unwrap().tiers["rare"].priority,
            initial_pri,
            "Priority drag must not save to disk mid-drag"
        );

        state.pending_save.as_mut().unwrap().ready_at = Instant::now() - Duration::from_secs(1);
        for _ in 0..3 {
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            assert!(state.pending_save.as_ref().is_some_and(|p| p.active_drag));
            assert_eq!(
                load_config(&cfg_path).unwrap().tiers["rare"].priority,
                initial_pri
            );
        }

        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerButton {
                pos: pri_drag,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(state.pending_save.is_none());
        assert_eq!(
            load_config(&cfg_path).unwrap().tiers["rare"].priority,
            dragged_pri
        );
    }

    #[test]
    fn settings_screen_rgb_color_picker_and_dragvalue_defer_while_dragging_and_commit_on_release() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path.clone());
        state.active_tab = NavTab::Settings;

        let ctx = egui::Context::default();
        let pal = apply_desktop_theme(&ctx, "adaptive");
        let size = egui::Vec2::new(1140.0, 1800.0);

        // Locate and open the Screen RGB rules collapsing section.
        let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let collapse_rect =
            find_text_rect_in_shapes(&out.shapes, "Customize Tier Screen RGB Rules")
                .expect("Screen RGB collapsing header must render on Settings tab");
        let click_pos = collapse_rect.center();
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        let expanded = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);

        // Part A: Drag the first tier's Tolerance DragValue and verify pausing mid-drag does not save early.
        let tol_lbl = find_text_rect_in_shapes(&expanded.shapes, "Tol:")
            .expect("Tol: label must render once Screen RGB section is expanded");
        let tol_start = egui::pos2(tol_lbl.right() + 18.0, tol_lbl.center().y);
        let tol_drag = egui::pos2(tol_start.x + 36.0, tol_start.y);
        let first_tier = crate::vibes::ordered_tier_keys(&state.config)
            .into_iter()
            .find(|k| {
                state
                    .config
                    .tiers
                    .get(k)
                    .and_then(|p| p.screen_color.as_ref())
                    .is_some()
            })
            .expect("at least one tier must have a screen_color rule");
        let initial_tol = state.config.tiers[&first_tier]
            .screen_color
            .as_ref()
            .unwrap()
            .tolerance;

        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(tol_start),
                egui::Event::PointerButton {
                    pos: tol_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(tol_drag)],
            true,
        );
        let dragged_tol = state.config.tiers[&first_tier]
            .screen_color
            .as_ref()
            .unwrap()
            .tolerance;
        assert_ne!(dragged_tol, initial_tol, "dragging Tol: must update draft");
        assert!(
            state.pending_save.as_ref().is_some_and(|p| p.active_drag),
            "dragging Screen RGB DragValue must set active_drag == true"
        );
        assert!(!cfg_path.exists());

        state.pending_save.as_mut().unwrap().ready_at = Instant::now() - Duration::from_secs(1);
        for _ in 0..3 {
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            assert!(state.pending_save.as_ref().is_some_and(|p| p.active_drag));
            assert!(!cfg_path.exists());
        }

        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerButton {
                pos: tol_drag,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(state.pending_save.is_none());
        assert_eq!(
            load_config(&cfg_path).unwrap().tiers[&first_tier]
                .screen_color
                .as_ref()
                .unwrap()
                .tolerance,
            dragged_tol
        );

        // Part B: Open the first tier's Border color picker popup and drag continuously in the 2D spectrum.
        let border_lbl = find_text_rect_in_shapes(&expanded.shapes, "Border:")
            .expect("Border: label must render in Screen RGB rules");
        let swatch_pos = egui::pos2(border_lbl.right() + 18.0, border_lbl.center().y);
        let initial_rgb = state.config.tiers[&first_tier]
            .screen_color
            .as_ref()
            .unwrap()
            .border_rgb;

        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(swatch_pos),
                egui::Event::PointerButton {
                    pos: swatch_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerButton {
                pos: swatch_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        let popup_out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let spectrum_rect = find_large_textured_rect(&popup_out.shapes)
            .expect("clicking color swatch must open 2D color spectrum popup");
        let p0 = egui::pos2(
            spectrum_rect.left() + spectrum_rect.width() * 0.25,
            spectrum_rect.top() + spectrum_rect.height() * 0.35,
        );
        let p1 = egui::pos2(
            spectrum_rect.left() + spectrum_rect.width() * 0.72,
            spectrum_rect.top() + spectrum_rect.height() * 0.65,
        );

        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(p1)],
            true,
        );
        let picked_rgb = state.config.tiers[&first_tier]
            .screen_color
            .as_ref()
            .unwrap()
            .border_rgb;
        assert_ne!(
            picked_rgb, initial_rgb,
            "dragging inside color picker popup must update border_rgb draft"
        );
        assert!(
            state.pending_save.as_ref().is_some_and(|p| p.active_drag),
            "continuous color picker drag must keep active_drag == true"
        );
        assert!(state.color_picker_dragging);
        assert_eq!(
            load_config(&cfg_path).unwrap().tiers[&first_tier]
                .screen_color
                .as_ref()
                .unwrap()
                .border_rgb,
            initial_rgb,
            "color picker drag must not prematurely write to disk mid-drag"
        );

        // Pausing mouse mid-drag inside color picker must still defer saving.
        state.pending_save.as_mut().unwrap().ready_at = Instant::now() - Duration::from_secs(1);
        for _ in 0..3 {
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            assert!(state.pending_save.as_ref().is_some_and(|p| p.active_drag));
            assert_eq!(
                load_config(&cfg_path).unwrap().tiers[&first_tier]
                    .screen_color
                    .as_ref()
                    .unwrap()
                    .border_rgb,
                initial_rgb
            );
        }

        // Releasing pointer commits the picked color immediately.
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerButton {
                pos: p1,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(state.pending_save.is_none());
        assert!(!state.color_picker_dragging);
        assert_eq!(
            load_config(&cfg_path).unwrap().tiers[&first_tier]
                .screen_color
                .as_ref()
                .unwrap()
                .border_rgb,
            picked_rgb
        );
    }

    #[test]
    fn interrupted_drag_via_pointer_or_focus_loss_clears_active_drag_and_flushes() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path.clone());
        state.active_tab = NavTab::Vibrations;
        state.selected_tier = "rare".to_string();
        state.sync_selected_tier_label();

        let ctx = egui::Context::default();
        let pal = apply_desktop_theme(&ctx, "adaptive");
        let size = egui::Vec2::new(1140.0, 1400.0);

        let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let power_lbl = find_text_rect_in_shapes(&out.shapes, "Power:").unwrap();
        let p0 = egui::pos2(power_lbl.right() + 50.0, power_lbl.center().y);
        let p1 = egui::pos2(power_lbl.right() + 120.0, power_lbl.center().y);

        // Case 1: Drag interrupted by PointerGone without PointerButton::Released.
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(p1)],
            true,
        );
        let expected_v1 = state.config.tiers["rare"].steps[0].intensity;
        assert!(state.pending_save.as_ref().is_some_and(|p| p.active_drag));
        state.pending_save.as_mut().unwrap().ready_at = Instant::now() - Duration::from_secs(1);

        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerGone],
            true,
        );
        assert!(
            state.pending_save.is_none(),
            "PointerGone without drag_stopped must clear active_drag and flush instead of sticking"
        );
        assert!(
            (load_config(&cfg_path).unwrap().tiers["rare"].steps[0].intensity - expected_v1).abs()
                < 1e-6
        );

        // Case 2: Drag interrupted by window focus loss (focused = false) without PointerButton::Released.
        ctx.stop_dragging();
        let p2 = egui::pos2(power_lbl.right() + 25.0, power_lbl.center().y);
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(p1),
                egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(p2)],
            true,
        );
        let expected_v2 = state.config.tiers["rare"].steps[0].intensity;
        assert!((expected_v2 - expected_v1).abs() > 1e-4);
        assert!(state.pending_save.as_ref().is_some_and(|p| p.active_drag));
        state.pending_save.as_mut().unwrap().ready_at = Instant::now() - Duration::from_secs(1);

        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::WindowFocused(false)],
            false,
        );
        assert!(
            state.pending_save.is_none(),
            "focus loss without drag_stopped must clear active_drag and flush"
        );
        assert!(
            (load_config(&cfg_path).unwrap().tiers["rare"].steps[0].intensity - expected_v2).abs()
                < 1e-6
        );
    }

    struct TrackingBridge {
        targets: std::sync::Mutex<Vec<BridgeTarget>>,
        connect_calls: std::sync::atomic::AtomicUsize,
        set_target_in_flight: std::sync::atomic::AtomicUsize,
        max_concurrent_set_target: std::sync::atomic::AtomicUsize,
        connect_in_flight: std::sync::atomic::AtomicUsize,
        max_concurrent_connect: std::sync::atomic::AtomicUsize,
        gate_next_set_target: std::sync::atomic::AtomicBool,
        entered_gate: Arc<tokio::sync::Notify>,
        release_gate: Arc<tokio::sync::Notify>,
        gate_next_connect: std::sync::atomic::AtomicBool,
        entered_connect_gate: Arc<tokio::sync::Notify>,
        release_connect_gate: Arc<tokio::sync::Notify>,
        played_steps: std::sync::Mutex<Vec<Vec<HapticStep>>>,
    }

    impl TrackingBridge {
        fn new() -> Self {
            Self {
                targets: std::sync::Mutex::new(Vec::new()),
                connect_calls: std::sync::atomic::AtomicUsize::new(0),
                set_target_in_flight: std::sync::atomic::AtomicUsize::new(0),
                max_concurrent_set_target: std::sync::atomic::AtomicUsize::new(0),
                connect_in_flight: std::sync::atomic::AtomicUsize::new(0),
                max_concurrent_connect: std::sync::atomic::AtomicUsize::new(0),
                gate_next_set_target: std::sync::atomic::AtomicBool::new(false),
                entered_gate: Arc::new(tokio::sync::Notify::new()),
                release_gate: Arc::new(tokio::sync::Notify::new()),
                gate_next_connect: std::sync::atomic::AtomicBool::new(false),
                entered_connect_gate: Arc::new(tokio::sync::Notify::new()),
                release_connect_gate: Arc::new(tokio::sync::Notify::new()),
                played_steps: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl HapticBridge for TrackingBridge {
        async fn status(&self) -> BridgeStatus {
            BridgeStatus::default()
        }
        async fn connected(&self) -> bool {
            true
        }
        async fn set_target(&self, target: BridgeTarget) {
            let active = self.set_target_in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_concurrent_set_target
                .fetch_max(active, Ordering::SeqCst);
            if self.gate_next_set_target.swap(false, Ordering::SeqCst) {
                self.entered_gate.notify_one();
                self.release_gate.notified().await;
            }
            self.targets.lock().unwrap().push(target);
            self.set_target_in_flight.fetch_sub(1, Ordering::SeqCst);
        }
        async fn connect(&self) -> Result<()> {
            let active = self.connect_in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_concurrent_connect
                .fetch_max(active, Ordering::SeqCst);
            if self.gate_next_connect.swap(false, Ordering::SeqCst) {
                self.entered_connect_gate.notify_one();
                self.release_connect_gate.notified().await;
            }
            self.connect_calls.fetch_add(1, Ordering::SeqCst);
            self.connect_in_flight.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        }
        async fn disconnect(&self) -> Result<()> {
            Ok(())
        }
        async fn start_scanning(&self) -> Result<()> {
            Ok(())
        }
        async fn stop_scanning(&self) -> Result<()> {
            Ok(())
        }
        async fn stop_all(&self) -> Result<()> {
            Ok(())
        }
        async fn play_pattern(
            &self,
            steps: &[HapticStep],
            _cancel: watch::Receiver<bool>,
        ) -> Result<bool> {
            self.played_steps.lock().unwrap().push(steps.to_vec());
            Ok(true)
        }
    }

    #[test]
    fn overlapping_config_saves_serialize_in_order_and_preserve_bridge_reconnect() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let tracker = Arc::new(TrackingBridge::new());
        let bridge_dyn: Arc<dyn HapticBridge> = tracker.clone();
        let mut state = make_test_state_with_bridge(&rt, cfg_path.clone(), bridge_dyn);

        // Scenario 1: Save #1 changes bridge target (External -> Embedded, bridge_changed = true),
        // immediately followed by Save #2 with bridge_changed = false. Neither reconnect nor latest
        // config may be dropped.
        assert_eq!(state.config.server_mode, ServerMode::External);
        let mut save1 = state.config.clone();
        save1.server_mode = ServerMode::Embedded;
        save1.embedded.simulated_device = true;
        state.save_and_apply_config(save1, "Switched to Embedded");

        let mut save2 = state.config.clone();
        save2.theme = "cyberpunk".to_string();
        state.save_and_apply_config(save2, "Switched theme");

        wait_for_config_settled(&state);
        let live_cfg = rt.block_on(state.service.config());
        assert_eq!(live_cfg.server_mode, ServerMode::Embedded);
        assert!(live_cfg.embedded.simulated_device);
        assert_eq!(live_cfg.theme, "cyberpunk");
        assert!(
            tracker.connect_calls.load(Ordering::SeqCst) >= 1,
            "rapid non-bridge follow-up save must NOT drop required bridge.connect()"
        );
        assert_eq!(
            tracker.max_concurrent_set_target.load(Ordering::SeqCst),
            1,
            "service.update_config / set_target calls must be strictly serialized"
        );
        assert_eq!(
            tracker.max_concurrent_connect.load(Ordering::SeqCst),
            1,
            "bridge.connect calls must be strictly serialized"
        );

        // Scenario 2: Pause Save #3 inside set_target while Save #4 (bridge_changed = true) and
        // Save #5 (bridge_changed = false) arrive mid-flight. Final applied state must strictly be
        // Save #5 and bridge.connect() must still run for Save #4's bridge change.
        let connects_before = tracker.connect_calls.load(Ordering::SeqCst);
        tracker.gate_next_set_target.store(true, Ordering::SeqCst);

        let mut save3 = state.config.clone();
        save3.safety.max_intensity = 0.70;
        save3.theme = "dracula".to_string();
        state.save_and_apply_config(save3, "Save 3");

        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(2), tracker.entered_gate.notified())
                .await
                .expect("Save 3 must enter set_target gate");
        });

        let mut save4 = state.config.clone();
        save4.server_mode = ServerMode::External;
        save4.intiface_url = "ws://127.0.0.1:54321".to_string();
        save4.safety.max_intensity = 0.50;
        save4.theme = "nord".to_string();
        state.save_and_apply_config(save4, "Save 4 (bridge changed)");

        let mut save5 = state.config.clone();
        save5.safety.max_intensity = 0.35;
        save5.theme = "gruvbox".to_string();
        state.save_and_apply_config(save5, "Save 5 (theme + cap)");

        // Unblock Save 3 and wait for the serialized apply queue to finish draining.
        tracker.release_gate.notify_one();
        wait_for_config_settled(&state);

        let final_cfg = rt.block_on(state.service.config());
        assert_eq!(
            final_cfg.theme, "gruvbox",
            "older in-flight save must never overwrite newer save"
        );
        assert!(
            (final_cfg.safety.max_intensity - 0.35).abs() < 1e-6,
            "final safety cap must reflect latest save (got {})",
            final_cfg.safety.max_intensity
        );
        assert_eq!(final_cfg.server_mode, ServerMode::External);
        assert_eq!(final_cfg.intiface_url, "ws://127.0.0.1:54321");
        assert!(
            tracker.connect_calls.load(Ordering::SeqCst) > connects_before,
            "bridge.connect() from Save 4 must run even though Save 5 coalesced on top with bridge_changed=false"
        );
        assert_eq!(
            tracker.max_concurrent_set_target.load(Ordering::SeqCst),
            1,
            "overlapping saves must never run set_target concurrently"
        );
        assert_eq!(
            tracker.max_concurrent_connect.load(Ordering::SeqCst),
            1,
            "overlapping saves must never run bridge.connect concurrently"
        );
    }

    #[test]
    fn slow_bridge_connect_does_not_block_safety_cap_and_wizard_done_never_reverts_newer_save() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let tracker = Arc::new(TrackingBridge::new());
        let bridge_dyn: Arc<dyn HapticBridge> = tracker.clone();
        let mut state = make_test_state_with_bridge(&rt, cfg_path.clone(), bridge_dyn);

        // 1) Block Save #1 inside a slow bridge.connect() (simulating a 6s dead-socket timeout).
        tracker.gate_next_connect.store(true, Ordering::SeqCst);
        let mut slow_bridge_save = state.config.clone();
        slow_bridge_save.intiface_url = "ws://127.0.0.1:45678".to_string();
        state.save_and_apply_config(slow_bridge_save, "Switch Intiface URL");

        rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(2),
                tracker.entered_connect_gate.notified(),
            )
            .await
            .expect("Save #1 must enter bridge.connect gate");
        });

        // While bridge.connect() is stuck, an urgent safety ceiling reduction must apply IMMEDIATELY
        // to service.config() instead of waiting behind the stalled network connect.
        let mut urgent_cap = state.config.clone();
        urgent_cap.safety.max_intensity = 0.25;
        state.save_and_apply_config(urgent_cap, "Urgent safety cap reduction");
        wait_for_config_apply_only(&state);
        let live_while_connecting = rt.block_on(state.service.config());
        assert!(
            (live_while_connecting.safety.max_intensity - 0.25).abs() < 1e-6,
            "urgent safety cap reduction must not stall behind slow bridge.connect()"
        );

        // Now queue a second bridge target change while Save #1's connect is still blocked:
        // once Save #1 unblocks, a second connect() must run for the newer target.
        let connects_before = tracker.connect_calls.load(Ordering::SeqCst);
        let mut switch_embedded = state.config.clone();
        switch_embedded.server_mode = ServerMode::Embedded;
        switch_embedded.embedded.simulated_device = true;
        state.save_and_apply_config(switch_embedded, "Switch to Embedded");
        wait_for_config_apply_only(&state);
        assert_eq!(
            rt.block_on(state.service.config()).server_mode,
            ServerMode::Embedded
        );

        tracker.release_connect_gate.notify_one();
        wait_for_config_settled(&state);
        assert!(
            tracker.connect_calls.load(Ordering::SeqCst) >= connects_before + 2,
            "second bridge change queued during slow connect must trigger a follow-up connect()"
        );

        // 2) Real run_wizard_async() racing with a follow-up TrayCommand while bridge.connect() is
        // still blocked: wizard config must apply immediately to service and notify UI BEFORE
        // bridge.connect() finishes, and a newer save_and_apply_config / stale WizardDone must
        // never revert newer state or diverge disk vs live service.
        tracker.gate_next_connect.store(true, Ordering::SeqCst);
        state.wizard_plan.detection = crate::wizard::WizardDetectionChoice::ScreenOnly;
        state.wizard_plan.filter_action = crate::wizard::WizardFilterAction::Skip;
        state.wizard_plan.server_mode = ServerMode::Embedded;
        state.wizard_plan.log_watcher_enabled = true;
        state.wizard_plan.theme = "dracula".to_string();
        state.run_wizard_async();

        // Wait until wizard has applied its config and entered bridge.connect(), then poll UI.
        rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(2),
                tracker.entered_connect_gate.notified(),
            )
            .await
            .expect("wizard must enter bridge.connect gate");
        });
        for _ in 0..50 {
            state.poll_updates();
            if !state.wizard_running {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !state.wizard_running,
            "WizardDone must reach UI immediately without waiting on slow bridge.connect()"
        );
        assert_eq!(state.config.theme, "dracula");
        assert!(state.config.screen.enabled);

        // Now fire a TrayCommand while wizard's bridge.connect() is STILL blocked: must preserve
        // wizard's theme & screen settings instead of clobbering them with stale pre-wizard state!
        state.handle_tray_command(TrayCommand::ToggleLogWatcher);
        wait_for_config_apply_only(&state);
        tracker.release_connect_gate.notify_one();
        wait_for_config_settled(&state);

        let disk_after_wizard_and_tray = load_config(&cfg_path).unwrap();
        let svc_after_wizard_and_tray = rt.block_on(state.service.config());
        assert_eq!(disk_after_wizard_and_tray.theme, "dracula");
        assert!(disk_after_wizard_and_tray.screen.enabled);
        assert!(!disk_after_wizard_and_tray.log_watcher.enabled);
        assert_eq!(svc_after_wizard_and_tray, disk_after_wizard_and_tray);
        assert_eq!(state.config, disk_after_wizard_and_tray);

        // 2b) Stale BgUpdate::WizardDone arriving out of band must NEVER revert a newer save.
        let stale_gen = state.config_gen.load(Ordering::SeqCst);
        let mut newer = state.config.clone();
        newer.safety.max_intensity = 0.40;
        state.save_and_apply_config(newer, "Newer tray/UI save");
        wait_for_config_settled(&state);

        let mut old_wizard_cfg = AppConfig::default();
        old_wizard_cfg.safety.max_intensity = 0.95;
        let fake_report = crate::wizard::WizardExecutionReport {
            config_saved_path: cfg_path.clone(),
            applied_config: old_wizard_cfg,
            sounds_written: Vec::new(),
            watermarked_sounds: Vec::new(),
            dsp_verified_count: 0,
            dsp_total_count: 0,
            filter_written: None,
            patched_blocks: 0,
            warnings: Vec::new(),
            next_steps: Vec::new(),
        };
        let _ = state.bg_tx.send(BgUpdate::WizardDone {
            result: Ok(fake_report),
            applied_gen: Some(stale_gen),
        });
        state.poll_updates();
        assert!(
            (state.config.safety.max_intensity - 0.40).abs() < 1e-6,
            "stale WizardDone must never overwrite newer config (got {})",
            state.config.safety.max_intensity
        );

        // 3) trigger_tier_async immediately after save_and_apply_config must observe the newly saved
        // pattern even when service.update_config was briefly gated.
        tracker.gate_next_set_target.store(true, Ordering::SeqCst);
        let mut pattern_update = state.config.clone();
        pattern_update.safety.max_intensity = 1.0;
        pattern_update.safety.intensity_scale = 1.0;
        pattern_update.tiers.get_mut("rare").unwrap().steps = vec![HapticStep {
            intensity: 0.77,
            duration_ms: 15,
            pause_ms: 0,
        }];
        state.save_and_apply_config(pattern_update, "Updated rare pattern");
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(2), tracker.entered_gate.notified())
                .await
                .expect("pattern save must enter set_target gate");
        });

        state.trigger_tier_async("rare".to_string(), true);
        tracker.release_gate.notify_one();

        let mut saw_new_pattern = false;
        for _ in 0..100 {
            if let Some(last) = tracker.played_steps.lock().unwrap().last()
                && last.len() == 1
                && (last[0].intensity - 0.77).abs() < 1e-6
            {
                saw_new_pattern = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            saw_new_pattern,
            "trigger_tier_async immediately after save must preview the newly saved pattern"
        );
    }

    #[test]
    fn cross_section_focus_loss_into_slider_drag_does_not_flush_mid_drag() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path.clone());
        state.active_tab = NavTab::Vibrations;
        state.selected_tier = "rare".to_string();
        state.sync_selected_tier_label();

        let ctx = egui::Context::default();
        let pal = apply_desktop_theme(&ctx, "adaptive");
        let size = egui::Vec2::new(1140.0, 1400.0);

        let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let pri_lbl = find_text_rect_in_shapes(&out.shapes, "Priority:").unwrap();
        let pri_pos = egui::pos2(pri_lbl.right() + 18.0, pri_lbl.center().y);
        let max_lbl = find_text_rect_in_shapes(&out.shapes, "Max Ceiling:").unwrap();
        let max_start = egui::pos2(max_lbl.right() + 50.0, max_lbl.center().y);
        let max_drag = egui::pos2(max_lbl.right() + 100.0, max_lbl.center().y);

        // Click Priority DragValue in Section 2 to focus its text editor, and type a new value
        // without pressing Enter (creating a pending debounced draft).
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(pri_pos),
                egui::Event::PointerButton {
                    pos: pri_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: pri_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Text("9".to_string()),
            ],
            true,
        );
        assert!(state.pending_save.is_some());
        assert!(!cfg_path.exists());

        // Immediately press & drag Section 1's Max Ceiling slider while Section 2's Priority
        // DragValue loses focus on the same frame. Must NOT flush mid-drag!
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(max_start),
                egui::Event::PointerButton {
                    pos: max_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(max_drag)],
            true,
        );
        assert!(
            state.pending_save.as_ref().is_some_and(|p| p.active_drag),
            "starting a drag on Section 1 while Section 2 loses focus must stay deferred mid-drag"
        );
        assert!(
            !cfg_path.exists(),
            "cross-section focus loss into a new drag must not flush to disk mid-drag"
        );

        // Releasing Section 1's drag commits BOTH the Priority edit and the Max Ceiling edit.
        let expected_max = state.config.safety.max_intensity;
        let expected_pri = state.config.tiers["rare"].priority;
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerButton {
                pos: max_drag,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(state.pending_save.is_none());
        let saved = load_config(&cfg_path).unwrap();
        assert!((saved.safety.max_intensity - expected_max).abs() < 1e-6);
        assert_eq!(saved.tiers["rare"].priority, expected_pri);
    }

    #[test]
    fn failed_validation_preserves_pending_draft_and_color_picker_subcontrols_commit_cleanly() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path.clone());

        // 1) A failed validation in save_and_apply_config must NOT wipe out an existing valid draft.
        state.config.safety.max_intensity = 0.62;
        state.mark_draft_config_change("Updated safety cap", false, false);
        assert!(state.pending_save.is_some());

        let mut invalid = state.config.clone();
        invalid.server_mode = ServerMode::External;
        invalid.intiface_url = "ftp://not-a-websocket".to_string();
        state.save_and_apply_config(invalid, "invalid url");
        assert!(
            state.pending_save.is_some(),
            "failed validation must preserve existing valid pending_save draft"
        );
        state.flush_pending_save_now();
        assert!(
            (load_config(&cfg_path).unwrap().safety.max_intensity - 0.62).abs() < 1e-6,
            "preserved draft must still flush cleanly to disk"
        );

        // 2) Exercise Settings Screen RGB color picker sub-controls: R DragValue drag,
        // Hue 1D slider drag + Escape mid-drag, and single click in 2D spectrum.
        let ctx = egui::Context::default();
        let pal = apply_desktop_theme(&ctx, "adaptive");
        let size = egui::Vec2::new(1140.0, 1800.0);
        state.active_tab = NavTab::Settings;

        let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let collapse_rect =
            find_text_rect_in_shapes(&out.shapes, "Customize Tier Screen RGB Rules").unwrap();
        let click_pos = collapse_rect.center();
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let expanded = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let first_tier = crate::vibes::ordered_tier_keys(&state.config)
            .into_iter()
            .find(|k| {
                state
                    .config
                    .tiers
                    .get(k)
                    .and_then(|p| p.screen_color.as_ref())
                    .is_some()
            })
            .unwrap();
        let border_lbl = find_text_rect_in_shapes(&expanded.shapes, "Border:").unwrap();
        let swatch_pos = egui::pos2(border_lbl.right() + 18.0, border_lbl.center().y);
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(swatch_pos),
                egui::Event::PointerButton {
                    pos: swatch_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: swatch_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let popup_out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
        let spectrum_rect = find_large_textured_rect(&popup_out.shapes).unwrap();
        let r_rect = find_text_rect_in_shapes(&popup_out.shapes, "R ")
            .expect("R DragValue must render inside color picker popup");

        // 2a) Dragging R DragValue inside popup defers while dragging/paused and commits on release.
        let rgb_before_r = state.config.tiers[&first_tier]
            .screen_color
            .as_ref()
            .unwrap()
            .border_rgb;
        let rp0 = r_rect.center();
        let rp1 = egui::pos2(rp0.x + 50.0, rp0.y);
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(rp0),
                egui::Event::PointerButton {
                    pos: rp0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(rp1)],
            true,
        );
        let rgb_after_r = state.config.tiers[&first_tier]
            .screen_color
            .as_ref()
            .unwrap()
            .border_rgb;
        assert_ne!(rgb_after_r, rgb_before_r);
        assert!(state.pending_save.as_ref().is_some_and(|p| p.active_drag));
        assert_eq!(
            load_config(&cfg_path).unwrap().tiers[&first_tier]
                .screen_color
                .as_ref()
                .unwrap()
                .border_rgb,
            rgb_before_r,
            "dragging R DragValue inside color picker must not save mid-drag"
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerButton {
                pos: rp1,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(state.pending_save.is_none());
        assert_eq!(
            load_config(&cfg_path).unwrap().tiers[&first_tier]
                .screen_color
                .as_ref()
                .unwrap()
                .border_rgb,
            rgb_after_r
        );

        // 2b) Dragging Hue bar and pressing Escape mid-drag closes popup, clears drag, and commits.
        let hue_p0 = egui::pos2(spectrum_rect.left() + 30.0, spectrum_rect.bottom() + 16.0);
        let hue_p1 = egui::pos2(spectrum_rect.left() + 180.0, spectrum_rect.bottom() + 16.0);
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![
                egui::Event::PointerMoved(hue_p0),
                egui::Event::PointerButton {
                    pos: hue_p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::PointerMoved(hue_p1)],
            true,
        );
        let rgb_after_hue = state.config.tiers[&first_tier]
            .screen_color
            .as_ref()
            .unwrap()
            .border_rgb;
        assert!(state.color_picker_dragging);
        let _ = run_shell_frame(
            &ctx,
            &mut state,
            &pal,
            size,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(
            !state.color_picker_dragging && state.pending_save.is_none(),
            "Escape mid-drag in color picker must clear drag state and flush cleanly"
        );
        assert_eq!(
            load_config(&cfg_path).unwrap().tiers[&first_tier]
                .screen_color
                .as_ref()
                .unwrap()
                .border_rgb,
            rgb_after_hue
        );
    }

    #[test]
    fn responsive_layout_fits_viewport_without_overlap_at_min_and_default_sizes() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut state = make_test_state(&rt, cfg_path);
        let ctx = egui::Context::default();
        let pal = apply_desktop_theme(&ctx, "adaptive");

        for size in [
            egui::Vec2::new(820.0, 1200.0),
            egui::Vec2::new(1140.0, 1200.0),
        ] {
            // Home: primary sections must render inside the viewport, and welcome banner
            // buttons must not overlap the subtitle text.
            state.active_tab = NavTab::Dashboard;
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            let sub_rect = find_text_rect_in_shapes(&out.shapes, "New here? Run the 60-second")
                .expect("welcome subtitle must render");
            let wiz_btn = find_text_rect_in_shapes(&out.shapes, "Launch Setup Wizard")
                .expect("Launch Setup Wizard button must render");
            assert!(
                !sub_rect.intersects(wiz_btn),
                "Home welcome subtitle ({sub_rect:?}) must not overlap Launch Setup Wizard ({wiz_btn:?}) at {size:?}"
            );
            for card in [
                "YOUR TOY",
                "VIBRATION STRENGTH",
                "TRY A DROP",
                "RECENT DROPS",
            ] {
                let r = find_text_rect_in_shapes(&out.shapes, card)
                    .unwrap_or_else(|| panic!("Home section '{card}' missing at {size:?}"));
                assert!(
                    r.right() <= size.x,
                    "Home section '{card}' ({r:?}) clipped past viewport width {} at {size:?}",
                    size.x
                );
            }

            // Top bar: right-aligned Cap indicator must not overlap Hide to Tray button.
            let cap_badge = find_text_rect_in_shapes(&out.shapes, "Cap ")
                .expect("top bar Cap indicator must render");
            let hide_btn = find_text_rect_in_shapes(&out.shapes, "Hide to Tray")
                .expect("top bar Hide to Tray button must render");
            assert!(
                !cap_badge.intersects(hide_btn),
                "top bar Cap indicator ({cap_badge:?}) must not overlap Hide to Tray ({hide_btn:?}) at {size:?}"
            );

            // My Toy: pairing hero and connection mode controls must fit inside the viewport.
            state.active_tab = NavTab::Devices;
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            for item in [
                "CONNECT YOUR TOY",
                "Find my toy",
                "Direct Bluetooth (Recommended)",
                "Intiface Central",
                "Not connected",
            ] {
                let r = find_text_rect_in_shapes(&out.shapes, item)
                    .unwrap_or_else(|| panic!("Devices '{item}' missing at {size:?}"));
                assert!(
                    r.right() <= size.x - 16.0,
                    "Devices '{item}' ({r:?}) clipped past card/viewport width {} at {size:?}",
                    size.x
                );
            }

            // Vibrations: header button must not overlap subtitle, and Pattern Editor actions must fit.
            state.active_tab = NavTab::Vibrations;
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            let safety_sub =
                find_text_rect_in_shapes(&out.shapes, "Your toy will never go stronger")
                    .expect("Vibrations safety subtitle must render");
            let reset_btn = find_text_rect_in_shapes(&out.shapes, "Reset all")
                .expect("Reset all button must render");
            assert!(
                !safety_sub.intersects(reset_btn),
                "Vibrations safety subtitle ({safety_sub:?}) must not overlap Reset button ({reset_btn:?}) at {size:?}"
            );
            for item in ["DROPS & EVENTS", "Test now", "Reset"] {
                let r = find_text_rect_in_shapes(&out.shapes, item)
                    .unwrap_or_else(|| panic!("Vibrations '{item}' missing at {size:?}"));
                assert!(
                    r.right() <= size.x - 16.0,
                    "Vibrations '{item}' ({r:?}) clipped past card/viewport width {} at {size:?}",
                    size.x
                );
            }
            // Verify tier rail names never collide with Play, and step controls never collide with Up/Down
            if let (Some(mv), Some(play)) = (
                find_text_rect_in_shapes(&out.shapes, "Maybe Valuable"),
                find_text_rect_in_shapes(&out.shapes, "Play"),
            ) {
                assert!(
                    !mv.intersects(play),
                    "Vibrations tier name ({mv:?}) must not overlap Play ({play:?}) at {size:?}"
                );
            }
            let tall_out = run_shell_frame(
                &ctx,
                &mut state,
                &pal,
                egui::Vec2::new(size.x, 1100.0),
                Vec::new(),
                true,
            );
            if let (Some(pause), Some(down)) = (
                find_text_rect_in_shapes(&tall_out.shapes, "Pause:"),
                find_text_rect_in_shapes(&tall_out.shapes, "Down"),
            ) {
                assert!(
                    !pause.intersects(down),
                    "Vibrations step Pause ({pause:?}) must not overlap Down ({down:?}) at {size:?}"
                );
            }

            // Settings: everyday sections and right-aligned action buttons must fit inside viewport without clipping.
            state.active_tab = NavTab::Settings;
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            for item in [
                "APPEARANCE & APP BEHAVIOR",
                "GAME DETECTION",
                "Refresh Audio Sources",
                "Check for updates",
                "Support on Ko-fi",
            ] {
                let r = find_text_rect_in_shapes(&out.shapes, item)
                    .unwrap_or_else(|| panic!("Settings '{item}' missing at {size:?}"));
                assert!(
                    r.right() <= size.x - 16.0,
                    "Settings '{item}' ({r:?}) overflowed Settings card at {size:?}"
                );
            }

            // PoE2 Setup: Re-scan button must not overlap wizard subtitle.
            state.active_tab = NavTab::FilterStudio;
            let _ = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            let out = run_shell_frame(&ctx, &mut state, &pal, size, Vec::new(), true);
            let wiz_sub =
                find_text_rect_in_shapes(&out.shapes, "Connect Path of Exile 2 in 4 quick steps")
                    .expect("PoE2 Setup wizard subtitle must render");
            let rescan_btn = find_text_rect_in_shapes(&out.shapes, "Re-scan PoE2 Folders")
                .expect("Re-scan PoE2 Folders button must render");
            assert!(
                !wiz_sub.intersects(rescan_btn),
                "PoE2 Setup subtitle ({wiz_sub:?}) must not overlap Re-scan button ({rescan_btn:?}) at {size:?}"
            );
        }
    }

    #[test]
    fn advanced_drawer_sliders_defer_mid_drag_and_commit_on_release() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();

        // 1) Vibrations -> "More strength options" -> Global Scale slider defers mid-drag & commits on release.
        let cfg_v = dir.path().join("vib.toml");
        let mut st_v = make_test_state(&rt, cfg_v.clone());
        st_v.active_tab = NavTab::Vibrations;
        let ctx_v = egui::Context::default();
        let pal_v = apply_desktop_theme(&ctx_v, "adaptive");
        ctx_v.global_style_mut(|s| s.animation_time = 0.0);
        let sz_v = egui::Vec2::new(1140.0, 1400.0);

        let _ = run_shell_frame(&ctx_v, &mut st_v, &pal_v, sz_v, Vec::new(), true);
        let out_v = run_shell_frame(&ctx_v, &mut st_v, &pal_v, sz_v, Vec::new(), true);
        let more_pos = find_text_rect_in_shapes(&out_v.shapes, "More strength options")
            .expect("More strength options drawer must render")
            .center();
        let _ = run_shell_frame(
            &ctx_v,
            &mut st_v,
            &pal_v,
            sz_v,
            vec![
                egui::Event::PointerMoved(more_pos),
                egui::Event::PointerButton {
                    pos: more_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx_v,
            &mut st_v,
            &pal_v,
            sz_v,
            vec![egui::Event::PointerButton {
                pos: more_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        let exp_v = run_shell_frame(&ctx_v, &mut st_v, &pal_v, sz_v, Vec::new(), true);
        let scale_lbl = find_text_rect_in_shapes(&exp_v.shapes, "Global Scale:")
            .expect("Global Scale slider must render when More strength options is expanded");
        let sc0 = egui::pos2(scale_lbl.right() + 50.0, scale_lbl.center().y);
        let sc1 = egui::pos2(scale_lbl.right() + 135.0, scale_lbl.center().y);
        let init_scale = st_v.config.safety.intensity_scale;

        let _ = run_shell_frame(
            &ctx_v,
            &mut st_v,
            &pal_v,
            sz_v,
            vec![
                egui::Event::PointerMoved(sc0),
                egui::Event::PointerButton {
                    pos: sc0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let _ = run_shell_frame(
            &ctx_v,
            &mut st_v,
            &pal_v,
            sz_v,
            vec![egui::Event::PointerMoved(sc1)],
            true,
        );
        let dragged_scale = st_v.config.safety.intensity_scale;
        assert!((dragged_scale - init_scale).abs() > 1e-4);
        assert!(st_v.pending_save.as_ref().is_some_and(|p| p.active_drag));
        assert!(!cfg_v.exists(), "Global Scale drag must not flush mid-drag");
        st_v.pending_save.as_mut().unwrap().ready_at = Instant::now() - Duration::from_secs(1);
        for _ in 0..2 {
            let _ = run_shell_frame(&ctx_v, &mut st_v, &pal_v, sz_v, Vec::new(), true);
            assert!(st_v.pending_save.as_ref().is_some_and(|p| p.active_drag));
            assert!(!cfg_v.exists());
        }
        let _ = run_shell_frame(
            &ctx_v,
            &mut st_v,
            &pal_v,
            sz_v,
            vec![egui::Event::PointerButton {
                pos: sc1,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(st_v.pending_save.is_none());
        assert!((load_config(&cfg_v).unwrap().safety.intensity_scale - dragged_scale).abs() < 1e-6);

        // 2) Settings -> "Advanced audio, DSP & log tuning" sliders (Min RMS, Min SNR, Screen scan interval)
        // defer while dragging/paused and commit on release, including after Tol: focus loss.
        let cfg_s = dir.path().join("settings.toml");
        let mut st_s = make_test_state(&rt, cfg_s.clone());
        st_s.active_tab = NavTab::Settings;
        let ctx_s = egui::Context::default();
        let pal_s = apply_desktop_theme(&ctx_s, "adaptive");
        ctx_s.global_style_mut(|s| s.animation_time = 0.0);
        let sz_s = egui::Vec2::new(1140.0, 2600.0);

        let _ = run_shell_frame(&ctx_s, &mut st_s, &pal_s, sz_s, Vec::new(), true);
        for hdr in [
            "Customize Tier Screen RGB Rules",
            "Advanced audio, DSP & log tuning",
        ] {
            let _ = run_shell_frame(&ctx_s, &mut st_s, &pal_s, sz_s, Vec::new(), true);
            let o = run_shell_frame(&ctx_s, &mut st_s, &pal_s, sz_s, Vec::new(), true);
            let pos = find_text_rect_in_shapes(&o.shapes, hdr).unwrap().center();
            let _ = run_shell_frame(
                &ctx_s,
                &mut st_s,
                &pal_s,
                sz_s,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                true,
            );
            let _ = run_shell_frame(
                &ctx_s,
                &mut st_s,
                &pal_s,
                sz_s,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                true,
            );
        }
        let exp_s = run_shell_frame(&ctx_s, &mut st_s, &pal_s, sz_s, Vec::new(), true);

        for (label, extract) in [
            (
                "Min RMS gate",
                Box::new(|c: &AppConfig| c.audio.min_rms as f64) as Box<dyn Fn(&AppConfig) -> f64>,
            ),
            (
                "Min SNR",
                Box::new(|c: &AppConfig| c.audio.min_snr_ratio as f64),
            ),
            (
                "Screen scan interval",
                Box::new(|c: &AppConfig| c.screen.interval_ms as f64),
            ),
        ] {
            let lbl = find_text_rect_in_shapes(&exp_s.shapes, label)
                .unwrap_or_else(|| panic!("Settings advanced slider '{label}' missing"));
            let p0 = egui::pos2(lbl.right() + 50.0, lbl.center().y);
            let p1 = egui::pos2(lbl.right() + 130.0, lbl.center().y);
            let before = extract(&st_s.config);

            let _ = run_shell_frame(
                &ctx_s,
                &mut st_s,
                &pal_s,
                sz_s,
                vec![
                    egui::Event::PointerMoved(p0),
                    egui::Event::PointerButton {
                        pos: p0,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                true,
            );
            let _ = run_shell_frame(
                &ctx_s,
                &mut st_s,
                &pal_s,
                sz_s,
                vec![egui::Event::PointerMoved(p1)],
                true,
            );
            let after = extract(&st_s.config);
            assert!(
                (after - before).abs() > 1e-5,
                "dragging '{label}' must change draft value (before={before}, after={after})"
            );
            assert!(
                st_s.pending_save.as_ref().is_some_and(|p| p.active_drag),
                "dragging '{label}' must keep active_drag == true"
            );
            st_s.pending_save.as_mut().unwrap().ready_at = Instant::now() - Duration::from_secs(1);
            let _ = run_shell_frame(&ctx_s, &mut st_s, &pal_s, sz_s, Vec::new(), true);
            assert!(
                st_s.pending_save.as_ref().is_some_and(|p| p.active_drag),
                "pausing mid-drag on '{label}' must not prematurely flush"
            );

            let _ = run_shell_frame(
                &ctx_s,
                &mut st_s,
                &pal_s,
                sz_s,
                vec![egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                true,
            );
            assert!(
                st_s.pending_save.is_none(),
                "releasing '{label}' must commit immediately"
            );
            let disk_val = extract(&load_config(&cfg_s).unwrap());
            assert!(
                (disk_val - after).abs() < 1e-4,
                "disk value for '{label}' must match dragged value ({disk_val} vs {after})"
            );
        }
    }

    #[test]
    fn usability_regressions_wizard_step_sync_tier_row_click_and_home_drop_chips() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempdir().unwrap();

        // 1) PoE2 Setup: typing a custom folder in Step 2 and clicking "4 Finish" in step bar syncs path.
        let mut st_w = make_test_state(&rt, dir.path().join("wiz.toml"));
        st_w.active_tab = NavTab::FilterStudio;
        st_w.wizard_step = 1;
        let ctx_w = egui::Context::default();
        let pal_w = apply_desktop_theme(&ctx_w, "adaptive");
        let sz_w = egui::Vec2::new(1140.0, 900.0);
        let _ = run_shell_frame(&ctx_w, &mut st_w, &pal_w, sz_w, Vec::new(), true);
        st_w.wizard_dir_input = "/tmp/my_custom_poe2_dir".to_string();
        let o_w = run_shell_frame(&ctx_w, &mut st_w, &pal_w, sz_w, Vec::new(), true);
        let step4_pos = find_text_rect_in_shapes(&o_w.shapes, "4 Finish")
            .expect("step 4 button must render")
            .center();
        let _ = run_shell_frame(
            &ctx_w,
            &mut st_w,
            &pal_w,
            sz_w,
            vec![
                egui::Event::PointerMoved(step4_pos),
                egui::Event::PointerButton {
                    pos: step4_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: step4_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        let o_rev = run_shell_frame(&ctx_w, &mut st_w, &pal_w, sz_w, Vec::new(), true);
        assert_eq!(st_w.wizard_step, 3);
        assert_eq!(
            st_w.wizard_plan.target_filter_dir,
            std::path::PathBuf::from("/tmp/my_custom_poe2_dir")
        );
        assert!(
            find_text_rect_in_shapes(&o_rev.shapes, "/tmp/my_custom_poe2_dir").is_some(),
            "Step 4 Review must display the custom directory typed on Step 2"
        );

        // 2) PoE2 Setup Step 1: clicking description text selects that detection option.
        st_w.wizard_step = 0;
        let _ = run_shell_frame(&ctx_w, &mut st_w, &pal_w, sz_w, Vec::new(), true);
        let o_det = run_shell_frame(&ctx_w, &mut st_w, &pal_w, sz_w, Vec::new(), true);
        let desc_pos = find_text_rect_in_shapes(&o_det.shapes, "Inaudible to human ears")
            .expect("Ultrasonic description must render")
            .center();
        let _ = run_shell_frame(
            &ctx_w,
            &mut st_w,
            &pal_w,
            sz_w,
            vec![
                egui::Event::PointerMoved(desc_pos),
                egui::Event::PointerButton {
                    pos: desc_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: desc_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        assert_eq!(
            st_w.wizard_plan.detection,
            crate::wizard::WizardDetectionChoice::Ultrasonic
        );

        // 3) Vibrations: clicking the subtitle area of a tier row selects that tier.
        let mut st_t = make_test_state(&rt, dir.path().join("tier.toml"));
        st_t.active_tab = NavTab::Vibrations;
        st_t.selected_tier = "rare".to_string();
        let ctx_t = egui::Context::default();
        let pal_t = apply_desktop_theme(&ctx_t, "adaptive");
        let sz_t = egui::Vec2::new(1140.0, 900.0);
        let _ = run_shell_frame(&ctx_t, &mut st_t, &pal_t, sz_t, Vec::new(), true);
        let o_t = run_shell_frame(&ctx_t, &mut st_t, &pal_t, sz_t, Vec::new(), true);
        let magic_lbl = find_text_rect_in_shapes(&o_t.shapes, "Magic").unwrap();
        let row_sub_pos = egui::pos2(magic_lbl.center().x + 25.0, magic_lbl.bottom() + 14.0);
        let _ = run_shell_frame(
            &ctx_t,
            &mut st_t,
            &pal_t,
            sz_t,
            vec![
                egui::Event::PointerMoved(row_sub_pos),
                egui::Event::PointerButton {
                    pos: row_sub_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: row_sub_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        assert_eq!(
            st_t.selected_tier, "magic",
            "clicking anywhere inside the Magic tier row body must select 'magic'"
        );

        // 4) Home TRY A DROP hides disabled character events (Whisper, New area) by default.
        let mut st_h = make_test_state(&rt, dir.path().join("home.toml"));
        st_h.show_first_run_banner = false;
        st_h.active_tab = NavTab::Dashboard;
        let ctx_h = egui::Context::default();
        let pal_h = apply_desktop_theme(&ctx_h, "adaptive");
        let sz_h = egui::Vec2::new(1140.0, 760.0);
        let _ = run_shell_frame(&ctx_h, &mut st_h, &pal_h, sz_h, Vec::new(), true);
        let o_h = run_shell_frame(&ctx_h, &mut st_h, &pal_h, sz_h, Vec::new(), true);
        assert!(find_text_rect_in_shapes(&o_h.shapes, "Jackpot").is_some());
        assert!(find_text_rect_in_shapes(&o_h.shapes, "Level up").is_some());
        assert!(
            find_text_rect_in_shapes(&o_h.shapes, "Whisper").is_none(),
            "disabled Whisper event should not clutter Home TRY A DROP chips"
        );
        assert!(
            find_text_rect_in_shapes(&o_h.shapes, "New area").is_none(),
            "disabled New area event should not clutter Home TRY A DROP chips"
        );

        // 5) Home @820x760 minimum width: What triggers your toy & Audio ready never overlap,
        // and Top Bar Settings tab & Cap chip never overlap at 820px or 960px.
        for w in [820.0_f32, 960.0, 1140.0] {
            let sz = egui::Vec2::new(w, 760.0);
            let _ = run_shell_frame(&ctx_h, &mut st_h, &pal_h, sz, Vec::new(), true);
            let o = run_shell_frame(&ctx_h, &mut st_h, &pal_h, sz, Vec::new(), true);
            let triggers = find_text_rect_in_shapes(&o.shapes, "What triggers your toy").unwrap();
            let audio_rdy = find_text_rect_in_shapes(&o.shapes, "Audio ready").unwrap();
            assert!(
                !triggers.intersects(audio_rdy),
                "Home triggers label ({triggers:?}) must not overlap Audio ready ({audio_rdy:?}) at {w}px"
            );
            let settings_tab = find_text_rect_in_shapes(&o.shapes, "Settings").unwrap();
            let cap_chip = find_text_rect_in_shapes(&o.shapes, "Cap ").unwrap();
            assert!(
                settings_tab.right() + 8.0 < cap_chip.left(),
                "Top bar Settings ({settings_tab:?}) must stay clear of Cap ({cap_chip:?}) at {w}px"
            );
        }
    }
}
