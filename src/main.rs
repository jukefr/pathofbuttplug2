mod audio_capture;
mod cli;
mod config;
mod desktop_entry;
mod dsp;
mod filter;
#[cfg(feature = "desktop")]
mod gui;
mod http;
mod icon;
mod intiface;
mod log_watcher;
mod screen;
mod service;
mod sounds;
mod theme;
#[cfg(feature = "desktop")]
mod tray;
mod tui;
mod updater;
mod vibes;
mod wizard;

use crate::audio_capture::{AudioChunk, CaptureStatus, list_audio_sources, spawn_audio_capture};
use crate::cli::{
    Cli, Command, DaemonCommand, DesktopEntryCommand, DetectMode, PairArgs, ServerCommand,
    VibesCommand, print_completions,
};
use crate::config::{
    AppConfig, HapticStep, ServerMode, SoundMode, default_tiers, load_config,
    load_config_without_creating, save_config, validate_intiface_url,
};
use crate::desktop_entry::{
    desktop_integration_status, install_desktop_entry, uninstall_desktop_entry,
};
use crate::dsp::{SignalTelemetry, TonePatternDetector};
use crate::filter::{
    FilterMode, discover_poe2_filter_dirs, patch_filter_file, render_poe2_filter_snippet,
    sanitize_sound_subdir, suggested_patched_filter_path, write_filter_file,
};
use crate::http::{HttpAppState, build_router};
use crate::intiface::{
    BridgeDeviceInfo, BridgeStatus, HapticBridge, IntifaceBridge, probe_bluetooth_adapters,
    spawn_reconnect_supervisor, validate_embedded_device_configs, wait_for_bridge_device,
};
use crate::log_watcher::{discover_client_log_paths, resolve_client_log_path, run_log_watcher};
use crate::screen::{ScreenColorDetector, capture_screen_rgb24};
use crate::service::{LootEvent, LootHapticsService, TriggerResult};
use crate::sounds::{decode_audio_to_mono_f32, embed_watermark, write_sound_pack};
use crate::vibes::{
    VIBRATION_PRESETS, VibrationFeel, find_preset, format_pattern_sparkline, format_steps_compact,
    ordered_tier_keys, parse_intensity_value, parse_steps_spec, pattern_effective_peak,
    pattern_total_ms, reset_tier_to_default,
};
use crate::wizard::{
    WizardDetectionChoice, WizardStartupOverrides, expand_tilde_path, run_classic_wizard,
};
use anyhow::{Context, Result, bail};
use clap::Parser;
use serde_json::json;
use std::io::{BufRead, IsTerminal, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tokio::time::{Duration, sleep};

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to initialize Tokio runtime");
    let res = run_main(&rt);
    rt.shutdown_timeout(Duration::from_millis(500));
    if let Err(err) = res {
        if !tui::is_fullscreen_active() {
            eprintln!("error: {err:#}");
        }
        std::process::exit(1);
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
struct DesktopRunOptions {
    config_path: PathBuf,
    minimized: bool,
    enable_tray: bool,
    no_http: bool,
    port: Option<u16>,
    audio_source: Option<String>,
    log_path: Option<PathBuf>,
    screen: bool,
    open_wizard: bool,
}

#[derive(Debug)]
enum MainDispatch {
    Update,
    Desktop(DesktopRunOptions),
    DaemonStop(PathBuf),
    DaemonShow(PathBuf),
    CliAsync {
        config_path: PathBuf,
        command: Command,
    },
}

fn should_launch_desktop_by_default() -> bool {
    #[cfg(feature = "desktop")]
    {
        gui::has_desktop_display()
    }
    #[cfg(not(feature = "desktop"))]
    {
        false
    }
}

fn resolve_main_dispatch(cli: Cli, desktop_by_default: bool) -> MainDispatch {
    if cli.update {
        return MainDispatch::Update;
    }

    let config_path = cli.resolved_config_path();
    let command = if cli.init {
        Command::Wizard {
            classic: cli.classic,
            yes: false,
            poe2_dir: None,
            mode: None,
            server_mode: None,
        }
    } else if let Some(cmd) = cli.command {
        cmd
    } else if cli.tui {
        Command::Tui {
            no_http: false,
            port: None,
            audio_source: None,
            log_path: None,
            screen: false,
        }
    } else if cli.gui || cli.minimized || desktop_by_default {
        Command::Gui {
            minimized: cli.minimized,
            no_tray: false,
            no_http: false,
            port: None,
            audio_source: None,
            log_path: None,
            screen: false,
            wizard: false,
        }
    } else {
        Command::Run {
            headless: false,
            tui: false,
            gui: false,
            minimized: false,
            no_tray: false,
            no_http: false,
            port: None,
            audio_source: None,
            log_path: None,
            screen: false,
        }
    };

    // Route Desktop GUI commands directly on the OS main thread (outside `rt.block_on`).
    match command {
        Command::Gui {
            minimized,
            no_tray,
            no_http,
            port,
            audio_source,
            log_path,
            screen,
            wizard,
        } => MainDispatch::Desktop(DesktopRunOptions {
            config_path,
            minimized,
            enable_tray: !no_tray,
            no_http,
            port,
            audio_source,
            log_path,
            screen,
            open_wizard: wizard,
        }),
        Command::Run {
            headless: false,
            tui: false,
            gui,
            minimized,
            no_tray,
            no_http,
            port,
            audio_source,
            log_path,
            screen,
        } if gui || minimized || no_tray => MainDispatch::Desktop(DesktopRunOptions {
            config_path,
            minimized,
            enable_tray: !no_tray,
            no_http,
            port,
            audio_source,
            log_path,
            screen,
            open_wizard: false,
        }),
        Command::Daemon { action } => match action.unwrap_or(DaemonCommand::Start {
            no_tray: false,
            no_http: false,
            port: None,
            audio_source: None,
            log_path: None,
            screen: false,
        }) {
            DaemonCommand::Start {
                no_tray,
                no_http,
                port,
                audio_source,
                log_path,
                screen,
            } => {
                if !no_tray && desktop_by_default {
                    MainDispatch::Desktop(DesktopRunOptions {
                        config_path,
                        minimized: true,
                        enable_tray: true,
                        no_http,
                        port,
                        audio_source,
                        log_path,
                        screen,
                        open_wizard: false,
                    })
                } else {
                    MainDispatch::CliAsync {
                        config_path,
                        command: Command::Run {
                            headless: true,
                            tui: false,
                            gui: false,
                            minimized: false,
                            no_tray: true,
                            no_http,
                            port,
                            audio_source,
                            log_path,
                            screen,
                        },
                    }
                }
            }
            DaemonCommand::Stop => MainDispatch::DaemonStop(config_path),
            DaemonCommand::Show => MainDispatch::DaemonShow(config_path),
        },
        other => MainDispatch::CliAsync {
            config_path,
            command: other,
        },
    }
}

fn run_main(rt: &tokio::runtime::Runtime) -> Result<()> {
    updater::cleanup_old_update_backups();
    let cli = Cli::parse();
    match resolve_main_dispatch(cli, should_launch_desktop_by_default()) {
        MainDispatch::Update => rt.block_on(handle_update(false)),
        MainDispatch::Desktop(opts) => run_desktop_entry(rt, opts),
        MainDispatch::DaemonStop(config_path) => rt.block_on(handle_daemon_stop(&config_path)),
        MainDispatch::DaemonShow(config_path) => rt.block_on(handle_daemon_show(&config_path)),
        MainDispatch::CliAsync {
            config_path,
            command,
        } => rt.block_on(run_cli_async(config_path, command)),
    }
}

fn run_desktop_entry(rt: &tokio::runtime::Runtime, opts: DesktopRunOptions) -> Result<()> {
    #[cfg(not(feature = "desktop"))]
    {
        let _ = (rt, opts);
        bail!(
            "This binary was built without the `desktop` GUI feature (static headless/TUI build). Use `pathofbuttplug2 tui`, or install the Desktop release build via: curl -fsSL https://raw.githubusercontent.com/jukefr/pathofbuttplug2/main/install.sh | sh"
        );
    }

    #[cfg(feature = "desktop")]
    {
        let (mut config, is_first_run) = {
            let (cfg, existed) = load_config_without_creating(&opts.config_path)?;
            if existed && !opts.config_path.exists() {
                save_config(&cfg, &opts.config_path)?;
            }
            (cfg, !existed)
        };
        if let Some(src) = opts.audio_source {
            config.audio.source = src;
        }
        if let Some(lp) = opts.log_path {
            config.log_watcher.client_log_path = Some(lp);
            config.log_watcher.enabled = true;
        }
        if opts.screen {
            config.screen.enabled = true;
        }
        let listen_port = if opts.no_http {
            None
        } else {
            if let Some(p) = opts.port {
                config.http_port = p;
            }
            Some(config.http_port)
        };

        // Single-instance ergonomics: if a matching desktop daemon is already running, never
        // spawn a second competing daemon/tray icon. If launching visibly (or with `--wizard`),
        // focus the existing window; if launching minimized (`daemon start` / autostart), exit cleanly.
        if let Some(port) = listen_port {
            let show_existing = !opts.minimized || opts.open_wizard;
            match rt.block_on(try_handle_existing_desktop_daemon(
                port,
                &opts.config_path,
                show_existing,
                opts.open_wizard,
            )) {
                ExistingDesktopAction::Focused => {
                    if std::io::stdout().is_terminal() {
                        println!("Focused already-running Path of Buttplug 2 desktop window.");
                    }
                    return Ok(());
                }
                ExistingDesktopAction::AlreadyRunningInTray => {
                    if std::io::stdout().is_terminal() {
                        println!("Path of Buttplug 2 desktop daemon is already running.");
                    }
                    return Ok(());
                }
                ExistingDesktopAction::NotRunning => {}
            }
        }

        gui::detach_console_if_standalone();

        let show_handle = gui::DesktopShowHandle::new();
        let show_cb_handle = show_handle.clone();
        let tokio_handle = rt.handle().clone();

        let (launch_ctx, shutdown_rx) = rt.block_on(async {
            let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new_from_config(&config));
            let service = Arc::new(LootHapticsService::new(bridge.clone(), config.clone()));
            let (shutdown_tx, shutdown_rx) = watch::channel(false);

            let _reconnect = spawn_reconnect_supervisor(bridge.clone(), shutdown_rx.clone());

            let (capture_status_tx, capture_status_rx) = watch::channel(CaptureStatus {
                active: false,
                backend: "starting".into(),
                source: config.audio.source.clone(),
                sample_rate: config.audio.sample_rate,
                last_error: None,
            });
            let (telemetry_tx, telemetry_rx) = watch::channel(SignalTelemetry::default());
            let initial_log = if config.log_watcher.enabled {
                resolve_client_log_path(&config.log_watcher)
            } else {
                None
            };
            let (log_display_tx, log_display_rx) =
                watch::channel(initial_log.as_ref().map(|p| p.display().to_string()));
            let (screen_err_tx, screen_err_rx) = watch::channel::<Option<String>>(None);
            let (config_reload_tx, config_reload_rx) = watch::channel(config.clone());

            spawn_detector_supervisor(
                config.clone(),
                service.clone(),
                capture_status_tx,
                telemetry_tx,
                log_display_tx,
                screen_err_tx,
                config_reload_rx,
                shutdown_rx.clone(),
                false,
            );

            let mut active_http_port = None;
            let mut http_bind_error = None;
            if let Some(port) = listen_port {
                let addr = SocketAddr::from(([127, 0, 0, 1], port));
                match tokio::net::TcpListener::bind(addr).await {
                    Ok(listener) => {
                        active_http_port = Some(port);
                        let router = build_router(HttpAppState {
                            config_path: opts.config_path.clone(),
                            bridge: bridge.clone(),
                            service: service.clone(),
                            config_reload_tx: Some(config_reload_tx.clone()),
                            ui_mode: "desktop",
                            ui_show_cb: Some(Arc::new(move |tab| {
                                show_cb_handle.show_window(tab);
                            })),
                            shutdown_tx: Some(shutdown_tx.clone()),
                        });
                        let mut http_stop = shutdown_rx.clone();
                        tokio::spawn(async move {
                            let _ = axum::serve(listener, router)
                                .with_graceful_shutdown(async move {
                                    let _ = http_stop.changed().await;
                                })
                                .await;
                        });
                    }
                    Err(err) => {
                        http_bind_error = Some(format!(
                            "HTTP server disabled (could not bind {addr}: {err})"
                        ));
                    }
                }
            }

            let launch_ctx = gui::state::DesktopLaunchContext {
                tokio: tokio_handle,
                config_path: opts.config_path,
                initial_config: config,
                bridge,
                service,
                capture_status_rx,
                telemetry_rx,
                log_display_rx,
                screen_err_rx,
                config_reload_tx,
                active_http_port,
                http_bind_error,
                open_wizard_on_start: opts.open_wizard,
                is_first_run,
                start_minimized: opts.minimized,
                enable_tray: opts.enable_tray,
                wizard_overrides: WizardStartupOverrides::default(),
                shutdown_tx,
            };
            (launch_ctx, shutdown_rx)
        });

        gui::run_desktop_app(launch_ctx, show_handle, shutdown_rx)
    }
}

async fn run_cli_async(config_path: PathBuf, command: Command) -> Result<()> {
    match command {
        Command::Gui { .. } | Command::Daemon { .. } => {
            unreachable!("Gui and Daemon are handled on the OS main thread")
        }
        Command::DesktopEntry { action } => {
            let act = action.unwrap_or(DesktopEntryCommand::Status { json: false });
            match act {
                DesktopEntryCommand::Install { autostart } => {
                    let st = install_desktop_entry(autostart)?;
                    println!("{}", serde_json::to_string_pretty(&st)?);
                    Ok(())
                }
                DesktopEntryCommand::Uninstall => {
                    let st = uninstall_desktop_entry()?;
                    println!("{}", serde_json::to_string_pretty(&st)?);
                    Ok(())
                }
                DesktopEntryCommand::Status { json: as_json } => {
                    let st = desktop_integration_status();
                    if as_json {
                        println!("{}", serde_json::to_string_pretty(&st)?);
                    } else {
                        println!("Desktop Integration ({})", st.platform);
                        println!(
                            "  Launcher shortcut: {}",
                            if st.launcher_installed {
                                st.launcher_path
                                    .as_ref()
                                    .map(|p| format!("installed ({})", p.display()))
                                    .unwrap_or_else(|| "installed".into())
                            } else {
                                "not installed (run `pathofbuttplug2 desktop-entry install`)".into()
                            }
                        );
                        println!(
                            "  Launch at login:   {}",
                            if st.autostart_enabled {
                                "enabled"
                            } else {
                                "disabled"
                            }
                        );
                    }
                    Ok(())
                }
            }
        }
        Command::Tui {
            no_http,
            port,
            audio_source,
            log_path,
            screen,
        } => {
            let (mut config, is_first_run) = {
                let (cfg, existed) = load_config_without_creating(&config_path)?;
                if existed && !config_path.exists() {
                    save_config(&cfg, &config_path)?;
                }
                (cfg, !existed)
            };
            if let Some(src) = audio_source {
                config.audio.source = src;
            }
            if let Some(lp) = log_path {
                config.log_watcher.client_log_path = Some(lp);
                config.log_watcher.enabled = true;
            }
            if screen {
                config.screen.enabled = true;
            }
            let listen_port = if no_http {
                None
            } else {
                if let Some(p) = port {
                    config.http_port = p;
                }
                Some(config.http_port)
            };
            let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
            if !is_tty {
                bail!(
                    "`pathofbuttplug2 tui` requires an interactive terminal. Use `pathofbuttplug2 run --headless` for non-interactive mode."
                );
            }
            run_unified(
                config_path,
                config,
                listen_port,
                true,
                is_first_run,
                is_first_run,
                WizardStartupOverrides::default(),
            )
            .await
        }
        Command::Completions { shell } => {
            print_completions(shell);
            Ok(())
        }
        Command::Update { check } => handle_update(check).await,
        Command::Devices => {
            let (config, _) = load_config_without_creating(&config_path)?;
            let audio_sources = list_audio_sources();
            let client_logs = discover_client_log_paths();
            let filter_dirs = discover_poe2_filter_dirs();
            let bluetooth = probe_bluetooth_adapters().await;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "platform": std::env::consts::OS,
                    "server_mode": config.server_mode,
                    "bluetooth": bluetooth,
                    "audio_sources": audio_sources,
                    "poe2_client_logs": client_logs,
                    "poe2_filter_dirs": filter_dirs,
                }))?
            );
            Ok(())
        }
        Command::Sounds {
            out_dir,
            mode,
            sample_rate,
            install_poe2,
            sound_subdir,
        } => {
            let (config, _) = load_config_without_creating(&config_path)?;
            let sound_mode: SoundMode = mode.into();
            let clean_sub = sanitize_sound_subdir(&sound_subdir);
            let detected_dirs = discover_poe2_filter_dirs();
            let primary_dir = if let Some(explicit_dir) = out_dir {
                explicit_dir
            } else if let Some(first_poe2) = detected_dirs.first() {
                if clean_sub.is_empty() {
                    first_poe2.clone()
                } else {
                    first_poe2.join(&clean_sub)
                }
            } else {
                PathBuf::from("./sounds")
            };
            let (manifest, files) =
                write_sound_pack(&config, &primary_dir, sample_rate, sound_mode)?;
            let mut installed_dirs = Vec::new();
            if install_poe2 {
                if detected_dirs.is_empty() {
                    bail!(
                        "Could not auto-detect Path of Exile 2 filter directory. Generated WAV cues are in {} — copy them into your PoE2 filter folder manually.",
                        primary_dir.display()
                    );
                }
                for dir in detected_dirs {
                    let target = if clean_sub.is_empty() {
                        dir
                    } else {
                        dir.join(&clean_sub)
                    };
                    if target != primary_dir {
                        write_sound_pack(&config, &target, sample_rate, sound_mode)?;
                    }
                    installed_dirs.push(target);
                }
            } else if detected_dirs.iter().any(|d| {
                let target = if clean_sub.is_empty() {
                    d.clone()
                } else {
                    d.join(&clean_sub)
                };
                target == primary_dir
            }) {
                installed_dirs.push(primary_dir.clone());
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "outDir": primary_dir,
                    "installedPoe2Dirs": installed_dirs,
                    "filterbladeHint": "In FilterBlade (PoE2), enable Custom Sounds (Overview/Style -> Custom Sounds, or Customize -> Sound -> Custom per tier) and assign 1trash.wav, 2currency.wav, 3magic.wav, 4maps.wav, 5uniques.wav, 6jackpot.wav from your PoE2 filter folder.",
                    "manifest": manifest,
                    "files": files,
                }))?
            );
            Ok(())
        }
        Command::Embed {
            input,
            tier,
            output,
            mode,
            amplitude,
        } => {
            let (config, _) = load_config_without_creating(&config_path)?;
            let sound_mode: SoundMode = mode.into();
            let bytes = embed_watermark(&config, &input, &tier, sound_mode, &output, amplitude)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "input": input,
                    "output": output,
                    "tier": tier,
                    "mode": sound_mode.as_str(),
                    "bytes": bytes,
                }))?
            );
            Ok(())
        }
        Command::Filter {
            out,
            mode,
            sound_subdir,
            install_poe2,
            patch,
            watermark_custom,
        } => {
            let (config, _) = load_config_without_creating(&config_path)?;
            let filter_mode: FilterMode = mode.into();
            if let Some(input_filter) = patch {
                let effective_subdir = sound_subdir.as_deref();
                let out_path = out.unwrap_or_else(|| suggested_patched_filter_path(&input_filter));
                let report = patch_filter_file(
                    &input_filter,
                    &out_path,
                    &config,
                    effective_subdir,
                    watermark_custom,
                )?;
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else if install_poe2 {
                let dirs = discover_poe2_filter_dirs();
                if dirs.is_empty() {
                    bail!(
                        "Could not auto-detect Path of Exile 2 filter directory. Pass `--out <path>` instead."
                    );
                }
                // Default to the PoE2 root filter folder (matching FilterBlade's custom sound default).
                let effective_subdir = sound_subdir.as_deref();
                let mut written = Vec::new();
                for dir in dirs {
                    let target = dir.join("PathOfButtplug2.filter");
                    write_filter_file(&config, &target, filter_mode, effective_subdir)?;
                    written.push(target);
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "soundSubdir": effective_subdir,
                        "written": written,
                    }))?
                );
            } else if let Some(path) = out {
                write_filter_file(&config, &path, filter_mode, sound_subdir.as_deref())?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "path": path,
                    }))?
                );
            } else {
                print!(
                    "{}",
                    render_poe2_filter_snippet(&config, filter_mode, sound_subdir.as_deref())
                );
            }
            Ok(())
        }
        Command::Wizard {
            classic,
            yes,
            poe2_dir,
            mode,
            server_mode,
        } => {
            let (config, existed) = load_config_without_creating(&config_path)?;
            let mode_override: Option<WizardDetectionChoice> = mode.map(Into::into);
            let server_mode_override: Option<ServerMode> = server_mode.map(Into::into);
            let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();

            if classic || yes || !is_tty {
                let report = run_classic_wizard(
                    &config_path,
                    config,
                    yes,
                    poe2_dir,
                    mode_override,
                    server_mode_override,
                )?;
                let _ = try_reload_live_daemon(report.applied_config.http_port, &config_path).await;
                Ok(())
            } else {
                let listen_port = Some(config.http_port);
                run_unified(
                    config_path,
                    config,
                    listen_port,
                    true,
                    true,
                    !existed,
                    WizardStartupOverrides {
                        mode: mode_override,
                        poe2_dir,
                        server_mode: server_mode_override,
                    },
                )
                .await
            }
        }
        Command::Pair(args) => handle_pair_command(&config_path, args).await,
        Command::Server { action } => {
            handle_server_command(
                &config_path,
                action.unwrap_or(ServerCommand::Status { json: false }),
            )
            .await
        }
        Command::Vibes { action } => {
            handle_vibes_command(
                &config_path,
                action.unwrap_or(VibesCommand::List { json: false }),
            )
            .await
        }
        Command::TestAudio {
            file,
            noise_amplitude,
            trace,
        } => {
            let (config, _) = load_config_without_creating(&config_path)?;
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
            // Append tiny trailing silence so final overlapping frames flush completely.
            samples.extend(std::iter::repeat_n(0.0_f32, 2048));

            let mut detector = TonePatternDetector::from_config(&config, sample_rate);
            let mut traces = Vec::new();
            let matches = detector.push_with_trace(&samples, |t| {
                if trace {
                    traces.push(t);
                }
            });

            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "file": file,
                    "sampleRate": sample_rate,
                    "durationMs": (samples.len() as u64 * 1000) / (sample_rate.max(1) as u64),
                    "noiseAmplitude": noise_amplitude,
                    "activeBands": detector.active_bands(),
                    "matches": matches,
                    "traceCount": traces.len(),
                }))?
            );
            if trace {
                for t in traces {
                    println!("{}", serde_json::to_string(&t)?);
                }
            }
            Ok(())
        }
        Command::Config { toml: as_toml } => {
            let config = load_config(&config_path)?;
            if as_toml {
                print!("{}", toml::to_string_pretty(&config)?);
            } else {
                println!("{}", serde_json::to_string_pretty(&config)?);
            }
            Ok(())
        }
        Command::Status => {
            let (config, _) = load_config_without_creating(&config_path)?;
            // If a local `serve` or `run` instance using the same config is listening, return its live status!
            if let Some(mut live_json) =
                fetch_matching_live_daemon_status(config.http_port, &config_path).await
            {
                if let Some(obj) = live_json.as_object_mut() {
                    obj.insert("live".into(), json!(true));
                }
                println!("{}", serde_json::to_string_pretty(&live_json)?);
                return Ok(());
            }

            let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new_from_config(&config));
            let service = LootHapticsService::new(bridge.clone(), config.clone());
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "live": false,
                    "configPath": config_path,
                    "config": config,
                    "bridge": bridge.status().await,
                    "service": service.state().await,
                }))?
            );
            Ok(())
        }
        Command::Emit {
            tier,
            label,
            source,
            positional,
        } => {
            let chosen = tier.or(positional).unwrap_or_default();
            if chosen.trim().is_empty() {
                bail!("Missing tier. Use `--tier <name>` or pass a tier name.");
            }
            let config = load_config(&config_path)?;
            let event = LootEvent {
                tier: chosen,
                label,
                source: source.or_else(|| Some("cli".into())),
                confidence: None,
            };

            // If a matching local daemon is running, forward through HTTP so we share its active
            // Bluetooth adapter or single-client Intiface Central WebSocket connection cleanly.
            if let Some(result) =
                try_forward_event_to_live_daemon(config.http_port, &config_path, &event).await
            {
                println!("{}", serde_json::to_string_pretty(&result)?);
                if !result.accepted {
                    std::process::exit(2);
                }
                return Ok(());
            }

            let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new_from_config(&config));
            if config.server_mode == ServerMode::Embedded && bridge.connect().await.is_ok() {
                let _ = wait_for_bridge_device(bridge.as_ref(), Duration::from_secs(6)).await;
            }
            let service = LootHapticsService::new(bridge.clone(), config);
            let result = service.trigger(event).await;
            let _ = bridge.disconnect().await;
            println!("{}", serde_json::to_string_pretty(&result)?);
            if !result.accepted {
                std::process::exit(2);
            }
            Ok(())
        }
        Command::Serve { port } => {
            let mut config = load_config(&config_path)?;
            if let Some(p) = port {
                config.http_port = p;
            }
            let listen_port = config.http_port;
            let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new_from_config(&config));
            let service = Arc::new(LootHapticsService::new(bridge.clone(), config.clone()));
            let (shutdown_tx, shutdown_rx) = watch::channel(false);

            let _reconnect = spawn_reconnect_supervisor(bridge.clone(), shutdown_rx.clone());

            let router = build_router(HttpAppState {
                config_path: config_path.clone(),
                bridge: bridge.clone(),
                service: service.clone(),
                config_reload_tx: None,
                ui_mode: "serve",
                ui_show_cb: None,
                shutdown_tx: Some(shutdown_tx.clone()),
            });
            let addr = SocketAddr::from(([127, 0, 0, 1], listen_port));
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("Failed to bind HTTP server on {addr}"))?;
            println!("pathofbuttplug2 listening on http://{addr}");
            match config.server_mode {
                ServerMode::Embedded => println!(
                    "Haptic server: Built-in Buttplug Server ({})",
                    config.embedded.enabled_transports().join(", ")
                ),
                ServerMode::External => {
                    println!("Haptic server: Intiface ({})", config.intiface_url)
                }
            }

            axum::serve(listener, router)
                .with_graceful_shutdown(wait_for_ctrl_c_or_shutdown(shutdown_tx, shutdown_rx))
                .await?;

            let _ = service.emergency_stop().await;
            let _ = bridge.disconnect().await;
            Ok(())
        }
        Command::Detect {
            mode,
            audio_source,
            log_path,
            trace,
            dry_run,
        } => {
            let mut config = load_config(&config_path)?;
            if let Some(src) = audio_source {
                config.audio.source = src;
            }
            if let Some(lp) = log_path {
                config.log_watcher.client_log_path = Some(lp);
                config.log_watcher.enabled = true;
            }
            run_detect_headless(config, mode, trace, dry_run).await
        }
        Command::Run {
            headless,
            tui: force_tui,
            gui: _,
            minimized: _,
            no_tray: _,
            no_http,
            port,
            audio_source,
            log_path,
            screen,
        } => {
            let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
            if force_tui && !is_tty {
                bail!("`--tui` requires an interactive terminal.");
            }
            let use_tui = !headless && is_tty;
            let (mut config, is_first_run) = if use_tui {
                let (cfg, existed) = load_config_without_creating(&config_path)?;
                if existed && !config_path.exists() {
                    // Persist migrated legacy `poe2-buttplug` or JSON config into the new path.
                    save_config(&cfg, &config_path)?;
                }
                (cfg, !existed)
            } else {
                (load_config(&config_path)?, false)
            };
            if let Some(src) = audio_source {
                config.audio.source = src;
            }
            if let Some(lp) = log_path {
                config.log_watcher.client_log_path = Some(lp);
                config.log_watcher.enabled = true;
            }
            if screen {
                config.screen.enabled = true;
            }
            let listen_port = if no_http {
                None
            } else {
                if let Some(p) = port {
                    config.http_port = p;
                }
                Some(config.http_port)
            };
            run_unified(
                config_path,
                config,
                listen_port,
                use_tui,
                is_first_run,
                is_first_run,
                WizardStartupOverrides::default(),
            )
            .await
        }
    }
}

async fn handle_update(check_only: bool) -> Result<()> {
    let Some(info) = updater::check_for_update().await? else {
        println!(
            "pathofbuttplug2 v{} is already up to date.",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    };
    println!(
        "Update available: v{} -> {} ({})",
        info.current_version, info.latest_tag, info.asset_name
    );
    if check_only {
        return Ok(());
    }
    let installed_path = updater::install_update(&info).await?;
    println!(
        "Updated {} to {} (SHA-256 verified).",
        installed_path.display(),
        info.latest_tag
    );
    if std::env::var("PATHOFBUTTPLUG2_NO_DESKTOP_ENTRY")
        .ok()
        .as_deref()
        != Some("1")
        && !info.asset_name.contains("musl")
        && std::process::Command::new(&installed_path)
            .args(["desktop-entry", "install"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    {
        println!("Updated desktop application launcher shortcut & icon.");
    }
    Ok(())
}

async fn handle_vibes_command(config_path: &std::path::Path, action: VibesCommand) -> Result<()> {
    match action {
        VibesCommand::List { json: as_json } => {
            let (config, _) = load_config_without_creating(config_path)?;
            let keys = ordered_tier_keys(&config);
            if as_json {
                let tiers_json: Vec<serde_json::Value> = keys
                    .iter()
                    .filter_map(|k| {
                        let p = config.tiers.get(k)?;
                        Some(json!({
                            "tier": k,
                            "label": p.label,
                            "enabled": p.enabled,
                            "priority": p.priority,
                            "cooldown_ms": p.cooldown_ms,
                            "total_ms": pattern_total_ms(&p.steps),
                            "effective_peak": pattern_effective_peak(&p.steps, &config.safety),
                            "sparkline": format_pattern_sparkline(&p.steps, &config.safety),
                            "steps": p.steps,
                        }))
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "configPath": config_path,
                        "safety": config.safety,
                        "feel": VibrationFeel::detect(&config.safety).label(),
                        "tiers": tiers_json,
                    }))?
                );
            } else {
                println!(
                    "Vibration Safety: feel={} · max_intensity={}% · intensity_scale={}% · preempt={}",
                    VibrationFeel::detect(&config.safety).label(),
                    (config.safety.max_intensity * 100.0).round() as u32,
                    (config.safety.intensity_scale * 100.0).round() as u32,
                    config.safety.preempt_higher_priority
                );
                println!();
                println!(
                    "  {:<13} {:<3} {:<4} {:<7} {:<7} {:<8} STEPS",
                    "TIER", "ON", "PRI", "CD(ms)", "DUR", "SHAPE"
                );
                for key in keys {
                    let Some(p) = config.tiers.get(&key) else {
                        continue;
                    };
                    let on = if p.enabled { "yes" } else { "no" };
                    let spark = format_pattern_sparkline(&p.steps, &config.safety);
                    let dur = format!("{}ms", pattern_total_ms(&p.steps));
                    let steps_str = format_steps_compact(&p.steps);
                    println!(
                        "  {:<13} {:<3} {:<4} {:<7} {:<7} {:<8} {}",
                        key, on, p.priority, p.cooldown_ms, dur, spark, steps_str
                    );
                }
            }
            Ok(())
        }
        VibesCommand::Presets => {
            let default_safety = crate::config::SafetyConfig::default();
            println!("Built-in Vibration Presets:");
            for preset in VIBRATION_PRESETS {
                let steps = preset.to_steps();
                let spark = format_pattern_sparkline(&steps, &default_safety);
                let dur = pattern_total_ms(&steps);
                println!(
                    "  {:<12} {:<17} {:<7} {:>4}ms  {} ({})",
                    preset.id,
                    preset.name,
                    spark,
                    dur,
                    preset.description,
                    format_steps_compact(&steps)
                );
            }
            Ok(())
        }
        VibesCommand::Set {
            tier,
            steps,
            preset,
            cooldown,
            priority,
            enable,
            disable,
            label,
        } => {
            if steps.is_none()
                && preset.is_none()
                && cooldown.is_none()
                && priority.is_none()
                && !enable
                && !disable
                && label.is_none()
            {
                bail!(
                    "No changes specified for tier '{tier}'. Pass at least one of --steps, --preset, --cooldown, --priority, --enable, --disable, or --label."
                );
            }
            if steps.is_some() && preset.is_some() {
                bail!("Pass either --steps or --preset, not both.");
            }

            let mut config = load_config(config_path)?;
            let tier_key = tier.trim().to_lowercase();
            let Some(profile) = config.tiers.get_mut(&tier_key) else {
                let available = ordered_tier_keys(&config).join(", ");
                bail!("Unknown tier '{tier}'. Available tiers: {available}");
            };

            if let Some(spec) = steps {
                profile.steps = parse_steps_spec(&spec)?;
            }
            if let Some(preset_name) = preset {
                let Some(p) = find_preset(&preset_name) else {
                    let names: Vec<&str> = VIBRATION_PRESETS.iter().map(|p| p.id).collect();
                    bail!(
                        "Unknown preset '{preset_name}'. Available presets: {}",
                        names.join(", ")
                    );
                };
                profile.steps = p.to_steps();
            }
            if let Some(cd) = cooldown {
                if !(50..=300_000).contains(&cd) {
                    bail!("Cooldown {cd}ms out of range (expected 50..=300000 ms).");
                }
                profile.cooldown_ms = cd;
            }
            if let Some(pri) = priority {
                if !(1..=20).contains(&pri) {
                    bail!("Priority {pri} out of range (expected 1..=20).");
                }
                profile.priority = pri;
            }
            if enable {
                profile.enabled = true;
            }
            if disable {
                profile.enabled = false;
            }
            if let Some(lbl) = label {
                let clean = lbl.trim();
                if clean.is_empty() {
                    bail!("Label cannot be empty.");
                }
                profile.label = clean.to_string();
            }

            config.normalize()?;
            save_config(&config, config_path)?;
            let _ = try_reload_live_daemon(config.http_port, config_path).await;
            let updated = &config.tiers[&tier_key];
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "configPath": config_path,
                    "tier": tier_key,
                    "sparkline": format_pattern_sparkline(&updated.steps, &config.safety),
                    "totalMs": pattern_total_ms(&updated.steps),
                    "profile": updated,
                }))?
            );
            Ok(())
        }
        VibesCommand::Safety {
            feel,
            max_intensity,
            intensity_scale,
            preempt,
        } => {
            if feel.is_none()
                && max_intensity.is_none()
                && intensity_scale.is_none()
                && preempt.is_none()
            {
                bail!(
                    "No safety changes specified. Pass --feel, --max-intensity, --intensity-scale, or --preempt."
                );
            }
            let mut config = load_config(config_path)?;
            if let Some(f) = feel {
                let vf: VibrationFeel = f.into();
                vf.apply(&mut config.safety);
            }
            if let Some(max_raw) = max_intensity {
                let val = parse_intensity_value(&max_raw, 1.0)?;
                if val < 0.05 {
                    bail!("max_intensity must be at least 0.05 (5%)");
                }
                config.safety.max_intensity = val;
            }
            if let Some(scale_raw) = intensity_scale {
                let val = parse_intensity_value(&scale_raw, 2.0)?;
                if val < 0.05 {
                    bail!("intensity_scale must be at least 0.05 (5%)");
                }
                config.safety.intensity_scale = val;
            }
            if let Some(p) = preempt {
                config.safety.preempt_higher_priority = p;
            }
            config.normalize()?;
            save_config(&config, config_path)?;
            let _ = try_reload_live_daemon(config.http_port, config_path).await;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "configPath": config_path,
                    "feel": VibrationFeel::detect(&config.safety).label(),
                    "safety": config.safety,
                }))?
            );
            Ok(())
        }
        VibesCommand::Reset { tier, all } => {
            let mut config = load_config(config_path)?;
            if all {
                let defaults = default_tiers();
                for (k, v) in defaults {
                    config.tiers.insert(k, v);
                }
                config.safety = crate::config::SafetyConfig::default();
                config.normalize()?;
                save_config(&config, config_path)?;
                let _ = try_reload_live_daemon(config.http_port, config_path).await;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "reset": "all",
                        "configPath": config_path,
                    }))?
                );
                Ok(())
            } else if let Some(t) = tier {
                let key = t.trim().to_lowercase();
                if !reset_tier_to_default(&mut config, &key) {
                    bail!("Tier '{t}' has no built-in default.");
                }
                config.normalize()?;
                save_config(&config, config_path)?;
                let _ = try_reload_live_daemon(config.http_port, config_path).await;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "reset": key,
                        "profile": config.tiers.get(&key),
                        "configPath": config_path,
                    }))?
                );
                Ok(())
            } else {
                bail!("Specify a tier name to reset or pass `--all`.");
            }
        }
        VibesCommand::Test { tier } => {
            let (config, _) = load_config_without_creating(config_path)?;
            let tier_key = tier.trim().to_lowercase();
            let Some(profile) = config.tiers.get(&tier_key).cloned() else {
                let available = ordered_tier_keys(&config).join(", ");
                bail!("Unknown tier '{tier}'. Available tiers: {available}");
            };

            // Forward to a matching running local daemon when present so embedded Bluetooth
            // adapters and WebSocket device ports are shared cleanly without contention.
            if let Some(result) =
                try_forward_tier_test_to_live_daemon(config.http_port, config_path, &tier_key).await
            {
                println!("{}", serde_json::to_string_pretty(&result)?);
                if !result.accepted {
                    std::process::exit(2);
                }
                return Ok(());
            }

            let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new_from_config(&config));
            if config.server_mode == ServerMode::Embedded && bridge.connect().await.is_ok() {
                let _ = wait_for_bridge_device(bridge.as_ref(), Duration::from_secs(6)).await;
            }
            let service = LootHapticsService::new(bridge.clone(), config.clone());
            let result = service
                .preview_pattern(
                    &tier_key,
                    &format!("CLI Test ({})", profile.label),
                    &profile.steps,
                    &config.safety,
                )
                .await;
            let _ = bridge.disconnect().await;
            println!("{}", serde_json::to_string_pretty(&result)?);
            if !result.accepted {
                std::process::exit(2);
            }
            Ok(())
        }
    }
}

fn normalized_path_key(path: &std::path::Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    }
}

fn live_daemon_matches_config(
    live_json: &serde_json::Value,
    config_path: &std::path::Path,
) -> bool {
    let Some(daemon_cfg) = live_json.get("configPath").and_then(|v| v.as_str()) else {
        return false;
    };
    normalized_path_key(std::path::Path::new(daemon_cfg)) == normalized_path_key(config_path)
}

async fn fetch_live_daemon_status(http_port: u16) -> Option<serde_json::Value> {
    let url = format!("http://127.0.0.1:{http_port}/status");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(450))
        .build()
        .ok()?;
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<serde_json::Value>().await.ok()
}

async fn fetch_matching_live_daemon_status(
    http_port: u16,
    config_path: &std::path::Path,
) -> Option<serde_json::Value> {
    let status = fetch_live_daemon_status(http_port).await?;
    live_daemon_matches_config(&status, config_path).then_some(status)
}

async fn try_reload_live_daemon(http_port: u16, config_path: &std::path::Path) -> bool {
    if fetch_matching_live_daemon_status(http_port, config_path)
        .await
        .is_none()
    {
        return false;
    }
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
    else {
        return false;
    };
    client
        .post(format!("http://127.0.0.1:{http_port}/config/reload"))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

async fn try_forward_event_to_live_daemon(
    http_port: u16,
    config_path: &std::path::Path,
    event: &LootEvent,
) -> Option<TriggerResult> {
    fetch_matching_live_daemon_status(http_port, config_path).await?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .ok()?;
    let resp = client
        .post(format!("http://127.0.0.1:{http_port}/event"))
        .json(event)
        .send()
        .await
        .ok()?;
    resp.json::<TriggerResult>().await.ok()
}

async fn try_forward_tier_test_to_live_daemon(
    http_port: u16,
    config_path: &std::path::Path,
    tier: &str,
) -> Option<TriggerResult> {
    fetch_matching_live_daemon_status(http_port, config_path).await?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .ok()?;
    let resp = client
        .post(format!("http://127.0.0.1:{http_port}/bridge/test"))
        .json(&json!({ "tier": tier }))
        .send()
        .await
        .ok()?;
    resp.json::<TriggerResult>().await.ok()
}

async fn post_live_daemon_scan_start(http_port: u16) -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let resp = client
        .post(format!("http://127.0.0.1:{http_port}/bridge/scan/start"))
        .send()
        .await
        .context("Failed to reach live pathofbuttplug2 daemon to start device scan")?;
    let status = resp.status();
    let body = resp.json::<serde_json::Value>().await.ok();
    if !status.is_success() {
        let detail = body
            .as_ref()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()))
            .unwrap_or("haptic server unavailable");
        bail!("{detail}");
    }
    Ok(())
}

fn live_bridge_status(live_json: &serde_json::Value) -> Option<BridgeStatus> {
    serde_json::from_value(live_json.get("bridge")?.clone()).ok()
}

fn find_matching_device<'a>(
    devices: &'a [BridgeDeviceInfo],
    needle: Option<&str>,
) -> Option<&'a BridgeDeviceInfo> {
    if let Some(pref) = needle.filter(|s| !s.trim().is_empty()) {
        let lower = pref.trim().to_lowercase();
        if let Some(exact) = devices.iter().find(|d| {
            d.name.to_lowercase() == lower
                || d.display_name
                    .as_deref()
                    .is_some_and(|dn| dn.to_lowercase() == lower)
        }) {
            return Some(exact);
        }
        devices.iter().find(|d| {
            d.name.to_lowercase().contains(&lower)
                || d.display_name
                    .as_deref()
                    .is_some_and(|dn| dn.to_lowercase().contains(&lower))
        })
    } else {
        devices.first()
    }
}

fn print_device_line(idx: usize, dev: &BridgeDeviceInfo) {
    let outs = if dev.outputs.is_empty() {
        "none".to_string()
    } else {
        dev.outputs.join(", ")
    };
    let star = if dev.selected { "*" } else { " " };
    println!(
        "  [{idx}]{star} {} (index {}, outputs: {outs})",
        dev.effective_name(),
        dev.index
    );
}

/// Prompt on stdin. Returns `Ok(None)` on EOF (e.g. Ctrl+D) so callers cancel cleanly.
fn prompt_stdin(prompt: &str) -> Result<Option<String>> {
    print!("{prompt}: ");
    std::io::stdout().flush()?;
    let stdin = std::io::stdin();
    let mut line = String::new();
    let bytes = stdin.lock().read_line(&mut line)?;
    if bytes == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim().to_string()))
}

async fn handle_server_command(config_path: &std::path::Path, action: ServerCommand) -> Result<()> {
    match action {
        ServerCommand::Status { json: as_json } => {
            let (config, _) = load_config_without_creating(config_path)?;
            let bt_probe = probe_bluetooth_adapters().await;
            let live_json = fetch_matching_live_daemon_status(config.http_port, config_path).await;
            let live_bridge = live_json.as_ref().and_then(live_bridge_status);

            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "configPath": config_path,
                        "live": live_bridge.is_some(),
                        "server_mode": config.server_mode,
                        "intiface_url": config.intiface_url,
                        "preferred_device": config.device_name,
                        "embedded": config.embedded,
                        "bluetooth": bt_probe,
                        "live_bridge": live_bridge,
                    }))?
                );
            } else {
                println!("Haptic Server Status ({})", config_path.display());
                println!(
                    "  Mode:             {} ({})",
                    config.server_mode.label(),
                    config.server_mode.as_str()
                );
                match config.server_mode {
                    ServerMode::Embedded => {
                        let transports = config.embedded.enabled_transports();
                        println!(
                            "  Transports:       {}",
                            if transports.is_empty() {
                                "NONE (enable bluetooth or websocket-devices)".to_string()
                            } else {
                                transports.join(", ")
                            }
                        );
                        if let Some(ref p) = config.embedded.device_config_path {
                            println!("  Device config:    {}", p.display());
                        }
                        if let Some(ref p) = config.embedded.user_device_config_path {
                            println!("  User dev config:  {}", p.display());
                        }
                    }
                    ServerMode::External => {
                        println!("  Intiface URL:     {}", config.intiface_url);
                    }
                }
                println!(
                    "  Preferred device: {}",
                    config
                        .device_name
                        .as_deref()
                        .unwrap_or("(auto: first available)")
                );
                println!(
                    "  Bluetooth LE:     {} — {}",
                    if bt_probe.available {
                        "ready"
                    } else {
                        "unavailable"
                    },
                    bt_probe.note
                );
                for adapter in &bt_probe.adapters {
                    println!("    • {adapter}");
                }
                if let Some(br) = live_bridge {
                    println!(
                        "  Live daemon:      running ({}, connected={}, scanning={})",
                        br.mode.short_label(),
                        br.connected,
                        br.scanning
                    );
                    if br.device_details.is_empty() {
                        println!("  Connected toys:   none");
                    } else {
                        println!("  Connected toys:");
                        for (i, d) in br.device_details.iter().enumerate() {
                            print_device_line(i + 1, d);
                        }
                    }
                } else {
                    println!("  Live daemon:      not running");
                }
                println!();
                println!("Tips:");
                println!("  Switch to built-in server:  pathofbuttplug2 server mode embedded");
                println!("  Scan & pair a device:       pathofbuttplug2 pair");
            }
            Ok(())
        }
        ServerCommand::Mode { mode, url } => {
            let mut config = load_config(config_path)?;
            let target_mode: ServerMode = mode.into();
            config.server_mode = target_mode;
            if config.server_mode == ServerMode::Embedded && !config.embedded.has_any_transport() {
                config.embedded.bluetooth_le = true;
            }
            if let Some(raw_url) = url {
                config.intiface_url = validate_intiface_url(&raw_url)?;
            }
            config.normalize()?;
            save_config(&config, config_path)?;
            let live_reloaded = try_reload_live_daemon(config.http_port, config_path).await;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "configPath": config_path,
                    "server_mode": config.server_mode,
                    "intiface_url": config.intiface_url,
                    "embedded": config.embedded,
                    "live_reloaded": live_reloaded,
                    "nextStep": match config.server_mode {
                        ServerMode::Embedded => "Run `pathofbuttplug2 pair` (or press [d] in TUI) to scan and pair a Bluetooth device.",
                        ServerMode::External => "Start Intiface Central and run `pathofbuttplug2` (or `pathofbuttplug2 pair`) to verify connection.",
                    }
                }))?
            );
            Ok(())
        }
        ServerCommand::Config {
            bluetooth_le,
            websocket_devices,
            websocket_port,
            websocket_listen_all,
            simulated_device,
            device_config,
            clear_device_config,
            user_device_config,
            clear_user_device_config,
            url,
            device,
            clear_device,
        } => {
            if bluetooth_le.is_none()
                && websocket_devices.is_none()
                && websocket_port.is_none()
                && websocket_listen_all.is_none()
                && simulated_device.is_none()
                && device_config.is_none()
                && !clear_device_config
                && user_device_config.is_none()
                && !clear_user_device_config
                && url.is_none()
                && device.is_none()
                && !clear_device
            {
                bail!(
                    "No server settings specified. Pass e.g. --bluetooth, --websocket-devices, --websocket-port, --simulated, --url, or --device."
                );
            }

            let mut config = load_config(config_path)?;
            if let Some(v) = bluetooth_le {
                config.embedded.bluetooth_le = v;
            }
            if let Some(v) = websocket_devices {
                config.embedded.websocket_devices = v;
            }
            if let Some(port) = websocket_port {
                if port == 0 {
                    bail!("--websocket-port must be between 1 and 65535");
                }
                config.embedded.device_websocket_port = port;
            }
            if let Some(v) = websocket_listen_all {
                config.embedded.websocket_listen_all = v;
            }
            if let Some(v) = simulated_device {
                config.embedded.simulated_device = v;
            }
            if let Some(path) = device_config {
                let expanded = expand_tilde_path(&path.to_string_lossy());
                if !expanded.exists() {
                    bail!(
                        "Custom device config file does not exist: {}",
                        expanded.display()
                    );
                }
                config.embedded.device_config_path = Some(expanded);
            }
            if clear_device_config {
                config.embedded.device_config_path = None;
            }
            if let Some(path) = user_device_config {
                let expanded = expand_tilde_path(&path.to_string_lossy());
                if !expanded.exists() {
                    bail!(
                        "Custom user device config file does not exist: {}",
                        expanded.display()
                    );
                }
                config.embedded.user_device_config_path = Some(expanded);
            }
            if clear_user_device_config {
                config.embedded.user_device_config_path = None;
            }
            if let Some(raw_url) = url {
                config.intiface_url = validate_intiface_url(&raw_url)?;
            }
            if let Some(dev) = device {
                let clean = dev.trim();
                if clean.is_empty() {
                    bail!("--device cannot be empty (use --clear-device to clear).");
                }
                config.device_name = Some(clean.to_string());
            }
            if clear_device {
                config.device_name = None;
            }

            config.normalize()?;
            if config.embedded.device_config_path.is_some()
                || config.embedded.user_device_config_path.is_some()
            {
                validate_embedded_device_configs(&config.embedded)?;
            }
            save_config(&config, config_path)?;
            let live_reloaded = try_reload_live_daemon(config.http_port, config_path).await;
            let warning = (config.server_mode == ServerMode::Embedded
                && !config.embedded.has_any_transport())
            .then_some(
                "All built-in server transports are currently disabled; enable --bluetooth, --websocket-devices, or --simulated before pairing.",
            );
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "configPath": config_path,
                    "server_mode": config.server_mode,
                    "intiface_url": config.intiface_url,
                    "device_name": config.device_name,
                    "embedded": config.embedded,
                    "live_reloaded": live_reloaded,
                    "warning": warning,
                }))?
            );
            Ok(())
        }
        ServerCommand::Pair(args) => handle_pair_command(config_path, args).await,
        ServerCommand::Devices {
            timeout,
            json: as_json,
        } => {
            let (config, _) = load_config_without_creating(config_path)?;
            let timeout_secs = timeout.clamp(1, 60);
            let bt_probe =
                if config.server_mode == ServerMode::Embedded && config.embedded.bluetooth_le {
                    Some(probe_bluetooth_adapters().await)
                } else {
                    None
                };

            let devices = scan_devices_once(config_path, &config, timeout_secs, !as_json).await?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "server_mode": config.server_mode,
                        "preferred_device": config.device_name,
                        "bluetooth": bt_probe,
                        "devices": devices,
                    }))?
                );
            } else {
                if let Some(ref bt) = bt_probe {
                    println!("Bluetooth LE: {}", bt.note);
                }
                if devices.is_empty() {
                    println!("No haptic devices found within {timeout_secs}s.");
                } else {
                    println!("Discovered {} device(s):", devices.len());
                    for (idx, d) in devices.iter().enumerate() {
                        print_device_line(idx + 1, d);
                    }
                }
            }
            Ok(())
        }
        ServerCommand::Select { device, clear } => {
            if !clear && device.as_deref().map(str::trim).unwrap_or("").is_empty() {
                bail!("Provide a device name or pass `--clear`.");
            }
            let mut config = load_config(config_path)?;
            config.device_name = if clear {
                None
            } else {
                device
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            };
            config.normalize()?;
            save_config(&config, config_path)?;

            // Also update a matching live running daemon if present (never hijack a daemon
            // serving a different `--config` file).
            let mut live_updated = false;
            if fetch_matching_live_daemon_status(config.http_port, config_path)
                .await
                .is_some()
                && let Ok(client) = reqwest::Client::builder()
                    .timeout(Duration::from_millis(500))
                    .build()
                && let Ok(resp) = client
                    .post(format!(
                        "http://127.0.0.1:{}/bridge/select",
                        config.http_port
                    ))
                    .json(&json!({ "device_name": config.device_name }))
                    .send()
                    .await
            {
                live_updated = resp.status().is_success();
            }

            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "configPath": config_path,
                    "device_name": config.device_name,
                    "live_updated": live_updated,
                }))?
            );
            Ok(())
        }
    }
}

async fn scan_devices_once(
    config_path: &std::path::Path,
    config: &AppConfig,
    timeout_secs: u64,
    verbose: bool,
) -> Result<Vec<BridgeDeviceInfo>> {
    // Share live daemon if it's already running with the same config and server mode.
    if let Some(live_json) = fetch_matching_live_daemon_status(config.http_port, config_path).await
        && let Some(live_br) = live_bridge_status(&live_json)
        && live_br.mode == config.server_mode
    {
        let was_scanning = live_br.scanning;
        post_live_daemon_scan_start(config.http_port).await?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .build()?;
        if verbose {
            println!(
                "Scanning via live daemon ({}) for up to {timeout_secs}s...",
                config.server_mode.label()
            );
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
        let mut latest = live_br.device_details;
        while tokio::time::Instant::now() < deadline {
            if let Some(st_json) =
                fetch_matching_live_daemon_status(config.http_port, config_path).await
                && let Some(st) = live_bridge_status(&st_json)
            {
                latest = st.device_details;
                if !latest.is_empty() {
                    break;
                }
            }
            sleep(Duration::from_millis(250)).await;
        }
        if !was_scanning {
            let _ = client
                .post(format!(
                    "http://127.0.0.1:{}/bridge/scan/stop",
                    config.http_port
                ))
                .send()
                .await;
        }
        return Ok(latest);
    }

    let bridge = IntifaceBridge::new_from_config(config);
    bridge.connect().await?;
    let _ = bridge.start_scanning().await;
    if verbose {
        println!(
            "Scanning ({}) for up to {timeout_secs}s...",
            config.server_mode.label()
        );
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
    let mut latest = Vec::new();
    while tokio::time::Instant::now() < deadline {
        let st = bridge.status().await;
        latest = st.device_details;
        if !latest.is_empty() {
            // Brief grace period so multi-device setups can settle.
            let grace = (deadline - tokio::time::Instant::now()).min(Duration::from_millis(800));
            if !grace.is_zero() {
                sleep(grace).await;
                latest = bridge.status().await.device_details;
            }
            break;
        }
        sleep(Duration::from_millis(250)).await;
    }
    let _ = bridge.stop_scanning().await;
    let _ = bridge.disconnect().await;
    Ok(latest)
}

async fn handle_pair_command(config_path: &std::path::Path, args: PairArgs) -> Result<()> {
    let (mut config, _) = load_config_without_creating(config_path)?;
    let mut mode_explicitly_changed = false;

    if args.embedded {
        config.server_mode = ServerMode::Embedded;
        if !config.embedded.has_any_transport() {
            config.embedded.bluetooth_le = true;
        }
        mode_explicitly_changed = true;
    } else if args.external {
        config.server_mode = ServerMode::External;
        mode_explicitly_changed = true;
    }
    if let Some(ref raw_url) = args.url {
        config.intiface_url = validate_intiface_url(raw_url)?;
        if !args.embedded {
            config.server_mode = ServerMode::External;
        }
        mode_explicitly_changed = true;
    }
    config.normalize()?;

    if mode_explicitly_changed {
        save_config(&config, config_path)?;
        let _ = try_reload_live_daemon(config.http_port, config_path).await;
    }

    let timeout_secs = args.timeout.clamp(1, 120);
    let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let non_interactive = args.yes || args.json || !is_tty;

    let bt_probe = if config.server_mode == ServerMode::Embedded && config.embedded.bluetooth_le {
        Some(probe_bluetooth_adapters().await)
    } else {
        None
    };

    if !args.json {
        println!("Path of Buttplug 2 — Device Pairing");
        println!(
            "  Server mode: {}",
            match config.server_mode {
                ServerMode::Embedded => format!(
                    "Built-in Buttplug Server ({})",
                    config.embedded.enabled_transports().join(", ")
                ),
                ServerMode::External =>
                    format!("External Intiface Central ({})", config.intiface_url),
            }
        );
        if let Some(ref bt) = bt_probe {
            println!("  Bluetooth:   {}", bt.note);
        }
        if config.server_mode == ServerMode::Embedded {
            println!(
                "  Tip: Turn your toy ON so its LED blinks (do NOT pair in OS Bluetooth settings)."
            );
        } else {
            println!(
                "  Tip: Ensure Intiface Central is running and your device is connected or scanning."
            );
        }
        println!();
    }

    // Reuse a matching live running daemon if it is in the same server mode so we don't fight for BLE.
    let (use_live_daemon, live_was_scanning) = if let Some(live_json) =
        fetch_matching_live_daemon_status(config.http_port, config_path).await
        && let Some(live_br) = live_bridge_status(&live_json)
        && live_br.mode == config.server_mode
    {
        (true, live_br.scanning)
    } else {
        (false, false)
    };

    let standalone_bridge = if !use_live_daemon {
        let br = Arc::new(IntifaceBridge::new_from_config(&config));
        if let Err(err) = br.connect().await {
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": false,
                        "server_mode": config.server_mode,
                        "bluetooth": bt_probe,
                        "devices": [],
                        "error": err.to_string(),
                    }))?
                );
                std::process::exit(2);
            }
            return Err(err);
        }
        let _ = br.start_scanning().await;
        Some(br)
    } else {
        if let Err(err) = post_live_daemon_scan_start(config.http_port).await {
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": false,
                        "server_mode": config.server_mode,
                        "bluetooth": bt_probe,
                        "devices": [],
                        "error": err.to_string(),
                    }))?
                );
                std::process::exit(2);
            }
            return Err(err);
        }
        None
    };

    let mut discovered: Vec<BridgeDeviceInfo> = Vec::new();
    let mut chosen: Option<BridgeDeviceInfo> = None;

    'scan: loop {
        if !args.json {
            println!("Scanning for devices (up to {timeout_secs}s)...");
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
        let mut printed_count = 0usize;
        let mut first_seen_at: Option<tokio::time::Instant> = None;

        while tokio::time::Instant::now() < deadline {
            let status_opt = if let Some(ref br) = standalone_bridge {
                Some(br.status().await)
            } else {
                fetch_matching_live_daemon_status(config.http_port, config_path)
                    .await
                    .and_then(|v| live_bridge_status(&v))
            };

            if let Some(st) = status_opt {
                discovered = st.device_details;
                if !args.json && discovered.len() > printed_count {
                    for (i, d) in discovered.iter().enumerate().skip(printed_count) {
                        print_device_line(i + 1, d);
                    }
                    printed_count = discovered.len();
                }

                if non_interactive || args.select.is_some() {
                    if find_matching_device(&discovered, args.select.as_deref()).is_some() {
                        break;
                    }
                } else if !discovered.is_empty() {
                    if let Some(t0) = first_seen_at {
                        if t0.elapsed() >= Duration::from_millis(1200) {
                            break;
                        }
                    } else {
                        first_seen_at = Some(tokio::time::Instant::now());
                    }
                }
            }
            sleep(Duration::from_millis(220)).await;
        }

        if non_interactive {
            chosen = find_matching_device(&discovered, args.select.as_deref()).cloned();
            break;
        }

        if discovered.is_empty() {
            println!("No devices found yet.");
            let Some(ans) = prompt_stdin("Press [r] to scan again, or Enter to cancel")? else {
                println!();
                break;
            };
            if ans.eq_ignore_ascii_case("r") {
                if let Some(ref br) = standalone_bridge {
                    if let Err(err) = br.start_scanning().await {
                        eprintln!("Rescan failed: {err}");
                    }
                } else if let Err(err) = post_live_daemon_scan_start(config.http_port).await {
                    eprintln!("Rescan failed: {err}");
                }
                continue;
            }
            break;
        }

        if let Some(matched) = args
            .select
            .as_deref()
            .and_then(|s| find_matching_device(&discovered, Some(s)))
        {
            chosen = Some(matched.clone());
            break;
        }

        println!();
        let prompt = if discovered.len() == 1 {
            "Select device [1, Enter=1, r=rescan, q=cancel]".to_string()
        } else {
            format!(
                "Select device [1-{}, Enter=1, r=rescan, q=cancel]",
                discovered.len()
            )
        };
        loop {
            let Some(input) = prompt_stdin(&prompt)? else {
                println!();
                break 'scan;
            };
            if input.eq_ignore_ascii_case("q") {
                break 'scan;
            }
            if input.eq_ignore_ascii_case("r") {
                if let Some(ref br) = standalone_bridge {
                    if let Err(err) = br.start_scanning().await {
                        eprintln!("Rescan failed: {err}");
                    }
                } else if let Err(err) = post_live_daemon_scan_start(config.http_port).await {
                    eprintln!("Rescan failed: {err}");
                }
                continue 'scan;
            }
            let pick_idx = if input.is_empty() {
                1
            } else {
                input.parse::<usize>().unwrap_or(0)
            };
            if (1..=discovered.len()).contains(&pick_idx) {
                chosen = Some(discovered[pick_idx - 1].clone());
                break 'scan;
            }
            println!(
                "Invalid choice '{input}'. Enter 1-{}, 'r' to rescan, or 'q' to cancel.",
                discovered.len()
            );
        }
    }

    let Some(paired) = chosen else {
        if let Some(ref br) = standalone_bridge {
            let _ = br.stop_scanning().await;
            let _ = br.disconnect().await;
        } else if use_live_daemon
            && !live_was_scanning
            && let Ok(client) = reqwest::Client::builder()
                .timeout(Duration::from_secs(2))
                .build()
        {
            let _ = client
                .post(format!(
                    "http://127.0.0.1:{}/bridge/scan/stop",
                    config.http_port
                ))
                .send()
                .await;
        }
        if args.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": false,
                    "server_mode": config.server_mode,
                    "bluetooth": bt_probe,
                    "devices": discovered,
                    "error": "No matching haptic device found or pairing cancelled.",
                }))?
            );
            std::process::exit(2);
        }
        bail!(
            "No device paired. Ensure your device is turned on in pairing mode and run `pathofbuttplug2 pair` again."
        );
    };

    let chosen_name = paired.effective_name().to_string();
    config.device_name = Some(chosen_name.clone());
    config.normalize()?;
    save_config(&config, config_path)?;

    if use_live_daemon {
        if let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .build()
        {
            let _ = client
                .post(format!(
                    "http://127.0.0.1:{}/bridge/select",
                    config.http_port
                ))
                .json(&json!({ "device_name": chosen_name }))
                .send()
                .await;
        }
    } else if let Some(ref br) = standalone_bridge {
        br.set_target(crate::intiface::BridgeTarget::from_config(&config))
            .await;
    }

    // Optional gentle confirmation pulse (respecting safety max_intensity cap!).
    let mut tested = false;
    let mut test_error: Option<String> = None;
    let should_test = if args.no_test {
        false
    } else if args.test {
        true
    } else if non_interactive {
        false
    } else if let Some(ans) = prompt_stdin("Send a brief gentle test pulse? [Y/n]")? {
        ans.is_empty() || ans.eq_ignore_ascii_case("y") || ans.eq_ignore_ascii_case("yes")
    } else {
        println!();
        false
    };

    if should_test {
        let safe_intensity = (0.35 * config.safety.intensity_scale)
            .clamp(0.0, config.safety.max_intensity.clamp(0.05, 1.0));
        if let Some(ref br) = standalone_bridge {
            let (_tx, cancel_rx) = watch::channel(false);
            let steps = [HapticStep {
                intensity: safe_intensity,
                duration_ms: 240,
                pause_ms: 0,
            }];
            match br.play_pattern(&steps, cancel_rx).await {
                Ok(_) => tested = true,
                Err(err) => test_error = Some(err.to_string()),
            }
        } else if use_live_daemon {
            match reqwest::Client::builder()
                .timeout(Duration::from_secs(6))
                .build()
            {
                Ok(client) => match client
                    .post(format!("http://127.0.0.1:{}/bridge/test", config.http_port))
                    .send()
                    .await
                {
                    Ok(resp) => match resp.json::<TriggerResult>().await {
                        Ok(res) if res.accepted => tested = true,
                        Ok(res) => {
                            test_error =
                                Some(res.reason.unwrap_or_else(|| "test pulse rejected".into()));
                        }
                        Err(err) => test_error = Some(err.to_string()),
                    },
                    Err(err) => test_error = Some(err.to_string()),
                },
                Err(err) => test_error = Some(err.to_string()),
            }
        }
    }

    if let Some(ref br) = standalone_bridge {
        let _ = br.stop_scanning().await;
        let _ = br.disconnect().await;
    } else if use_live_daemon
        && !live_was_scanning
        && let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
    {
        let _ = client
            .post(format!(
                "http://127.0.0.1:{}/bridge/scan/stop",
                config.http_port
            ))
            .send()
            .await;
    }

    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "configPath": config_path,
                "server_mode": config.server_mode,
                "paired": paired,
                "tested": tested,
                "test_error": test_error,
                "devices": discovered,
            }))?
        );
    } else {
        println!();
        println!("Paired & saved!");
        println!("  Device:      {chosen_name}");
        println!("  Server mode: {}", config.server_mode.label());
        println!("  Config:      {}", config_path.display());
        if tested {
            println!("  Test pulse:  sent");
        } else if let Some(err) = test_error {
            println!("  Test pulse:  failed ({err})");
        }
        println!("Run `pathofbuttplug2` to start listening for Path of Exile 2 drops!");
    }

    Ok(())
}

fn audio_signatures_changed(a: &AppConfig, b: &AppConfig) -> bool {
    if a.tiers.len() != b.tiers.len() {
        return true;
    }
    for (k, va) in &a.tiers {
        let Some(vb) = b.tiers.get(k) else {
            return true;
        };
        if va.audio != vb.audio || va.ultrasonic != vb.ultrasonic {
            return true;
        }
    }
    false
}

fn screen_rules_changed(a: &AppConfig, b: &AppConfig) -> bool {
    if a.tiers.len() != b.tiers.len() {
        return true;
    }
    for (k, va) in &a.tiers {
        let Some(vb) = b.tiers.get(k) else {
            return true;
        };
        if va.screen_color != vb.screen_color {
            return true;
        }
    }
    false
}

async fn run_detect_headless(
    config: AppConfig,
    mode: DetectMode,
    trace: bool,
    dry_run: bool,
) -> Result<()> {
    let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new_from_config(&config));
    let service = Arc::new(LootHapticsService::new(bridge.clone(), config.clone()));
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    if !dry_run {
        let _reconnect = spawn_reconnect_supervisor(bridge.clone(), shutdown_rx.clone());
    }

    let enable_audio = matches!(mode, DetectMode::Audio | DetectMode::All);
    let enable_log = matches!(mode, DetectMode::Log | DetectMode::All);
    let enable_screen = matches!(mode, DetectMode::Screen | DetectMode::All);

    let (capture_status_tx, capture_status_rx) = watch::channel(CaptureStatus {
        active: false,
        backend: "disabled".into(),
        source: config.audio.source.clone(),
        sample_rate: config.audio.sample_rate,
        last_error: None,
    });
    let (telemetry_tx, _telemetry_rx) = watch::channel(SignalTelemetry::default());

    if enable_audio {
        spawn_audio_pipeline(
            config.clone(),
            service.clone(),
            capture_status_tx,
            telemetry_tx,
            shutdown_rx.clone(),
            trace,
            dry_run,
            true,
        );
        spawn_audio_error_reporter(capture_status_rx, shutdown_rx.clone());
    }

    let resolved_log = if enable_log {
        let p = resolve_client_log_path(&config.log_watcher);
        if let Some(log_path) = p.clone() {
            spawn_log_pipeline(
                log_path,
                config.log_watcher.clone(),
                service.clone(),
                shutdown_rx.clone(),
                dry_run,
                true,
            );
        }
        p
    } else {
        None
    };

    let (screen_err_tx, _screen_err_rx) = watch::channel::<Option<String>>(None);
    if enable_screen {
        spawn_screen_pipeline(
            config.clone(),
            service.clone(),
            screen_err_tx,
            shutdown_rx.clone(),
            dry_run,
            true,
        );
    }

    println!(
        "{}",
        serde_json::to_string(&json!({
            "ok": true,
            "mode": format!("{mode:?}").to_lowercase(),
            "audioSource": config.audio.source,
            "logPath": resolved_log,
            "screenEnabled": enable_screen,
            "dryRun": dry_run,
            "trace": trace,
        }))?
    );

    wait_for_ctrl_c(shutdown_tx).await;
    if !dry_run {
        let _ = service.emergency_stop().await;
        let _ = bridge.disconnect().await;
    }
    Ok(())
}

async fn run_unified(
    config_path: PathBuf,
    config: AppConfig,
    http_port: Option<u16>,
    use_tui: bool,
    open_wizard_on_start: bool,
    is_first_run: bool,
    wizard_overrides: WizardStartupOverrides,
) -> Result<()> {
    let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new_from_config(&config));
    let service = Arc::new(LootHapticsService::new(bridge.clone(), config.clone()));
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let _reconnect = spawn_reconnect_supervisor(bridge.clone(), shutdown_rx.clone());

    let (capture_status_tx, capture_status_rx) = watch::channel(CaptureStatus {
        active: false,
        backend: "starting".into(),
        source: config.audio.source.clone(),
        sample_rate: config.audio.sample_rate,
        last_error: None,
    });
    let (telemetry_tx, telemetry_rx) = watch::channel(SignalTelemetry::default());
    let initial_log = if config.log_watcher.enabled {
        resolve_client_log_path(&config.log_watcher)
    } else {
        None
    };
    let (log_display_tx, log_display_rx) =
        watch::channel(initial_log.as_ref().map(|p| p.display().to_string()));
    let (screen_err_tx, screen_err_rx) = watch::channel::<Option<String>>(None);
    let (config_reload_tx, config_reload_rx) = watch::channel(config.clone());

    spawn_detector_supervisor(
        config.clone(),
        service.clone(),
        capture_status_tx,
        telemetry_tx,
        log_display_tx,
        screen_err_tx,
        config_reload_rx,
        shutdown_rx.clone(),
        !use_tui,
    );

    // Optional local HTTP server alongside detectors.
    let mut active_http_port = None;
    let mut http_bind_error: Option<String> = None;
    if let Some(port) = http_port {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                active_http_port = Some(port);
                let router = build_router(HttpAppState {
                    config_path: config_path.clone(),
                    bridge: bridge.clone(),
                    service: service.clone(),
                    config_reload_tx: Some(config_reload_tx.clone()),
                    ui_mode: if use_tui { "tui" } else { "headless" },
                    ui_show_cb: None,
                    shutdown_tx: Some(shutdown_tx.clone()),
                });
                let mut http_stop = shutdown_rx.clone();
                tokio::spawn(async move {
                    let _ = axum::serve(listener, router)
                        .with_graceful_shutdown(async move {
                            let _ = http_stop.changed().await;
                        })
                        .await;
                });
            }
            Err(err) => {
                http_bind_error = Some(format!(
                    "HTTP server disabled (could not bind {addr}: {err})"
                ));
            }
        }
    }

    if use_tui {
        tui::run_fullscreen_tui(
            config_path,
            config,
            bridge,
            service,
            capture_status_rx,
            telemetry_rx,
            log_display_rx,
            screen_err_rx,
            config_reload_tx,
            active_http_port,
            http_bind_error,
            open_wizard_on_start,
            is_first_run,
            wizard_overrides,
            shutdown_tx,
        )
        .await
    } else {
        spawn_audio_error_reporter(capture_status_rx, shutdown_rx.clone());
        println!(
            "{}",
            serde_json::to_string(&json!({
                "ok": true,
                "mode": "unified-headless",
                "httpPort": active_http_port,
                "httpError": http_bind_error,
                "audioSource": config.audio.source,
                "logPath": initial_log,
                "screenEnabled": config.screen.enabled,
            }))?
        );
        wait_for_ctrl_c_or_shutdown(shutdown_tx, shutdown_rx).await;
        let _ = service.emergency_stop().await;
        let _ = bridge.disconnect().await;
        Ok(())
    }
}

#[cfg(feature = "desktop")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExistingDesktopAction {
    NotRunning,
    Focused,
    AlreadyRunningInTray,
}

#[cfg(feature = "desktop")]
async fn try_handle_existing_desktop_daemon(
    http_port: u16,
    config_path: &std::path::Path,
    show_window: bool,
    open_wizard: bool,
) -> ExistingDesktopAction {
    let Some(live) = fetch_matching_live_daemon_status(http_port, config_path).await else {
        return ExistingDesktopAction::NotRunning;
    };
    if live.get("uiMode").and_then(|v| v.as_str()) != Some("desktop") {
        return ExistingDesktopAction::NotRunning;
    }
    if !show_window {
        return ExistingDesktopAction::AlreadyRunningInTray;
    }
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(800))
        .build()
    else {
        return ExistingDesktopAction::NotRunning;
    };
    let req = client.post(format!("http://127.0.0.1:{http_port}/ui/show"));
    let req = if open_wizard {
        req.json(&json!({ "tab": "wizard" }))
    } else {
        req
    };
    if req
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
    {
        ExistingDesktopAction::Focused
    } else {
        ExistingDesktopAction::NotRunning
    }
}

async fn handle_daemon_show(config_path: &std::path::Path) -> Result<()> {
    let (config, _) = load_config_without_creating(config_path)?;
    if fetch_matching_live_daemon_status(config.http_port, config_path)
        .await
        .is_none()
    {
        bail!(
            "No running pathofbuttplug2 daemon found on http://127.0.0.1:{} for {}",
            config.http_port,
            config_path.display()
        );
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?;
    let resp = client
        .post(format!("http://127.0.0.1:{}/ui/show", config.http_port))
        .send()
        .await
        .context("Failed to contact running daemon")?;
    if !resp.status().is_success() {
        let body = resp.json::<serde_json::Value>().await.ok();
        let err = body
            .as_ref()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()))
            .unwrap_or("daemon does not have a desktop GUI window");
        bail!("{err}");
    }
    println!("Brought Path of Buttplug 2 desktop window to the front.");
    Ok(())
}

async fn handle_daemon_stop(config_path: &std::path::Path) -> Result<()> {
    let (config, _) = load_config_without_creating(config_path)?;
    if fetch_matching_live_daemon_status(config.http_port, config_path)
        .await
        .is_none()
    {
        bail!(
            "No running pathofbuttplug2 daemon found on http://127.0.0.1:{} for {}",
            config.http_port,
            config_path.display()
        );
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()?;
    let resp = client
        .post(format!("http://127.0.0.1:{}/shutdown", config.http_port))
        .send()
        .await
        .context("Failed to contact running daemon")?;
    if !resp.status().is_success() {
        bail!("Daemon rejected shutdown request (HTTP {})", resp.status());
    }
    println!("Stopped all haptic devices and requested clean daemon shutdown.");
    Ok(())
}

async fn wait_for_ctrl_c_or_shutdown(
    shutdown_tx: watch::Sender<bool>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::select! {
        _ = wait_for_ctrl_c(shutdown_tx) => {}
        _ = async {
            while !*shutdown_rx.borrow() {
                if shutdown_rx.changed().await.is_err() {
                    break;
                }
            }
        } => {}
    }
}

fn spawn_audio_error_reporter(
    mut capture_status_rx: watch::Receiver<CaptureStatus>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let mut last_err: Option<String> = None;
        let emit_if_changed = |st: &CaptureStatus, last_err: &mut Option<String>| {
            if st.last_error != *last_err {
                *last_err = st.last_error.clone();
                if let Some(ref msg) = *last_err
                    && !tui::is_fullscreen_active()
                    && let Ok(line) = serde_json::to_string(&json!({
                        "type": "audioError",
                        "backend": st.backend,
                        "source": st.source,
                        "error": msg,
                    }))
                {
                    eprintln!("{line}");
                }
            }
        };

        // Check current status immediately in case capture already errored before this task ran.
        {
            let st = capture_status_rx.borrow().clone();
            emit_if_changed(&st, &mut last_err);
        }

        loop {
            tokio::select! {
                res = capture_status_rx.changed() => {
                    if res.is_err() {
                        break;
                    }
                    let st = capture_status_rx.borrow().clone();
                    emit_if_changed(&st, &mut last_err);
                }
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn spawn_detector_supervisor(
    initial_config: AppConfig,
    service: Arc<LootHapticsService>,
    capture_status_tx: watch::Sender<CaptureStatus>,
    telemetry_tx: watch::Sender<SignalTelemetry>,
    log_display_tx: watch::Sender<Option<String>>,
    screen_err_tx: watch::Sender<Option<String>>,
    mut config_rx: watch::Receiver<AppConfig>,
    mut shutdown_rx: watch::Receiver<bool>,
    print_events: bool,
) {
    tokio::spawn(async move {
        let mut cur = initial_config;

        let (mut audio_stop_tx, audio_stop_rx) = watch::channel(false);
        spawn_audio_pipeline(
            cur.clone(),
            service.clone(),
            capture_status_tx.clone(),
            telemetry_tx.clone(),
            audio_stop_rx,
            false,
            false,
            print_events,
        );

        let mut log_stop_tx: Option<watch::Sender<bool>> = None;
        if cur.log_watcher.enabled {
            let resolved = resolve_client_log_path(&cur.log_watcher);
            let _ = log_display_tx.send(resolved.as_ref().map(|p| p.display().to_string()));
            if let Some(log_path) = resolved {
                let (tx, rx) = watch::channel(false);
                spawn_log_pipeline(
                    log_path,
                    cur.log_watcher.clone(),
                    service.clone(),
                    rx,
                    false,
                    print_events,
                );
                log_stop_tx = Some(tx);
            }
        } else {
            let _ = log_display_tx.send(None);
        }

        let mut screen_stop_tx: Option<watch::Sender<bool>> = None;
        if cur.screen.enabled {
            let (tx, rx) = watch::channel(false);
            spawn_screen_pipeline(
                cur.clone(),
                service.clone(),
                screen_err_tx.clone(),
                rx,
                false,
                print_events,
            );
            screen_stop_tx = Some(tx);
        }

        loop {
            tokio::select! {
                res = config_rx.changed() => {
                    if res.is_err() {
                        break;
                    }
                    let next = config_rx.borrow().clone();

                    if next.audio != cur.audio || audio_signatures_changed(&cur, &next) {
                        let _ = audio_stop_tx.send(true);
                        let (tx, rx) = watch::channel(false);
                        audio_stop_tx = tx;
                        let _ = capture_status_tx.send(CaptureStatus {
                            active: false,
                            backend: "restarting".into(),
                            source: next.audio.source.clone(),
                            sample_rate: next.audio.sample_rate,
                            last_error: None,
                        });
                        spawn_audio_pipeline(
                            next.clone(),
                            service.clone(),
                            capture_status_tx.clone(),
                            telemetry_tx.clone(),
                            rx,
                            false,
                            false,
                            print_events,
                        );
                    }

                    if next.log_watcher != cur.log_watcher {
                        if let Some(old) = log_stop_tx.take() {
                            let _ = old.send(true);
                        }
                        if next.log_watcher.enabled {
                            let resolved = resolve_client_log_path(&next.log_watcher);
                            let _ = log_display_tx.send(resolved.as_ref().map(|p| p.display().to_string()));
                            if let Some(log_path) = resolved {
                                let (tx, rx) = watch::channel(false);
                                spawn_log_pipeline(
                                    log_path,
                                    next.log_watcher.clone(),
                                    service.clone(),
                                    rx,
                                    false,
                                    print_events,
                                );
                                log_stop_tx = Some(tx);
                            }
                        } else {
                            let _ = log_display_tx.send(None);
                        }
                    }

                    if next.screen != cur.screen
                        || (next.screen.enabled && screen_rules_changed(&cur, &next))
                    {
                        if let Some(old) = screen_stop_tx.take() {
                            let _ = old.send(true);
                        }
                        let _ = screen_err_tx.send(None);
                        if next.screen.enabled {
                            let (tx, rx) = watch::channel(false);
                            spawn_screen_pipeline(
                                next.clone(),
                                service.clone(),
                                screen_err_tx.clone(),
                                rx,
                                false,
                                print_events,
                            );
                            screen_stop_tx = Some(tx);
                        }
                    }

                    cur = next;
                }
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }

        let _ = audio_stop_tx.send(true);
        if let Some(old) = log_stop_tx.take() {
            let _ = old.send(true);
        }
        if let Some(old) = screen_stop_tx.take() {
            let _ = old.send(true);
        }
    });
}

fn write_stdout_line(line: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

#[allow(clippy::too_many_arguments)]
fn spawn_audio_pipeline(
    config: AppConfig,
    service: Arc<LootHapticsService>,
    capture_status_tx: watch::Sender<CaptureStatus>,
    telemetry_tx: watch::Sender<SignalTelemetry>,
    mut shutdown_rx: watch::Receiver<bool>,
    trace: bool,
    dry_run: bool,
    print_events: bool,
) {
    let (audio_tx, mut audio_rx) = mpsc::channel::<AudioChunk>(64);
    let _cap = spawn_audio_capture(
        config.audio.source.clone(),
        config.audio.sample_rate,
        audio_tx,
        capture_status_tx,
        shutdown_rx.clone(),
    );

    tokio::spawn(async move {
        let mut detector = TonePatternDetector::from_config(&config, config.audio.sample_rate);
        let mut active_sr = config.audio.sample_rate;

        loop {
            tokio::select! {
                Some(chunk) = audio_rx.recv() => {
                    if chunk.sample_rate != active_sr && chunk.sample_rate >= 8_000 {
                        let latest_cfg = service.config().await;
                        detector = TonePatternDetector::from_config(&latest_cfg, chunk.sample_rate);
                        active_sr = chunk.sample_rate;
                    }
                    let matches = detector.push_with_trace(&chunk.samples, |tr| {
                        if trace && print_events && !tui::is_fullscreen_active()
                            && let Ok(line) = serde_json::to_string(&json!({ "type": "trace", "trace": tr }))
                        {
                            write_stdout_line(&line);
                        }
                    });
                    let _ = telemetry_tx.send(detector.telemetry());

                    for m in matches {
                        let svc = service.clone();
                        tokio::spawn(async move {
                            let result = if dry_run {
                                None
                            } else {
                                Some(
                                    svc.trigger(LootEvent {
                                        tier: m.tier.clone(),
                                        label: Some(format!("{} ({})", m.label, m.band.as_str())),
                                        source: Some("audio".into()),
                                        confidence: Some(m.avg_snr),
                                    })
                                    .await,
                                )
                            };
                            if print_events && !tui::is_fullscreen_active()
                                && let Ok(line) = serde_json::to_string(&json!({
                                    "match": m,
                                    "result": result,
                                }))
                            {
                                write_stdout_line(&line);
                            }
                        });
                    }
                }
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });
}

fn spawn_log_pipeline(
    log_path: PathBuf,
    log_cfg: crate::config::LogWatcherConfig,
    service: Arc<LootHapticsService>,
    shutdown_rx: watch::Receiver<bool>,
    dry_run: bool,
    print_events: bool,
) {
    tokio::spawn(async move {
        let svc_outer = service.clone();
        run_log_watcher(log_path, log_cfg, shutdown_rx, move |ev| {
            let svc = svc_outer.clone();
            tokio::spawn(async move {
                let tier = ev.kind.tier_name().to_string();
                let result = if dry_run {
                    None
                } else {
                    Some(
                        svc.trigger(LootEvent {
                            tier,
                            label: Some(ev.label.clone()),
                            source: Some("log".into()),
                            confidence: None,
                        })
                        .await,
                    )
                };
                if print_events
                    && !tui::is_fullscreen_active()
                    && let Ok(line) = serde_json::to_string(&json!({
                        "logEvent": ev,
                        "result": result,
                    }))
                {
                    write_stdout_line(&line);
                }
            });
        })
        .await;
    });
}

fn spawn_screen_pipeline(
    config: AppConfig,
    service: Arc<LootHapticsService>,
    screen_err_tx: watch::Sender<Option<String>>,
    mut shutdown_rx: watch::Receiver<bool>,
    dry_run: bool,
    print_events: bool,
) {
    tokio::spawn(async move {
        let mut detector = ScreenColorDetector::from_config(&config);
        let interval_ms = config.screen.interval_ms.clamp(100, 5_000);
        let mut last_reported_err: Option<String> = None;

        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            if detector.rule_count() > 0 {
                match capture_screen_rgb24(&mut shutdown_rx).await {
                    Ok(None) => break,
                    Ok(Some((w, h, rgb))) => {
                        if last_reported_err.is_some() {
                            last_reported_err = None;
                            let _ = screen_err_tx.send(None);
                        }
                        let matches = detector.inspect_rgb24(w, h, &rgb);
                        for m in matches {
                            let svc = service.clone();
                            tokio::spawn(async move {
                                let result = if dry_run {
                                    None
                                } else {
                                    Some(
                                        svc.trigger(LootEvent {
                                            tier: m.tier.clone(),
                                            label: Some(format!("{} (on-screen)", m.label)),
                                            source: Some("screen".into()),
                                            confidence: None,
                                        })
                                        .await,
                                    )
                                };
                                if print_events
                                    && !tui::is_fullscreen_active()
                                    && let Ok(line) = serde_json::to_string(&json!({
                                        "screenMatch": m,
                                        "result": result,
                                    }))
                                {
                                    write_stdout_line(&line);
                                }
                            });
                        }
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        if last_reported_err.as_deref() != Some(msg.as_str()) {
                            last_reported_err = Some(msg.clone());
                            let _ = screen_err_tx.send(Some(msg.clone()));
                            if print_events
                                && !tui::is_fullscreen_active()
                                && let Ok(line) = serde_json::to_string(&json!({
                                    "type": "screenError",
                                    "error": msg,
                                }))
                            {
                                eprintln!("{line}");
                            }
                        }
                    }
                }
            }

            tokio::select! {
                _ = sleep(Duration::from_millis(interval_ms)) => {}
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });
}

async fn wait_for_ctrl_c(shutdown_tx: watch::Sender<bool>) {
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
    let _ = shutdown_tx.send(true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn find_matching_device_prefers_exact_name_over_prefix_substring() {
        let devices = vec![
            BridgeDeviceInfo {
                index: 0,
                name: "Lovense Lush 3".into(),
                display_name: None,
                outputs: vec!["Vibrate".into()],
                selected: false,
            },
            BridgeDeviceInfo {
                index: 1,
                name: "Lovense Lush".into(),
                display_name: None,
                outputs: vec!["Vibrate".into()],
                selected: false,
            },
        ];
        let exact = find_matching_device(&devices, Some("Lovense Lush")).unwrap();
        assert_eq!(exact.index, 1);
        assert_eq!(exact.name, "Lovense Lush");

        let sub = find_matching_device(&devices, Some("Lush 3")).unwrap();
        assert_eq!(sub.index, 0);
    }

    #[test]
    fn live_daemon_matches_config_isolates_distinct_config_files() {
        let dir = tempdir().unwrap();
        let cfg1 = dir.path().join("cfg1.toml");
        let cfg2 = dir.path().join("cfg2.toml");
        std::fs::write(&cfg1, "").unwrap();
        std::fs::write(&cfg2, "").unwrap();

        let status = json!({ "configPath": cfg1 });
        assert!(live_daemon_matches_config(&status, &cfg1));
        assert!(!live_daemon_matches_config(&status, &cfg2));
    }

    #[tokio::test]
    async fn post_live_daemon_scan_start_surfaces_http_503_error_detail() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("cfg.toml");
        // Point IntifaceBridge at an unreachable embedded config (0 transports) so /bridge/scan/start returns 503.
        let mut cfg = AppConfig {
            server_mode: ServerMode::Embedded,
            ..Default::default()
        };
        cfg.embedded.bluetooth_le = false;
        cfg.embedded.websocket_devices = false;
        cfg.embedded.simulated_device = false;
        save_config(&cfg, &cfg_path).unwrap();

        let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new_from_config(&cfg));
        let service = Arc::new(LootHapticsService::new(bridge.clone(), cfg));
        let router = build_router(HttpAppState {
            config_path: cfg_path,
            bridge,
            service,
            config_reload_tx: None,
            ui_mode: "test",
            ui_show_cb: None,
            shutdown_tx: None,
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        let err = post_live_daemon_scan_start(port).await.unwrap_err();
        assert!(
            err.to_string().contains("no transports enabled"),
            "expected actionable 503 error, got: {err}"
        );
        server_task.abort();
    }

    #[test]
    fn resolve_main_dispatch_routes_run_no_tray_and_cli_modes_correctly() {
        // `run --no-tray` must launch the Desktop App without a tray icon rather than falling into TUI.
        for desktop_by_default in [true, false] {
            let cli = Cli::try_parse_from(["pathofbuttplug2", "run", "--no-tray"]).unwrap();
            match resolve_main_dispatch(cli, desktop_by_default) {
                MainDispatch::Desktop(opts) => {
                    assert!(
                        !opts.enable_tray,
                        "expected tray disabled for `run --no-tray`"
                    );
                    assert!(!opts.minimized);
                    assert!(!opts.open_wizard);
                }
                other => panic!(
                    "expected Desktop dispatch for `run --no-tray` (desktop_by_default={desktop_by_default}), got {other:?}"
                ),
            }
        }

        // `run --minimized` and `run --gui --no-tray` route to Desktop with matching options.
        let cli = Cli::try_parse_from(["pathofbuttplug2", "run", "--minimized"]).unwrap();
        match resolve_main_dispatch(cli, false) {
            MainDispatch::Desktop(opts) => {
                assert!(opts.minimized);
                assert!(opts.enable_tray);
            }
            other => panic!("expected Desktop dispatch for `run --minimized`, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pathofbuttplug2", "run", "--gui", "--no-tray", "--screen"])
            .unwrap();
        match resolve_main_dispatch(cli, false) {
            MainDispatch::Desktop(opts) => {
                assert!(!opts.minimized);
                assert!(!opts.enable_tray);
                assert!(opts.screen);
            }
            other => panic!("expected Desktop dispatch for `run --gui --no-tray`, got {other:?}"),
        }

        // Plain `run`, `run --tui`, and `run --headless` remain in terminal/headless CLI routing.
        for args in [
            vec!["pathofbuttplug2", "run"],
            vec!["pathofbuttplug2", "run", "--tui"],
            vec!["pathofbuttplug2", "run", "--headless"],
        ] {
            let cli = Cli::try_parse_from(args.clone()).unwrap();
            match resolve_main_dispatch(cli, true) {
                MainDispatch::CliAsync {
                    command: Command::Run { .. },
                    ..
                } => {}
                other => panic!("expected CliAsync(Run) for {args:?}, got {other:?}"),
            }
        }

        // Bare invocation routes to Desktop when a display is present and falls back to Run otherwise.
        let bare = Cli::try_parse_from(["pathofbuttplug2"]).unwrap();
        assert!(matches!(
            resolve_main_dispatch(bare, true),
            MainDispatch::Desktop(DesktopRunOptions {
                minimized: false,
                enable_tray: true,
                ..
            })
        ));
        let bare = Cli::try_parse_from(["pathofbuttplug2"]).unwrap();
        assert!(matches!(
            resolve_main_dispatch(bare, false),
            MainDispatch::CliAsync {
                command: Command::Run {
                    headless: false,
                    tui: false,
                    ..
                },
                ..
            }
        ));

        // Top-level `--tui` overrides default Desktop launch.
        let tui = Cli::try_parse_from(["pathofbuttplug2", "--tui"]).unwrap();
        assert!(matches!(
            resolve_main_dispatch(tui, true),
            MainDispatch::CliAsync {
                command: Command::Tui { .. },
                ..
            }
        ));

        // `daemon start` vs `daemon start --no-tray`.
        let d_start = Cli::try_parse_from(["pathofbuttplug2", "daemon", "start"]).unwrap();
        assert!(matches!(
            resolve_main_dispatch(d_start, true),
            MainDispatch::Desktop(DesktopRunOptions {
                minimized: true,
                enable_tray: true,
                ..
            })
        ));
        let d_no_tray =
            Cli::try_parse_from(["pathofbuttplug2", "daemon", "start", "--no-tray"]).unwrap();
        assert!(matches!(
            resolve_main_dispatch(d_no_tray, true),
            MainDispatch::CliAsync {
                command: Command::Run { headless: true, .. },
                ..
            }
        ));
    }
}
