use crate::config::LogWatcherConfig;
use serde::{Deserialize, Serialize};
use std::fs::{File, Metadata};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tokio::sync::watch;
use tokio::time::{Duration, sleep};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogEventKind {
    Death,
    LevelUp,
    Whisper,
    AreaEntered,
}

impl LogEventKind {
    pub fn tier_name(&self) -> &'static str {
        match self {
            Self::Death => "death",
            Self::LevelUp => "level_up",
            Self::Whisper => "whisper",
            Self::AreaEntered => "area_entered",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedLogEvent {
    pub kind: LogEventKind,
    pub label: String,
    pub raw_line: String,
}

/// Auto-discover Path of Exile 2 `Client.txt` across Windows and Linux Steam/Proton installs.
pub fn discover_client_log_paths() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    for steam_root in crate::filter::discover_steam_library_roots() {
        let p = steam_root
            .join("steamapps")
            .join("common")
            .join("Path of Exile 2")
            .join("logs")
            .join("Client.txt");
        if !candidates.contains(&p) {
            candidates.push(p);
        }
        #[cfg(not(windows))]
        {
            let proton_log = steam_root.join(
                "steamapps/compatdata/2694490/pfx/drive_c/users/steamuser/Documents/My Games/Path of Exile 2/logs/Client.txt",
            );
            if !candidates.contains(&proton_log) {
                candidates.push(proton_log);
            }
        }
    }

    #[cfg(windows)]
    {
        for root in [
            PathBuf::from(
                r"C:\Program Files (x86)\Grinding Gear Games\Path of Exile 2\logs\Client.txt",
            ),
            PathBuf::from(r"C:\Program Files\Grinding Gear Games\Path of Exile 2\logs\Client.txt"),
            PathBuf::from(r"C:\Program Files\Epic Games\PathOfExile2\logs\Client.txt"),
        ] {
            if !candidates.contains(&root) {
                candidates.push(root);
            }
        }
        if let Some(docs) = dirs::document_dir() {
            let p = docs
                .join("My Games")
                .join("Path of Exile 2")
                .join("logs")
                .join("Client.txt");
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }

    candidates.into_iter().filter(|p| p.exists()).collect()
}

/// Parse a single Path of Exile 2 `Client.txt` line into a structured event if relevant.
pub fn parse_client_log_line(line: &str) -> Option<ParsedLogEvent> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Standard header: `YYYY/MM/DD HH:MM:SS <ticks> <hex> [INFO Client <pid>] <message>`
    let marker = "] ";
    let idx = trimmed.find(marker)?;
    let prefix = &trimmed[..idx];
    if !prefix.contains("Client ") {
        return None;
    }
    let message = trimmed[idx + marker.len()..].trim();
    if message.is_empty() {
        return None;
    }

    // 1. Incoming whispers: `@From <Player>: <Message>`
    if let Some(rest) = message.strip_prefix("@From ") {
        let sender = rest
            .split(':')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Exile");
        return Some(ParsedLogEvent {
            kind: LogEventKind::Whisper,
            label: format!("Whisper from {sender}"),
            raw_line: trimmed.to_string(),
        });
    }

    // Ignore outgoing/general chat messages so chat text can never spoof system events.
    if message.starts_with("@To ")
        || message.starts_with('#')
        || message.starts_with('$')
        || message.starts_with('&')
        || message.starts_with('%')
    {
        return None;
    }

    let body = message.strip_prefix(": ").unwrap_or(message);

    // 2. Area transitions: `: You have entered <Zone>.`
    if let Some(zone) = body.strip_prefix("You have entered ") {
        let zone_name = zone.trim_end_matches('.').trim();
        if !zone_name.is_empty() {
            return Some(ParsedLogEvent {
                kind: LogEventKind::AreaEntered,
                label: format!("Entered {zone_name}"),
                raw_line: trimmed.to_string(),
            });
        }
    }

    // 3. Player death: `<Char> has been slain.` or `Player died, killer=...`
    if let Some(char_name) = body.strip_suffix(" has been slain.") {
        let char_name = char_name.trim();
        if !char_name.is_empty() && !char_name.contains(':') {
            return Some(ParsedLogEvent {
                kind: LogEventKind::Death,
                label: format!("{char_name} slain"),
                raw_line: trimmed.to_string(),
            });
        }
    }
    if body.starts_with("Player died") && !body.contains(':') {
        return Some(ParsedLogEvent {
            kind: LogEventKind::Death,
            label: "Player died".to_string(),
            raw_line: trimmed.to_string(),
        });
    }

    // 4. Level up: `<Char> (Class) is now level <N>` or `<Char> is now level <N>`
    if let Some((who, lvl_part)) = body.split_once(" is now level ") {
        let who = who.trim();
        let lvl = lvl_part.trim().trim_end_matches('.');
        if !who.is_empty()
            && !who.contains(':')
            && lvl.chars().all(|c| c.is_ascii_digit())
            && !lvl.is_empty()
        {
            return Some(ParsedLogEvent {
                kind: LogEventKind::LevelUp,
                label: format!("{who} reached level {lvl}"),
                raw_line: trimmed.to_string(),
            });
        }
    }

    None
}

pub fn event_enabled(cfg: &LogWatcherConfig, kind: &LogEventKind) -> bool {
    match kind {
        LogEventKind::Death => cfg.on_death,
        LogEventKind::LevelUp => cfg.on_level_up,
        LogEventKind::Whisper => cfg.on_whisper,
        LogEventKind::AreaEntered => cfg.on_area_entered,
    }
}

pub fn resolve_client_log_path(cfg: &LogWatcherConfig) -> Option<PathBuf> {
    if let Some(explicit) = &cfg.client_log_path {
        return Some(explicit.clone());
    }
    discover_client_log_paths().into_iter().next()
}

/// Tail a Path of Exile 2 `Client.txt` file, emitting enabled events to `on_event`.
/// Seeks to EOF on startup so historical log lines never fire.
/// Handles file creation, truncation, and log rotation gracefully.
pub async fn run_log_watcher<F>(
    path: PathBuf,
    cfg: LogWatcherConfig,
    mut shutdown: watch::Receiver<bool>,
    mut on_event: F,
) where
    F: FnMut(ParsedLogEvent) + Send,
{
    let mut offset: u64 = file_len(&path).unwrap_or(0);
    let mut initialized = path.exists();

    loop {
        if *shutdown.borrow() {
            break;
        }

        if let Ok(meta) = std::fs::metadata(&path) {
            let len = meta.len();
            if !initialized {
                // File just appeared after startup; seek to its current end.
                offset = len;
                initialized = true;
            } else if len < offset {
                // File truncated or rotated by PoE2; restart from 0.
                offset = 0;
            }

            if len > offset
                && let Ok(new_offset) = read_new_lines(&path, offset, &cfg, &mut on_event)
            {
                offset = new_offset;
            }
        }

        tokio::select! {
            _ = sleep(Duration::from_millis(200)) => {}
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
        }
    }
}

fn file_len(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m: Metadata| m.len())
}

fn read_new_lines<F>(
    path: &Path,
    offset: u64,
    cfg: &LogWatcherConfig,
    on_event: &mut F,
) -> std::io::Result<u64>
where
    F: FnMut(ParsedLogEvent),
{
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut reader = BufReader::new(file);
    let mut current_pos = offset;
    let mut raw_buf = Vec::new();

    loop {
        raw_buf.clear();
        let bytes = reader.read_until(b'\n', &mut raw_buf)?;
        if bytes == 0 {
            break;
        }
        // Only consume complete lines so we never parse a half-written log line mid-flush.
        if !raw_buf.ends_with(b"\n") {
            break;
        }
        current_pos += bytes as u64;
        let line = String::from_utf8_lossy(&raw_buf);
        if let Some(ev) = parse_client_log_line(&line)
            && event_enabled(cfg, &ev.kind)
        {
            on_event(ev);
        }
    }

    Ok(current_pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn parses_real_poe2_client_log_events() {
        let death = parse_client_log_line(
            "2026/12/09 12:05:30 1894200 c42 [INFO Client 4120] : WitchExile has been slain.",
        )
        .unwrap();
        assert_eq!(death.kind, LogEventKind::Death);
        assert_eq!(death.label, "WitchExile slain");

        let lvl = parse_client_log_line(
            "2026/12/09 12:06:10 1899000 a11 [INFO Client 4120] : WitchExile (Infernalist) is now level 84",
        )
        .unwrap();
        assert_eq!(lvl.kind, LogEventKind::LevelUp);
        assert_eq!(lvl.label, "WitchExile (Infernalist) reached level 84");

        let area = parse_client_log_line(
            "2026/12/09 12:07:00 1901000 b02 [INFO Client 4120] : You have entered The Ziggurat Refuge.",
        )
        .unwrap();
        assert_eq!(area.kind, LogEventKind::AreaEntered);
        assert_eq!(area.label, "Entered The Ziggurat Refuge");

        let whisper = parse_client_log_line(
            "2026/12/09 12:08:00 1902000 d19 [INFO Client 4120] @From BuyerName: Hi, I would like to buy your Divine Orb",
        )
        .unwrap();
        assert_eq!(whisper.kind, LogEventKind::Whisper);
        assert_eq!(whisper.label, "Whisper from BuyerName");
    }

    #[test]
    fn ignores_global_chat_spoofing_attempts() {
        assert!(
            parse_client_log_line(
                "2026/12/09 12:05:30 1894200 c42 [INFO Client 4120] #Troll: WitchExile has been slain."
            )
            .is_none()
        );
        assert!(
            parse_client_log_line(
                "2026/12/09 12:05:30 1894200 c42 [INFO Client 4120] @To Friend: You have entered Hideout."
            )
            .is_none()
        );
        assert!(
            parse_client_log_line(
                "2026/12/09 12:05:30 1894200 c42 [INFO Client 4120] Player died: haha local chat spoof"
            )
            .is_none()
        );
        assert!(
            parse_client_log_line(
                "2026/12/09 12:05:30 1894200 c42 [INFO Client 4120] LocalTroll: WitchExile has been slain."
            )
            .is_none()
        );
    }

    #[tokio::test]
    async fn tails_appended_lines_and_handles_truncation() {
        let mut tmp = NamedTempFile::new().unwrap();
        writeln!(
            tmp,
            "2026/12/09 12:00:00 100 a [INFO Client 1] : OldPlayer has been slain."
        )
        .unwrap();
        tmp.flush().unwrap();

        let path = tmp.path().to_path_buf();
        let cfg = LogWatcherConfig {
            enabled: true,
            client_log_path: Some(path.clone()),
            on_death: true,
            on_level_up: true,
            on_whisper: true,
            on_area_entered: false,
        };

        let (tx_stop, rx_stop) = watch::channel(false);
        let (tx_ev, mut rx_ev) = tokio::sync::mpsc::unbounded_channel();

        let watcher_path = path.clone();
        let handle = tokio::spawn(async move {
            run_log_watcher(watcher_path, cfg, rx_stop, move |ev| {
                let _ = tx_ev.send(ev);
            })
            .await;
        });

        sleep(Duration::from_millis(80)).await;
        // Historical line must NOT have fired.
        assert!(rx_ev.try_recv().is_err());

        // Append a new death line.
        writeln!(
            tmp,
            "2026/12/09 12:01:00 200 b [INFO Client 1] : Hero has been slain."
        )
        .unwrap();
        tmp.flush().unwrap();

        let ev = tokio::time::timeout(Duration::from_secs(2), rx_ev.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev.kind, LogEventKind::Death);
        assert_eq!(ev.label, "Hero slain");

        // Truncate and write a level-up line.
        std::fs::write(
            &path,
            "2026/12/09 12:02:00 300 c [INFO Client 1] : Hero is now level 50\n",
        )
        .unwrap();

        let ev2 = tokio::time::timeout(Duration::from_secs(2), rx_ev.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev2.kind, LogEventKind::LevelUp);

        let _ = tx_stop.send(true);
        let _ = handle.await;
    }
}
