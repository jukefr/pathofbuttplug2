mod audio_capture;
mod cli;
mod config;
mod dsp;
mod filter;
mod http;
mod intiface;
mod log_watcher;
mod screen;
mod service;
mod sounds;
mod theme;
mod tui;
mod updater;

use crate::audio_capture::{AudioChunk, CaptureStatus, list_audio_sources, spawn_audio_capture};
use crate::cli::{Cli, Command, DetectMode, print_completions};
use crate::config::{AppConfig, SoundMode, load_config};
use crate::dsp::{SignalTelemetry, TonePatternDetector};
use crate::filter::{
    FilterMode, discover_poe2_filter_dirs, render_poe2_filter_snippet, write_filter_file,
};
use crate::http::{HttpAppState, build_router};
use crate::intiface::{HapticBridge, IntifaceBridge, spawn_reconnect_supervisor};
use crate::log_watcher::{discover_client_log_paths, resolve_client_log_path, run_log_watcher};
use crate::screen::{ScreenColorDetector, capture_screen_rgb24};
use crate::service::{LootEvent, LootHapticsService};
use crate::sounds::{decode_audio_to_mono_f32, embed_watermark, write_sound_pack};
use anyhow::{Context, Result, bail};
use clap::Parser;
use serde_json::json;
use std::io::{IsTerminal, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tokio::time::{Duration, sleep};

#[tokio::main]
async fn main() {
    if let Err(err) = run_main().await {
        if !tui::is_fullscreen_active() {
            eprintln!("error: {err:#}");
        }
        std::process::exit(1);
    }
}

async fn run_main() -> Result<()> {
    updater::cleanup_old_update_backups();
    let cli = Cli::parse();

    if cli.update {
        return handle_update(false).await;
    }

    let config_path = cli.resolved_config_path();
    let command = cli.command.unwrap_or(Command::Run {
        headless: false,
        no_http: false,
        port: None,
        audio_source: None,
        log_path: None,
        screen: false,
    });

    match command {
        Command::Completions { shell } => {
            print_completions(shell);
            Ok(())
        }
        Command::Update { check } => handle_update(check).await,
        Command::Devices => {
            let audio_sources = list_audio_sources();
            let client_logs = discover_client_log_paths();
            let filter_dirs = discover_poe2_filter_dirs();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "platform": std::env::consts::OS,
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
            let config = load_config(&config_path)?;
            let sound_mode: SoundMode = mode.into();
            let (manifest, files) = write_sound_pack(&config, &out_dir, sample_rate, sound_mode)?;
            let mut installed_dirs = Vec::new();
            if install_poe2 {
                let dirs = discover_poe2_filter_dirs();
                if dirs.is_empty() {
                    bail!(
                        "Could not auto-detect Path of Exile 2 filter directory. Generated WAV cues are in {} — copy them into your PoE2 filter folder manually.",
                        out_dir.display()
                    );
                }
                let clean_sub = sound_subdir.trim().replace('\\', "/");
                let clean_sub = clean_sub.trim_matches('/');
                for dir in dirs {
                    let target = if clean_sub.is_empty() {
                        dir
                    } else {
                        dir.join(clean_sub)
                    };
                    write_sound_pack(&config, &target, sample_rate, sound_mode)?;
                    installed_dirs.push(target);
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "outDir": out_dir,
                    "installedPoe2Dirs": installed_dirs,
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
            let config = load_config(&config_path)?;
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
        } => {
            let config = load_config(&config_path)?;
            let filter_mode: FilterMode = mode.into();
            if install_poe2 {
                let dirs = discover_poe2_filter_dirs();
                if dirs.is_empty() {
                    bail!(
                        "Could not auto-detect Path of Exile 2 filter directory. Pass `--out <path>` instead."
                    );
                }
                // Match `sounds --install-poe2` default subfolder (`pob2`) unless caller overrode it.
                let effective_subdir = sound_subdir.as_deref().or(Some("pob2"));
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
        Command::TestAudio {
            file,
            noise_amplitude,
            trace,
        } => {
            let config = load_config(&config_path)?;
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
            let config = load_config(&config_path)?;
            // If a local `serve` or `run` instance is listening, return its live status!
            let live_url = format!("http://127.0.0.1:{}/status", config.http_port);
            if let Ok(client) = reqwest::Client::builder()
                .timeout(Duration::from_millis(400))
                .build()
                && let Ok(resp) = client.get(&live_url).send().await
                && resp.status().is_success()
                && let Ok(mut live_json) = resp.json::<serde_json::Value>().await
            {
                if let Some(obj) = live_json.as_object_mut() {
                    obj.insert("live".into(), json!(true));
                }
                println!("{}", serde_json::to_string_pretty(&live_json)?);
                return Ok(());
            }

            let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new(
                config.intiface_url.clone(),
                config.device_name.clone(),
            ));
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
            let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new(
                config.intiface_url.clone(),
                config.device_name.clone(),
            ));
            let service = LootHapticsService::new(bridge.clone(), config);
            let result = service
                .trigger(LootEvent {
                    tier: chosen,
                    label,
                    source: source.or_else(|| Some("cli".into())),
                    confidence: None,
                })
                .await;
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
            let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new(
                config.intiface_url.clone(),
                config.device_name.clone(),
            ));
            let service = Arc::new(LootHapticsService::new(bridge.clone(), config.clone()));
            let (shutdown_tx, shutdown_rx) = watch::channel(false);

            let _reconnect = spawn_reconnect_supervisor(bridge.clone(), shutdown_rx.clone());

            let router = build_router(HttpAppState {
                config_path: config_path.clone(),
                bridge: bridge.clone(),
                service: service.clone(),
            });
            let addr = SocketAddr::from(([127, 0, 0, 1], listen_port));
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("Failed to bind HTTP server on {addr}"))?;
            println!("poe2-buttplug listening on http://{addr}");
            println!("Intiface: {}", config.intiface_url);

            axum::serve(listener, router)
                .with_graceful_shutdown(wait_for_ctrl_c(shutdown_tx))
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
            no_http,
            port,
            audio_source,
            log_path,
            screen,
        } => {
            let mut config = load_config(&config_path)?;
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
            let use_tui =
                !headless && std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
            run_unified(config_path, config, listen_port, use_tui).await
        }
    }
}

async fn handle_update(check_only: bool) -> Result<()> {
    let Some(info) = updater::check_for_update().await? else {
        println!(
            "poe2-buttplug v{} is already up to date.",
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
    Ok(())
}

async fn run_detect_headless(
    config: AppConfig,
    mode: DetectMode,
    trace: bool,
    dry_run: bool,
) -> Result<()> {
    let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new(
        config.intiface_url.clone(),
        config.device_name.clone(),
    ));
    let service = Arc::new(LootHapticsService::new(bridge.clone(), config.clone()));
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    if !dry_run {
        let _reconnect = spawn_reconnect_supervisor(bridge.clone(), shutdown_rx.clone());
    }

    let enable_audio = matches!(mode, DetectMode::Audio | DetectMode::All);
    let enable_log = matches!(mode, DetectMode::Log | DetectMode::All);
    let enable_screen = matches!(mode, DetectMode::Screen | DetectMode::All);

    let (capture_status_tx, _capture_status_rx) = watch::channel(CaptureStatus {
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
) -> Result<()> {
    let bridge: Arc<dyn HapticBridge> = Arc::new(IntifaceBridge::new(
        config.intiface_url.clone(),
        config.device_name.clone(),
    ));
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
            shutdown_tx,
        )
        .await
    } else {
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
        wait_for_ctrl_c(shutdown_tx).await;
        let _ = service.emergency_stop().await;
        let _ = bridge.disconnect().await;
        Ok(())
    }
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

                    if next.audio != cur.audio {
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

                    if next.screen != cur.screen {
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
                let capture = tokio::task::spawn_blocking(capture_screen_rgb24).await;
                match capture {
                    Ok(Ok((w, h, rgb))) => {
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
                    Ok(Err(err)) => {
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
                    Err(join_err) => {
                        let msg = format!("screen capture worker failed: {join_err}");
                        if last_reported_err.as_deref() != Some(msg.as_str()) {
                            last_reported_err = Some(msg.clone());
                            let _ = screen_err_tx.send(Some(msg));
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
