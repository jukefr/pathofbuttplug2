#[cfg(windows)]
use anyhow::Context;
use anyhow::Result;
#[cfg(target_os = "linux")]
use anyhow::bail;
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
                last_error: Some(
                    "Loopback audio capture is supported on Linux and Windows.".into(),
                ),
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

/// Decode interleaved signed 24-bit little-endian PCM bytes into mono f32 samples.
#[allow(dead_code)]
pub fn decode_pcm24le_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
    let ch = channels.max(1);
    let frame_bytes = ch * 3;
    let frame_count = bytes.len() / frame_bytes;
    let mut out = Vec::with_capacity(frame_count);
    let inv = 1.0_f32 / (ch as f32 * 8_388_608.0_f32);

    for frame in bytes.chunks_exact(frame_bytes) {
        let mut acc = 0.0_f32;
        for c in 0..ch {
            let b0 = frame[c * 3] as i32;
            let b1 = (frame[c * 3 + 1] as i32) << 8;
            let b2 = (frame[c * 3 + 2] as i32) << 16;
            // Sign-extend 24-bit integer to 32-bit.
            let sample = ((b0 | b1 | b2) << 8) >> 8;
            acc += sample as f32;
        }
        out.push(acc * inv);
    }
    out
}

/// Decode interleaved signed 32-bit little-endian PCM bytes into mono f32 samples.
#[allow(dead_code)]
pub fn decode_pcm32le_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
    let ch = channels.max(1);
    let frame_bytes = ch * 4;
    let frame_count = bytes.len() / frame_bytes;
    let mut out = Vec::with_capacity(frame_count);
    let inv = 1.0_f32 / (ch as f32 * 2_147_483_648.0_f32);

    for frame in bytes.chunks_exact(frame_bytes) {
        let mut acc = 0.0_f32;
        for c in 0..ch {
            let sample = i32::from_le_bytes([
                frame[c * 4],
                frame[c * 4 + 1],
                frame[c * 4 + 2],
                frame[c * 4 + 3],
            ]) as f32;
            acc += sample;
        }
        out.push(acc * inv);
    }
    out
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum WindowsSourceTarget {
    Auto,
    Default,
    ProcessName(String),
    ProcessId(u32),
    WasapiIndex(usize),
    DeviceName(String),
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_windows_source_target(requested: &str) -> WindowsSourceTarget {
    let req = requested.trim();
    if req.is_empty() || req.eq_ignore_ascii_case("default") {
        return WindowsSourceTarget::Default;
    }
    if req.eq_ignore_ascii_case("auto") {
        return WindowsSourceTarget::Auto;
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(req, "pid:")
        && let Ok(pid) = rest.trim().parse::<u32>()
        && pid > 0
    {
        return WindowsSourceTarget::ProcessId(pid);
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(req, "wasapi:")
        && let Ok(idx) = rest.trim().parse::<usize>()
    {
        return WindowsSourceTarget::WasapiIndex(idx);
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(req, "process:") {
        let mut clean = rest.trim();
        // Strip display suffix like " (PID 1234)" emitted by `poe2-buttplug devices`.
        if let Some(pos) = clean.to_ascii_lowercase().rfind(" (pid ") {
            clean = clean[..pos].trim();
        }
        if clean.is_empty() {
            return WindowsSourceTarget::Auto;
        }
        return WindowsSourceTarget::ProcessName(clean.to_string());
    }
    WindowsSourceTarget::DeviceName(req.to_string())
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LivenessAction {
    Continue,
    Reattach,
}

#[cfg_attr(not(windows), allow(dead_code))]
struct CaptureLivenessMonitor {
    interval: std::time::Duration,
    last_checked: std::time::Instant,
    watched_process: Option<(u32, Option<String>)>,
    tracked_default_device_id: Option<String>,
    awaiting_process_attach: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl CaptureLivenessMonitor {
    fn new(
        interval: std::time::Duration,
        now: std::time::Instant,
        watched_process: Option<(u32, Option<String>)>,
        tracked_default_device_id: Option<String>,
        awaiting_process_attach: bool,
    ) -> Self {
        Self {
            interval,
            last_checked: now,
            watched_process,
            tracked_default_device_id,
            awaiting_process_attach,
        }
    }

    fn poll<F, G, H>(
        &mut self,
        now: std::time::Instant,
        is_process_alive: F,
        current_default_device_id: G,
        find_pending_process: H,
    ) -> LivenessAction
    where
        F: FnOnce(u32, Option<&str>) -> bool,
        G: FnOnce() -> Option<String>,
        H: FnOnce() -> Option<u32>,
    {
        if self.watched_process.is_none()
            && self.tracked_default_device_id.is_none()
            && !self.awaiting_process_attach
        {
            return LivenessAction::Continue;
        }
        if now.saturating_duration_since(self.last_checked) < self.interval {
            return LivenessAction::Continue;
        }
        self.last_checked = now;

        if let Some((pid, ref expected_name)) = self.watched_process
            && !is_process_alive(pid, expected_name.as_deref())
        {
            return LivenessAction::Reattach;
        }
        if let Some(ref old_id) = self.tracked_default_device_id
            && let Some(cur_id) = current_default_device_id()
            && &cur_id != old_id
        {
            return LivenessAction::Reattach;
        }
        if self.watched_process.is_none()
            && self.awaiting_process_attach
            && find_pending_process().is_some()
        {
            return LivenessAction::Reattach;
        }
        LivenessAction::Continue
    }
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
            if let Some((node_id, _)) = find_pipewire_app_streams("pathofexile").into_iter().next()
            {
                return (Some(node_id), "@DEFAULT_MONITOR@".into());
            }
            return (None, "@DEFAULT_MONITOR@".into());
        }
        if let Some(proc_query) = strip_prefix_ignore_ascii_case(req, "process:") {
            let q = proc_query.trim().to_lowercase();
            if !q.is_empty()
                && let Some((node_id, _)) = find_pipewire_app_streams(&q).into_iter().next()
            {
                return (Some(node_id), "@DEFAULT_MONITOR@".into());
            }
            return (None, "@DEFAULT_MONITOR@".into());
        }
        if let Some(node_id) = strip_prefix_ignore_ascii_case(req, "pw-node:") {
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

    pub(crate) fn build_pw_record_args(
        target: Option<&str>,
        sample_rate: u32,
        channels: usize,
    ) -> Vec<String> {
        let mut args = vec![
            "--raw".into(),
            "--rate".into(),
            sample_rate.to_string(),
            "--channels".into(),
            channels.to_string(),
            "--format".into(),
            "s16".into(),
            "--latency".into(),
            "25ms".into(),
            "-P".into(),
            "stream.capture.sink=true".into(),
        ];
        if let Some(t) = target {
            let clean = t.trim().strip_suffix(".monitor").unwrap_or(t.trim());
            if !clean.is_empty() && clean != "@DEFAULT_MONITOR@" {
                args.push("--target".into());
                args.push(clean.to_string());
            }
        }
        args.push("-".into());
        args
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

        // If targeting a PipeWire application stream node directly, prefer pw-record with sink capture.
        if let Some(node_id) = pw_node {
            candidates.push((
                "pw-record",
                build_pw_record_args(Some(node_id), sample_rate, channels),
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

        // Pure PipeWire fallback (when `parec` is unavailable): never pass PulseAudio's
        // `@DEFAULT_MONITOR@` string to `pw-record`; use `-P stream.capture.sink=true` instead.
        let pw_fallback_target = if pulse_source == "@DEFAULT_MONITOR@" {
            None
        } else {
            Some(pulse_source)
        };
        candidates.push((
            "pw-record",
            build_pw_record_args(pw_fallback_target, sample_rate, channels),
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
    use anyhow::bail;
    use std::collections::{HashSet, VecDeque};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System};
    use tokio::time::{Duration, sleep};
    use wasapi::{
        AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
        initialize_mta,
    };

    #[derive(Debug, Clone, Copy)]
    enum CapturedFormat {
        Float32,
        Int16,
        Int24,
        Int32,
    }

    fn is_poe2_exe(name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        lower.starts_with("pathofexile") && lower.ends_with(".exe")
    }

    pub(super) fn is_process_alive(pid: u32, expected_name: Option<&str>) -> bool {
        let refreshes = RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing());
        let Ok(system) = System::new_with_specifics(refreshes) else {
            return true;
        };
        let Some(proc_info) = system.process(Pid::from_u32(pid)) else {
            return false;
        };
        match expected_name {
            Some(expected) => proc_info
                .name()
                .to_string_lossy()
                .eq_ignore_ascii_case(expected),
            None => true,
        }
    }

    fn find_process_name_by_pid(pid: u32) -> Option<String> {
        let refreshes = RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing());
        let system = System::new_with_specifics(refreshes).ok()?;
        system
            .process(Pid::from_u32(pid))
            .map(|p| p.name().to_string_lossy().into_owned())
    }

    fn current_default_render_device_id() -> Option<String> {
        let enumerator = DeviceEnumerator::new().ok()?;
        let dev = enumerator.get_default_device(Direction::Render).ok()?;
        dev.get_id().ok()
    }

    pub fn list_sources() -> Vec<AudioSourceInfo> {
        let mut results = Vec::new();
        let _ = initialize_mta();

        if let Ok(enumerator) = DeviceEnumerator::new() {
            let default_id = enumerator
                .get_default_device(Direction::Render)
                .ok()
                .and_then(|d| d.get_id().ok());

            if let Ok(collection) = enumerator.get_device_collection(Direction::Render) {
                for (idx, item) in (&collection).into_iter().enumerate() {
                    if let Ok(dev) = item
                        && let Ok(name) = dev.get_friendlyname()
                    {
                        let dev_id = dev.get_id().ok();
                        let is_default = default_id.is_some() && dev_id == default_id;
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

        if let Some((pid, pname)) = find_process_pid(None, None) {
            results.push(AudioSourceInfo {
                id: format!("pid:{pid}"),
                name: format!("process:{pname} (PID {pid})"),
                kind: "poe2-process-loopback".into(),
                is_default: false,
            });
        }

        results
    }

    fn find_process_pid(
        custom_query: Option<&str>,
        skip_pids: Option<&HashSet<u32>>,
    ) -> Option<(u32, String)> {
        let refreshes = RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing());
        let system = System::new_with_specifics(refreshes).ok()?;
        let query_lower = custom_query.map(str::to_lowercase);

        for proc_info in system.processes().values() {
            let pid = proc_info.pid().as_u32();
            if skip_pids.is_some_and(|skip| skip.contains(&pid)) {
                continue;
            }
            let name = proc_info.name().to_string_lossy();
            let matched = match &query_lower {
                Some(q) => name.to_lowercase().contains(q),
                None => is_poe2_exe(&name),
            };
            if matched {
                return Some((pid, name.into_owned()));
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
        // Track PIDs where per-process WASAPI loopback activation failed (e.g. older Windows 10)
        // so fallback mode does not thrash re-attaching every 2 seconds.
        let failed_process_pids = Arc::new(Mutex::new(HashSet::<u32>::new()));

        loop {
            if *shutdown.borrow() {
                break;
            }

            let stop_flag = Arc::new(AtomicBool::new(false));
            let thread_stop = stop_flag.clone();
            let req = requested_source.clone();
            let tx_clone = tx.clone();
            let status_clone = status_tx.clone();
            let failed_pids_clone = failed_process_pids.clone();

            let mut handle = tokio::task::spawn_blocking(move || {
                run_wasapi_blocking(
                    &req,
                    sample_rate,
                    tx_clone,
                    status_clone,
                    thread_stop,
                    failed_pids_clone,
                )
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

    fn decode_captured(bytes: &[u8], channels: usize, fmt: CapturedFormat) -> Vec<f32> {
        match fmt {
            CapturedFormat::Float32 => decode_f32le_to_mono(bytes, channels),
            CapturedFormat::Int16 => decode_pcm16le_to_mono(bytes, channels),
            CapturedFormat::Int24 => decode_pcm24le_to_mono(bytes, channels),
            CapturedFormat::Int32 => decode_pcm32le_to_mono(bytes, channels),
        }
    }

    fn try_init_process_loopback(pid: u32, desired_format: &WaveFormat) -> Result<AudioClient> {
        let mut app_client = AudioClient::new_application_loopback_client(pid, true)
            .with_context(|| format!("Failed to activate WASAPI process loopback for PID {pid}"))?;
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        };
        app_client
            .initialize_client(desired_format, Direction::Capture, mode, None)
            .with_context(|| {
                format!("Failed to initialize WASAPI process loopback for PID {pid}")
            })?;
        Ok(app_client)
    }

    fn run_wasapi_blocking(
        requested_source: &str,
        preferred_sample_rate: u32,
        tx: mpsc::Sender<AudioChunk>,
        status_tx: watch::Sender<CaptureStatus>,
        stop_flag: Arc<AtomicBool>,
        failed_process_pids: Arc<Mutex<HashSet<u32>>>,
    ) -> Result<()> {
        let _ = initialize_mta();

        let mut channels = 2usize;
        let mut sample_rate = preferred_sample_rate.max(44_100);
        let desired_format = WaveFormat::new(
            32,
            32,
            SampleType::Float,
            sample_rate as usize,
            channels,
            None,
        );
        let mut blockalign = desired_format.get_blockalign() as usize;
        let mut captured_fmt = CapturedFormat::Float32;

        let target = parse_windows_source_target(requested_source);
        let mut selected_label = String::new();
        let mut backend_name = "wasapi-loopback".to_string();
        let mut watched_process: Option<(u32, Option<String>)> = None;
        let mut tracked_default_device_id: Option<String> = None;
        let mut use_event_mode = false;

        // Attempt per-process WASAPI Application Loopback when targeting Auto, ProcessName, or ProcessId.
        let mut maybe_client: Option<AudioClient> = None;
        let pending_process_query: Option<Option<String>> = match &target {
            WindowsSourceTarget::Auto => Some(None),
            WindowsSourceTarget::ProcessName(q) => Some(Some(q.clone())),
            _ => None,
        };

        match &target {
            WindowsSourceTarget::ProcessId(pid) => {
                let Some(pname) = find_process_name_by_pid(*pid) else {
                    bail!("Windows process PID {pid} is not running");
                };
                let app_client = try_init_process_loopback(*pid, &desired_format)?;
                backend_name = "wasapi-process-loopback".into();
                selected_label = format!("process:{pname} (PID {pid})");
                watched_process = Some((*pid, Some(pname)));
                use_event_mode = true;
                maybe_client = Some(app_client);
            }
            WindowsSourceTarget::Auto | WindowsSourceTarget::ProcessName(_) => {
                let query = match &target {
                    WindowsSourceTarget::ProcessName(q) => Some(q.as_str()),
                    _ => None,
                };
                let skip_snapshot = failed_process_pids
                    .lock()
                    .ok()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                if let Some((pid, pname)) = find_process_pid(query, Some(&skip_snapshot)) {
                    match try_init_process_loopback(pid, &desired_format) {
                        Ok(app_client) => {
                            backend_name = "wasapi-process-loopback".into();
                            selected_label = format!("process:{pname} (PID {pid})");
                            watched_process = Some((pid, Some(pname)));
                            use_event_mode = true;
                            maybe_client = Some(app_client);
                        }
                        Err(_) => {
                            if let Ok(mut failed) = failed_process_pids.lock() {
                                if failed.len() > 64 {
                                    failed.clear();
                                }
                                failed.insert(pid);
                            }
                        }
                    }
                }
            }
            WindowsSourceTarget::Default
            | WindowsSourceTarget::WasapiIndex(_)
            | WindowsSourceTarget::DeviceName(_) => {}
        }

        // Fall back to standard WASAPI render-device loopback (captures system output audio).
        // Uses PollingShared (immune to EVENTCALLBACK + LOOPBACK driver E_INVALIDARG / silent-event bugs)
        // with automatic fallback to the device's native mix format if autoconvert is rejected.
        let audio_client = match maybe_client {
            Some(c) => c,
            None => {
                let enumerator =
                    DeviceEnumerator::new().context("Failed to create WASAPI DeviceEnumerator")?;

                let device = match &target {
                    WindowsSourceTarget::WasapiIndex(idx) => {
                        let idx_u32 = u32::try_from(*idx).with_context(|| {
                            format!("Invalid Windows audio device index wasapi:{idx}")
                        })?;
                        let collection = enumerator
                            .get_device_collection(Direction::Render)
                            .context("Failed to list WASAPI output devices")?;
                        collection.get_device_at_index(idx_u32).with_context(|| {
                            format!("No Windows output audio device at index wasapi:{idx}")
                        })?
                    }
                    WindowsSourceTarget::DeviceName(req_name) => {
                        let req_lower = req_name.to_lowercase();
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
                        found.with_context(|| {
                            format!("No Windows output audio device matching '{req_name}'")
                        })?
                    }
                    WindowsSourceTarget::Auto
                    | WindowsSourceTarget::Default
                    | WindowsSourceTarget::ProcessName(_)
                    | WindowsSourceTarget::ProcessId(_) => {
                        let dev = enumerator.get_default_device(Direction::Render).context(
                            "Failed to get default Windows playback device for WASAPI loopback",
                        )?;
                        tracked_default_device_id = dev.get_id().ok();
                        dev
                    }
                };

                selected_label = device
                    .get_friendlyname()
                    .unwrap_or_else(|_| "Default Render Device".into());

                let mut client = device
                    .get_iaudioclient()
                    .context("Failed to activate WASAPI IAudioClient")?;
                let (def_time, _min_time) =
                    client.get_device_period().unwrap_or((100_000, 100_000));
                let buf_hns = def_time.max(100_000) * 2;
                let auto_mode = StreamMode::PollingShared {
                    autoconvert: true,
                    buffer_duration_hns: buf_hns,
                };

                if client
                    .initialize_client(&desired_format, Direction::Capture, auto_mode, None)
                    .is_ok()
                {
                    client
                } else {
                    // Fallback: re-activate and capture using the endpoint's exact native mix format
                    // (handles surround 5.1/7.1, 44.1/96/192 kHz, or drivers rejecting AUTOCONVERTPCM).
                    let mut native_client = device.get_iaudioclient().context(
                        "Failed to re-activate WASAPI IAudioClient for mixformat fallback",
                    )?;
                    let mix = native_client
                        .get_mixformat()
                        .context("Failed to query WASAPI native mix format")?;
                    sample_rate = mix.get_samplespersec();
                    channels = (mix.get_nchannels() as usize).max(1);
                    blockalign = (mix.get_blockalign() as usize).max(channels * 2);
                    captured_fmt = match (mix.get_subformat().ok(), mix.get_bitspersample()) {
                        (Some(SampleType::Float), _) => CapturedFormat::Float32,
                        (_, 16) => CapturedFormat::Int16,
                        (_, 24) => CapturedFormat::Int24,
                        (_, 32) => CapturedFormat::Int32,
                        _ => CapturedFormat::Float32,
                    };
                    let native_mode = StreamMode::PollingShared {
                        autoconvert: false,
                        buffer_duration_hns: buf_hns,
                    };
                    native_client
                        .initialize_client(&mix, Direction::Capture, native_mode, None)
                        .context(
                            "Failed to initialize WASAPI loopback client with native mix format",
                        )?;
                    native_client
                }
            }
        };

        let maybe_event = if use_event_mode {
            Some(
                audio_client
                    .set_get_eventhandle()
                    .context("Failed to attach WASAPI event handle")?,
            )
        } else {
            None
        };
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

        const LIVENESS_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);
        const MAX_PACKETS_PER_TICK: usize = 64;
        let mut sample_queue = VecDeque::<u8>::with_capacity(blockalign * 4096);
        let mut idle_ms: u64 = 0;
        let awaiting_process_attach = watched_process.is_none() && pending_process_query.is_some();
        let mut liveness = CaptureLivenessMonitor::new(
            LIVENESS_CHECK_INTERVAL,
            std::time::Instant::now(),
            watched_process,
            tracked_default_device_id,
            awaiting_process_attach,
        );

        while !stop_flag.load(Ordering::Relaxed) {
            let step_ms: u64 = if let Some(ref h_event) = maybe_event {
                match h_event.wait_for_event(50) {
                    Ok(()) => 0,
                    Err(_) => 50,
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(12));
                12
            };

            let mut read_any_packet = false;
            for _ in 0..MAX_PACKETS_PER_TICK {
                if stop_flag.load(Ordering::Relaxed) {
                    break;
                }
                let next = capture_client
                    .get_next_packet_size()
                    .context("WASAPI get_next_packet_size failed")?
                    .unwrap_or(0);
                if next == 0 {
                    break;
                }
                let before_len = sample_queue.len();
                capture_client
                    .read_from_device_to_deque(&mut sample_queue)
                    .context("WASAPI loopback read failed")?;
                if sample_queue.len() == before_len {
                    // Guard against WASAPI returning 0 frames while next > 0.
                    break;
                }
                read_any_packet = true;
            }

            let usable = sample_queue.len() - (sample_queue.len() % blockalign);
            if usable > 0 {
                idle_ms = 0;
                let bytes: Vec<u8> = sample_queue.drain(..usable).collect();
                let mono = decode_captured(&bytes, channels, captured_fmt);
                let _ = tx.try_send(AudioChunk {
                    sample_rate,
                    samples: mono,
                });
            } else if !read_any_packet {
                idle_ms += step_ms.max(12);

                // Push 50 ms of silence when idle so DSP virtual clock advances and expires stale sequences.
                if idle_ms >= 50 {
                    let silence_len = ((sample_rate as u64 * idle_ms) / 1000) as usize;
                    idle_ms = 0;
                    if silence_len > 0 {
                        let _ = tx.try_send(AudioChunk {
                            sample_rate,
                            samples: vec![0.0_f32; silence_len],
                        });
                    }
                }
            }

            // Periodically check on wall-clock time (regardless of whether packets are arriving)
            // if a watched PoE2 PID exited, the Windows default render device changed, or a
            // requested process launched while running on fallback loopback.
            if !stop_flag.load(Ordering::Relaxed)
                && liveness.poll(
                    std::time::Instant::now(),
                    is_process_alive,
                    current_default_render_device_id,
                    || {
                        let query = pending_process_query.as_ref()?.as_deref();
                        let skip_snapshot = failed_process_pids
                            .lock()
                            .ok()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        find_process_pid(query, Some(&skip_snapshot)).map(|(pid, _)| pid)
                    },
                ) == LivenessAction::Reattach
            {
                let _ = audio_client.stop_stream();
                return Ok(());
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

    #[test]
    fn decodes_pcm24le_and_pcm32le_multichannel_to_mono() {
        // 24-bit stereo: L = +4194304 (+0.5), R = +4194304 (+0.5) => +0.5
        //                L = -8388608 (-1.0), R = 0 => -0.5
        let bytes24 = [
            0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00,
        ];
        let mono24 = decode_pcm24le_to_mono(&bytes24, 2);
        assert_eq!(mono24.len(), 2);
        assert!((mono24[0] - 0.5).abs() < 1e-4);
        assert!((mono24[1] - (-0.5)).abs() < 1e-4);

        // 32-bit 4-channel: [0.5, 0.5, 0.5, 0.5] => 0.5
        let half = (1_i32 << 30).to_le_bytes();
        let mut bytes32 = Vec::new();
        for _ in 0..4 {
            bytes32.extend_from_slice(&half);
        }
        let mono32 = decode_pcm32le_to_mono(&bytes32, 4);
        assert_eq!(mono32.len(), 1);
        assert!((mono32[0] - 0.5).abs() < 1e-4);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pw_record_args_use_sink_capture_and_never_pass_default_monitor() {
        let default_args = linux::build_pw_record_args(None, 48_000, 2);
        assert!(default_args.contains(&"stream.capture.sink=true".to_string()));
        assert!(!default_args.iter().any(|a| a.contains("@DEFAULT_MONITOR@")));
        assert!(!default_args.contains(&"--target".to_string()));

        let sink_args = linux::build_pw_record_args(Some("alsa_output.pci.monitor"), 48_000, 2);
        assert!(sink_args.contains(&"stream.capture.sink=true".to_string()));
        assert!(sink_args.contains(&"alsa_output.pci".to_string()));
        assert!(!sink_args.iter().any(|a| a.ends_with(".monitor")));
    }

    #[test]
    fn parses_windows_source_targets_including_devices_output_formats() {
        assert_eq!(
            parse_windows_source_target(""),
            WindowsSourceTarget::Default
        );
        assert_eq!(
            parse_windows_source_target("DEFAULT"),
            WindowsSourceTarget::Default
        );
        assert_eq!(
            parse_windows_source_target("auto"),
            WindowsSourceTarget::Auto
        );
        assert_eq!(
            parse_windows_source_target("wasapi:0"),
            WindowsSourceTarget::WasapiIndex(0)
        );
        assert_eq!(
            parse_windows_source_target("WASAPI:2"),
            WindowsSourceTarget::WasapiIndex(2)
        );
        assert_eq!(
            parse_windows_source_target("pid:8412"),
            WindowsSourceTarget::ProcessId(8412)
        );
        assert_eq!(
            parse_windows_source_target("Process:PathOfExile"),
            WindowsSourceTarget::ProcessName("PathOfExile".into())
        );
        assert_eq!(
            parse_windows_source_target("process:PathOfExileSteam.exe (PID 8412)"),
            WindowsSourceTarget::ProcessName("PathOfExileSteam.exe".into())
        );
        assert_eq!(
            parse_windows_source_target("process:"),
            WindowsSourceTarget::Auto
        );
        assert_eq!(
            parse_windows_source_target("Speakers (Realtek Audio)"),
            WindowsSourceTarget::DeviceName("Speakers (Realtek Audio)".into())
        );
    }

    #[test]
    fn liveness_monitor_detects_default_device_change_on_wall_clock_interval() {
        let start = std::time::Instant::now();
        let interval = std::time::Duration::from_secs(2);
        let mut monitor = CaptureLivenessMonitor::new(
            interval,
            start,
            None,
            Some("endpoint-old".to_string()),
            false,
        );

        let mut probes = 0usize;
        // Simulate active 12ms audio packets arriving continuously for 1.98s: never probes early.
        for step in 1..=165 {
            let now = start + std::time::Duration::from_millis(step * 12);
            let action = monitor.poll(
                now,
                |_, _| unreachable!("PID probe should not run when watched_process is None"),
                || {
                    probes += 1;
                    Some("endpoint-new".to_string())
                },
                || unreachable!("pending process probe should not run when awaiting is false"),
            );
            assert_eq!(action, LivenessAction::Continue);
        }
        assert_eq!(probes, 0);

        // At 2.004s, probe fires even though packets kept arriving, and detects the new default device.
        let action = monitor.poll(
            start + std::time::Duration::from_millis(167 * 12),
            |_, _| unreachable!(),
            || {
                probes += 1;
                Some("endpoint-new".to_string())
            },
            || unreachable!(),
        );
        assert_eq!(probes, 1);
        assert_eq!(action, LivenessAction::Reattach);
    }

    #[test]
    fn liveness_monitor_detects_pid_exit_late_process_launch_and_handles_edge_cases() {
        let start = std::time::Instant::now();
        let interval = std::time::Duration::from_secs(2);
        let mut monitor = CaptureLivenessMonitor::new(
            interval,
            start,
            Some((4242, Some("PathOfExileSteam.exe".into()))),
            None,
            false,
        );

        // First wall-clock interval: process is still alive with matching name.
        let mut pid_checks = 0usize;
        assert_eq!(
            monitor.poll(
                start + std::time::Duration::from_secs(2),
                |pid, name| {
                    assert_eq!(pid, 4242);
                    assert_eq!(name, Some("PathOfExileSteam.exe"));
                    pid_checks += 1;
                    true
                },
                || unreachable!(
                    "device probe should not run when tracked_default_device_id is None"
                ),
                || unreachable!("pending process probe should not run while watching a PID"),
            ),
            LivenessAction::Continue
        );
        assert_eq!(pid_checks, 1);

        // Before the next full interval elapses (and even with an older Instant), no re-probe happens.
        assert_eq!(
            monitor.poll(
                start + std::time::Duration::from_secs(3),
                |_, _| {
                    pid_checks += 1;
                    false
                },
                || unreachable!(),
                || unreachable!(),
            ),
            LivenessAction::Continue
        );
        assert_eq!(
            monitor.poll(
                start,
                |_, _| {
                    pid_checks += 1;
                    false
                },
                || unreachable!(),
                || unreachable!(),
            ),
            LivenessAction::Continue
        );
        assert_eq!(pid_checks, 1);

        // Next interval: watched PID exited (or was reused by another exe) -> Reattach.
        assert_eq!(
            monitor.poll(
                start + std::time::Duration::from_secs(4),
                |pid, _| {
                    assert_eq!(pid, 4242);
                    pid_checks += 1;
                    false
                },
                || unreachable!(),
                || unreachable!(),
            ),
            LivenessAction::Reattach
        );
        assert_eq!(pid_checks, 2);

        // Fallback mode awaiting PoE2 launch: re-attaches once PoE2 appears on wall-clock interval.
        let mut awaiting = CaptureLivenessMonitor::new(
            interval,
            start,
            None,
            Some("endpoint-a".to_string()),
            true,
        );
        assert_eq!(
            awaiting.poll(
                start + std::time::Duration::from_secs(2),
                |_, _| unreachable!(),
                || Some("endpoint-a".to_string()),
                || None,
            ),
            LivenessAction::Continue
        );
        assert_eq!(
            awaiting.poll(
                start + std::time::Duration::from_secs(4),
                |_, _| unreachable!(),
                || Some("endpoint-a".to_string()),
                || Some(7777),
            ),
            LivenessAction::Reattach
        );

        // Explicit device (neither PID, default device, nor pending process): never probes.
        let mut untracked = CaptureLivenessMonitor::new(interval, start, None, None, false);
        assert_eq!(
            untracked.poll(
                start + std::time::Duration::from_secs(10),
                |_, _| unreachable!(),
                || unreachable!(),
                || unreachable!(),
            ),
            LivenessAction::Continue
        );

        // Transient failure reading default device returns Continue rather than thrashing.
        let mut dev_monitor = CaptureLivenessMonitor::new(
            interval,
            start,
            None,
            Some("endpoint-a".to_string()),
            false,
        );
        assert_eq!(
            dev_monitor.poll(
                start + std::time::Duration::from_secs(2),
                |_, _| unreachable!(),
                || None,
                || unreachable!(),
            ),
            LivenessAction::Continue
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_pid_liveness_detects_running_mismatched_and_exited_process() {
        let my_pid = std::process::id();
        let my_exe_name = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));

        assert!(windows_wasapi::is_process_alive(my_pid, None));
        if let Some(ref exe) = my_exe_name {
            assert!(windows_wasapi::is_process_alive(my_pid, Some(exe)));
        }
        // Guard against PID reuse by another executable.
        assert!(!windows_wasapi::is_process_alive(
            my_pid,
            Some("definitely-not-this-process.exe")
        ));

        let child_pid = {
            let mut child = std::process::Command::new("cmd")
                .args(["/C", "exit", "0"])
                .spawn()
                .expect("spawn short-lived cmd child");
            let pid = child.id();
            let status = child.wait().expect("wait for child exit");
            assert!(status.success());
            pid
        };

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while windows_wasapi::is_process_alive(child_pid, None)
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(!windows_wasapi::is_process_alive(child_pid, None));
    }
}
