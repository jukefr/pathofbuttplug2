use crate::config::{AppConfig, SoundMode};
use crate::sounds::{embed_watermark, tier_filename};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    Audio,
    Screen,
    Both,
}

/// Parse Steam `libraryfolders.vdf` and extract all configured Steam library root paths.
pub fn parse_steam_library_vdf(vdf_text: &str) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for line in vdf_text.lines() {
        let trimmed = line.trim();
        let mut tokens = Vec::new();
        let mut chars = trimmed.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                let mut buf = String::new();
                while let Some(nc) = chars.next() {
                    if nc == '\\' {
                        if let Some(esc) = chars.next() {
                            buf.push(esc);
                        }
                    } else if nc == '"' {
                        break;
                    } else {
                        buf.push(nc);
                    }
                }
                tokens.push(buf);
            }
        }
        if tokens.len() >= 2 && tokens[0].eq_ignore_ascii_case("path") && !tokens[1].is_empty() {
            let path = PathBuf::from(&tokens[1]);
            if !roots.contains(&path) {
                roots.push(path);
            }
        }
    }
    roots
}

/// Discover Steam library roots across Linux and Windows by checking standard Steam installs
/// and parsing their `steamapps/libraryfolders.vdf` files.
pub fn discover_steam_library_roots() -> Vec<PathBuf> {
    let mut base_roots = Vec::new();

    #[cfg(windows)]
    {
        for p in [
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"C:\Program Files\Steam"),
            PathBuf::from(r"D:\SteamLibrary"),
            PathBuf::from(r"E:\SteamLibrary"),
        ] {
            if !base_roots.contains(&p) {
                base_roots.push(p);
            }
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(home) = dirs::home_dir() {
            for p in [
                home.join(".local/share/Steam"),
                home.join(".steam/steam"),
                home.join(".steam/root"),
                home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            ] {
                if !base_roots.contains(&p) {
                    base_roots.push(p);
                }
            }
        }
    }

    let mut all_roots = base_roots.clone();
    for base in &base_roots {
        let vdf = base.join("steamapps").join("libraryfolders.vdf");
        if let Ok(text) = fs::read_to_string(&vdf) {
            for extra in parse_steam_library_vdf(&text) {
                if !all_roots.contains(&extra) {
                    all_roots.push(extra);
                }
            }
        }
    }
    all_roots
}

/// Auto-discover the Path of Exile 2 user filter/documents directory on Windows and Linux (Steam/Proton).
pub fn discover_poe2_filter_dirs() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    #[cfg(windows)]
    {
        if let Some(docs) = dirs::document_dir() {
            candidates.push(docs.join("My Games").join("Path of Exile 2"));
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let p = PathBuf::from(profile)
                .join("Documents")
                .join("My Games")
                .join("Path of Exile 2");
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }

    #[cfg(not(windows))]
    {
        let proton_suffixes = [
            "steamapps/compatdata/2694490/pfx/drive_c/users/steamuser/Documents/My Games/Path of Exile 2",
            "steamapps/compatdata/2694490/pfx/drive_c/users/steamuser/My Documents/My Games/Path of Exile 2",
        ];
        for steam_root in discover_steam_library_roots() {
            for suffix in proton_suffixes {
                let path = steam_root.join(suffix);
                if !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
        }
    }

    let mut seen_canon = Vec::new();
    let mut out = Vec::new();
    for path in candidates {
        if !path.exists() {
            continue;
        }
        let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen_canon.contains(&canon) {
            seen_canon.push(canon);
            out.push(path);
        }
    }
    out
}

/// Render a ready-to-use Path of Exile 2 `.filter` snippet wired to the configured tiers.
pub fn render_poe2_filter_snippet(
    config: &AppConfig,
    mode: FilterMode,
    sound_subdir: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str(
        "# ============================================================================\n",
    );
    out.push_str("# Path of Buttplug 2 - Path of Exile 2 Loot Filter Snippet\n");
    out.push_str("# Copy these CustomAlertSound / SetBorderColor lines into your .filter rules,\n");
    out.push_str("# or save this file as PathOfButtplug2.filter in your PoE2 filter folder.\n");
    out.push_str("# FilterBlade users: enable Custom Sounds (Overview/Style -> Custom Sounds or\n");
    out.push_str(
        "# Customize -> Sound -> Custom) and keep the WAV files in the PoE2 root filter folder.\n",
    );
    out.push_str(
        "# ============================================================================\n\n",
    );

    let rules: &[(&str, &str, &[&str])] = &[
        (
            "jackpot",
            "High-value currency (Divine Orb, Mirror of Kalandra, Perfect Jeweller's Orb)",
            &[
                r#"Class == "Stackable Currency""#,
                r#"BaseType == "Mirror of Kalandra" "Divine Orb" "Perfect Jeweller's Orb" "Hinekora's Lock""#,
            ],
        ),
        ("unique", "Unique drops", &[r#"Rarity == Unique"#]),
        (
            "rare",
            "Waystones & high-tier maps / rare jewelry",
            &[r#"Class == "Waystones""#],
        ),
        (
            "magic",
            "Notable currency (Exalted Orb, Chaos Orb, Vaal Orb, Greater Jeweller's Orb)",
            &[
                r#"Class == "Stackable Currency""#,
                r#"BaseType == "Exalted Orb" "Chaos Orb" "Vaal Orb" "Orb of Alchemy" "Greater Jeweller's Orb" "Regal Orb""#,
            ],
        ),
        (
            "normal",
            "Common currency & sockets",
            &[
                r#"Class == "Stackable Currency""#,
                r#"BaseType == "Orb of Augmentation" "Orb of Transmutation" "Artificer's Orb" "Lesser Jeweller's Orb""#,
            ],
        ),
        ("trash", "Rare equipment", &[r#"Rarity == Rare"#]),
    ];

    for &(tier, desc, conditions) in rules {
        let Some(profile) = config.tiers.get(tier) else {
            continue;
        };
        out.push_str(&format!(
            "# Tier: {} ({}) - {}\n",
            tier, profile.label, desc
        ));
        out.push_str("Show\n");
        for cond in conditions {
            out.push_str(&format!("    {cond}\n"));
        }

        if matches!(mode, FilterMode::Audio | FilterMode::Both) {
            let file = tier_filename(tier);
            let sound_ref = format_sound_ref(&file, sound_subdir);
            out.push_str(&format!("    CustomAlertSound \"{sound_ref}\" 300\n"));
        }

        if matches!(mode, FilterMode::Screen | FilterMode::Both)
            && let Some(sc) = &profile.screen_color
        {
            out.push_str(&format!(
                "    SetBorderColor {} {} {} 255\n",
                sc.border_rgb[0], sc.border_rgb[1], sc.border_rgb[2]
            ));
            out.push_str(&format!(
                "    SetBackgroundColor {} {} {} 255\n",
                sc.bg_rgb[0], sc.bg_rgb[1], sc.bg_rgb[2]
            ));
        }

        if tier == "jackpot" {
            out.push_str("    SetFontSize 45\n");
            out.push_str("    PlayEffect Red\n");
            out.push_str("    MinimapIcon 0 Red Star\n");
        } else if tier == "unique" {
            out.push_str("    SetFontSize 42\n");
            out.push_str("    PlayEffect Brown\n");
            out.push_str("    MinimapIcon 1 Brown Star\n");
        } else if tier == "rare" {
            out.push_str("    SetFontSize 38\n");
            out.push_str("    PlayEffect Yellow\n");
            out.push_str("    MinimapIcon 2 Yellow Triangle\n");
        }
        out.push('\n');
    }

    out.push_str("# Keep remaining items visible\nShow\n");
    out
}

pub fn write_filter_file(
    config: &AppConfig,
    path: &Path,
    mode: FilterMode,
    sound_subdir: Option<&str>,
) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let content = render_poe2_filter_snippet(config, mode, sound_subdir);
    fs::write(path, content)
        .with_context(|| format!("Failed to write PoE2 filter to {}", path.display()))
}

/// Sanitize a relative sound subfolder path, removing path-traversal (`..`, `.`) and normalizing slashes.
pub fn sanitize_sound_subdir(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .split('/')
        .filter(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
        .collect::<Vec<_>>()
        .join("/")
}

pub fn format_sound_ref(filename: &str, sound_subdir: Option<&str>) -> String {
    match sound_subdir {
        Some(sub) => {
            let clean = sanitize_sound_subdir(sub);
            if clean.is_empty() {
                filename.to_string()
            } else {
                format!("{clean}/{filename}")
            }
        }
        None => filename.to_string(),
    }
}

/// Discover user-owned `.filter` files inside a PoE2 filter folder (excluding our generated outputs).
pub fn discover_existing_filter_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            if !p.is_file() {
                return false;
            }
            let is_filter = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("filter"))
                .unwrap_or(false);
            if !is_filter {
                return false;
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_lowercase();
            name != "pathofbuttplug2.filter" && !name.ends_with("_pathofbuttplug2.filter")
        })
        .collect();
    files.sort();
    files
}

/// Identify generated Path of Buttplug 2 WAV cues and watermarked copies so re-running
/// sound discovery or root-folder patching never treats our own generated files as user custom sounds.
pub fn is_generated_pob2_sound_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "1trash.wav"
            | "2currency.wav"
            | "3magic.wav"
            | "4maps.wav"
            | "5uniques.wav"
            | "6jackpot.wav"
    ) || lower.ends_with("_pob2.wav")
}

/// Discover custom audio files (`.wav`, `.mp3`, `.ogg`) in a PoE2 filter folder and its 1-level subfolders
/// (skipping PoB2's own generated WAV cues and any legacy `pob2` subfolder).
pub fn discover_custom_sound_files(dir: &Path) -> Vec<PathBuf> {
    fn is_audio(p: &Path) -> bool {
        p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .map(|e| {
                    e.eq_ignore_ascii_case("wav")
                        || e.eq_ignore_ascii_case("mp3")
                        || e.eq_ignore_ascii_case("ogg")
                })
                .unwrap_or(false)
    }

    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if is_audio(&path) {
            let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !is_generated_pob2_sound_filename(fname) {
                out.push(path);
            }
        } else if path.is_dir() {
            let folder_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_lowercase();
            if folder_name == "pob2" || folder_name.starts_with('.') {
                continue;
            }
            if let Ok(sub_entries) = fs::read_dir(&path) {
                for sub in sub_entries.flatten() {
                    let sub_path = sub.path();
                    if is_audio(&sub_path) {
                        out.push(sub_path);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

/// Infer a PoB2 loot tier from a custom sound filename or path (e.g. `MySounds/6_divine.wav`, `divine_tink.mp3`).
pub fn infer_tier_from_filename(name: &str) -> Option<&'static str> {
    fn starts_with_single_digit(s: &str, digit: char) -> bool {
        let mut chars = s.chars();
        chars.next() == Some(digit) && !chars.next().is_some_and(|c| c.is_ascii_digit())
    }

    let trimmed = name.trim();
    let basename = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_lowercase();
    let full_lower = trimmed.to_lowercase();

    for candidate in [&basename, &full_lower] {
        let check_digits = std::ptr::eq(candidate, &basename);
        if candidate.contains("jackpot")
            || candidate.contains("divine")
            || candidate.contains("mirror")
            || candidate.contains("t0")
            || (check_digits && starts_with_single_digit(candidate, '6'))
        {
            return Some("jackpot");
        } else if candidate.contains("unique")
            || (check_digits && starts_with_single_digit(candidate, '5'))
        {
            return Some("unique");
        } else if candidate.contains("waystone")
            || candidate.contains("map")
            || candidate.contains("rare")
            || (check_digits && starts_with_single_digit(candidate, '4'))
        {
            return Some("rare");
        } else if candidate.contains("magic")
            || candidate.contains("exalt")
            || candidate.contains("chaos")
            || candidate.contains("vaal")
            || (check_digits && starts_with_single_digit(candidate, '3'))
        {
            return Some("magic");
        } else if candidate.contains("currency")
            || candidate.contains("normal")
            || (check_digits && starts_with_single_digit(candidate, '2'))
        {
            return Some("normal");
        } else if candidate.contains("trash")
            || (check_digits && starts_with_single_digit(candidate, '1'))
        {
            return Some("trash");
        }
    }
    None
}

/// Suggested sibling path for a patched copy of an existing `.filter` file.
pub fn suggested_patched_filter_path(input_path: &Path) -> PathBuf {
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Filter");
    let clean_stem = stem.strip_suffix("_PathOfButtplug2").unwrap_or(stem);
    let new_name = format!("{clean_stem}_PathOfButtplug2.filter");
    match input_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(new_name),
        _ => PathBuf::from(new_name),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatermarkedSoundEntry {
    pub source: PathBuf,
    pub output: PathBuf,
    pub tier: String,
    pub relative_ref: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilterPatchReport {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_path: Option<PathBuf>,
    pub patched_blocks: usize,
    pub tier_counts: BTreeMap<String, usize>,
    pub watermarked_files: Vec<WatermarkedSoundEntry>,
    pub warnings: Vec<String>,
}

/// Strip `#` comment outside double-quoted strings.
fn strip_filter_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockHeader {
    Show,
    Hide,
    Minimal,
}

fn parse_block_header(line: &str) -> Option<BlockHeader> {
    let code = strip_filter_comment(line).trim();
    if code.is_empty() {
        return None;
    }
    let first = code.split_whitespace().next()?;
    match first {
        "Show" => Some(BlockHeader::Show),
        "Hide" => Some(BlockHeader::Hide),
        "Minimal" => Some(BlockHeader::Minimal),
        _ => None,
    }
}

#[derive(Debug, Clone)]
enum SoundDirective {
    PlayAlert { id: String, volume: u16 },
    CustomAlert { path: String, volume: u16 },
    Muted,
}

fn parse_sound_directive(line: &str) -> Option<SoundDirective> {
    let code = strip_filter_comment(line).trim();
    if code.is_empty() {
        return None;
    }
    let mut parts = code.split_whitespace();
    let kw = parts.next()?;
    match kw {
        "PlayAlertSound" | "PlayAlertSoundPositional" => {
            let id = parts.next()?;
            if id.eq_ignore_ascii_case("none") {
                return Some(SoundDirective::Muted);
            }
            let vol = parts
                .next()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(300);
            if vol == 0 {
                return Some(SoundDirective::Muted);
            }
            Some(SoundDirective::PlayAlert {
                id: id.to_string(),
                volume: vol.clamp(50, 300),
            })
        }
        "CustomAlertSound" | "CustomAlertSoundOptional" => {
            let rest = code[kw.len()..].trim();
            let (raw_path, after_path) = if let Some(after_open) = rest.strip_prefix('"') {
                let close = after_open.find('"')?;
                (&after_open[..close], after_open[close + 1..].trim())
            } else {
                let mut sp = rest.splitn(2, char::is_whitespace);
                (sp.next()?, sp.next().unwrap_or("").trim())
            };
            if raw_path.is_empty() || raw_path.eq_ignore_ascii_case("none") {
                return Some(SoundDirective::Muted);
            }
            let vol = after_path
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(300);
            if vol == 0 {
                return Some(SoundDirective::Muted);
            }
            Some(SoundDirective::CustomAlert {
                path: raw_path.to_string(),
                volume: vol.clamp(50, 300),
            })
        }
        _ => None,
    }
}

/// Strip leading UTF-8 BOM, any prior PoB2 patch banner, and unwrap previous `# pob2-orig:`
/// blocks so re-patching an already-patched `.filter` file is clean and idempotent.
fn normalize_filter_for_patching(input: &str) -> String {
    let without_bom = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut lines: Vec<&str> = without_bom.lines().collect();

    // Strip any leading PoB2 banner block(s).
    while lines.len() >= 4
        && lines[0].starts_with("# =====")
        && lines[1].starts_with("# Patched by Path of Buttplug 2 ")
    {
        let mut idx = 2;
        while idx < lines.len() && !lines[idx].starts_with("# =====") {
            idx += 1;
        }
        if idx < lines.len() {
            idx += 1; // skip closing `# =====`
        }
        while idx < lines.len() && lines[idx].trim().is_empty() {
            idx += 1;
        }
        lines.drain(..idx);
    }

    let mut out = String::with_capacity(without_bom.len());
    let mut skip_next_pob2_replacement = false;
    for line in lines {
        let trimmed = line.trim();
        if let Some(orig) = trimmed.strip_prefix("# pob2-orig:") {
            let indent = leading_whitespace(line);
            out.push_str(indent);
            out.push_str(orig.trim());
            out.push('\n');
            skip_next_pob2_replacement = true;
            continue;
        }
        if skip_next_pob2_replacement {
            skip_next_pob2_replacement = false;
            if trimmed.starts_with("CustomAlertSound ") {
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn line_requires_unique_rarity(code_lower: &str) -> bool {
    let trimmed = code_lower.trim();
    let Some(rest) = trimmed.strip_prefix("rarity") else {
        return false;
    };
    if rest.is_empty()
        || !rest.starts_with(|c: char| c.is_whitespace() || matches!(c, '=' | '!' | '<' | '>'))
    {
        return false;
    }
    let rest = rest.trim();
    let value = if let Some(after) = rest.strip_prefix("==") {
        after.trim()
    } else if let Some(after) = rest.strip_prefix(">=") {
        after.trim()
    } else if rest.starts_with("!=")
        || rest.starts_with("<=")
        || rest.starts_with('<')
        || rest.starts_with('>')
    {
        return false;
    } else if let Some(after) = rest.strip_prefix('=') {
        after.trim()
    } else {
        rest
    };
    value
        .split_whitespace()
        .next()
        .map(|tok| tok.trim_matches('"') == "unique")
        .unwrap_or(false)
}

fn infer_block_tier(block_lines: &[&str], directive: &SoundDirective) -> &'static str {
    let mut is_jackpot_text = false;
    let mut is_unique_text = false;
    let mut is_waystone_text = false;
    let mut is_t1_tag = false;

    for &line in block_lines {
        let lower = line.to_lowercase();
        let code_lower = strip_filter_comment(line).to_lowercase();
        let is_negated = code_lower.contains("!=");

        if !is_negated
            && (code_lower.contains("mirror of kalandra")
                || code_lower.contains("divine orb")
                || code_lower.contains("perfect jeweller's orb")
                || code_lower.contains("hinekora's lock"))
            || lower.contains("$tier->t0")
        {
            is_jackpot_text = true;
        }
        if line_requires_unique_rarity(&code_lower) {
            is_unique_text = true;
        }
        if !is_negated && code_lower.contains("waystone") {
            is_waystone_text = true;
        }
        if lower.contains("$tier->t1") {
            is_t1_tag = true;
        }
    }

    if is_jackpot_text {
        return "jackpot";
    }

    match directive {
        SoundDirective::PlayAlert { id, .. } => {
            let id_lower = id.to_lowercase();
            if id_lower == "6" || id_lower == "shmirror" || id_lower == "shdivine" {
                "jackpot"
            } else if is_unique_text || id_lower == "3" {
                "unique"
            } else if is_waystone_text || matches!(id_lower.as_str(), "1" | "4" | "5") {
                if is_t1_tag && id_lower == "1" && !is_waystone_text {
                    "unique"
                } else {
                    "rare"
                }
            } else if matches!(id_lower.as_str(), "2" | "shexalted" | "shchaos" | "shvaal") {
                "magic"
            } else {
                "normal"
            }
        }
        SoundDirective::CustomAlert { path, .. } => {
            if is_unique_text {
                "unique"
            } else if is_waystone_text {
                "rare"
            } else if let Some(by_name) = infer_tier_from_filename(path) {
                by_name
            } else if is_t1_tag {
                "rare"
            } else {
                "normal"
            }
        }
        SoundDirective::Muted => "normal",
    }
}

fn leading_whitespace(line: &str) -> &str {
    let non_ws = line
        .find(|c: char| !c.is_whitespace())
        .unwrap_or(line.len());
    &line[..non_ws]
}

fn sanitize_filename_stem(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let fname = normalized.rsplit('/').next().unwrap_or(&normalized);
    let stem = fname.rsplit_once('.').map(|(s, _)| s).unwrap_or(fname);
    let clean: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "custom".to_string()
    } else {
        clean
    }
}

/// Patch the text of an existing PoE2 `.filter` file so `Show` blocks with alert sounds
/// emit `CustomAlertSound` cues pointing at `sound_subdir` (or watermarked custom sounds).
/// `Hide`, `Minimal`, and silent `Show` blocks are preserved untouched.
pub fn patch_filter_content(
    input: &str,
    sound_subdir: Option<&str>,
    custom_sound_map: &BTreeMap<(String, String), String>,
) -> (String, usize, BTreeMap<String, usize>) {
    let normalized = normalize_filter_for_patching(input);
    let lines: Vec<&str> = normalized.lines().collect();
    let mut segments: Vec<(Option<BlockHeader>, Vec<&str>)> = Vec::new();
    let mut current_header: Option<BlockHeader> = None;
    let mut current_lines: Vec<&str> = Vec::new();

    for line in lines {
        if let Some(hdr) = parse_block_header(line) {
            if !current_lines.is_empty() {
                segments.push((current_header, std::mem::take(&mut current_lines)));
            }
            current_header = Some(hdr);
            current_lines.push(line);
        } else {
            current_lines.push(line);
        }
    }
    if !current_lines.is_empty() {
        segments.push((current_header, current_lines));
    }

    let mut out = String::with_capacity(normalized.len() + 1024);
    let mut patched_blocks = 0usize;
    let mut tier_counts: BTreeMap<String, usize> = BTreeMap::new();

    for (header, block_lines) in segments {
        if header != Some(BlockHeader::Show) {
            for l in block_lines {
                out.push_str(l);
                out.push('\n');
            }
            continue;
        }

        // Find all sound directives (including explicit mutes) inside this Show block.
        let sound_indices: Vec<(usize, SoundDirective)> = block_lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| parse_sound_directive(l).map(|d| (i, d)))
            .collect();

        // Last sound directive wins in PoE2 filter semantics; if missing or Muted, leave untouched.
        let Some((primary_idx, primary_dir)) = sound_indices.last() else {
            for l in block_lines {
                out.push_str(l);
                out.push('\n');
            }
            continue;
        };
        if matches!(primary_dir, SoundDirective::Muted) {
            for l in block_lines {
                out.push_str(l);
                out.push('\n');
            }
            continue;
        }

        let tier = infer_block_tier(&block_lines, primary_dir);
        let volume = match primary_dir {
            SoundDirective::PlayAlert { volume, .. } => *volume,
            SoundDirective::CustomAlert { volume, .. } => *volume,
            SoundDirective::Muted => unreachable!(),
        };

        let sound_ref = match primary_dir {
            SoundDirective::CustomAlert { path, .. } => custom_sound_map
                .get(&(path.clone(), tier.to_string()))
                .cloned()
                .unwrap_or_else(|| format_sound_ref(&tier_filename(tier), sound_subdir)),
            SoundDirective::PlayAlert { .. } => {
                format_sound_ref(&tier_filename(tier), sound_subdir)
            }
            SoundDirective::Muted => unreachable!(),
        };

        patched_blocks += 1;
        *tier_counts.entry(tier.to_string()).or_insert(0) += 1;

        for (i, line) in block_lines.iter().enumerate() {
            if sound_indices.iter().any(|(si, _)| *si == i) {
                let indent = leading_whitespace(line);
                out.push_str(&format!("{indent}# pob2-orig: {}\n", line.trim()));
                if i == *primary_idx {
                    out.push_str(&format!(
                        "{indent}CustomAlertSound \"{sound_ref}\" {volume}\n"
                    ));
                }
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
    }

    (out, patched_blocks, tier_counts)
}

/// Clone and patch an existing PoE2 `.filter` file safely (never mutating the input unless
/// `output_path == input_path`, in which case a `.bak` backup is created first).
pub fn patch_filter_file(
    input_path: &Path,
    output_path: &Path,
    config: &AppConfig,
    sound_subdir: Option<&str>,
    watermark_custom_sounds: bool,
) -> Result<FilterPatchReport> {
    let raw = fs::read_to_string(input_path)
        .with_context(|| format!("Failed to read existing filter {}", input_path.display()))?;
    let normalized = normalize_filter_for_patching(&raw);

    let mut custom_sound_map: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut watermarked_files = Vec::new();
    let mut warnings = Vec::new();

    let src_base = input_path.parent().unwrap_or_else(|| Path::new("."));
    let out_base = output_path.parent().unwrap_or_else(|| Path::new("."));
    let clean_sub = sound_subdir.map(sanitize_sound_subdir).unwrap_or_default();
    let sub_opt = if clean_sub.is_empty() {
        None
    } else {
        Some(clean_sub.as_str())
    };
    let out_sound_dir = if clean_sub.is_empty() {
        out_base.to_path_buf()
    } else {
        out_base.join(&clean_sub)
    };

    if watermark_custom_sounds {
        // Scan Show blocks for active CustomAlertSound directives to watermark in ultrasonic mode.
        let mut current_show: Option<Vec<&str>> = None;
        let mut discovered: Vec<(String, String)> = Vec::new();

        let flush_block = |lines: &[&str], out_list: &mut Vec<(String, String)>| {
            let dirs: Vec<SoundDirective> = lines
                .iter()
                .filter_map(|l| parse_sound_directive(l))
                .collect();
            if let Some(dir @ SoundDirective::CustomAlert { path, .. }) = dirs.last() {
                let tier = infer_block_tier(lines, dir).to_string();
                let key = (path.clone(), tier);
                if !out_list.contains(&key) {
                    out_list.push(key);
                }
            }
        };

        for line in normalized.lines() {
            if let Some(hdr) = parse_block_header(line) {
                if let Some(prev) = current_show.take() {
                    flush_block(&prev, &mut discovered);
                }
                if hdr == BlockHeader::Show {
                    current_show = Some(vec![line]);
                }
            } else if let Some(ref mut buf) = current_show {
                buf.push(line);
            }
        }
        if let Some(prev) = current_show.take() {
            flush_block(&prev, &mut discovered);
        }

        let canon_out_sound_dir = fs::canonicalize(&out_sound_dir).ok();
        let mut used_out_names = std::collections::HashSet::new();
        for (raw_ref, tier) in discovered {
            let rel_path = PathBuf::from(raw_ref.replace('\\', "/"));
            let candidate = if rel_path.is_absolute() {
                rel_path
            } else {
                src_base.join(&rel_path)
            };
            if !candidate.exists() {
                warnings.push(format!(
                    "Custom sound '{}' not found at {} — falling back to generated {} cue.",
                    raw_ref,
                    candidate.display(),
                    tier
                ));
                continue;
            }
            // Avoid double-watermarking files already generated by PoB2.
            if !clean_sub.is_empty() {
                if let (Some(out_canon), Ok(cand_canon)) =
                    (&canon_out_sound_dir, fs::canonicalize(&candidate))
                    && cand_canon.starts_with(out_canon)
                {
                    warnings.push(format!(
                        "Skipped watermarking '{}' because it already resides inside {}.",
                        raw_ref,
                        out_sound_dir.display()
                    ));
                    continue;
                }
            } else {
                let cand_name = candidate.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if is_generated_pob2_sound_filename(cand_name) {
                    warnings.push(format!(
                        "Skipped watermarking '{}' because it is already a generated Path of Buttplug 2 cue.",
                        raw_ref
                    ));
                    continue;
                }
            }
            let stem = sanitize_filename_stem(&raw_ref);
            let mut out_filename = if clean_sub.is_empty() {
                format!("{stem}_{tier}_pob2.wav")
            } else {
                format!("{stem}_{tier}.wav")
            };
            let mut suffix = 2usize;
            while !used_out_names.insert(out_filename.clone()) {
                out_filename = if clean_sub.is_empty() {
                    format!("{stem}_{tier}_{suffix}_pob2.wav")
                } else {
                    format!("{stem}_{tier}_{suffix}.wav")
                };
                suffix += 1;
            }
            let out_wav = out_sound_dir.join(&out_filename);
            match embed_watermark(
                config,
                &candidate,
                &tier,
                SoundMode::Ultrasonic,
                &out_wav,
                0.22,
            ) {
                Ok(_) => {
                    let rel_ref = format_sound_ref(&out_filename, sub_opt);
                    custom_sound_map.insert((raw_ref.clone(), tier.clone()), rel_ref.clone());
                    watermarked_files.push(WatermarkedSoundEntry {
                        source: candidate,
                        output: out_wav,
                        tier,
                        relative_ref: rel_ref,
                    });
                }
                Err(err) => {
                    warnings.push(format!(
                        "Failed to watermark '{}' ({err}) — falling back to generated {} cue.",
                        raw_ref, tier
                    ));
                }
            }
        }
    }

    let (patched_body, patched_blocks, tier_counts) =
        patch_filter_content(&normalized, sub_opt, &custom_sound_map);

    // Warn if the patched filter references generated WAV cues not yet present on disk.
    let mut missing_cues = 0usize;
    for &tier in AppConfig::loot_tier_names() {
        let fname = tier_filename(tier);
        let expected_ref = format_sound_ref(&fname, sub_opt);
        if patched_body.contains(&format!("CustomAlertSound \"{expected_ref}\""))
            && !out_sound_dir.join(&fname).exists()
        {
            missing_cues += 1;
        }
    }
    if missing_cues > 0 {
        warnings.push(format!(
            "Patched filter references {missing_cues} generated WAV cue(s) not yet in {} — run `pathofbuttplug2 sounds` or the Setup Wizard before loading in PoE2.",
            out_sound_dir.display()
        ));
    }

    let mut header = String::new();
    header.push_str(
        "# ============================================================================\n",
    );
    header.push_str(&format!(
        "# Patched by Path of Buttplug 2 from {}\n",
        input_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("existing filter")
    ));
    header.push_str(&format!(
        "# Patched {} Show blocks across {} tiers (original sound lines kept as # pob2-orig).\n",
        patched_blocks,
        tier_counts.len()
    ));
    header.push_str(
        "# ============================================================================\n\n",
    );
    let final_text = format!("{header}{patched_body}");

    let mut backup_path = None;
    let is_same_file = output_path == input_path
        || (output_path.exists()
            && fs::canonicalize(input_path).ok() == fs::canonicalize(output_path).ok());
    if is_same_file {
        let bak = input_path.with_extension("filter.bak");
        fs::copy(input_path, &bak)
            .with_context(|| format!("Failed to create filter backup at {}", bak.display()))?;
        backup_path = Some(bak);
    }

    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(output_path, final_text).with_context(|| {
        format!(
            "Failed to write patched filter to {}",
            output_path.display()
        )
    })?;

    Ok(FilterPatchReport {
        input_path: input_path.to_path_buf(),
        output_path: output_path.to_path_buf(),
        backup_path,
        patched_blocks,
        tier_counts,
        watermarked_files,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_poe2_filter_rules_for_audio_and_screen() {
        let cfg = AppConfig::default();
        let snippet = render_poe2_filter_snippet(&cfg, FilterMode::Both, Some(r"pob2\"));
        assert!(snippet.contains(r#"CustomAlertSound "pob2/6jackpot.wav" 300"#));
        assert!(snippet.contains(r#"CustomAlertSound "pob2/5uniques.wav" 300"#));
        assert!(snippet.contains("SetBorderColor 255 8 96 255"));
        assert!(snippet.contains("SetBackgroundColor 250 248 244 255"));
    }

    #[test]
    fn parses_steam_libraryfolders_vdf_on_linux_and_windows() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "C:\\Program Files (x86)\\Steam"
    }
    "1"
    {
        "path"      "F:\\Games\\SteamLibrary"
    }
    "2"
    {
        "path"      "/mnt/nvme/SteamLibrary"
    }
}
"#;
        let roots = parse_steam_library_vdf(vdf);
        assert_eq!(roots.len(), 3);
        assert_eq!(roots[0], PathBuf::from(r"C:\Program Files (x86)\Steam"));
        assert_eq!(roots[1], PathBuf::from(r"F:\Games\SteamLibrary"));
        assert_eq!(roots[2], PathBuf::from("/mnt/nvme/SteamLibrary"));
    }

    #[test]
    fn patches_neversink_style_filter_and_leaves_hide_minimal_and_muted_untouched() {
        let sample = r#"
# NeverSink PoE2 sample
Show # $type->currency $tier->t0
    Class == "Stackable Currency"
    BaseType == "Divine Orb" "Mirror of Kalandra"
    PlayAlertSound 6 300
    PlayEffect Red

Show
    Rarity == Unique
    PlayAlertSoundPositional 3 240

Show
    Class == "Waystones"
    PlayAlertSound 4 200

Show
    Class == "Stackable Currency"
    BaseType == "Chaos Orb"
    PlayAlertSound 2 180

Show
    Class == "Stackable Currency"
    BaseType == "Orb of Transmutation"
    PlayAlertSound None

Show
    Rarity == Normal
    SetFontSize 30

Hide
    Rarity == Normal
    PlayAlertSound 1 300

Minimal
    BaseType == "Scroll of Wisdom"
    PlayAlertSound 2 300
"#;
        let (patched, count, tier_counts) =
            patch_filter_content(sample, Some("pob2"), &BTreeMap::new());
        assert_eq!(count, 4);
        assert_eq!(tier_counts.get("jackpot"), Some(&1));
        assert_eq!(tier_counts.get("unique"), Some(&1));
        assert_eq!(tier_counts.get("rare"), Some(&1));
        assert_eq!(tier_counts.get("magic"), Some(&1));

        assert!(patched.contains(r#"CustomAlertSound "pob2/6jackpot.wav" 300"#));
        assert!(patched.contains(r#"CustomAlertSound "pob2/5uniques.wav" 240"#));
        assert!(patched.contains(r#"CustomAlertSound "pob2/4maps.wav" 200"#));
        assert!(patched.contains(r#"CustomAlertSound "pob2/3magic.wav" 180"#));
        assert!(patched.contains("# pob2-orig: PlayAlertSound 6 300"));
        assert!(patched.contains("PlayAlertSound None"));
        // Hide and Minimal blocks must keep their original lines untouched.
        assert!(patched.contains("Hide\n    Rarity == Normal\n    PlayAlertSound 1 300"));
        assert!(
            patched.contains(
                "Minimal\n    BaseType == \"Scroll of Wisdom\"\n    PlayAlertSound 2 300"
            )
        );
    }

    #[test]
    fn patch_filter_file_watermarks_referenced_custom_sound_and_detects_ultrasonic() {
        use crate::dsp::{DetectionBand, TonePatternDetector};
        use crate::sounds::{decode_audio_to_mono_f32, write_mono_wav};
        use std::f32::consts::PI;
        use tempfile::tempdir;

        let dir = tempdir().unwrap();
        let cfg = AppConfig::default();

        // Write a custom sound file referenced by a FilterBlade-style filter.
        let sr = 48_000_u32;
        let custom_samples: Vec<f32> = (0..(sr as usize / 2))
            .map(|i| {
                let t = i as f32 / sr as f32;
                (-t * 5.0).exp() * 0.5 * (2.0 * PI * 880.0 * t).sin()
            })
            .collect();
        let custom_wav = dir.path().join("my_divine.wav");
        write_mono_wav(&custom_wav, sr, &custom_samples).unwrap();

        let filter_path = dir.path().join("NeverSink.filter");
        let original = r#"Show
    Class == "Stackable Currency"
    BaseType == "Divine Orb"
    CustomAlertSound "my_divine.wav" 300
"#;
        fs::write(&filter_path, original).unwrap();

        assert_eq!(
            discover_existing_filter_files(dir.path()),
            vec![filter_path.clone()]
        );
        assert_eq!(
            discover_custom_sound_files(dir.path()),
            vec![custom_wav.clone()]
        );

        let out_path = suggested_patched_filter_path(&filter_path);
        assert_eq!(
            out_path,
            dir.path().join("NeverSink_PathOfButtplug2.filter")
        );

        let report = patch_filter_file(&filter_path, &out_path, &cfg, Some("pob2"), true).unwrap();
        assert_eq!(report.patched_blocks, 1);
        assert_eq!(report.watermarked_files.len(), 1);
        assert!(report.warnings.is_empty());
        // Original filter untouched!
        assert_eq!(fs::read_to_string(&filter_path).unwrap(), original);
        // Patched filter points to watermarked WAV!
        let patched_text = fs::read_to_string(&out_path).unwrap();
        assert!(patched_text.contains(r#"CustomAlertSound "pob2/my_divine_jackpot.wav" 300"#));

        // Verify watermarked WAV detects cleanly in ultrasonic band!
        let (wsr, wsamples) =
            decode_audio_to_mono_f32(&report.watermarked_files[0].output).unwrap();
        let mut detector = TonePatternDetector::from_config(&cfg, wsr);
        let matches = detector.push(&wsamples);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].tier, "jackpot");
        assert_eq!(matches[0].band, DetectionBand::Ultrasonic);

        // Re-patching the already-patched filter must be idempotent (no duplicate header,
        // no stacked `# pob2-orig:` lines, and no double-watermarking!).
        let repatch_out = dir.path().join("Repatched.filter");
        let repatch = patch_filter_file(&out_path, &repatch_out, &cfg, Some("pob2"), true).unwrap();
        assert_eq!(repatch.patched_blocks, 1);
        assert_eq!(repatch.watermarked_files.len(), 1);
        assert!(repatch.warnings.is_empty());
        let repatched_text = fs::read_to_string(&repatch_out).unwrap();
        assert_eq!(
            repatched_text
                .matches("# Patched by Path of Buttplug 2")
                .count(),
            1
        );
        assert_eq!(repatched_text.matches("# pob2-orig:").count(), 1);
        assert!(repatched_text.contains(r#"CustomAlertSound "pob2/my_divine_jackpot.wav" 300"#));

        // Also test root-folder mode (`sound_subdir = None`, matching FilterBlade's default
        // custom sound directory): watermarks directly into root as `<stem>_<tier>_pob2.wav`,
        // skips generated PoB2 files in discovery, and stays idempotent on re-patch.
        let root_out = dir.path().join("RootPatched.filter");
        let root_report = patch_filter_file(&filter_path, &root_out, &cfg, None, true).unwrap();
        assert_eq!(root_report.patched_blocks, 1);
        assert_eq!(root_report.watermarked_files.len(), 1);
        assert!(root_report.warnings.is_empty());
        assert!(dir.path().join("my_divine_jackpot_pob2.wav").exists());
        let root_text = fs::read_to_string(&root_out).unwrap();
        assert!(root_text.contains(r#"CustomAlertSound "my_divine_jackpot_pob2.wav" 300"#));

        // Discovery must skip generated PoB2 cues and `*_pob2.wav` files while keeping user audio.
        let discovered = discover_custom_sound_files(dir.path());
        assert_eq!(discovered, vec![custom_wav]);

        // Re-patching root-folder patched filter must remain idempotent with zero warnings.
        let root_repatch_out = dir.path().join("RootRepatched.filter");
        let root_repatch =
            patch_filter_file(&root_out, &root_repatch_out, &cfg, None, true).unwrap();
        assert_eq!(root_repatch.patched_blocks, 1);
        assert_eq!(root_repatch.watermarked_files.len(), 1);
        assert!(root_repatch.warnings.is_empty());
    }

    #[test]
    fn handles_utf8_bom_crlf_muted_override_subdir_custom_sounds_and_path_traversal() {
        let sample = concat!(
            "\u{feff}Show # $type->currency $tier->t0\r\n",
            "    Class == \"Stackable Currency\"\r\n",
            "    BaseType == \"Divine Orb\"\r\n",
            "    PlayAlertSound 6 300\r\n",
            "\r\n",
            "Show\r\n",
            "    BaseType == \"Scroll of Wisdom\"\r\n",
            "    PlayAlertSound 2 300\r\n",
            "    PlayAlertSound None\r\n",
            "\r\n",
            "Show\r\n",
            "    BaseType == \"Zero Volume\"\r\n",
            "    PlayAlertSound 3 300\r\n",
            "    CustomAlertSound \"tink.wav\" 0\r\n",
            "\r\n",
            "Show\r\n",
            "    BaseType == \"Mystery Item\"\r\n",
            "    CustomAlertSound \"MySounds/6_super_drop.wav\" 250\r\n",
            "\r\n",
            "Show\r\n",
            "    BaseType == \"Another Item\"\r\n",
            "    CustomAlertSoundOptional \"MySounds\\5_special.wav\" 200 # inline comment\r\n",
        );

        let (patched, count, tier_counts) =
            patch_filter_content(sample, Some("../../pob2/./cues"), &BTreeMap::new());
        assert!(
            !patched.contains('\u{feff}'),
            "BOM must be stripped cleanly"
        );
        assert_eq!(
            count, 3,
            "BOM Show + 2 custom sound blocks should patch; muted blocks skipped"
        );
        assert_eq!(tier_counts.get("jackpot"), Some(&2));
        assert_eq!(tier_counts.get("unique"), Some(&1));

        assert!(patched.contains(r#"CustomAlertSound "pob2/cues/6jackpot.wav" 300"#));
        assert!(patched.contains(r#"CustomAlertSound "pob2/cues/6jackpot.wav" 250"#));
        assert!(patched.contains(r#"CustomAlertSound "pob2/cues/5uniques.wav" 200"#));
        assert!(
            !patched.contains(".."),
            "path traversal must be stripped from sound refs"
        );

        // Muted blocks must remain completely untouched (not partially patched!).
        assert!(patched.contains(
            "BaseType == \"Scroll of Wisdom\"\n    PlayAlertSound 2 300\n    PlayAlertSound None"
        ));
        assert!(patched.contains("BaseType == \"Zero Volume\"\n    PlayAlertSound 3 300\n    CustomAlertSound \"tink.wav\" 0"));

        // Basename digit inference must not confuse multi-digit prefixes like `10_misc.wav` with tier 1.
        assert_eq!(
            infer_tier_from_filename("MySounds/6_drop.mp3"),
            Some("jackpot")
        );
        assert_eq!(
            infer_tier_from_filename(r"MySounds\5_drop.mp3"),
            Some("unique")
        );
        assert_eq!(infer_tier_from_filename("MySounds/10_misc.mp3"), None);
    }

    #[test]
    fn negated_rarity_and_class_conditions_never_misclassify_tiers() {
        let sample = r#"
Show # $type->currency $tier->t2
    Rarity != Unique
    Class == "Stackable Currency"
    BaseType == "Exalted Orb"
    PlayAlertSound 2 200

Show # $type->equipment
    Rarity < Unique
    Class != "Waystones"
    BaseType != "Divine Orb"
    PlayAlertSound 4 180

Show
    Rarity <= Unique
    PlayAlertSound 2 150

Show
    Rarity >= Unique
    PlayAlertSound 1 250

Show
    Rarity Unique
    PlayAlertSound 2 250

Show
    Rarity=Unique
    PlayAlertSound 2 250
"#;
        let (patched, count, tier_counts) =
            patch_filter_content(sample, Some("pob2"), &BTreeMap::new());
        assert_eq!(count, 6);
        assert_eq!(tier_counts.get("magic"), Some(&2));
        assert_eq!(tier_counts.get("rare"), Some(&1));
        assert_eq!(tier_counts.get("unique"), Some(&3));
        assert!(patched.contains(
            "Rarity != Unique\n    Class == \"Stackable Currency\"\n    BaseType == \"Exalted Orb\"\n    # pob2-orig: PlayAlertSound 2 200\n    CustomAlertSound \"pob2/3magic.wav\" 200"
        ));
        assert!(patched.contains(
            "Rarity < Unique\n    Class != \"Waystones\"\n    BaseType != \"Divine Orb\"\n    # pob2-orig: PlayAlertSound 4 180\n    CustomAlertSound \"pob2/4maps.wav\" 180"
        ));
        assert!(patched.contains(
            "Rarity <= Unique\n    # pob2-orig: PlayAlertSound 2 150\n    CustomAlertSound \"pob2/3magic.wav\" 150"
        ));
        assert!(patched.contains(
            "Rarity >= Unique\n    # pob2-orig: PlayAlertSound 1 250\n    CustomAlertSound \"pob2/5uniques.wav\" 250"
        ));
    }
}
