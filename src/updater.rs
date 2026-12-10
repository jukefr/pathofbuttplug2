use anyhow::{Context, Result, bail};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const GITHUB_REPO: &str = "jukefr/pathofbuttplug2";
pub const APP_BIN_NAME: &str = "pathofbuttplug2";

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_tag: String,
    pub latest_version: Version,
    pub asset_name: String,
    pub asset_url: String,
    pub sums_url: String,
    pub release_body: String,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    body: Option<String>,
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("CARGO_PKG_VERSION is valid semver")
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn linux_prefer_desktop_asset(
    compiled_desktop: bool,
    env_headless: bool,
    env_desktop: bool,
    has_glibc_loader: bool,
    has_gui_session: bool,
) -> bool {
    if env_headless {
        return false;
    }
    if env_desktop || compiled_desktop {
        return true;
    }
    has_glibc_loader && has_gui_session
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn linux_runtime_prefer_desktop() -> bool {
    let env_headless = std::env::var("PATHOFBUTTPLUG2_HEADLESS").ok().as_deref() == Some("1");
    let env_desktop = std::env::var("PATHOFBUTTPLUG2_DESKTOP").ok().as_deref() == Some("1");
    let has_gui_session = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    #[cfg(target_arch = "x86_64")]
    let has_glibc_loader = Path::new("/lib64/ld-linux-x86-64.so.2").exists()
        || Path::new("/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2").exists();
    #[cfg(target_arch = "aarch64")]
    let has_glibc_loader = Path::new("/lib/ld-linux-aarch64.so.1").exists()
        || Path::new("/lib64/ld-linux-aarch64.so.1").exists();
    linux_prefer_desktop_asset(
        cfg!(feature = "desktop"),
        env_headless,
        env_desktop,
        has_glibc_loader,
        has_gui_session,
    )
}

pub fn target_asset_suffixes() -> Vec<&'static str> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        if linux_runtime_prefer_desktop() {
            vec![
                "x86_64-unknown-linux-gnu.tar.gz",
                "x86_64-unknown-linux-musl.tar.gz",
            ]
        } else {
            vec![
                "x86_64-unknown-linux-musl.tar.gz",
                "x86_64-unknown-linux-gnu.tar.gz",
            ]
        }
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        if linux_runtime_prefer_desktop() {
            vec![
                "aarch64-unknown-linux-gnu.tar.gz",
                "aarch64-unknown-linux-musl.tar.gz",
            ]
        } else {
            vec![
                "aarch64-unknown-linux-musl.tar.gz",
                "aarch64-unknown-linux-gnu.tar.gz",
            ]
        }
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        vec!["x86_64-pc-windows-msvc.zip", "x86_64-pc-windows-gnu.zip"]
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64")
    )))]
    {
        vec![]
    }
}

pub async fn check_for_update() -> Result<Option<UpdateInfo>> {
    let suffixes = target_asset_suffixes();
    if suffixes.is_empty() {
        return Ok(None);
    }

    let client = reqwest::Client::builder()
        .user_agent(format!("{APP_BIN_NAME}/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(12))
        .build()?;

    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases");
    let releases: Vec<GhRelease> = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let current = current_version();
    Ok(select_best_release(releases, &current, &suffixes))
}

fn select_best_release(
    releases: Vec<GhRelease>,
    current: &Version,
    suffixes: &[&str],
) -> Option<UpdateInfo> {
    let allow_prerelease = !current.pre.is_empty();
    let mut best: Option<UpdateInfo> = None;

    for rel in releases {
        if rel.draft {
            continue;
        }
        let Ok(ver) = parse_tag_version(&rel.tag_name) else {
            continue;
        };
        if (rel.prerelease || !ver.pre.is_empty()) && !allow_prerelease {
            continue;
        }
        if &ver <= current {
            continue;
        }

        let Some(asset) = pick_asset(&rel.assets, suffixes) else {
            continue;
        };
        let Some(sums) = rel
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        else {
            continue;
        };

        let is_newer = best
            .as_ref()
            .map(|b| ver > b.latest_version)
            .unwrap_or(true);
        if is_newer {
            best = Some(UpdateInfo {
                current_version: current.to_string(),
                latest_tag: rel.tag_name,
                latest_version: ver,
                asset_name: asset.name.clone(),
                asset_url: asset.browser_download_url.clone(),
                sums_url: sums.browser_download_url.clone(),
                release_body: rel.body.unwrap_or_default(),
            });
        }
    }

    best
}

#[cfg_attr(not(windows), allow(dead_code))]
fn is_old_update_backup_name(name: &str) -> bool {
    let current_prefix = format!(".{APP_BIN_NAME}.old.");
    name.starts_with(current_prefix.as_str()) || name.starts_with(".poe2-buttplug.old.")
}

/// Best-effort cleanup of stale Windows `.pathofbuttplug2.old.*` (and legacy `.poe2-buttplug.old.*`) rename-aside backups from prior updates.
pub fn cleanup_old_update_backups() {
    #[cfg(windows)]
    {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Some(parent) = exe.parent() else {
            return;
        };
        if let Ok(entries) = fs::read_dir(parent) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str()
                    && is_old_update_backup_name(name)
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
}

pub async fn install_update(info: &UpdateInfo) -> Result<PathBuf> {
    let client = reqwest::Client::builder()
        .user_agent(format!("{APP_BIN_NAME}/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(60))
        .build()?;

    let archive_bytes = client
        .get(&info.asset_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await
        .context("Failed to download release archive")?;

    let sums_text = client
        .get(&info.sums_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await
        .context("Failed to download SHA256SUMS.txt")?;

    let expected_sum = parse_checksum_for(&sums_text, &info.asset_name)
        .with_context(|| format!("{} not found in SHA256SUMS.txt", info.asset_name))?;
    let actual_sum = sha256_hex(&archive_bytes);
    if actual_sum != expected_sum {
        bail!(
            "SHA-256 checksum mismatch for {} (expected {}, actual {})",
            info.asset_name,
            expected_sum,
            actual_sum
        );
    }

    let extracted_bin = if info.asset_name.ends_with(".zip") {
        extract_binary_from_zip(&archive_bytes)?
    } else {
        extract_binary_from_tar_gz(&archive_bytes)?
    };

    verify_binary_magic(&extracted_bin)?;

    let current_exe =
        std::env::current_exe().context("Could not determine current executable path")?;
    let parent = current_exe
        .parent()
        .context("Executable path has no parent directory")?;
    let staged = parent.join(format!(".{APP_BIN_NAME}.new.{}", std::process::id()));
    fs::write(&staged, &extracted_bin)
        .with_context(|| format!("Failed to write staged binary {}", staged.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))?;
        fs::rename(&staged, &current_exe).with_context(|| {
            let _ = fs::remove_file(&staged);
            format!("Failed to replace executable at {}", current_exe.display())
        })?;
    }

    #[cfg(windows)]
    {
        // Windows locks running .exe files against deletion, but allows renaming the running .exe away.
        let backup = parent.join(format!(".{APP_BIN_NAME}.old.{}", std::process::id()));
        let _ = fs::remove_file(&backup);
        fs::rename(&current_exe, &backup)
            .context("Failed to move running Windows binary aside for update")?;
        if let Err(err) = fs::rename(&staged, &current_exe) {
            let _ = fs::rename(&backup, &current_exe);
            let _ = fs::remove_file(&staged);
            return Err(err).context("Failed to move updated Windows binary into place");
        }
    }

    Ok(current_exe)
}

pub fn parse_tag_version(tag: &str) -> Result<Version> {
    let clean = tag.trim().trim_start_matches(['v', 'V']);
    Version::parse(clean).with_context(|| format!("Invalid semver tag '{tag}'"))
}

fn pick_asset<'a>(assets: &'a [GhAsset], suffixes: &[&str]) -> Option<&'a GhAsset> {
    let preferred_prefix = format!("{APP_BIN_NAME}-");
    for suffix in suffixes {
        if let Some(asset) = assets
            .iter()
            .find(|a| a.name.starts_with(&preferred_prefix) && a.name.ends_with(suffix))
        {
            return Some(asset);
        }
    }
    for suffix in suffixes {
        if let Some(asset) = assets.iter().find(|a| a.name.ends_with(suffix)) {
            return Some(asset);
        }
    }
    None
}

pub fn parse_checksum_for(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(raw_name) = parts.next() else {
            continue;
        };
        let clean = raw_name.trim_start_matches('*').trim_start_matches("./");
        if clean == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn extract_binary_from_tar_gz(bytes: &[u8]) -> Result<Vec<u8>> {
    let gz = flate2::read::GzDecoder::new(bytes);
    let mut archive = tar::Archive::new(gz);
    for entry in archive.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path()?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == APP_BIN_NAME {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            return Ok(buf);
        }
    }
    bail!("Binary '{APP_BIN_NAME}' not found inside tar.gz archive")
}

fn extract_binary_from_zip(bytes: &[u8]) -> Result<Vec<u8>> {
    let reader = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader)?;
    let expected = format!("{APP_BIN_NAME}.exe");
    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        if file.is_dir() {
            continue;
        }
        let raw_name = file.name()?;
        let name = Path::new(raw_name.as_ref())
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if name.eq_ignore_ascii_case(&expected) || name.eq_ignore_ascii_case(APP_BIN_NAME) {
            let mut buf = Vec::new();
            file.read_to_end(&mut buf)?;
            return Ok(buf);
        }
    }
    bail!("Binary '{expected}' not found inside zip archive")
}

fn verify_binary_magic(bytes: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        if bytes.len() < 4 || &bytes[0..4] != b"\x7fELF" {
            bail!("Downloaded binary failed ELF magic header verification");
        }
    }
    #[cfg(windows)]
    {
        if bytes.len() < 2 || &bytes[0..2] != b"MZ" {
            bail!("Downloaded binary failed Windows PE/MZ magic header verification");
        }
    }
    Ok(())
}

/// Extract at most `max_bullets` concise single-line bullets from GitHub release markdown,
/// each truncated cleanly to `max_width` chars so update modals never clip buttons.
pub fn parse_changelog_bullets(body: &str, max_bullets: usize, max_width: usize) -> Vec<String> {
    let mut bullets = Vec::new();
    for raw in body.lines() {
        if bullets.len() >= max_bullets {
            break;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("```")
            || trimmed.starts_with("**Full Changelog**")
        {
            continue;
        }
        let cleaned = trimmed
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .trim();
        if cleaned.is_empty() {
            continue;
        }
        let line = format!("- {}", truncate_end(cleaned, max_width.saturating_sub(2)));
        bullets.push(line);
    }
    if bullets.is_empty() {
        bullets.push("- Bug fixes and reliability improvements.".into());
    }
    bullets
}

pub fn truncate_end(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    if max_chars <= 3 {
        return text.chars().take(max_chars).collect();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags_including_prereleases() {
        let a = parse_tag_version("v0.2.0-alpha.1").unwrap();
        let b = parse_tag_version("v0.2.0-alpha.2").unwrap();
        let c = parse_tag_version("v0.2.0").unwrap();
        assert!(a < b);
        assert!(b < c);
    }

    #[test]
    fn parses_sha256sums_strictly() {
        let hash = "a".repeat(64);
        let text = format!("{hash}  pathofbuttplug2-v0.2.0-x86_64-unknown-linux-musl.tar.gz\n");
        assert_eq!(
            parse_checksum_for(
                &text,
                "pathofbuttplug2-v0.2.0-x86_64-unknown-linux-musl.tar.gz"
            )
            .as_deref(),
            Some(hash.as_str())
        );
        assert!(parse_checksum_for(&text, "other.tar.gz").is_none());
        assert!(parse_checksum_for("notahash  foo.tar.gz", "foo.tar.gz").is_none());
    }

    #[test]
    fn truncates_long_markdown_changelog_to_bounded_bullets() {
        let long_md = (0..25)
            .map(|i| {
                format!(
                    "- Very long release note entry #{i} with lots of extra details that would wrap across multiple lines on narrow terminals"
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let bullets = parse_changelog_bullets(&long_md, 5, 48);
        assert_eq!(bullets.len(), 5);
        for b in bullets {
            assert!(b.chars().count() <= 48);
        }
    }

    #[test]
    fn skips_prereleases_for_stable_users_and_allows_them_on_prerelease_builds() {
        let make_rel = |tag: &str, prerelease: bool| GhRelease {
            tag_name: tag.into(),
            draft: false,
            prerelease,
            body: Some("- test".into()),
            assets: vec![
                GhAsset {
                    name: format!("pathofbuttplug2-{tag}-x86_64-unknown-linux-musl.tar.gz"),
                    browser_download_url: "https://example.invalid/bin.tar.gz".into(),
                },
                GhAsset {
                    name: "SHA256SUMS.txt".into(),
                    browser_download_url: "https://example.invalid/SHA256SUMS.txt".into(),
                },
            ],
        };
        let suffixes = &["x86_64-unknown-linux-musl.tar.gz"];

        // Stable user on 0.2.0 must NOT be upgraded to 0.3.0-alpha.1!
        let picked = select_best_release(
            vec![make_rel("v0.3.0-alpha.1", true), make_rel("v0.2.1", false)],
            &Version::parse("0.2.0").unwrap(),
            suffixes,
        )
        .unwrap();
        assert_eq!(picked.latest_tag, "v0.2.1");

        // Prerelease user on 0.3.0-alpha.1 CAN upgrade to 0.3.0-alpha.2!
        let picked_pre = select_best_release(
            vec![make_rel("v0.3.0-alpha.2", true)],
            &Version::parse("0.3.0-alpha.1").unwrap(),
            suffixes,
        )
        .unwrap();
        assert_eq!(picked_pre.latest_tag, "v0.3.0-alpha.2");
    }

    #[test]
    fn extracts_windows_exe_from_zip_even_with_directory_entry_named_like_app() {
        use std::io::Write;
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default();
            zw.add_directory("pathofbuttplug2/", opts).unwrap();
            zw.start_file("pathofbuttplug2/pathofbuttplug2.exe", opts)
                .unwrap();
            zw.write_all(b"MZfake-pe-binary").unwrap();
            zw.finish().unwrap();
        }
        let extracted = extract_binary_from_zip(cursor.get_ref()).unwrap();
        assert_eq!(extracted, b"MZfake-pe-binary");
        assert!(is_old_update_backup_name(".pathofbuttplug2.old.1234"));
        assert!(is_old_update_backup_name(".poe2-buttplug.old.5678"));
        assert!(!is_old_update_backup_name("pathofbuttplug2.exe"));
    }

    #[test]
    fn pick_asset_prefers_current_app_name_over_legacy_prefix() {
        let assets = vec![
            GhAsset {
                name: "poe2-buttplug-v0.3.0-x86_64-unknown-linux-musl.tar.gz".into(),
                browser_download_url: "https://example.invalid/old.tar.gz".into(),
            },
            GhAsset {
                name: "pathofbuttplug2-v0.3.0-x86_64-unknown-linux-musl.tar.gz".into(),
                browser_download_url: "https://example.invalid/new.tar.gz".into(),
            },
        ];
        let picked = pick_asset(&assets, &["x86_64-unknown-linux-musl.tar.gz"]).unwrap();
        assert_eq!(
            picked.name,
            "pathofbuttplug2-v0.3.0-x86_64-unknown-linux-musl.tar.gz"
        );
    }

    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[test]
    fn linux_target_suffix_preference_matches_desktop_feature() {
        // Explicit env flags win.
        assert!(!linux_prefer_desktop_asset(true, true, false, true, true));
        assert!(linux_prefer_desktop_asset(false, false, true, false, false));
        // Compiled desktop stays desktop even over SSH.
        assert!(linux_prefer_desktop_asset(true, false, false, true, false));
        // Headless/musl binary running in a glibc GUI session upgrades to Desktop.
        assert!(linux_prefer_desktop_asset(false, false, false, true, true));
        // Headless SSH or non-glibc (Alpine/musl) stays on static musl.
        assert!(!linux_prefer_desktop_asset(
            false, false, false, true, false
        ));
        assert!(!linux_prefer_desktop_asset(
            false, false, false, false, true
        ));

        let suffixes = target_asset_suffixes();
        assert_eq!(suffixes.len(), 2);
    }
}
