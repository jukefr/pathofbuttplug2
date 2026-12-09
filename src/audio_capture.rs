#[cfg(any(target_os = "linux", windows))]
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

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum LinuxSourceTarget {
    Auto,
    DefaultMonitor,
    ProcessName(String),
    SinkInputIndex(u32),
    SourceIndex(u32),
    SourceName(String),
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_linux_source_target(requested: &str) -> LinuxSourceTarget {
    let req = requested.trim();
    if req.is_empty()
        || req.eq_ignore_ascii_case("default")
        || req.eq_ignore_ascii_case("@DEFAULT_MONITOR@")
    {
        return LinuxSourceTarget::DefaultMonitor;
    }
    if req.eq_ignore_ascii_case("auto") {
        return LinuxSourceTarget::Auto;
    }
    for prefix in ["sink-input:", "pa-input:", "stream:", "pw-node:"] {
        if let Some(rest) = strip_prefix_ignore_ascii_case(req, prefix) {
            let token = rest.split_whitespace().next().unwrap_or(rest).trim();
            if let Ok(idx) = token.parse::<u32>() {
                return LinuxSourceTarget::SinkInputIndex(idx);
            }
        }
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(req, "source:") {
        let token = rest.split_whitespace().next().unwrap_or(rest).trim();
        if let Ok(idx) = token.parse::<u32>() {
            return LinuxSourceTarget::SourceIndex(idx);
        }
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(req, "process:") {
        let mut clean = rest.trim();
        // Strip display suffixes like " (stream 42)" or " (PID 1234)" emitted by `pathofbuttplug2 devices`.
        let lower = clean.to_ascii_lowercase();
        if let Some(pos) = lower.rfind(" (stream ").or_else(|| lower.rfind(" (pid ")) {
            clean = clean[..pos].trim();
        }
        if clean.is_empty() {
            return LinuxSourceTarget::Auto;
        }
        return LinuxSourceTarget::ProcessName(clean.to_string());
    }
    LinuxSourceTarget::SourceName(req.to_string())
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
        // Strip display suffix like " (PID 1234)" emitted by `pathofbuttplug2 devices`.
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
    use pulseaudio::protocol::{
        self, Command, CommandReply, Descriptor, Prop, Props, SampleFormat,
    };
    use std::collections::HashSet;
    use std::ffi::{CStr, CString};
    use std::fs;
    use std::io::{Cursor, Read, Write};
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::{Path, PathBuf};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream as AsyncUnixStream;
    use tokio::time::{Duration, Instant, MissedTickBehavior, interval, sleep};

    const MAX_PACKET_BYTES: usize = protocol::MAX_MEMBLOCKQ_LENGTH + 65_536;

    #[derive(Debug)]
    pub(super) struct PulsePacket {
        pub desc: Descriptor,
        pub payload: Vec<u8>,
    }

    /// Cancel-safe incremental frame parser for the PulseAudio native binary wire protocol.
    #[derive(Default)]
    pub(super) struct PulsePacketReader {
        buf: Vec<u8>,
        pos: usize,
    }

    impl PulsePacketReader {
        pub(super) fn push(&mut self, bytes: &[u8]) {
            self.buf.extend_from_slice(bytes);
        }

        pub(super) fn try_pop(&mut self) -> Result<Option<PulsePacket>> {
            let avail = self.buf.len().saturating_sub(self.pos);
            if avail < protocol::DESCRIPTOR_SIZE {
                return Ok(None);
            }
            let header = &self.buf[self.pos..self.pos + protocol::DESCRIPTOR_SIZE];
            let desc = protocol::read_descriptor(&mut Cursor::new(header))
                .context("Failed to decode PulseAudio packet descriptor")?;
            let payload_len = desc.length as usize;
            if payload_len > MAX_PACKET_BYTES {
                bail!("PulseAudio packet exceeds maximum size ({payload_len} bytes)");
            }
            let total = protocol::DESCRIPTOR_SIZE + payload_len;
            if avail < total {
                return Ok(None);
            }
            let payload_start = self.pos + protocol::DESCRIPTOR_SIZE;
            let payload = self.buf[payload_start..payload_start + payload_len].to_vec();
            self.pos += total;
            if self.pos == self.buf.len() {
                self.buf.clear();
                self.pos = 0;
            } else if self.pos >= 65_536 {
                self.buf.drain(..self.pos);
                self.pos = 0;
            }
            Ok(Some(PulsePacket { desc, payload }))
        }
    }

    pub(super) fn parse_pulse_server_unix_paths(raw: &str) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for token in raw.split_whitespace() {
            // Strip optional `{machine-id}` host constraint prefix used by PulseAudio server strings.
            let stripped = if let Some(rest) = token.strip_prefix('{') {
                match rest.find('}') {
                    Some(close) => &rest[close + 1..],
                    None => token,
                }
            } else {
                token
            };
            let candidate =
                if let Some(unix_path) = strip_prefix_ignore_ascii_case(stripped, "unix:") {
                    unix_path
                } else if stripped.starts_with('/') {
                    stripped
                } else {
                    continue;
                };
            if !candidate.is_empty() {
                let path = PathBuf::from(candidate);
                if !out.contains(&path) {
                    out.push(path);
                }
            }
        }
        out
    }

    fn current_effective_uid() -> Option<u32> {
        let status = fs::read_to_string("/proc/self/status").ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                let mut cols = rest.split_whitespace();
                let real = cols.next();
                let eff = cols.next().or(real)?;
                return eff.parse::<u32>().ok();
            }
        }
        None
    }

    fn append_legacy_runtime_sockets(pulse_dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(pulse_dir) else {
            return;
        };
        let mut runtime_dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.ends_with("-runtime"))
                    .unwrap_or(false)
            })
            .collect();
        runtime_dirs.sort();
        for dir in runtime_dirs {
            let sock = dir.join("native");
            if !out.contains(&sock) {
                out.push(sock);
            }
        }
    }

    pub(super) fn discover_pulse_socket_candidates(
        pulse_server: Option<&str>,
        pulse_runtime_path: Option<&str>,
        xdg_runtime_dir: Option<&str>,
        xdg_config_home: Option<&str>,
        home: Option<&Path>,
        uid: Option<u32>,
    ) -> Vec<PathBuf> {
        fn push_unique(out: &mut Vec<PathBuf>, p: PathBuf) {
            if !out.contains(&p) {
                out.push(p);
            }
        }

        let mut out = Vec::new();
        if let Some(server) = pulse_server {
            for p in parse_pulse_server_unix_paths(server) {
                push_unique(&mut out, p);
            }
        }
        if let Some(rt) = pulse_runtime_path.filter(|s| !s.trim().is_empty()) {
            let base = PathBuf::from(rt.trim());
            push_unique(&mut out, base.join("native"));
            push_unique(&mut out, base.join("pulse").join("native"));
        }
        if let Some(xdg) = xdg_runtime_dir.filter(|s| !s.trim().is_empty()) {
            push_unique(
                &mut out,
                PathBuf::from(xdg.trim()).join("pulse").join("native"),
            );
        }
        if let Some(id) = uid {
            push_unique(
                &mut out,
                PathBuf::from(format!("/run/user/{id}/pulse/native")),
            );
        }
        if let Some(cfg) = xdg_config_home.filter(|s| !s.trim().is_empty()) {
            append_legacy_runtime_sockets(&PathBuf::from(cfg.trim()).join("pulse"), &mut out);
        }
        if let Some(h) = home {
            append_legacy_runtime_sockets(&h.join(".config").join("pulse"), &mut out);
            append_legacy_runtime_sockets(&h.join(".pulse"), &mut out);
        }
        push_unique(&mut out, PathBuf::from("/run/pulse/native"));
        push_unique(&mut out, PathBuf::from("/var/run/pulse/native"));
        out
    }

    pub(super) fn find_pulse_socket_candidates() -> Vec<PathBuf> {
        let pulse_server = std::env::var("PULSE_SERVER").ok();
        let pulse_runtime = std::env::var("PULSE_RUNTIME_PATH").ok();
        let xdg_runtime = std::env::var("XDG_RUNTIME_DIR").ok();
        let xdg_config = std::env::var("XDG_CONFIG_HOME").ok();
        let home = dirs::home_dir();
        let uid = current_effective_uid();

        let candidates = discover_pulse_socket_candidates(
            pulse_server.as_deref(),
            pulse_runtime.as_deref(),
            xdg_runtime.as_deref(),
            xdg_config.as_deref(),
            home.as_deref(),
            uid,
        );
        candidates
            .into_iter()
            .filter(|p| {
                fs::metadata(p)
                    .map(|m| m.file_type().is_socket())
                    .unwrap_or(false)
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn find_pulse_socket() -> Option<PathBuf> {
        let candidates = find_pulse_socket_candidates();
        candidates
            .iter()
            .find(|p| StdUnixStream::connect(p).is_ok())
            .cloned()
            .or_else(|| candidates.into_iter().next())
    }

    pub(super) fn read_pulse_cookie() -> Vec<u8> {
        let mut candidates = Vec::new();
        if let Ok(cookie_env) = std::env::var("PULSE_COOKIE")
            && !cookie_env.trim().is_empty()
        {
            candidates.push(PathBuf::from(cookie_env.trim()));
        }
        if let Ok(xdg_cfg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg_cfg.trim().is_empty()
        {
            candidates.push(PathBuf::from(xdg_cfg.trim()).join("pulse").join("cookie"));
        }
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".config").join("pulse").join("cookie"));
            candidates.push(home.join(".pulse-cookie"));
        }
        for path in candidates {
            if let Ok(bytes) = fs::read(&path)
                && !bytes.is_empty()
                && bytes.len() <= 4096
            {
                return bytes;
            }
        }
        Vec::new()
    }

    fn encode_cmd(seq: u32, cmd: &Command, protocol_version: u16) -> Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(256);
        protocol::encode_command_message(&mut buf, seq, cmd, protocol_version)
            .context("Failed to encode PulseAudio command")?;
        Ok(buf)
    }

    fn decode_reply_payload<T: CommandReply>(payload: &[u8], protocol_version: u16) -> Result<T> {
        let mut cursor = Cursor::new(payload);
        let (_seq, cmd) = Command::read_tag_prefixed(&mut cursor, protocol_version)
            .context("Failed to decode PulseAudio reply header")?;
        match cmd {
            Command::Reply => {
                let mut ts = protocol::TagStructReader::new(&mut cursor, protocol_version);
                T::read(&mut ts, protocol_version).context("Failed to decode PulseAudio reply body")
            }
            Command::Error(err) => bail!("PulseAudio server error: {err}"),
            other => bail!("Unexpected PulseAudio command in reply: {other:?}"),
        }
    }

    fn read_packet_sync<R: Read>(r: &mut R, reader: &mut PulsePacketReader) -> Result<PulsePacket> {
        let mut scratch = [0u8; 8192];
        loop {
            if let Some(pkt) = reader.try_pop()? {
                return Ok(pkt);
            }
            let n = r
                .read(&mut scratch)
                .context("PulseAudio socket read failed")?;
            if n == 0 {
                bail!("PulseAudio server closed the connection");
            }
            reader.push(&scratch[..n]);
        }
    }

    fn rpc_reply_sync<T: CommandReply>(
        stream: &mut StdUnixStream,
        reader: &mut PulsePacketReader,
        seq: &mut u32,
        cmd: &Command,
        protocol_version: u16,
    ) -> Result<T> {
        let req_seq = *seq;
        *seq = seq.wrapping_add(1);
        let bytes = encode_cmd(req_seq, cmd, protocol_version)?;
        stream
            .write_all(&bytes)
            .context("Failed to write PulseAudio command")?;

        loop {
            let pkt = read_packet_sync(stream, reader)?;
            if pkt.desc.channel != u32::MAX {
                continue;
            }
            let mut cursor = Cursor::new(pkt.payload.as_slice());
            let (resp_seq, resp_cmd) = Command::read_tag_prefixed(&mut cursor, protocol_version)
                .context("Failed to decode PulseAudio control packet")?;
            if resp_seq != req_seq {
                continue;
            }
            return match resp_cmd {
                Command::Reply => {
                    let mut ts = protocol::TagStructReader::new(&mut cursor, protocol_version);
                    T::read(&mut ts, protocol_version)
                        .context("Failed to decode PulseAudio reply body")
                }
                Command::Error(err) => bail!("PulseAudio server error: {err}"),
                other => bail!("Unexpected PulseAudio response: {other:?}"),
            };
        }
    }

    async fn read_packet_async(
        stream: &mut AsyncUnixStream,
        reader: &mut PulsePacketReader,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<Option<PulsePacket>> {
        let mut scratch = [0u8; 8192];
        loop {
            if let Some(pkt) = reader.try_pop()? {
                return Ok(Some(pkt));
            }
            if *shutdown.borrow() {
                return Ok(None);
            }
            tokio::select! {
                res = stream.read(&mut scratch) => {
                    let n = res.context("PulseAudio socket read failed")?;
                    if n == 0 {
                        bail!("PulseAudio server closed the connection");
                    }
                    reader.push(&scratch[..n]);
                }
                res = shutdown.changed() => {
                    if res.is_err() || *shutdown.borrow() {
                        return Ok(None);
                    }
                }
            }
        }
    }

    async fn send_cmd_async(
        stream: &mut AsyncUnixStream,
        seq: &mut u32,
        cmd: &Command,
        protocol_version: u16,
    ) -> Result<u32> {
        let req_seq = *seq;
        *seq = seq.wrapping_add(1);
        let bytes = encode_cmd(req_seq, cmd, protocol_version)?;
        stream
            .write_all(&bytes)
            .await
            .context("Failed to write PulseAudio command")?;
        Ok(req_seq)
    }

    async fn rpc_reply_async<T: CommandReply>(
        stream: &mut AsyncUnixStream,
        reader: &mut PulsePacketReader,
        seq: &mut u32,
        cmd: &Command,
        protocol_version: u16,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<Option<T>> {
        let req_seq = send_cmd_async(stream, seq, cmd, protocol_version).await?;
        let deadline = tokio::time::sleep(Duration::from_secs(5));
        tokio::pin!(deadline);
        loop {
            let pkt = tokio::select! {
                res = read_packet_async(stream, reader, shutdown) => {
                    match res? {
                        Some(p) => p,
                        None => return Ok(None),
                    }
                }
                _ = &mut deadline => {
                    bail!("Timed out waiting for PipeWire/PulseAudio reply (seq {req_seq})");
                }
            };
            if pkt.desc.channel != u32::MAX {
                continue;
            }
            let mut cursor = Cursor::new(pkt.payload.as_slice());
            let (resp_seq, resp_cmd) = Command::read_tag_prefixed(&mut cursor, protocol_version)
                .context("Failed to decode PulseAudio control packet")?;
            if resp_seq != req_seq {
                continue;
            }
            return match resp_cmd {
                Command::Reply => {
                    let mut ts = protocol::TagStructReader::new(&mut cursor, protocol_version);
                    let reply = T::read(&mut ts, protocol_version)
                        .context("Failed to decode PulseAudio reply body")?;
                    Ok(Some(reply))
                }
                Command::Error(err) => bail!("PulseAudio server error: {err}"),
                other => bail!("Unexpected PulseAudio response: {other:?}"),
            };
        }
    }

    async fn rpc_ack_async(
        stream: &mut AsyncUnixStream,
        reader: &mut PulsePacketReader,
        seq: &mut u32,
        cmd: &Command,
        protocol_version: u16,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<bool> {
        let req_seq = send_cmd_async(stream, seq, cmd, protocol_version).await?;
        let deadline = tokio::time::sleep(Duration::from_secs(5));
        tokio::pin!(deadline);
        loop {
            let pkt = tokio::select! {
                res = read_packet_async(stream, reader, shutdown) => {
                    match res? {
                        Some(p) => p,
                        None => return Ok(false),
                    }
                }
                _ = &mut deadline => {
                    bail!("Timed out waiting for PipeWire/PulseAudio ack (seq {req_seq})");
                }
            };
            if pkt.desc.channel != u32::MAX {
                continue;
            }
            let mut cursor = Cursor::new(pkt.payload.as_slice());
            let (resp_seq, resp_cmd) = Command::read_tag_prefixed(&mut cursor, protocol_version)
                .context("Failed to decode PulseAudio control packet")?;
            if resp_seq != req_seq {
                continue;
            }
            return match resp_cmd {
                Command::Reply => Ok(true),
                Command::Error(err) => bail!("PulseAudio server error: {err}"),
                other => bail!("Unexpected PulseAudio ack response: {other:?}"),
            };
        }
    }

    fn build_client_props(app_name: &str) -> Props {
        let mut props = Props::new();
        props.set(
            Prop::ApplicationName,
            CString::new(app_name).unwrap_or_else(|_| c"pathofbuttplug2".to_owned()),
        );
        props.set(Prop::ApplicationId, c"pathofbuttplug2");
        if let Ok(pid) = CString::new(std::process::id().to_string()) {
            props.set(Prop::ApplicationProcessId, pid);
        }
        props
    }

    fn cstr_to_string(s: &CStr) -> String {
        s.to_string_lossy().into_owned()
    }

    fn prop_bytes_to_string(bytes: &[u8]) -> String {
        let trimmed = bytes.strip_suffix(&[0]).unwrap_or(bytes);
        String::from_utf8_lossy(trimmed).into_owned()
    }

    fn prop_string(props: &Props, key: &CStr) -> String {
        props
            .get_bytes(key)
            .map(prop_bytes_to_string)
            .unwrap_or_default()
    }

    pub(super) fn sink_input_display_name(info: &protocol::SinkInputInfo) -> String {
        for key in [
            Prop::ApplicationName.to_c_str(),
            Prop::ApplicationProcessBinary.to_c_str(),
            c"node.name",
            Prop::MediaName.to_c_str(),
        ] {
            let val = prop_string(&info.props, key);
            if !val.trim().is_empty() {
                return val.trim().to_string();
            }
        }
        cstr_to_string(&info.name)
    }

    pub(super) fn sink_input_matches(info: &protocol::SinkInputInfo, query_lower: &str) -> bool {
        let query_norm = query_lower.replace([' ', '_', '-', '.'], "");
        if query_norm.is_empty() {
            return false;
        }
        let app_name = prop_string(&info.props, Prop::ApplicationName.to_c_str());
        let bin_name = prop_string(&info.props, Prop::ApplicationProcessBinary.to_c_str());
        let node_name = prop_string(&info.props, c"node.name");
        let media_name = prop_string(&info.props, Prop::MediaName.to_c_str());
        let icon_name = prop_string(&info.props, Prop::ApplicationIconName.to_c_str());
        let stream_name = cstr_to_string(&info.name);
        let hay =
            format!("{app_name} {bin_name} {node_name} {media_name} {icon_name} {stream_name}")
                .to_lowercase();
        let hay_norm = hay.replace([' ', '_', '-', '.'], "");
        hay.contains(query_lower) || hay_norm.contains(&query_norm)
    }

    pub(super) fn find_matching_sink_input<'a>(
        inputs: &'a [protocol::SinkInputInfo],
        query_lower: &str,
        skip_indices: &HashSet<u32>,
    ) -> Option<&'a protocol::SinkInputInfo> {
        let mut fallback_corked = None;
        for info in inputs {
            if skip_indices.contains(&info.index) {
                continue;
            }
            if sink_input_matches(info, query_lower) {
                if !info.corked {
                    return Some(info);
                }
                if fallback_corked.is_none() {
                    fallback_corked = Some(info);
                }
            }
        }
        fallback_corked
    }

    fn detect_backend_label(server_name: Option<&str>, is_app_stream: bool) -> String {
        let is_pipewire = server_name
            .map(|s| s.to_ascii_lowercase().contains("pipewire"))
            .unwrap_or(false);
        match (is_pipewire, is_app_stream) {
            (true, true) => "pipewire-pulse-app".into(),
            (true, false) => "pipewire-pulse".into(),
            (false, true) => "pulseaudio-app".into(),
            (false, false) => "pulseaudio-native".into(),
        }
    }

    fn decode_u8_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
        let ch = channels.max(1);
        let mut out = Vec::with_capacity(bytes.len() / ch);
        let inv = 1.0_f32 / (ch as f32 * 128.0_f32);
        for frame in bytes.chunks_exact(ch) {
            let mut acc = 0.0_f32;
            for &b in frame {
                acc += (b as f32) - 128.0_f32;
            }
            out.push(acc * inv);
        }
        out
    }

    fn decode_pcm16be_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
        let ch = channels.max(1);
        let frame_bytes = ch * 2;
        let mut out = Vec::with_capacity(bytes.len() / frame_bytes);
        let inv = 1.0_f32 / (ch as f32 * 32768.0_f32);
        for frame in bytes.chunks_exact(frame_bytes) {
            let mut acc = 0.0_f32;
            for c in 0..ch {
                acc += i16::from_be_bytes([frame[c * 2], frame[c * 2 + 1]]) as f32;
            }
            out.push(acc * inv);
        }
        out
    }

    fn decode_f32be_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
        let ch = channels.max(1);
        let frame_bytes = ch * 4;
        let mut out = Vec::with_capacity(bytes.len() / frame_bytes);
        let inv = 1.0_f32 / (ch as f32);
        for frame in bytes.chunks_exact(frame_bytes) {
            let mut acc = 0.0_f32;
            for c in 0..ch {
                let s = f32::from_be_bytes([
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

    fn decode_pcm24be_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
        let ch = channels.max(1);
        let frame_bytes = ch * 3;
        let mut out = Vec::with_capacity(bytes.len() / frame_bytes);
        let inv = 1.0_f32 / (ch as f32 * 8_388_608.0_f32);
        for frame in bytes.chunks_exact(frame_bytes) {
            let mut acc = 0.0_f32;
            for c in 0..ch {
                let b0 = (frame[c * 3] as i32) << 16;
                let b1 = (frame[c * 3 + 1] as i32) << 8;
                let b2 = frame[c * 3 + 2] as i32;
                let sample = ((b0 | b1 | b2) << 8) >> 8;
                acc += sample as f32;
            }
            out.push(acc * inv);
        }
        out
    }

    fn decode_pcm24in32le_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
        let ch = channels.max(1);
        let frame_bytes = ch * 4;
        let mut out = Vec::with_capacity(bytes.len() / frame_bytes);
        let inv = 1.0_f32 / (ch as f32 * 8_388_608.0_f32);
        for frame in bytes.chunks_exact(frame_bytes) {
            let mut acc = 0.0_f32;
            for c in 0..ch {
                let raw = i32::from_le_bytes([
                    frame[c * 4],
                    frame[c * 4 + 1],
                    frame[c * 4 + 2],
                    frame[c * 4 + 3],
                ]);
                let sample = (raw << 8) >> 8;
                acc += sample as f32;
            }
            out.push(acc * inv);
        }
        out
    }

    fn decode_pcm24in32be_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
        let ch = channels.max(1);
        let frame_bytes = ch * 4;
        let mut out = Vec::with_capacity(bytes.len() / frame_bytes);
        let inv = 1.0_f32 / (ch as f32 * 8_388_608.0_f32);
        for frame in bytes.chunks_exact(frame_bytes) {
            let mut acc = 0.0_f32;
            for c in 0..ch {
                let raw = i32::from_be_bytes([
                    frame[c * 4],
                    frame[c * 4 + 1],
                    frame[c * 4 + 2],
                    frame[c * 4 + 3],
                ]);
                let sample = (raw << 8) >> 8;
                acc += sample as f32;
            }
            out.push(acc * inv);
        }
        out
    }

    fn decode_pcm32be_to_mono(bytes: &[u8], channels: usize) -> Vec<f32> {
        let ch = channels.max(1);
        let frame_bytes = ch * 4;
        let mut out = Vec::with_capacity(bytes.len() / frame_bytes);
        let inv = 1.0_f32 / (ch as f32 * 2_147_483_648.0_f32);
        for frame in bytes.chunks_exact(frame_bytes) {
            let mut acc = 0.0_f32;
            for c in 0..ch {
                acc += i32::from_be_bytes([
                    frame[c * 4],
                    frame[c * 4 + 1],
                    frame[c * 4 + 2],
                    frame[c * 4 + 3],
                ]) as f32;
            }
            out.push(acc * inv);
        }
        out
    }

    pub(super) fn is_supported_pulse_sample_format(format: SampleFormat) -> bool {
        matches!(
            format,
            SampleFormat::Float32Le
                | SampleFormat::Float32Be
                | SampleFormat::S16Le
                | SampleFormat::S16Be
                | SampleFormat::S24Le
                | SampleFormat::S24Be
                | SampleFormat::S24In32Le
                | SampleFormat::S24In32Be
                | SampleFormat::S32Le
                | SampleFormat::S32Be
                | SampleFormat::U8
        )
    }

    pub(super) fn decode_pulse_pcm_to_mono(
        bytes: &[u8],
        channels: usize,
        format: SampleFormat,
    ) -> Result<Vec<f32>> {
        match format {
            SampleFormat::Float32Le => Ok(decode_f32le_to_mono(bytes, channels)),
            SampleFormat::Float32Be => Ok(decode_f32be_to_mono(bytes, channels)),
            SampleFormat::S16Le => Ok(decode_pcm16le_to_mono(bytes, channels)),
            SampleFormat::S16Be => Ok(decode_pcm16be_to_mono(bytes, channels)),
            SampleFormat::S24Le => Ok(decode_pcm24le_to_mono(bytes, channels)),
            SampleFormat::S24Be => Ok(decode_pcm24be_to_mono(bytes, channels)),
            SampleFormat::S24In32Le => Ok(decode_pcm24in32le_to_mono(bytes, channels)),
            SampleFormat::S24In32Be => Ok(decode_pcm24in32be_to_mono(bytes, channels)),
            SampleFormat::S32Le => Ok(decode_pcm32le_to_mono(bytes, channels)),
            SampleFormat::S32Be => Ok(decode_pcm32be_to_mono(bytes, channels)),
            SampleFormat::U8 => Ok(decode_u8_to_mono(bytes, channels)),
            other => bail!("Unsupported PulseAudio sample format: {other:?}"),
        }
    }

    pub(super) fn list_sources_on_socket(
        socket_path: &Path,
        cookie: &[u8],
    ) -> Result<Vec<AudioSourceInfo>> {
        let mut stream = StdUnixStream::connect(socket_path)
            .with_context(|| format!("Failed to connect to {}", socket_path.display()))?;
        let timeout = Some(std::time::Duration::from_secs(2));
        let _ = stream.set_read_timeout(timeout);
        let _ = stream.set_write_timeout(timeout);

        let mut reader = PulsePacketReader::default();
        let mut seq = 0_u32;

        let auth_reply: protocol::AuthReply = rpc_reply_sync(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::Auth(protocol::AuthParams {
                version: protocol::MAX_VERSION,
                supports_shm: false,
                supports_memfd: false,
                cookie: cookie.to_vec(),
            }),
            protocol::MAX_VERSION,
        )?;
        let proto = auth_reply.version.min(protocol::MAX_VERSION);

        let _: protocol::SetClientNameReply = rpc_reply_sync(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::SetClientName(build_client_props("Path of Buttplug 2 (devices)")),
            proto,
        )?;

        let server_info: protocol::ServerInfo = rpc_reply_sync(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::GetServerInfo,
            proto,
        )?;
        let default_sink = server_info.default_sink_name.as_deref().map(cstr_to_string);

        let sources: protocol::SourceInfoList = rpc_reply_sync(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::GetSourceInfoList,
            proto,
        )?;

        let mut results = Vec::new();
        for src in sources {
            let name = cstr_to_string(&src.name);
            let mon_sink = src.monitor_of_sink_name.as_deref().map(cstr_to_string);
            let is_monitor = src.monitor_of_sink_index.is_some() || name.ends_with(".monitor");
            let is_default = default_sink
                .as_deref()
                .map(|ds| mon_sink.as_deref() == Some(ds) || format!("{ds}.monitor") == name)
                .unwrap_or(false);
            results.push(AudioSourceInfo {
                id: format!("source:{}", src.index),
                name,
                kind: if is_monitor {
                    "monitor".into()
                } else {
                    "input".into()
                },
                is_default,
            });
        }

        if let Ok(sink_inputs) = rpc_reply_sync::<protocol::SinkInputInfoList>(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::GetSinkInputInfoList,
            proto,
        ) {
            for input in sink_inputs {
                if sink_input_matches(&input, "pathofexile") {
                    let display = sink_input_display_name(&input);
                    results.push(AudioSourceInfo {
                        id: format!("sink-input:{}", input.index),
                        name: format!("process:{display} (stream {})", input.index),
                        kind: "poe2-app-stream".into(),
                        is_default: false,
                    });
                }
            }
        }

        Ok(results)
    }

    pub(super) fn list_sources_from_candidates(
        candidates: &[PathBuf],
        cookie: &[u8],
    ) -> Result<Vec<AudioSourceInfo>> {
        let mut last_err = None;
        for socket_path in candidates {
            match list_sources_on_socket(socket_path, cookie) {
                Ok(sources) => return Ok(sources),
                Err(err) => last_err = Some(err),
            }
        }
        match last_err {
            Some(err) => Err(err),
            None => bail!("No PipeWire/PulseAudio native socket found"),
        }
    }

    pub fn list_sources() -> Vec<AudioSourceInfo> {
        let candidates = find_pulse_socket_candidates();
        if candidates.is_empty() {
            return Vec::new();
        }
        let cookie = read_pulse_cookie();
        list_sources_from_candidates(&candidates, &cookie).unwrap_or_default()
    }

    fn resolve_source_for_target(
        target: &LinuxSourceTarget,
        default_sink: Option<&str>,
        sources: &[protocol::SourceInfo],
    ) -> Result<(Option<u32>, Option<CString>, String)> {
        match target {
            LinuxSourceTarget::DefaultMonitor
            | LinuxSourceTarget::Auto
            | LinuxSourceTarget::ProcessName(_)
            | LinuxSourceTarget::SinkInputIndex(_) => {
                if let Some(ds) = default_sink {
                    let mon_name = format!("{ds}.monitor");
                    if let Some(src) = sources.iter().find(|s| {
                        s.monitor_of_sink_name
                            .as_deref()
                            .map(cstr_to_string)
                            .as_deref()
                            == Some(ds)
                            || cstr_to_string(&s.name) == mon_name
                    }) {
                        return Ok((Some(src.index), None, cstr_to_string(&src.name)));
                    }
                }
                if let Some(src) = sources.iter().find(|s| {
                    s.monitor_of_sink_index.is_some()
                        || cstr_to_string(&s.name).ends_with(".monitor")
                }) {
                    return Ok((Some(src.index), None, cstr_to_string(&src.name)));
                }
                Ok((
                    None,
                    Some(c"@DEFAULT_MONITOR@".to_owned()),
                    "@DEFAULT_MONITOR@".into(),
                ))
            }
            LinuxSourceTarget::SourceIndex(idx) => {
                let label = sources
                    .iter()
                    .find(|s| s.index == *idx)
                    .map(|s| cstr_to_string(&s.name))
                    .unwrap_or_else(|| format!("source:{idx}"));
                Ok((Some(*idx), None, label))
            }
            LinuxSourceTarget::SourceName(req) => {
                let req_lower = req.to_lowercase();
                let req_mon_lower = format!("{req_lower}.monitor");

                // 1. Exact name match
                if let Some(src) = sources
                    .iter()
                    .find(|s| cstr_to_string(&s.name).to_lowercase() == req_lower)
                {
                    return Ok((Some(src.index), None, cstr_to_string(&src.name)));
                }
                // 2. Exact `<sink>.monitor` match if user passed a sink name
                if let Some(src) = sources
                    .iter()
                    .find(|s| cstr_to_string(&s.name).to_lowercase() == req_mon_lower)
                {
                    return Ok((Some(src.index), None, cstr_to_string(&src.name)));
                }
                // 3. Substring match on name or description (prefer monitors first)
                let mut non_monitor_match = None;
                for src in sources {
                    let name = cstr_to_string(&src.name);
                    let desc = src
                        .description
                        .as_deref()
                        .map(cstr_to_string)
                        .unwrap_or_default();
                    if name.to_lowercase().contains(&req_lower)
                        || desc.to_lowercase().contains(&req_lower)
                    {
                        let is_mon =
                            src.monitor_of_sink_index.is_some() || name.ends_with(".monitor");
                        if is_mon {
                            return Ok((Some(src.index), None, name));
                        }
                        if non_monitor_match.is_none() {
                            non_monitor_match = Some((src.index, name));
                        }
                    }
                }
                if let Some((idx, name)) = non_monitor_match {
                    return Ok((Some(idx), None, name));
                }
                bail!(
                    "No Linux audio source matching '{req}'. Run `pathofbuttplug2 devices` to list available sources."
                );
            }
        }
    }

    fn build_record_params(
        preferred_sample_rate: u32,
        source_index: Option<u32>,
        source_name: Option<CString>,
        direct_on_input_index: Option<u32>,
    ) -> protocol::RecordStreamParams {
        let rate = preferred_sample_rate.clamp(8_000, 192_000);
        let channels = 2_u8;
        let bytes_per_frame = (channels as u32) * 4; // Float32Le stereo = 8 bytes/frame
        let frag_25ms = (((rate as u64) * 25 / 1000) as u32)
            .max(256)
            .saturating_mul(bytes_per_frame);

        let mut props = build_client_props("Path of Buttplug 2");
        props.set(Prop::MediaName, c"Path of Exile 2 Loot Audio Monitor");

        protocol::RecordStreamParams {
            sample_spec: protocol::SampleSpec {
                format: SampleFormat::Float32Le,
                channels,
                sample_rate: rate,
            },
            channel_map: protocol::ChannelMap::stereo(),
            source_index,
            source_name,
            buffer_attr: protocol::stream::BufferAttr {
                max_length: u32::MAX,
                fragment_size: frag_25ms,
                ..Default::default()
            },
            flags: protocol::stream::StreamFlags {
                adjust_latency: true,
                // Keep `no_inhibit_auto_suspend: false`: pipewire-pulse delays CreateRecordStreamReply
                // indefinitely on suspended monitor sinks when `no_inhibit_auto_suspend` is true.
                no_inhibit_auto_suspend: false,
                ..Default::default()
            },
            direct_on_input_index,
            cvolume: None,
            props,
            formats: Vec::new(),
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum PendingQuery {
        CheckDefaultSink,
        CheckSinkInputs,
    }

    pub(super) async fn connect_first_pulse_socket_async(
        candidates: &[PathBuf],
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<Option<(PathBuf, AsyncUnixStream)>> {
        let mut errors = Vec::new();
        for socket_path in candidates {
            if *shutdown.borrow() {
                return Ok(None);
            }
            let connect_fut = AsyncUnixStream::connect(socket_path);
            tokio::pin!(connect_fut);
            let stream_res = loop {
                tokio::select! {
                    res = &mut connect_fut => break res,
                    changed = shutdown.changed() => {
                        if changed.is_err() || *shutdown.borrow() {
                            return Ok(None);
                        }
                    }
                }
            };
            match stream_res {
                Ok(stream) => return Ok(Some((socket_path.clone(), stream))),
                Err(err) => {
                    errors.push(format!("{}: {err}", socket_path.display()));
                }
            }
        }
        bail!(
            "Failed to connect to PipeWire/PulseAudio socket ({})",
            errors.join("; ")
        )
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_native_pulse_session_on_socket(
        socket_path: &Path,
        cookie: &[u8],
        requested_source: &str,
        preferred_sample_rate: u32,
        tx: &mpsc::Sender<AudioChunk>,
        status_tx: &watch::Sender<CaptureStatus>,
        shutdown: &mut watch::Receiver<bool>,
        failed_sink_inputs: &mut HashSet<u32>,
    ) -> Result<()> {
        let Some((_path, stream)) =
            connect_first_pulse_socket_async(&[socket_path.to_path_buf()], shutdown).await?
        else {
            return Ok(());
        };
        run_native_pulse_session_on_stream(
            stream,
            cookie,
            requested_source,
            preferred_sample_rate,
            tx,
            status_tx,
            shutdown,
            failed_sink_inputs,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_native_pulse_session_on_stream(
        mut stream: AsyncUnixStream,
        cookie: &[u8],
        requested_source: &str,
        preferred_sample_rate: u32,
        tx: &mpsc::Sender<AudioChunk>,
        status_tx: &watch::Sender<CaptureStatus>,
        shutdown: &mut watch::Receiver<bool>,
        failed_sink_inputs: &mut HashSet<u32>,
    ) -> Result<()> {
        let mut reader = PulsePacketReader::default();
        let mut seq = 0_u32;

        let Some(auth_reply) = rpc_reply_async::<protocol::AuthReply>(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::Auth(protocol::AuthParams {
                version: protocol::MAX_VERSION,
                supports_shm: false,
                supports_memfd: false,
                cookie: cookie.to_vec(),
            }),
            protocol::MAX_VERSION,
            shutdown,
        )
        .await?
        else {
            return Ok(());
        };
        let proto = auth_reply.version.min(protocol::MAX_VERSION);

        if rpc_reply_async::<protocol::SetClientNameReply>(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::SetClientName(build_client_props("Path of Buttplug 2")),
            proto,
            shutdown,
        )
        .await?
        .is_none()
        {
            return Ok(());
        }

        let Some(server_info) = rpc_reply_async::<protocol::ServerInfo>(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::GetServerInfo,
            proto,
            shutdown,
        )
        .await?
        else {
            return Ok(());
        };

        let server_name = server_info.server_name.as_deref().map(cstr_to_string);
        let default_sink_name = server_info.default_sink_name.as_deref().map(cstr_to_string);
        let target = parse_linux_source_target(requested_source);

        let pending_app_query: Option<String> = match &target {
            LinuxSourceTarget::Auto => Some("pathofexile".to_string()),
            LinuxSourceTarget::ProcessName(q) => Some(q.to_lowercase()),
            _ => None,
        };

        let mut watched_sink_input: Option<u32> = None;
        let mut watched_sink_input_corked = false;
        let mut tracked_default_sink: Option<String> = None;
        let mut selected_label = String::new();
        let mut stream_reply: Option<protocol::CreateRecordStreamReply> = None;

        // Attempt per-application stream capture via direct_on_input_index when targeting PoE2 / process / stream ID.
        match &target {
            LinuxSourceTarget::SinkInputIndex(idx) => {
                let params = build_record_params(preferred_sample_rate, None, None, Some(*idx));
                let Some(reply) = rpc_reply_async::<protocol::CreateRecordStreamReply>(
                    &mut stream,
                    &mut reader,
                    &mut seq,
                    &Command::CreateRecordStream(params),
                    proto,
                    shutdown,
                )
                .await
                .with_context(|| {
                    format!("Failed to capture Linux audio stream sink-input:{idx}")
                })?
                else {
                    return Ok(());
                };
                watched_sink_input = Some(*idx);
                selected_label = format!("sink-input:{idx}");
                stream_reply = Some(reply);
            }
            LinuxSourceTarget::Auto | LinuxSourceTarget::ProcessName(_) => {
                if let Some(ref query) = pending_app_query {
                    match rpc_reply_async::<protocol::SinkInputInfoList>(
                        &mut stream,
                        &mut reader,
                        &mut seq,
                        &Command::GetSinkInputInfoList,
                        proto,
                        shutdown,
                    )
                    .await
                    {
                        Ok(None) => return Ok(()),
                        Ok(Some(inputs)) => {
                            if let Some(matched) =
                                find_matching_sink_input(&inputs, query, failed_sink_inputs)
                            {
                                let idx = matched.index;
                                let is_corked = matched.corked;
                                let display = sink_input_display_name(matched);
                                let params = build_record_params(
                                    preferred_sample_rate,
                                    None,
                                    None,
                                    Some(idx),
                                );
                                match rpc_reply_async::<protocol::CreateRecordStreamReply>(
                                    &mut stream,
                                    &mut reader,
                                    &mut seq,
                                    &Command::CreateRecordStream(params),
                                    proto,
                                    shutdown,
                                )
                                .await
                                {
                                    Ok(Some(reply)) => {
                                        watched_sink_input = Some(idx);
                                        watched_sink_input_corked = is_corked;
                                        selected_label =
                                            format!("process:{display} (stream {idx})");
                                        stream_reply = Some(reply);
                                    }
                                    Ok(None) => return Ok(()),
                                    Err(_) => {
                                        // Server refused direct_on_input for this stream; remember and fall back cleanly.
                                        if failed_sink_inputs.len() > 64 {
                                            failed_sink_inputs.clear();
                                        }
                                        failed_sink_inputs.insert(idx);
                                    }
                                }
                            }
                        }
                        Err(_) => {}
                    }
                }
            }
            LinuxSourceTarget::DefaultMonitor
            | LinuxSourceTarget::SourceIndex(_)
            | LinuxSourceTarget::SourceName(_) => {}
        }

        // Fall back to (or explicitly attach to) a monitor or input source.
        let reply = match stream_reply {
            Some(r) => r,
            None => {
                let Some(sources) = rpc_reply_async::<protocol::SourceInfoList>(
                    &mut stream,
                    &mut reader,
                    &mut seq,
                    &Command::GetSourceInfoList,
                    proto,
                    shutdown,
                )
                .await?
                else {
                    return Ok(());
                };
                let (src_idx, src_name, label) =
                    resolve_source_for_target(&target, default_sink_name.as_deref(), &sources)?;
                if matches!(
                    target,
                    LinuxSourceTarget::DefaultMonitor
                        | LinuxSourceTarget::Auto
                        | LinuxSourceTarget::ProcessName(_)
                ) {
                    tracked_default_sink = default_sink_name.clone();
                }
                selected_label = label;
                let params = build_record_params(preferred_sample_rate, src_idx, src_name, None);
                let Some(r) = rpc_reply_async::<protocol::CreateRecordStreamReply>(
                    &mut stream,
                    &mut reader,
                    &mut seq,
                    &Command::CreateRecordStream(params),
                    proto,
                    shutdown,
                )
                .await
                .with_context(|| {
                    format!("Failed to start native Linux capture on '{selected_label}'")
                })?
                else {
                    return Ok(());
                };
                r
            }
        };

        let sample_format = reply.sample_spec.format;
        let sample_rate = reply.sample_spec.sample_rate.max(8_000);
        let channels = (reply.sample_spec.channels as usize).max(1);
        let bytes_per_sample = sample_format.bytes_per_sample();
        if bytes_per_sample == 0 || !is_supported_pulse_sample_format(sample_format) {
            bail!("PulseAudio negotiated unsupported sample format: {sample_format:?}");
        }
        let frame_bytes = channels * bytes_per_sample;
        let stream_channel = reply.channel;
        let stream_index = reply.stream_index;
        let backend_label =
            detect_backend_label(server_name.as_deref(), watched_sink_input.is_some());

        // Subscribe to server and sink-input events for hot default-sink switch and PoE2 stream attach/detach.
        let sub_mask = protocol::SubscriptionMask::SERVER | protocol::SubscriptionMask::SINK_INPUT;
        if !rpc_ack_async(
            &mut stream,
            &mut reader,
            &mut seq,
            &Command::Subscribe(sub_mask),
            proto,
            shutdown,
        )
        .await?
        {
            return Ok(());
        }

        let _ = status_tx.send(CaptureStatus {
            active: true,
            backend: backend_label.clone(),
            source: selected_label.clone(),
            sample_rate,
            last_error: None,
        });

        let awaiting_process_attach = pending_app_query.is_some()
            && (watched_sink_input.is_none() || watched_sink_input_corked);
        let mut pending_pcm = Vec::<u8>::with_capacity(frame_bytes * 2048);
        let mut read_scratch = [0u8; 8192];
        let mut last_audio_at = Instant::now();
        let mut silence_tick = interval(Duration::from_millis(50));
        silence_tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut need_default_check = false;
        let mut need_sink_input_check = false;
        let mut last_recheck_sent = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        let mut in_flight: Option<(u32, PendingQuery, Instant)> = None;

        'capture: loop {
            // Drain every complete packet already buffered before awaiting more bytes.
            while let Some(pkt) = reader.try_pop()? {
                if pkt.desc.channel == stream_channel {
                    if !pkt.payload.is_empty() {
                        last_audio_at = Instant::now();
                        pending_pcm.extend_from_slice(&pkt.payload);
                        let usable = pending_pcm.len() - (pending_pcm.len() % frame_bytes);
                        if usable > 0 {
                            let mono = decode_pulse_pcm_to_mono(
                                &pending_pcm[..usable],
                                channels,
                                sample_format,
                            )?;
                            pending_pcm.drain(..usable);
                            let _ = tx.try_send(AudioChunk {
                                sample_rate,
                                samples: mono,
                            });
                        }
                    }
                } else if pkt.desc.channel == u32::MAX {
                    let mut cursor = Cursor::new(pkt.payload.as_slice());
                    if let Ok((msg_seq, cmd)) = Command::read_tag_prefixed(&mut cursor, proto) {
                        match cmd {
                            Command::RecordStreamKilled(id)
                                if id == stream_index || id == stream_channel =>
                            {
                                break 'capture;
                            }
                            Command::RecordStreamMoved(ev)
                                if ev.stream_index == stream_channel
                                    || ev.stream_index == stream_index =>
                            {
                                let moved_name = cstr_to_string(&ev.device_name);
                                if !moved_name.is_empty() {
                                    selected_label = moved_name;
                                    let _ = status_tx.send(CaptureStatus {
                                        active: true,
                                        backend: backend_label.clone(),
                                        source: selected_label.clone(),
                                        sample_rate,
                                        last_error: None,
                                    });
                                }
                            }
                            Command::SubscribeEvent(ev) => {
                                if ev.event_facility
                                    == protocol::SubscriptionEventFacility::SinkInput
                                    && ev.event_type == protocol::SubscriptionEventType::Removed
                                    && let Some(removed_idx) = ev.index
                                {
                                    failed_sink_inputs.remove(&removed_idx);
                                    if watched_sink_input == Some(removed_idx) {
                                        break 'capture;
                                    }
                                }
                                if awaiting_process_attach
                                    && ev.event_facility
                                        == protocol::SubscriptionEventFacility::SinkInput
                                    && matches!(
                                        ev.event_type,
                                        protocol::SubscriptionEventType::New
                                            | protocol::SubscriptionEventType::Changed
                                    )
                                {
                                    need_sink_input_check = true;
                                }
                                if tracked_default_sink.is_some()
                                    && ev.event_facility
                                        == protocol::SubscriptionEventFacility::Server
                                    && ev.event_type == protocol::SubscriptionEventType::Changed
                                {
                                    need_default_check = true;
                                }
                            }
                            Command::Reply => {
                                if let Some((expected_seq, kind, _)) = in_flight
                                    && msg_seq == expected_seq
                                {
                                    in_flight = None;
                                    match kind {
                                        PendingQuery::CheckDefaultSink => {
                                            if let Ok(info) = decode_reply_payload::<
                                                protocol::ServerInfo,
                                            >(
                                                &pkt.payload, proto
                                            ) {
                                                let cur_default = info
                                                    .default_sink_name
                                                    .as_deref()
                                                    .map(cstr_to_string);
                                                if cur_default.is_some()
                                                    && cur_default != tracked_default_sink
                                                {
                                                    break 'capture;
                                                }
                                            }
                                        }
                                        PendingQuery::CheckSinkInputs => {
                                            if let Some(ref query) = pending_app_query
                                                && let Ok(inputs) = decode_reply_payload::<
                                                    protocol::SinkInputInfoList,
                                                >(
                                                    &pkt.payload, proto
                                                )
                                                && let Some(matched) = find_matching_sink_input(
                                                    &inputs,
                                                    query,
                                                    failed_sink_inputs,
                                                )
                                            {
                                                let should_reattach = match watched_sink_input {
                                                    None => true,
                                                    Some(cur_idx) => {
                                                        watched_sink_input_corked
                                                            && !matched.corked
                                                            && matched.index != cur_idx
                                                    }
                                                };
                                                if should_reattach {
                                                    break 'capture;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Command::Error(_) => {
                                if let Some((expected_seq, _, _)) = in_flight
                                    && msg_seq == expected_seq
                                {
                                    in_flight = None;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }

            if *shutdown.borrow() {
                break 'capture;
            }

            tokio::select! {
                read_res = stream.read(&mut read_scratch) => {
                    let n = read_res.context("PulseAudio socket read failed")?;
                    if n == 0 {
                        bail!("PulseAudio server closed the audio stream");
                    }
                    reader.push(&read_scratch[..n]);
                }
                _ = silence_tick.tick() => {
                    // Advance DSP virtual clock with silence when sink is idle/suspended so stale partial cues expire.
                    let elapsed = last_audio_at.elapsed();
                    if elapsed >= Duration::from_millis(50) {
                        let clamped_ms = elapsed.as_millis().min(200) as u64;
                        let silence_len = ((sample_rate as u64 * clamped_ms) / 1000) as usize;
                        last_audio_at = Instant::now();
                        if silence_len > 0 {
                            let _ = tx.try_send(AudioChunk {
                                sample_rate,
                                samples: vec![0.0_f32; silence_len],
                            });
                        }
                    }

                    // Expire stuck in-flight queries after 5s so rechecks can never wedge permanently.
                    if let Some((_, _, sent_at)) = in_flight
                        && sent_at.elapsed() >= Duration::from_secs(5)
                    {
                        in_flight = None;
                    }

                    // Coalesce subscription rechecks at most every 400ms without blocking incoming audio.
                    if in_flight.is_none() && last_recheck_sent.elapsed() >= Duration::from_millis(400) {
                        if need_sink_input_check {
                            need_sink_input_check = false;
                            last_recheck_sent = Instant::now();
                            let qseq = send_cmd_async(
                                &mut stream,
                                &mut seq,
                                &Command::GetSinkInputInfoList,
                                proto,
                            )
                            .await?;
                            in_flight = Some((qseq, PendingQuery::CheckSinkInputs, Instant::now()));
                        } else if need_default_check {
                            need_default_check = false;
                            last_recheck_sent = Instant::now();
                            let qseq = send_cmd_async(
                                &mut stream,
                                &mut seq,
                                &Command::GetServerInfo,
                                proto,
                            )
                            .await?;
                            in_flight = Some((qseq, PendingQuery::CheckDefaultSink, Instant::now()));
                        }
                    }
                }
                res = shutdown.changed() => {
                    if res.is_err() || *shutdown.borrow() {
                        break 'capture;
                    }
                }
            }
        }

        // Best-effort clean stream teardown so server frees capture node immediately.
        let _ = tokio::time::timeout(
            Duration::from_millis(200),
            send_cmd_async(
                &mut stream,
                &mut seq,
                &Command::DeleteRecordStream(stream_channel),
                proto,
            ),
        )
        .await;

        Ok(())
    }

    pub async fn supervised_capture(
        requested_source: String,
        sample_rate: u32,
        tx: mpsc::Sender<AudioChunk>,
        status_tx: watch::Sender<CaptureStatus>,
        mut shutdown: watch::Receiver<bool>,
    ) {
        let mut backoff_ms = 500_u64;
        let mut failed_sink_inputs = HashSet::<u32>::new();

        loop {
            if *shutdown.borrow() {
                break;
            }

            let candidates = find_pulse_socket_candidates();
            let res = if candidates.is_empty() {
                let tcp_hint = std::env::var("PULSE_SERVER")
                    .ok()
                    .filter(|s| !s.trim().is_empty() && parse_pulse_server_unix_paths(s).is_empty())
                    .map(|s| {
                        format!(
                            " Note: PULSE_SERVER='{s}' does not specify a local Unix socket (only local Unix sockets are supported)."
                        )
                    })
                    .unwrap_or_default();
                Err(anyhow::anyhow!(
                    "Could not find PipeWire/PulseAudio native socket (checked PULSE_SERVER, PULSE_RUNTIME_PATH, XDG_RUNTIME_DIR/pulse/native, /run/user/<uid>/pulse/native). Ensure pipewire-pulse or pulseaudio is running.{tcp_hint}"
                ))
            } else {
                match connect_first_pulse_socket_async(&candidates, &mut shutdown).await {
                    Ok(Some((_socket_path, stream))) => {
                        let cookie = read_pulse_cookie();
                        run_native_pulse_session_on_stream(
                            stream,
                            &cookie,
                            &requested_source,
                            sample_rate,
                            &tx,
                            &status_tx,
                            &mut shutdown,
                            &mut failed_sink_inputs,
                        )
                        .await
                    }
                    Ok(None) => Ok(()),
                    Err(err) => Err(err),
                }
            };

            if *shutdown.borrow() {
                break;
            }

            match res {
                Ok(()) => {
                    backoff_ms = 250;
                }
                Err(err) => {
                    let _ = status_tx.send(CaptureStatus {
                        active: false,
                        backend: "pulse-native".into(),
                        source: requested_source.clone(),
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

    #[test]
    fn parses_linux_source_targets_including_devices_output_formats() {
        assert_eq!(
            parse_linux_source_target(""),
            LinuxSourceTarget::DefaultMonitor
        );
        assert_eq!(
            parse_linux_source_target("default"),
            LinuxSourceTarget::DefaultMonitor
        );
        assert_eq!(
            parse_linux_source_target("@DEFAULT_MONITOR@"),
            LinuxSourceTarget::DefaultMonitor
        );
        assert_eq!(parse_linux_source_target("auto"), LinuxSourceTarget::Auto);
        assert_eq!(
            parse_linux_source_target("sink-input:77"),
            LinuxSourceTarget::SinkInputIndex(77)
        );
        assert_eq!(
            parse_linux_source_target("stream:42"),
            LinuxSourceTarget::SinkInputIndex(42)
        );
        assert_eq!(
            parse_linux_source_target("pw-node:99 (PathOfExile)"),
            LinuxSourceTarget::SinkInputIndex(99)
        );
        assert_eq!(
            parse_linux_source_target("source:61"),
            LinuxSourceTarget::SourceIndex(61)
        );
        assert_eq!(
            parse_linux_source_target("process:PathOfExileSteam.exe (stream 77)"),
            LinuxSourceTarget::ProcessName("PathOfExileSteam.exe".into())
        );
        assert_eq!(
            parse_linux_source_target("process:"),
            LinuxSourceTarget::Auto
        );
        assert_eq!(
            parse_linux_source_target("alsa_output.pci.monitor"),
            LinuxSourceTarget::SourceName("alsa_output.pci.monitor".into())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn discovers_pulse_sockets_and_parses_pulse_server_strings() {
        use std::path::PathBuf;

        let parsed = linux::parse_pulse_server_unix_paths(
            "{deadbeef}unix:/run/user/1000/pulse/native tcp:127.0.0.1:4713 /tmp/custom.sock",
        );
        assert_eq!(
            parsed,
            vec![
                PathBuf::from("/run/user/1000/pulse/native"),
                PathBuf::from("/tmp/custom.sock"),
            ]
        );

        let candidates = linux::discover_pulse_socket_candidates(
            Some("unix:/tmp/env-pulse.sock"),
            Some("/tmp/pulse-rt"),
            Some("/run/user/1000"),
            None,
            None,
            Some(1000),
        );
        assert_eq!(candidates[0], PathBuf::from("/tmp/env-pulse.sock"));
        assert!(candidates.contains(&PathBuf::from("/tmp/pulse-rt/native")));
        assert!(candidates.contains(&PathBuf::from("/tmp/pulse-rt/pulse/native")));
        assert!(candidates.contains(&PathBuf::from("/run/user/1000/pulse/native")));
        assert!(candidates.contains(&PathBuf::from("/var/run/pulse/native")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pulse_packet_reader_handles_fragmented_coalesced_and_oversized_packets() {
        use pulseaudio::protocol;

        let mut wire = Vec::new();
        protocol::write_memblock(&mut wire, 3, &[1, 2, 3, 4], 0).unwrap();
        protocol::write_memblock(&mut wire, 3, &[5, 6], 4).unwrap();

        let mut reader = linux::PulsePacketReader::default();
        // Feed byte-by-byte to prove fragmentation safety.
        let mut packets = Vec::new();
        for chunk in wire.chunks(3) {
            reader.push(chunk);
            while let Some(pkt) = reader.try_pop().unwrap() {
                packets.push(pkt);
            }
        }
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0].desc.channel, 3);
        assert_eq!(packets[0].payload, vec![1, 2, 3, 4]);
        assert_eq!(packets[1].payload, vec![5, 6]);

        // Oversized packet descriptor is rejected immediately without allocating.
        let mut bad = Vec::new();
        protocol::write_descriptor(
            &mut bad,
            &protocol::Descriptor {
                length: u32::MAX,
                channel: 0,
                offset: 0,
                flags: protocol::DescriptorFlags::empty(),
            },
        )
        .unwrap();
        reader.push(&bad);
        assert!(reader.try_pop().is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn decodes_all_pulse_pcm_formats_to_mono() {
        use pulseaudio::protocol::SampleFormat;

        // U8 stereo: [255 (~+1.0), 128 (0.0)] => ~+0.5
        let u8_mono = linux::decode_pulse_pcm_to_mono(&[255, 128], 2, SampleFormat::U8).unwrap();
        assert!((u8_mono[0] - 0.496).abs() < 0.01);

        // S16Be stereo: [+16384, +16384] => +0.5
        let mut s16be = Vec::new();
        s16be.extend_from_slice(&16384_i16.to_be_bytes());
        s16be.extend_from_slice(&16384_i16.to_be_bytes());
        let s16be_mono = linux::decode_pulse_pcm_to_mono(&s16be, 2, SampleFormat::S16Be).unwrap();
        assert!((s16be_mono[0] - 0.5).abs() < 1e-4);

        // Float32Be stereo with NaN sanitization: [NaN, 0.8] => +0.4
        let mut f32be = Vec::new();
        f32be.extend_from_slice(&f32::NAN.to_be_bytes());
        f32be.extend_from_slice(&0.8_f32.to_be_bytes());
        let f32be_mono =
            linux::decode_pulse_pcm_to_mono(&f32be, 2, SampleFormat::Float32Be).unwrap();
        assert!((f32be_mono[0] - 0.4).abs() < 1e-5);

        // S24In32Le stereo: [+4194304 (+0.5), +4194304 (+0.5)] => +0.5
        let mut s24in32 = Vec::new();
        s24in32.extend_from_slice(&0x0040_0000_i32.to_le_bytes());
        s24in32.extend_from_slice(&0x0040_0000_i32.to_le_bytes());
        let s24_mono =
            linux::decode_pulse_pcm_to_mono(&s24in32, 2, SampleFormat::S24In32Le).unwrap();
        assert!((s24_mono[0] - 0.5).abs() < 1e-4);

        // S32Be mono: +0.5
        let s32be = (1_i32 << 30).to_be_bytes();
        let s32be_mono = linux::decode_pulse_pcm_to_mono(&s32be, 1, SampleFormat::S32Be).unwrap();
        assert!((s32be_mono[0] - 0.5).abs() < 1e-4);

        assert!(linux::decode_pulse_pcm_to_mono(&[0, 0], 1, SampleFormat::Alaw).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn matches_poe2_sink_inputs_and_prefers_uncorked_streams() {
        use pulseaudio::protocol::{Prop, Props, SinkInputInfo};
        use std::collections::HashSet;
        use std::ffi::CString;

        let mut props_corked = Props::new();
        props_corked.set(Prop::ApplicationName, c"Path of Exile 2");
        let corked = SinkInputInfo {
            index: 10,
            name: CString::new("FMOD").unwrap(),
            props: props_corked,
            corked: true,
            ..Default::default()
        };

        let mut props_active = Props::new();
        props_active.set(Prop::ApplicationProcessBinary, c"PathOfExileSteam.exe");
        let active = SinkInputInfo {
            index: 20,
            name: CString::new("winepulse").unwrap(),
            props: props_active,
            corked: false,
            ..Default::default()
        };

        let inputs = vec![corked, active];
        let mut skip = HashSet::new();
        let picked = linux::find_matching_sink_input(&inputs, "pathofexile", &skip).unwrap();
        assert_eq!(picked.index, 20);
        assert_eq!(
            linux::sink_input_display_name(picked),
            "PathOfExileSteam.exe"
        );

        skip.insert(20);
        let fallback = linux::find_matching_sink_input(&inputs, "pathofexile", &skip).unwrap();
        assert_eq!(fallback.index, 10);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn mock_pulse_native_server_lists_sources_streams_jackpot_to_dsp_and_handles_reattach() {
        use crate::config::{AppConfig, default_audible_signature};
        use crate::dsp::TonePatternDetector;
        use crate::sounds::render_signature_samples;
        use pulseaudio::protocol::{self, Command, Prop, Props, SampleFormat};
        use std::collections::HashSet;
        use std::ffi::CString;
        use std::io::Cursor;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use tempfile::tempdir;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixListener;

        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("pulse-native");
        let listener = UnixListener::bind(&sock_path).unwrap();

        let reject_direct_input = Arc::new(AtomicBool::new(true));
        let reject_flag = reject_direct_input.clone();
        let saw_delete = Arc::new(AtomicBool::new(false));
        let saw_delete_srv = saw_delete.clone();

        // Synthesize a real audible jackpot cue as interleaved stereo Float32Le PCM.
        let jackpot_sig = default_audible_signature("jackpot").unwrap();
        let mono_cue = render_signature_samples(&jackpot_sig, 48_000, 70, 28, 0.35);
        let mut stereo_pcm = Vec::with_capacity(mono_cue.len() * 8);
        for s in mono_cue {
            stereo_pcm.extend_from_slice(&s.to_le_bytes());
            stereo_pcm.extend_from_slice(&s.to_le_bytes());
        }
        // Pad with 100ms silence so overlapping detector windows flush completely.
        stereo_pcm.resize(stereo_pcm.len() + 4800 * 8, 0);
        let pcm_shared = Arc::new(stereo_pcm);

        let server_task = tokio::spawn(async move {
            for _conn_idx in 0..3 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let reject_flag = reject_flag.clone();
                let saw_delete_srv = saw_delete_srv.clone();
                let pcm_shared = pcm_shared.clone();

                tokio::spawn(async move {
                    let mut reader = linux::PulsePacketReader::default();
                    let mut scratch = [0u8; 8192];
                    let proto = protocol::MAX_VERSION;

                    loop {
                        let pkt = loop {
                            if let Ok(Some(p)) = reader.try_pop() {
                                break p;
                            }
                            match sock.read(&mut scratch).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => reader.push(&scratch[..n]),
                            }
                        };
                        if pkt.desc.channel != u32::MAX {
                            continue;
                        }
                        let mut cursor = Cursor::new(pkt.payload.as_slice());
                        let Ok((seq, cmd)) = Command::read_tag_prefixed(&mut cursor, proto) else {
                            return;
                        };
                        match cmd {
                            Command::Auth(_) => {
                                let mut out = Vec::new();
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::AuthReply {
                                        version: proto,
                                        use_memfd: false,
                                        use_shm: false,
                                    },
                                    proto,
                                )
                                .unwrap();
                                if sock.write_all(&out).await.is_err() {
                                    return;
                                }
                            }
                            Command::SetClientName(_) => {
                                let mut out = Vec::new();
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::SetClientNameReply { client_id: 1 },
                                    proto,
                                )
                                .unwrap();
                                if sock.write_all(&out).await.is_err() {
                                    return;
                                }
                            }
                            Command::GetServerInfo => {
                                let mut out = Vec::new();
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::ServerInfo {
                                        server_name: Some(
                                            c"PulseAudio (on PipeWire 1.6.12)".to_owned(),
                                        ),
                                        default_sink_name: Some(c"alsa_output.pci".to_owned()),
                                        default_source_name: Some(c"alsa_input.mic".to_owned()),
                                        sample_spec: protocol::SampleSpec {
                                            format: SampleFormat::Float32Le,
                                            channels: 2,
                                            sample_rate: 48_000,
                                        },
                                        channel_map: protocol::ChannelMap::stereo(),
                                        ..Default::default()
                                    },
                                    proto,
                                )
                                .unwrap();
                                if sock.write_all(&out).await.is_err() {
                                    return;
                                }
                            }
                            Command::GetSourceInfoList => {
                                let list: protocol::SourceInfoList = vec![
                                    protocol::SourceInfo {
                                        index: 61,
                                        name: CString::new("alsa_output.pci.monitor").unwrap(),
                                        description: Some(c"Monitor of PCI Audio".to_owned()),
                                        monitor_of_sink_index: Some(1),
                                        monitor_of_sink_name: Some(c"alsa_output.pci".to_owned()),
                                        sample_spec: protocol::SampleSpec {
                                            format: SampleFormat::Float32Le,
                                            channels: 2,
                                            sample_rate: 48_000,
                                        },
                                        channel_map: protocol::ChannelMap::stereo(),
                                        ..Default::default()
                                    },
                                    protocol::SourceInfo {
                                        index: 62,
                                        name: CString::new("alsa_input.mic").unwrap(),
                                        description: Some(c"USB Mic".to_owned()),
                                        sample_spec: protocol::SampleSpec {
                                            format: SampleFormat::S16Le,
                                            channels: 1,
                                            sample_rate: 48_000,
                                        },
                                        channel_map: protocol::ChannelMap::mono(),
                                        ..Default::default()
                                    },
                                ];
                                let mut out = Vec::new();
                                protocol::encode_reply_message(&mut out, seq, &list, proto)
                                    .unwrap();
                                if sock.write_all(&out).await.is_err() {
                                    return;
                                }
                            }
                            Command::GetSinkInputInfoList => {
                                let mut props = Props::new();
                                props.set(Prop::ApplicationName, c"Path of Exile 2");
                                props.set(Prop::ApplicationProcessBinary, c"PathOfExileSteam.exe");
                                let list: protocol::SinkInputInfoList =
                                    vec![protocol::SinkInputInfo {
                                        index: 77,
                                        name: CString::new("FMOD Audio").unwrap(),
                                        props,
                                        sample_spec: protocol::SampleSpec {
                                            format: SampleFormat::Float32Le,
                                            channels: 2,
                                            sample_rate: 48_000,
                                        },
                                        channel_map: protocol::ChannelMap::stereo(),
                                        ..Default::default()
                                    }];
                                let mut out = Vec::new();
                                protocol::encode_reply_message(&mut out, seq, &list, proto)
                                    .unwrap();
                                if sock.write_all(&out).await.is_err() {
                                    return;
                                }
                            }
                            Command::CreateRecordStream(params) => {
                                if params.direct_on_input_index.is_some()
                                    && reject_flag.load(Ordering::Relaxed)
                                {
                                    let mut out = Vec::new();
                                    protocol::write_error(
                                        &mut out,
                                        seq,
                                        &protocol::PulseError::AccessDenied,
                                    )
                                    .unwrap();
                                    if sock.write_all(&out).await.is_err() {
                                        return;
                                    }
                                    continue;
                                }
                                let reply = protocol::CreateRecordStreamReply {
                                    channel: 5,
                                    stream_index: 500,
                                    buffer_attr: params.buffer_attr,
                                    sample_spec: params.sample_spec,
                                    channel_map: params.channel_map,
                                    sink_index: params.source_index.unwrap_or(61),
                                    sink_name: Some(c"alsa_output.pci.monitor".to_owned()),
                                    suspended: false,
                                    stream_latency: 25_000,
                                    format: protocol::FormatInfo::default(),
                                };
                                let mut out = Vec::new();
                                protocol::encode_reply_message(&mut out, seq, &reply, proto)
                                    .unwrap();
                                if sock.write_all(&out).await.is_err() {
                                    return;
                                }
                            }
                            Command::Subscribe(_) => {
                                let mut out = Vec::new();
                                protocol::encode_ack_message(seq, &mut out).unwrap();
                                if sock.write_all(&out).await.is_err() {
                                    return;
                                }
                                // Stream the synthesized jackpot cue in deliberately odd-sized chunks!
                                let mut offset = 0u64;
                                for chunk in pcm_shared.chunks(1003) {
                                    let mut pkt_bytes = Vec::new();
                                    protocol::write_memblock(&mut pkt_bytes, 5, chunk, offset)
                                        .unwrap();
                                    offset += chunk.len() as u64;
                                    if sock.write_all(&pkt_bytes).await.is_err() {
                                        return;
                                    }
                                }
                                // On the first capture session (fallback monitor), kill stream to test reattach!
                                if reject_flag.load(Ordering::Relaxed) {
                                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                                    let mut kill = Vec::new();
                                    protocol::encode_command_message(
                                        &mut kill,
                                        u32::MAX,
                                        &Command::RecordStreamKilled(500),
                                        proto,
                                    )
                                    .unwrap();
                                    let _ = sock.write_all(&kill).await;
                                }
                            }
                            Command::DeleteRecordStream(_) => {
                                saw_delete_srv.store(true, Ordering::Relaxed);
                                return;
                            }
                            _ => {}
                        }
                    }
                });
            }
        });

        // 1. Verify synchronous source & PoE2 stream listing over the Unix socket.
        let sock_for_list = sock_path.clone();
        let listed = tokio::task::spawn_blocking(move || {
            linux::list_sources_on_socket(&sock_for_list, &[]).unwrap()
        })
        .await
        .unwrap();
        assert_eq!(listed.len(), 3);
        assert!(
            listed
                .iter()
                .any(|s| s.name == "alsa_output.pci.monitor" && s.is_default)
        );
        assert!(
            listed
                .iter()
                .any(|s| s.name == "alsa_input.mic" && s.kind == "input")
        );
        assert!(
            listed
                .iter()
                .any(|s| s.id == "sink-input:77" && s.kind == "poe2-app-stream")
        );

        // 2. Verify fallback from rejected direct_on_input -> default monitor -> DSP jackpot match -> RecordStreamKilled reattach!
        let (tx, mut rx) = mpsc::channel(256);
        let (status_tx, status_rx) = watch::channel(CaptureStatus {
            active: false,
            backend: String::new(),
            source: String::new(),
            sample_rate: 48_000,
            last_error: None,
        });
        let (_stop_tx, mut stop_rx) = watch::channel(false);
        let mut failed_inputs = HashSet::new();

        linux::run_native_pulse_session_on_socket(
            &sock_path,
            &[],
            "auto",
            48_000,
            &tx,
            &status_tx,
            &mut stop_rx,
            &mut failed_inputs,
        )
        .await
        .unwrap();

        assert!(failed_inputs.contains(&77));
        assert_eq!(status_rx.borrow().backend, "pipewire-pulse");
        assert_eq!(status_rx.borrow().source, "alsa_output.pci.monitor");

        let cfg = AppConfig::default();
        let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
        let mut matched_tiers = Vec::new();
        while let Ok(chunk) = rx.try_recv() {
            for m in detector.push(&chunk.samples) {
                matched_tiers.push(m.tier);
            }
        }
        assert_eq!(matched_tiers, vec!["jackpot".to_string()]);

        // 3. Verify direct per-app stream capture when server accepts direct_on_input + clean shutdown!
        reject_direct_input.store(false, Ordering::Relaxed);
        saw_delete.store(false, Ordering::Relaxed);
        let (tx2, mut rx2) = mpsc::channel(256);
        let (status_tx2, mut status_rx2) = watch::channel(CaptureStatus {
            active: false,
            backend: String::new(),
            source: String::new(),
            sample_rate: 48_000,
            last_error: None,
        });
        let (stop_tx2, mut stop_rx2) = watch::channel(false);
        let sock2 = sock_path.clone();

        let cap_task = tokio::spawn(async move {
            let mut empty_failed = HashSet::new();
            linux::run_native_pulse_session_on_socket(
                &sock2,
                &[],
                "auto",
                48_000,
                &tx2,
                &status_tx2,
                &mut stop_rx2,
                &mut empty_failed,
            )
            .await
        });

        tokio::time::timeout(std::time::Duration::from_secs(2), status_rx2.changed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status_rx2.borrow().backend, "pipewire-pulse-app");
        assert!(status_rx2.borrow().source.contains("Path of Exile 2"));
        assert!(status_rx2.borrow().source.contains("stream 77"));

        let first_chunk = tokio::time::timeout(std::time::Duration::from_secs(2), rx2.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(!first_chunk.samples.is_empty());

        let _ = stop_tx2.send(true);
        cap_task.await.unwrap().unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(saw_delete.load(Ordering::Relaxed));

        let _ = server_task.await;
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn stale_socket_is_skipped_in_favor_of_next_live_candidate() {
        use pulseaudio::protocol::{self, Command, SampleFormat};
        use std::ffi::CString;
        use std::io::Cursor;
        use std::os::unix::net::UnixListener as StdUnixListener;
        use tempfile::tempdir;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixListener;

        let dir = tempdir().unwrap();
        let stale_path = dir.path().join("stale.sock");
        // Bind and immediately drop to leave a real dead Unix socket file on disk.
        {
            let _dead = StdUnixListener::bind(&stale_path).unwrap();
        }
        assert!(stale_path.exists());

        let live_path = dir.path().join("live.sock");
        let listener = UnixListener::bind(&live_path).unwrap();

        let srv = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut reader = linux::PulsePacketReader::default();
                    let mut scratch = [0u8; 4096];
                    let proto = protocol::MAX_VERSION;
                    loop {
                        let pkt = loop {
                            if let Ok(Some(p)) = reader.try_pop() {
                                break p;
                            }
                            match sock.read(&mut scratch).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => reader.push(&scratch[..n]),
                            }
                        };
                        if pkt.desc.channel != u32::MAX {
                            continue;
                        }
                        let mut cursor = Cursor::new(pkt.payload.as_slice());
                        let Ok((seq, cmd)) = Command::read_tag_prefixed(&mut cursor, proto) else {
                            return;
                        };
                        let mut out = Vec::new();
                        match cmd {
                            Command::Auth(_) => {
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::AuthReply {
                                        version: proto,
                                        use_memfd: false,
                                        use_shm: false,
                                    },
                                    proto,
                                )
                                .unwrap();
                            }
                            Command::SetClientName(_) => {
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::SetClientNameReply { client_id: 1 },
                                    proto,
                                )
                                .unwrap();
                            }
                            Command::GetServerInfo => {
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::ServerInfo {
                                        server_name: Some(c"PulseAudio (on PipeWire)".to_owned()),
                                        default_sink_name: Some(c"alsa_output.main".to_owned()),
                                        ..Default::default()
                                    },
                                    proto,
                                )
                                .unwrap();
                            }
                            Command::GetSourceInfoList => {
                                let list: protocol::SourceInfoList = vec![protocol::SourceInfo {
                                    index: 10,
                                    name: CString::new("alsa_output.main.monitor").unwrap(),
                                    monitor_of_sink_index: Some(1),
                                    monitor_of_sink_name: Some(c"alsa_output.main".to_owned()),
                                    sample_spec: protocol::SampleSpec {
                                        format: SampleFormat::Float32Le,
                                        channels: 2,
                                        sample_rate: 48_000,
                                    },
                                    channel_map: protocol::ChannelMap::stereo(),
                                    ..Default::default()
                                }];
                                protocol::encode_reply_message(&mut out, seq, &list, proto)
                                    .unwrap();
                            }
                            Command::GetSinkInputInfoList => {
                                let empty: protocol::SinkInputInfoList = vec![];
                                protocol::encode_reply_message(&mut out, seq, &empty, proto)
                                    .unwrap();
                            }
                            _ => continue,
                        }
                        if sock.write_all(&out).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });

        let candidates = vec![stale_path.clone(), live_path.clone()];
        let c_for_list = candidates.clone();
        let listed = tokio::task::spawn_blocking(move || {
            linux::list_sources_from_candidates(&c_for_list, &[]).unwrap()
        })
        .await
        .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "alsa_output.main.monitor");
        assert!(listed[0].is_default);

        let (_stop_tx, mut stop_rx) = watch::channel(false);
        let (connected_path, _stream) =
            linux::connect_first_pulse_socket_async(&candidates, &mut stop_rx)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(connected_path, live_path);

        drop(_stream);
        let _ = srv.await;
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn mock_pulse_native_handles_moved_channel_id_default_switch_corked_upgrade_and_bad_format()
     {
        use pulseaudio::protocol::{self, Command, Prop, Props, SampleFormat};
        use std::collections::HashSet;
        use std::ffi::CString;
        use std::io::Cursor;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tempfile::tempdir;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixListener;

        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("pulse-edge.sock");
        let listener = UnixListener::bind(&sock_path).unwrap();

        // Scenarios:
        // conn 0: negotiates unsupported SampleFormat::Alaw -> must fail upfront before active=true
        // conn 1: default monitor, sends RecordStreamMoved using channel ID (0 != stream_index 2740),
        //         then SubscribeEvent(Server, Changed) with new default sink -> breaks capture cleanly
        // conn 2: starts with corked PoE2 sink-input #10, then SubscribeEvent(SinkInput, New) adds
        //         uncorked PoE2 sink-input #20 -> upgrades cleanly
        let conn_counter = Arc::new(AtomicUsize::new(0));
        let conn_counter_srv = conn_counter.clone();

        let srv = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let conn_id = conn_counter_srv.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut reader = linux::PulsePacketReader::default();
                    let mut scratch = [0u8; 4096];
                    let proto = protocol::MAX_VERSION;
                    let mut server_info_calls = 0usize;
                    let mut sink_input_calls = 0usize;

                    loop {
                        let pkt = loop {
                            if let Ok(Some(p)) = reader.try_pop() {
                                break p;
                            }
                            match sock.read(&mut scratch).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => reader.push(&scratch[..n]),
                            }
                        };
                        if pkt.desc.channel != u32::MAX {
                            continue;
                        }
                        let mut cursor = Cursor::new(pkt.payload.as_slice());
                        let Ok((seq, cmd)) = Command::read_tag_prefixed(&mut cursor, proto) else {
                            return;
                        };
                        let mut out = Vec::new();
                        match cmd {
                            Command::Auth(_) => {
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::AuthReply {
                                        version: proto,
                                        use_memfd: false,
                                        use_shm: false,
                                    },
                                    proto,
                                )
                                .unwrap();
                            }
                            Command::SetClientName(_) => {
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::SetClientNameReply { client_id: 1 },
                                    proto,
                                )
                                .unwrap();
                            }
                            Command::GetServerInfo => {
                                server_info_calls += 1;
                                let sink_name = if conn_id == 1 && server_info_calls >= 2 {
                                    c"alsa_output.usb_dac".to_owned()
                                } else {
                                    c"alsa_output.pci".to_owned()
                                };
                                protocol::encode_reply_message(
                                    &mut out,
                                    seq,
                                    &protocol::ServerInfo {
                                        server_name: Some(c"PulseAudio (on PipeWire)".to_owned()),
                                        default_sink_name: Some(sink_name),
                                        ..Default::default()
                                    },
                                    proto,
                                )
                                .unwrap();
                            }
                            Command::GetSourceInfoList => {
                                let list: protocol::SourceInfoList = vec![protocol::SourceInfo {
                                    index: 61,
                                    name: CString::new("alsa_output.pci.monitor").unwrap(),
                                    monitor_of_sink_index: Some(1),
                                    monitor_of_sink_name: Some(c"alsa_output.pci".to_owned()),
                                    sample_spec: protocol::SampleSpec {
                                        format: SampleFormat::Float32Le,
                                        channels: 2,
                                        sample_rate: 48_000,
                                    },
                                    channel_map: protocol::ChannelMap::stereo(),
                                    ..Default::default()
                                }];
                                protocol::encode_reply_message(&mut out, seq, &list, proto)
                                    .unwrap();
                            }
                            Command::GetSinkInputInfoList => {
                                sink_input_calls += 1;
                                let list: protocol::SinkInputInfoList = if conn_id == 2 {
                                    let mut p10 = Props::new();
                                    p10.set(Prop::ApplicationName, c"Path of Exile 2");
                                    let mut v = vec![protocol::SinkInputInfo {
                                        index: 10,
                                        name: CString::new("FMOD").unwrap(),
                                        props: p10,
                                        corked: true,
                                        ..Default::default()
                                    }];
                                    if sink_input_calls >= 2 {
                                        let mut p20 = Props::new();
                                        p20.set(Prop::ApplicationName, c"Path of Exile 2");
                                        v.push(protocol::SinkInputInfo {
                                            index: 20,
                                            name: CString::new("FMOD Active").unwrap(),
                                            props: p20,
                                            corked: false,
                                            ..Default::default()
                                        });
                                    }
                                    v
                                } else {
                                    vec![]
                                };
                                protocol::encode_reply_message(&mut out, seq, &list, proto)
                                    .unwrap();
                            }
                            Command::CreateRecordStream(params) => {
                                let fmt = if conn_id == 0 {
                                    SampleFormat::Alaw
                                } else {
                                    SampleFormat::Float32Le
                                };
                                let reply = protocol::CreateRecordStreamReply {
                                    channel: 0,
                                    stream_index: 2740,
                                    buffer_attr: params.buffer_attr,
                                    sample_spec: protocol::SampleSpec {
                                        format: fmt,
                                        channels: 2,
                                        sample_rate: 48_000,
                                    },
                                    channel_map: params.channel_map,
                                    sink_index: 61,
                                    sink_name: Some(c"alsa_output.pci.monitor".to_owned()),
                                    suspended: false,
                                    stream_latency: 25_000,
                                    format: protocol::FormatInfo::default(),
                                };
                                protocol::encode_reply_message(&mut out, seq, &reply, proto)
                                    .unwrap();
                            }
                            Command::Subscribe(_) => {
                                protocol::encode_ack_message(seq, &mut out).unwrap();
                                if sock.write_all(&out).await.is_err() {
                                    return;
                                }
                                out.clear();
                                if conn_id == 1 {
                                    // Real PulseAudio/PipeWire sends channel ID (0), NOT global stream_index (2740)!
                                    let moved = protocol::RecordStreamMovedParams {
                                        stream_index: 0,
                                        device_index: 62,
                                        device_name: c"moved_output.monitor".to_owned(),
                                        device_suspended: false,
                                        buffer_attr: Default::default(),
                                        configured_source_latency: 20_000,
                                    };
                                    protocol::encode_command_message(
                                        &mut out,
                                        u32::MAX,
                                        &Command::RecordStreamMoved(moved),
                                        proto,
                                    )
                                    .unwrap();
                                    let _ = sock.write_all(&out).await;
                                    out.clear();

                                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                                    let ev = protocol::SubscriptionEvent {
                                        event_facility: protocol::SubscriptionEventFacility::Server,
                                        event_type: protocol::SubscriptionEventType::Changed,
                                        index: None,
                                    };
                                    protocol::encode_command_message(
                                        &mut out,
                                        u32::MAX,
                                        &Command::SubscribeEvent(ev),
                                        proto,
                                    )
                                    .unwrap();
                                    let _ = sock.write_all(&out).await;
                                } else if conn_id == 2 {
                                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                                    let ev = protocol::SubscriptionEvent {
                                        event_facility:
                                            protocol::SubscriptionEventFacility::SinkInput,
                                        event_type: protocol::SubscriptionEventType::New,
                                        index: Some(20),
                                    };
                                    protocol::encode_command_message(
                                        &mut out,
                                        u32::MAX,
                                        &Command::SubscribeEvent(ev),
                                        proto,
                                    )
                                    .unwrap();
                                    let _ = sock.write_all(&out).await;
                                }
                                continue;
                            }
                            Command::DeleteRecordStream(_) => return,
                            _ => continue,
                        }
                        if !out.is_empty() && sock.write_all(&out).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });

        // Conn 0: unsupported SampleFormat::Alaw fails immediately before setting active=true.
        let (tx0, _rx0) = mpsc::channel(16);
        let (st_tx0, st_rx0) = watch::channel(CaptureStatus {
            active: false,
            backend: String::new(),
            source: String::new(),
            sample_rate: 48_000,
            last_error: None,
        });
        let (_stop0, mut stop_rx0) = watch::channel(false);
        let mut failed0 = HashSet::new();
        let err0 = linux::run_native_pulse_session_on_socket(
            &sock_path,
            &[],
            "default",
            48_000,
            &tx0,
            &st_tx0,
            &mut stop_rx0,
            &mut failed0,
        )
        .await
        .unwrap_err();
        assert!(err0.to_string().contains("unsupported sample format"));
        assert!(!st_rx0.borrow().active);

        // Conn 1: RecordStreamMoved (channel 0 != stream_index 2740) updates status.source,
        // and SubscribeEvent(Server, Changed) triggers clean reattach exit.
        let (tx1, _rx1) = mpsc::channel(16);
        let (st_tx1, st_rx1) = watch::channel(CaptureStatus {
            active: false,
            backend: String::new(),
            source: String::new(),
            sample_rate: 48_000,
            last_error: None,
        });
        let (_stop1, mut stop_rx1) = watch::channel(false);
        let mut failed1 = HashSet::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            linux::run_native_pulse_session_on_socket(
                &sock_path,
                &[],
                "default",
                48_000,
                &tx1,
                &st_tx1,
                &mut stop_rx1,
                &mut failed1,
            ),
        )
        .await
        .expect("default-sink hot-switch should exit within 3s")
        .unwrap();
        assert_eq!(st_rx1.borrow().source, "moved_output.monitor");

        // Conn 2: corked PoE2 stream #10 upgrades cleanly when uncorked PoE2 stream #20 appears.
        let (tx2, _rx2) = mpsc::channel(16);
        let (st_tx2, st_rx2) = watch::channel(CaptureStatus {
            active: false,
            backend: String::new(),
            source: String::new(),
            sample_rate: 48_000,
            last_error: None,
        });
        let (_stop2, mut stop_rx2) = watch::channel(false);
        let mut failed2 = HashSet::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            linux::run_native_pulse_session_on_socket(
                &sock_path,
                &[],
                "auto",
                48_000,
                &tx2,
                &st_tx2,
                &mut stop_rx2,
                &mut failed2,
            ),
        )
        .await
        .expect("corked-to-uncorked upgrade should exit within 3s")
        .unwrap();
        assert!(st_rx2.borrow().source.contains("stream 10"));

        let _ = srv.await;
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "requires a live local PipeWire/PulseAudio daemon"]
    async fn live_host_pulse_socket_capture_smoke_test() {
        let sock = linux::find_pulse_socket().expect("host pulse socket");
        let cookie = linux::read_pulse_cookie();
        let sources = linux::list_sources_on_socket(&sock, &cookie).expect("list_sources");
        assert!(!sources.is_empty(), "expected at least one audio source");

        let (tx, mut rx) = mpsc::channel(64);
        let (status_tx, mut status_rx) = watch::channel(CaptureStatus {
            active: false,
            backend: String::new(),
            source: String::new(),
            sample_rate: 48_000,
            last_error: None,
        });
        let (stop_tx, mut stop_rx) = watch::channel(false);
        let sock_clone = sock.clone();
        let cookie_clone = cookie.clone();
        let task = tokio::spawn(async move {
            let mut failed = std::collections::HashSet::new();
            linux::run_native_pulse_session_on_socket(
                &sock_clone,
                &cookie_clone,
                "auto",
                48_000,
                &tx,
                &status_tx,
                &mut stop_rx,
                &mut failed,
            )
            .await
        });

        tokio::time::timeout(std::time::Duration::from_secs(2), status_rx.changed())
            .await
            .expect("status update within 2s")
            .unwrap();
        let st = status_rx.borrow().clone();
        eprintln!("LIVE STATUS: {st:?}");
        assert!(st.active);
        assert!(st.last_error.is_none());

        let chunk = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .expect("audio chunk within 2s")
            .expect("channel open");
        eprintln!(
            "LIVE CHUNK: {} samples @ {} Hz",
            chunk.samples.len(),
            chunk.sample_rate
        );
        assert!(!chunk.samples.is_empty());
        assert!(chunk.sample_rate >= 8_000);

        let _ = stop_tx.send(true);
        task.await.unwrap().unwrap();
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
