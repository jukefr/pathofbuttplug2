use crate::config::AppConfig;
use crate::sounds::tier_filename;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    Audio,
    Screen,
    Both,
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
        if let Some(home) = dirs::home_dir() {
            let proton_suffix =
                "steamapps/compatdata/2694490/pfx/drive_c/users/steamuser/Documents/My Games/Path of Exile 2";
            for steam_root in [
                home.join(".local/share/Steam"),
                home.join(".steam/steam"),
                home.join(".steam/root"),
                home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            ] {
                let path = steam_root.join(proton_suffix);
                if !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
        }
    }

    candidates.into_iter().filter(|p| p.exists()).collect()
}

/// Render a ready-to-use Path of Exile 2 `.filter` snippet wired to the configured tiers.
pub fn render_poe2_filter_snippet(
    config: &AppConfig,
    mode: FilterMode,
    sound_subdir: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str("# ============================================================================\n");
    out.push_str("# Path of Buttplug 2 - Path of Exile 2 Loot Filter Snippet\n");
    out.push_str("# Copy these CustomAlertSound / SetBorderColor lines into your .filter rules,\n");
    out.push_str("# or save this file as PathOfButtplug2.filter in your PoE2 filter folder.\n");
    out.push_str("# ============================================================================\n\n");

    let rules: &[(&str, &str, &[&str])] = &[
        (
            "jackpot",
            "High-value currency (Divine Orb, Mirror of Kalandra, Perfect Jeweller's Orb)",
            &[
                r#"Class == "Stackable Currency""#,
                r#"BaseType == "Mirror of Kalandra" "Divine Orb" "Perfect Jeweller's Orb" "Hinekora's Lock""#,
            ],
        ),
        (
            "unique",
            "Unique drops",
            &[r#"Rarity == Unique"#],
        ),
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
        (
            "trash",
            "Rare equipment",
            &[r#"Rarity == Rare"#],
        ),
    ];

    for &(tier, desc, conditions) in rules {
        let Some(profile) = config.tiers.get(tier) else {
            continue;
        };
        out.push_str(&format!("# Tier: {} ({}) - {}\n", tier, profile.label, desc));
        out.push_str("Show\n");
        for cond in conditions {
            out.push_str(&format!("    {cond}\n"));
        }

        if matches!(mode, FilterMode::Audio | FilterMode::Both) {
            let file = tier_filename(tier);
            let sound_ref = match sound_subdir {
                Some(sub) if !sub.trim().is_empty() => format!("{}/{}", sub.trim_end_matches('/'), file),
                _ => file,
            };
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
                "    SetBackgroundColor {} {} {} 245\n",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_poe2_filter_rules_for_audio_and_screen() {
        let cfg = AppConfig::default();
        let snippet = render_poe2_filter_snippet(&cfg, FilterMode::Both, Some("pob2"));
        assert!(snippet.contains(r#"CustomAlertSound "pob2/6jackpot.wav" 300"#));
        assert!(snippet.contains(r#"CustomAlertSound "pob2/5uniques.wav" 300"#));
        assert!(snippet.contains("SetBorderColor 255 8 96 255"));
        assert!(snippet.contains("SetBackgroundColor 250 248 244 245"));
    }
}
