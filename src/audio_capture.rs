#[cfg(windows)]
use anyhow::Context;
#[cfg(target_os = "linux")]
use anyhow::bail;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSourceInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct AudioChunk {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureStatus {
    pub active: bool,
    pub backend: String,
    pub source: String,
    pub sample_rate: u32,
    pub last_error: Option<String>,
}

/// Enumerate available audio loopback sources and running Path of Exile 2 audio streams.
pub fn list_audio_sources() -> Vec<AudioSourceInfo> {
    #[cfg(target_os = "linux")]
    {
        linux::list_sources()
    }
    #[cfg(windows)]
    {
        windows_wasapi::list_sources()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Vec::new()
    }
}

/// Spawn a supervised cross-platform loopback capture stream sending mono f32 audio chunks
/// into `tx` until `shutdown` becomes `true`.
pub fn spawn_audio_capture(
    requested_source: String,
    preferred_sample_rate: u32,
    tx: mpsc::Sender<AudioChunk>,
    status_tx: watch::Sender<CaptureStatus>,
    shutdown: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    #[cfg(target_os = "linux")]
    {
        tokio::spawn(linux::supervised_capture(
            requested_source,
            preferred_sample_rate,
            tx,
            status_tx,
            shutdown,
        ))
    }
    #[cfg(windows)]
    {
        tokio::spawn(windows_wasapi::supervised_capture(
            requested_source,
            preferred_sample_rate,
            tx,
            status_tx,
            shutdown,
        ))
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        tokio::spawn(async move {
            let _ = (requested_source, preferred_sample_rate, tx, shutdown);
            let _ = status_tx.send(CaptureStatus {
                active: false,
                backend: "unsupported".into(),
                source: "none".into(),
                sample_rate: 48_000,
                last_error: Some("Loopback audio capture is supported on Linux and Windows.".into()),
            });
        })
    }
}

/// Decode interleaved signed 16-bit little-endian PCM bytes into mono f32 samples in [-1.0, 1.0].
#[allow(dead_code)]
pub fn decode_pcm16le_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
    let ch = channels.max(1);
    let frame_bytes = ch * 2;
    let frame_count = bytes.len() / frame_bytes;
    let mut out = Vec::with_capacity(frame_count);
    let inv = 1.0_f32 / (ch as f32 * 32768.0_f32);

    for frame in bytes.chunks_exact(frame_bytes) {
        let mut acc = 0.0_f32;
        for c in 0..ch {
            let sample = i16::from_le_bytes([frame[c * 2], frame[c * 2 + 1]]) as f32;
            acc += sample;
        }
        out.push(acc * inv);
    }
    out
}

/// Decode interleaved 32-bit little-endian IEEE float PCM bytes into mono f32 samples.
#[allow(dead_code)]
pub fn decode_f32le_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
    let ch = channels.max(1);
    let frame_bytes = ch * 4;
    let frame_count = bytes.len() / frame_bytes;
    let mut out = Vec::with_capacity(frame_count);
    let inv = 1.0_f32 / (ch as f32);

    for frame in bytes.chunks_exact(frame_bytes) {
        let mut acc = 0.0_f32;
        for c in 0..ch {
            let s = f32::from_le_bytes([
                frame[c * 4],
                frame[c * 4 + 1],
                frame[c * 4 + 2],
                frame[c * 4 + 3],
            ]);
            acc += if s.is_finite() { s } else { 0.0 };
        }
        out.push(acc * inv);
    }
    out
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::process::{Command, Stdio};
    use tokio::io::AsyncReadExt;
    use tokio::process::Command as AsyncCommand;
    use tokio::time::{Duration, sleep};

    pub fn list_sources() -> Vec<AudioSourceInfo> {
        let mut results = Vec::new();
        let default_sink = Command::new("pactl")
            .args(["get-default-sink"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

        if let Ok(output) = Command::new("pactl")
            .args(["list", "short", "sources"])
            .output()
            && output.status.success()
        {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() >= 2 {
                    let name = cols[1].trim().to_string();
                    let is_monitor = name.ends_with(".monitor");
                    let is_default = default_sink
                        .as_deref()
                        .map(|s| format!("{s}.monitor") == name)
                        .unwrap_or(false);
                    results.push(AudioSourceInfo {
                        id: cols[0].trim().to_string(),
                        name,
                        kind: if is_monitor {
                            "monitor".into()
                        } else {
                            "input".into()
                        },
                        is_default,
                    });
                }
            }
        }

        // Also detect active Path of Exile 2 PipeWire stream nodes if pw-dump is present.
        for (id, app_name) in find_pipewire_app_streams("pathofexile") {
            results.push(AudioSourceInfo {
                id: id.clone(),
                name: format!("pw-node:{id} ({app_name})"),
                kind: "poe2-app-stream".into(),
                is_default: false,
            });
        }

        results
    }

    fn find_pipewire_app_streams(query_lower: &str) -> Vec<(String, String)> {
        let Ok(output) = Command::new("pw-dump").output() else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let Ok(nodes) = serde_json::from_slice::<Vec<serde_json::Value>>(&output.stdout) else {
            return Vec::new();
        };

        let mut matches = Vec::new();
        for node in nodes {
            if node.get("type").and_then(|v| v.as_str()) != Some("PipeWire:Interface:Node") {
                continue;
            }
            let Some(props) = node.pointer("/info/props") else {
                continue;
            };
            let media_class = props
                .get("media.class")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !media_class.contains("Stream/Output/Audio") {
                continue;
            }
            let app_name = props
                .get("application.name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let bin_name = props
                .get("application.process.binary")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let node_name = props
                .get("node.name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let hay = format!("{app_name} {bin_name} {node_name}").to_lowercase();
            let normalized = hay.replace([' ', '_', '-'], "");
            if (hay.contains(query_lower)
                || normalized.contains(&query_lower.replace([' ', '_', '-'], "")))
                && let Some(id) = node.get("id").and_then(|v| v.as_u64())
            {
                let display = if !app_name.is_empty() {
                    app_name.to_string()
                } else {
                    node_name.to_string()
                };
                matches.push((id.to_string(), display));
            }
        }
        matches
    }

    fn resolve_target(requested: &str) -> (Option<String>, String) {
        let req = requested.trim();
        if req.is_empty() || req.eq_ignore_ascii_case("default") {
            return (None, "@DEFAULT_MONITOR@".into());
        }
        if req.eq_ignore_ascii_case("auto") {
            if let Some((node_id, _)) = find_pipewire_app_streams("pathofexile").into_iter().next() {
                return (Some(node_id), "@DEFAULT_MONITOR@".into());
            }
            return (None, "@DEFAULT_MONITOR@".into());
        }
        if let Some(proc_query) = req.strip_prefix("process:") {
            let q = proc_query.trim().to_lowercase();
            if !q.is_empty()
                && let Some((node_id, _)) = find_pipewire_app_streams(&q).into_iter().next()
            {
                return (Some(node_id), "@DEFAULT_MONITOR@".into());
            }
            return (None, "@DEFAULT_MONITOR@".into());
        }
        if let Some(node_id) = req.strip_prefix("pw-node:") {
            let id = node_id.split_whitespace().next().unwrap_or(node_id).trim();
            return (Some(id.to_string()), "@DEFAULT_MONITOR@".into());
        }
        (None, req.to_string())
    }

    pub async fn supervised_capture(
        requested_source: String,
        sample_rate: u32,
        tx: mpsc::Sender<AudioChunk>,
        status_tx: watch::Sender<CaptureStatus>,
        mut shutdown: watch::Receiver<bool>,
    ) {
        let mut backoff_ms = 500_u64;
        loop {
            if *shutdown.borrow() {
                break;
            }

            let (pw_node, pulse_source) = resolve_target(&requested_source);
            let res = run_once(
                pw_node.as_deref(),
                &pulse_source,
                sample_rate,
                &tx,
                &status_tx,
                &mut shutdown,
            )
            .await;

            if *shutdown.borrow() {
                break;
            }

            match res {
                Ok(()) => {
                    backoff_ms = 500;
                }
                Err(err) => {
                    let _ = status_tx.send(CaptureStatus {
                        active: false,
                        backend: "linux".into(),
                        source: pw_node.unwrap_or(pulse_source),
                        sample_rate,
                        last_error: Some(err.to_string()),
                    });
                }
            }

            tokio::select! {
                _ = sleep(Duration::from_millis(backoff_ms)) => {
                    backoff_ms = (backoff_ms * 2).min(5_000);
                }
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    }

    async fn run_once(
        pw_node: Option<&str>,
        pulse_source: &str,
        sample_rate: u32,
        tx: &mpsc::Sender<AudioChunk>,
        status_tx: &watch::Sender<CaptureStatus>,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<()> {
        let channels = 2usize;
        let mut candidates: Vec<(&str, Vec<String>, String)> = Vec::new();

        // If targeting a PipeWire application stream node directly, prefer pw-record.
        if let Some(node_id) = pw_node {
            candidates.push((
                "pw-record",
                vec![
                    "--raw".into(),
                    "--rate".into(),
                    sample_rate.to_string(),
                    "--channels".into(),
                    channels.to_string(),
                    "--format".into(),
                    "s16".into(),
                    "--target".into(),
                    node_id.to_string(),
                    "-".into(),
                ],
                format!("pw-node:{node_id}"),
            ));
        }

        candidates.push((
            "parec",
            vec![
                "-d".into(),
                pulse_source.to_string(),
                "--format=s16le".into(),
                "--rate".into(),
                sample_rate.to_string(),
                "--channels".into(),
                channels.to_string(),
                "--latency-msec=25".into(),
            ],
            pulse_source.to_string(),
        ));

        candidates.push((
            "pw-record",
            vec![
                "--raw".into(),
                "--rate".into(),
                sample_rate.to_string(),
                "--channels".into(),
                channels.to_string(),
                "--format".into(),
                "s16".into(),
                "--target".into(),
                pulse_source.to_string(),
                "-".into(),
            ],
            pulse_source.to_string(),
        ));

        let mut last_err = String::new();
        for (cmd, args, label) in candidates {
            let mut child = match AsyncCommand::new(cmd)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    last_err = format!("{cmd}: {e}");
                    continue;
                }
            };

            let Some(mut stdout) = child.stdout.take() else {
                last_err = format!("{cmd}: failed to open stdout pipe");
                continue;
            };

            let _ = status_tx.send(CaptureStatus {
                active: true,
                backend: cmd.to_string(),
                source: label.clone(),
                sample_rate,
                last_error: None,
            });

            let mut read_buf = [0u8; 4096];
            let mut pending = Vec::<u8>::with_capacity(8192);
            let frame_bytes = channels * 2;
            let mut received_any = false;

            loop {
                tokio::select! {
                    read_res = stdout.read(&mut read_buf) => {
                        match read_res {
                            Ok(0) => {
                                let status = child.wait().await.ok();
                                last_err = format!("{cmd} exited ({status:?})");
                                break;
                            }
                            Ok(n) => {
                                received_any = true;
                                pending.extend_from_slice(&read_buf[..n]);
                                let usable = pending.len() - (pending.len() % frame_bytes);
                                if usable > 0 {
                                    let mono = decode_pcm16le_to_mono(&pending[..usable], channels);
                                    pending.drain(..usable);
                                    let _ = tx.try_send(AudioChunk {
                                        sample_rate,
                                        samples: mono,
                                    });
                                }
                            }
                            Err(e) => {
                                last_err = format!("{cmd} read error: {e}");
                                break;
                            }
                        }
                    }
                    _ = shutdown.changed() => {
                        if *shutdown.borrow() {
                            let _ = child.kill().await;
                            return Ok(());
                        }
                    }
                }
            }

            if received_any {
                return Err(anyhow::anyhow!(last_err));
            }
        }

        bail!(
            "Could not start Linux audio capture (install `parec` or `pw-record`). Last error: {last_err}"
        )
    }
}

#[cfg(windows)]
mod windows_wasapi {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use sysinfo::{ProcessRefreshKind, RefreshKind, System};
    use tokio::time::{Duration, sleep};
    use wasapi::{
        AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
        initialize_mta,
    };

    const POE2_PROCESS_NAMES: &[&str] = &[
        "PathOfExileSteam.exe",
        "PathOfExile.exe",
        "PathOfExile_x64.exe",
        "PathOfExile_x64Steam.exe",
    ];

    pub fn list_sources() -> Vec<AudioSourceInfo> {
        let mut results = Vec::new();
        let _ = initialize_mta();

        if let Ok(enumerator) = DeviceEnumerator::new() {
            let default_name = enumerator
                .get_default_device(Direction::Render)
                .ok()
                .and_then(|d| d.get_friendlyname().ok());

            if let Ok(collection) = enumerator.get_device_collection(Direction::Render) {
                for (idx, item) in (&collection).into_iter().enumerate() {
                    if let Ok(dev) = item
                        && let Ok(name) = dev.get_friendlyname()
                    {
                        let is_default = default_name.as_deref() == Some(name.as_str());
                        results.push(AudioSourceInfo {
                            id: format!("wasapi:{idx}"),
                            name,
                            kind: "wasapi-loopback".into(),
                            is_default,
                        });
                    }
                }
            }
        }

        if let Some((pid, pname)) = find_process_pid(None) {
            results.push(AudioSourceInfo {
                id: format!("pid:{pid}"),
                name: format!("process:{pname} (PID {pid})"),
                kind: "poe2-process-loopback".into(),
                is_default: false,
            });
        }

        results
    }

    fn find_process_pid(custom_query: Option<&str>) -> Option<(u32, String)> {
        let refreshes = RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing());
        let system = System::new_with_specifics(refreshes).ok()?;

        for proc_info in system.processes().values() {
            let name = proc_info.name().to_string_lossy();
            let lower = name.to_lowercase();
            let matched = match custom_query {
                Some(q) => lower.contains(&q.to_lowercase()),
                None => POE2_PROCESS_NAMES
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&name)),
            };
            if matched {
                return Some((proc_info.pid().as_u32(), name.into_owned()));
            }
        }
        None
    }

    pub async fn supervised_capture(
        requested_source: String,
        sample_rate: u32,
        tx: mpsc::Sender<AudioChunk>,
        status_tx: watch::Sender<CaptureStatus>,
        mut shutdown: watch::Receiver<bool>,
    ) {
        let mut backoff_ms = 500_u64;

        loop {
            if *shutdown.borrow() {
                break;
            }

            let stop_flag = Arc::new(AtomicBool::new(false));
            let thread_stop = stop_flag.clone();
            let req = requested_source.clone();
            let tx_clone = tx.clone();
            let status_clone = status_tx.clone();

            let mut handle = tokio::task::spawn_blocking(move || {
                run_wasapi_blocking(&req, sample_rate, tx_clone, status_clone, thread_stop)
            });

            let result = tokio::select! {
                res = &mut handle => Some(res),
                _ = shutdown.changed() => {
                    stop_flag.store(true, Ordering::Relaxed);
                    let _ = handle.await;
                    None
                }
            };

            if *shutdown.borrow() {
                break;
            }

            if let Some(join_res) = result {
                match join_res {
                    Ok(Ok(())) => backoff_ms = 500,
                    Ok(Err(err)) => {
                        let _ = status_tx.send(CaptureStatus {
                            active: false,
                            backend: "wasapi".into(),
                            source: requested_source.clone(),
                            sample_rate,
                            last_error: Some(err.to_string()),
                        });
                    }
                    Err(join_err) => {
                        let _ = status_tx.send(CaptureStatus {
                            active: false,
                            backend: "wasapi".into(),
                            source: requested_source.clone(),
                            sample_rate,
                            last_error: Some(format!("WASAPI thread panicked: {join_err}")),
                        });
                    }
                }
            }

            tokio::select! {
                _ = sleep(Duration::from_millis(backoff_ms)) => {
                    backoff_ms = (backoff_ms * 2).min(5_000);
                }
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    }

    fn run_wasapi_blocking(
        requested_source: &str,
        preferred_sample_rate: u32,
        tx: mpsc::Sender<AudioChunk>,
        status_tx: watch::Sender<CaptureStatus>,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<()> {
        let _ = initialize_mta();

        let channels = 2usize;
        let sample_rate = preferred_sample_rate.max(44_100);
        let desired_format = WaveFormat::new(32, 32, SampleType::Float, sample_rate as usize, channels, None);
        let blockalign = desired_format.get_blockalign() as usize;

        let req = requested_source.trim();
        let mut selected_label = String::new();
        let mut backend_name = "wasapi-loopback".to_string();

        // Attempt per-process WASAPI Application Loopback when source is "auto" or "process:<name>".
        let mut maybe_client: Option<AudioClient> = None;
        if req.eq_ignore_ascii_case("auto") || req.starts_with("process:") {
            let query = req.strip_prefix("process:").map(str::trim).filter(|s| !s.is_empty());
            if let Some((pid, pname)) = find_process_pid(query)
                && let Ok(mut app_client) = AudioClient::new_application_loopback_client(pid, true)
            {
                let mode = StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: 0,
                };
                if app_client
                    .initialize_client(&desired_format, Direction::Capture, mode, None)
                    .is_ok()
                {
                    backend_name = "wasapi-process-loopback".into();
                    selected_label = format!("process:{pname} (PID {pid})");
                    maybe_client = Some(app_client);
                }
            }
        }

        // Fall back to standard WASAPI render-device loopback (captures system output audio).
        let audio_client = match maybe_client {
            Some(c) => c,
            None => {
                let enumerator = DeviceEnumerator::new().context("Failed to create WASAPI DeviceEnumerator")?;
                let device = if !req.is_empty()
                    && !req.eq_ignore_ascii_case("auto")
                    && !req.eq_ignore_ascii_case("default")
                    && !req.starts_with("process:")
                {
                    let req_lower = req.to_lowercase();
                    let collection = enumerator
                        .get_device_collection(Direction::Render)
                        .context("Failed to list WASAPI output devices")?;
                    let mut found = None;
                    for item in &collection {
                        if let Ok(dev) = item
                            && let Ok(name) = dev.get_friendlyname()
                            && name.to_lowercase().contains(&req_lower)
                        {
                            found = Some(dev);
                            break;
                        }
                    }
                    found.context(format!("No Windows output audio device matching '{req}'"))?
                } else {
                    enumerator
                        .get_default_device(Direction::Render)
                        .context("Failed to get default Windows playback device for WASAPI loopback")?
                };

                selected_label = device
                    .get_friendlyname()
                    .unwrap_or_else(|_| "Default Render Device".into());

                let mut client = device
                    .get_iaudioclient()
                    .context("Failed to activate WASAPI IAudioClient")?;
                let (_def_time, min_time) = client.get_device_period().unwrap_or((100_000, 100_000));
                let mode = StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: min_time,
                };
                // Opening a Direction::Render device with Direction::Capture activates WASAPI Loopback!
                client
                    .initialize_client(&desired_format, Direction::Capture, mode, None)
                    .context("Failed to initialize WASAPI loopback client")?;
                client
            }
        };

        let h_event = audio_client
            .set_get_eventhandle()
            .context("Failed to attach WASAPI event handle")?;
        let capture_client = audio_client
            .get_audiocaptureclient()
            .context("Failed to acquire WASAPI capture client")?;
        audio_client
            .start_stream()
            .context("Failed to start WASAPI loopback stream")?;

        let _ = status_tx.send(CaptureStatus {
            active: true,
            backend: backend_name,
            source: selected_label,
            sample_rate,
            last_error: None,
        });

        let mut sample_queue = VecDeque::<u8>::with_capacity(blockalign * 4096);
        let silence_chunk_len = (sample_rate as usize) / 20; // 50 ms silence on idle loopback timeout

        while !stop_flag.load(Ordering::Relaxed) {
            // Wait up to 50 ms for audio buffer event.
            // On Windows WASAPI loopback, timeouts are completely normal whenever the system is silent!
            match h_event.wait_for_event(50) {
                Ok(()) => {
                    loop {
                        let next = capture_client.get_next_packet_size().unwrap_or(None).unwrap_or(0);
                        if next == 0 {
                            break;
                        }
                        capture_client
                            .read_from_device_to_deque(&mut sample_queue)
                            .context("WASAPI loopback read failed")?;
                    }

                    let usable = sample_queue.len() - (sample_queue.len() % blockalign);
                    if usable > 0 {
                        let bytes: Vec<u8> = sample_queue.drain(..usable).collect();
                        let mono = decode_f32le_to_mono(&bytes, channels);
                        let _ = tx.try_send(AudioChunk {
                            sample_rate,
                            samples: mono,
                        });
                    }
                }
                Err(_) => {
                    // Push silence so DSP virtual clock advances and expires stale partial patterns cleanly.
                    let _ = tx.try_send(AudioChunk {
                        sample_rate,
                        samples: vec![0.0_f32; silence_chunk_len],
                    });
                }
            }
        }

        let _ = audio_client.stop_stream();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pcm16le_stereo_to_mono_correctly() {
        // Frame 1: L = +16384 (+0.5), R = +16384 (+0.5) => mono = +0.5
        // Frame 2: L = -32768 (-1.0), R = +32768? (0)   => mono = -0.5
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&16384_i16.to_le_bytes());
        bytes.extend_from_slice(&16384_i16.to_le_bytes());
        bytes.extend_from_slice(&(-32768_i16).to_le_bytes());
        bytes.extend_from_slice(&0_i16.to_le_bytes());

        let mono = decode_pcm16le_to_mono(&bytes, 2);
        assert_eq!(mono.len(), 2);
        assert!((mono[0] - 0.5).abs() < 1e-4);
        assert!((mono[1] - (-0.5)).abs() < 1e-4);
    }

    #[test]
    fn decodes_f32le_stereo_to_mono_and_sanitizes_nan() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0.4_f32.to_le_bytes());
        bytes.extend_from_slice(&0.8_f32.to_le_bytes());
        bytes.extend_from_slice(&f32::NAN.to_le_bytes());
        bytes.extend_from_slice(&0.5_f32.to_le_bytes());

        let mono = decode_f32le_to_mono(&bytes, 2);
        assert_eq!(mono.len(), 2);
        assert!((mono[0] - 0.6).abs() < 1e-5);
        assert!((mono[1] - 0.25).abs() < 1e-5);
    }
}
