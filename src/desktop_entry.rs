#[cfg(target_os = "windows")]
use crate::icon::encode_rgba_ico;
#[cfg(any(target_os = "linux", test))]
use crate::icon::encode_rgba_png;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
use crate::icon::{TrayStatusKind, render_app_icon_rgba};
use anyhow::{Context, Result};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct DesktopIntegrationStatus {
    pub platform: &'static str,
    pub launcher_installed: bool,
    pub launcher_path: Option<PathBuf>,
    pub icon_installed: bool,
    pub icon_path: Option<PathBuf>,
    pub autostart_enabled: bool,
    pub autostart_path: Option<PathBuf>,
    pub executable: Option<PathBuf>,
}

/// Escape an executable path for Freedesktop `.desktop` `Exec=` fields.
#[cfg(any(target_os = "linux", test))]
pub fn quote_desktop_exec_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let needs_quotes = raw.chars().any(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\''
                    | '\\'
                    | '$'
                    | '`'
                    | ';'
                    | '&'
                    | '|'
                    | '<'
                    | '>'
                    | '('
                    | ')'
                    | '*'
                    | '?'
                    | '#'
                    | '~'
                    | '%'
            )
    });
    if !needs_quotes {
        return raw.into_owned();
    }
    let mut escaped = String::with_capacity(raw.len() + 4);
    escaped.push('"');
    for ch in raw.chars() {
        match ch {
            '"' | '`' | '$' | '\\' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            '%' => escaped.push_str("%%"),
            _ => escaped.push(ch),
        }
    }
    escaped.push('"');
    escaped
}

#[cfg(any(target_os = "linux", test))]
pub fn render_linux_desktop_entry(exe_path: &Path, minimized: bool) -> String {
    let exec_bin = quote_desktop_exec_path(exe_path);
    let exec_line = if minimized {
        format!("{exec_bin} gui --minimized")
    } else {
        format!("{exec_bin} gui")
    };
    let mut out = format!(
        "[Desktop Entry]\n\
Type=Application\n\
Version=1.0\n\
Name=Path of Buttplug 2\n\
GenericName=PoE2 Haptic Bridge\n\
Comment=Passive Path of Exile 2 loot & game event haptic bridge\n\
Exec={exec_line}\n\
Icon=pathofbuttplug2\n\
Terminal=false\n\
Categories=Game;Utility;\n\
Keywords=poe2;path of exile;haptics;buttplug;intiface;\n\
StartupNotify=true\n\
StartupWMClass=pathofbuttplug2\n"
    );
    if !minimized {
        out.push_str(&format!(
            "Actions=tray;wizard;\n\
\n\
[Desktop Action tray]\n\
Name=Start Minimized in Tray\n\
Exec={exec_bin} gui --minimized\n\
\n\
[Desktop Action wizard]\n\
Name=Open Setup Wizard\n\
Exec={exec_bin} gui --wizard\n"
        ));
    }
    out
}

#[cfg(target_os = "linux")]
fn linux_paths() -> Result<(PathBuf, PathBuf, PathBuf)> {
    let data_home = dirs::data_local_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local").join("share")))
        .context("Could not determine XDG data directory")?;
    let config_home = dirs::config_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
        .context("Could not determine XDG config directory")?;

    let desktop_file = data_home
        .join("applications")
        .join("pathofbuttplug2.desktop");
    let icon_file = data_home
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join("pathofbuttplug2.png");
    let autostart_file = config_home
        .join("autostart")
        .join("pathofbuttplug2.desktop");
    Ok((desktop_file, icon_file, autostart_file))
}

#[cfg(any(target_os = "linux", test))]
fn install_linux_files_into(
    exe_path: &Path,
    desktop_file: &Path,
    icon_file: &Path,
    autostart_file: Option<&Path>,
) -> Result<()> {
    if let Some(parent) = icon_file.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create icon directory {}", parent.display()))?;
    }
    let rgba = render_app_icon_rgba(256, TrayStatusKind::Ready);
    let png = encode_rgba_png(256, 256, &rgba);
    fs::write(icon_file, png)
        .with_context(|| format!("Failed to write app icon {}", icon_file.display()))?;

    if let Some(parent) = desktop_file.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create desktop directory {}", parent.display()))?;
    }
    fs::write(desktop_file, render_linux_desktop_entry(exe_path, false))
        .with_context(|| format!("Failed to write desktop entry {}", desktop_file.display()))?;

    if let Some(auto_path) = autostart_file {
        if let Some(parent) = auto_path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create autostart directory {}", parent.display())
            })?;
        }
        fs::write(auto_path, render_linux_desktop_entry(exe_path, true))
            .with_context(|| format!("Failed to write autostart entry {}", auto_path.display()))?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn windows_shortcut_paths() -> Result<(PathBuf, PathBuf, PathBuf)> {
    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .context("Could not resolve %APPDATA% for Windows Start Menu shortcuts")?;
    let local_appdata = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(|| appdata.clone());
    let programs = appdata
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs");
    let launcher = programs.join("Path of Buttplug 2.lnk");
    let autostart = programs.join("Startup").join("Path of Buttplug 2.lnk");
    let icon = local_appdata
        .join("pathofbuttplug2")
        .join("pathofbuttplug2.ico");
    Ok((launcher, icon, autostart))
}

#[cfg(target_os = "windows")]
fn write_windows_icon(icon_path: &Path) -> Result<()> {
    if let Some(parent) = icon_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let rgba = render_app_icon_rgba(256, TrayStatusKind::Ready);
    let ico = encode_rgba_ico(256, 256, &rgba);
    fs::write(icon_path, ico)
        .with_context(|| format!("Failed to write app icon {}", icon_path.display()))
}

#[cfg(target_os = "windows")]
fn create_windows_shortcut(
    lnk_path: &Path,
    exe_path: &Path,
    args: &str,
    icon_path: Option<&Path>,
) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let escape_ps = |s: &str| s.replace('\'', "''");
    let lnk = escape_ps(&lnk_path.to_string_lossy());
    let target = escape_ps(&exe_path.to_string_lossy());
    let workdir = exe_path
        .parent()
        .map(|p| escape_ps(&p.to_string_lossy()))
        .unwrap_or_default();
    let escaped_args = escape_ps(args);
    let icon_stmt = icon_path
        .map(|p| {
            format!(
                "$s.IconLocation = '{},0'; ",
                escape_ps(&p.to_string_lossy())
            )
        })
        .unwrap_or_default();

    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $s = $ws.CreateShortcut('{lnk}'); \
         $s.TargetPath = '{target}'; \
         $s.Arguments = '{escaped_args}'; \
         $s.WorkingDirectory = '{workdir}'; \
         {icon_stmt}\
         $s.Description = 'Path of Buttplug 2 - PoE2 Haptic Bridge'; \
         $s.Save()"
    );
    let status = Command::new("powershell")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .context("Failed to run PowerShell to create Windows shortcut")?;
    if !status.success() {
        anyhow::bail!("PowerShell shortcut creation exited with {status}");
    }
    Ok(())
}

pub fn desktop_integration_status() -> DesktopIntegrationStatus {
    let exe = std::env::current_exe().ok();

    #[cfg(target_os = "linux")]
    {
        if let Ok((desktop, icon, autostart)) = linux_paths() {
            return DesktopIntegrationStatus {
                platform: std::env::consts::OS,
                launcher_installed: desktop.exists(),
                launcher_path: Some(desktop),
                icon_installed: icon.exists(),
                icon_path: Some(icon),
                autostart_enabled: autostart.exists(),
                autostart_path: Some(autostart),
                executable: exe,
            };
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok((launcher, icon, autostart)) = windows_shortcut_paths() {
            return DesktopIntegrationStatus {
                platform: std::env::consts::OS,
                launcher_installed: launcher.exists(),
                launcher_path: Some(launcher),
                icon_installed: icon.exists(),
                icon_path: Some(icon),
                autostart_enabled: autostart.exists(),
                autostart_path: Some(autostart),
                executable: exe,
            };
        }
    }

    DesktopIntegrationStatus {
        platform: std::env::consts::OS,
        launcher_installed: false,
        launcher_path: None,
        icon_installed: false,
        icon_path: None,
        autostart_enabled: false,
        autostart_path: None,
        executable: exe,
    }
}

pub fn install_desktop_entry(enable_autostart: bool) -> Result<DesktopIntegrationStatus> {
    let exe = std::env::current_exe().context("Could not determine current executable path")?;

    #[cfg(target_os = "linux")]
    {
        let (desktop, icon, autostart) = linux_paths()?;
        install_linux_files_into(
            &exe,
            &desktop,
            &icon,
            enable_autostart.then_some(autostart.as_path()),
        )?;
        // Best-effort refresh desktop database & icon cache if installed.
        if let Some(apps_dir) = desktop.parent() {
            let _ = std::process::Command::new("update-desktop-database")
                .arg(apps_dir)
                .status();
        }
        if let Some(hicolor_dir) = icon
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
        {
            let _ = std::process::Command::new("gtk-update-icon-cache")
                .args(["-f", "-t"])
                .arg(hicolor_dir)
                .status();
        }
        Ok(desktop_integration_status())
    }

    #[cfg(target_os = "windows")]
    {
        let (launcher, icon, autostart) = windows_shortcut_paths()?;
        write_windows_icon(&icon)?;
        create_windows_shortcut(&launcher, &exe, "gui", Some(&icon))?;
        if enable_autostart {
            create_windows_shortcut(&autostart, &exe, "gui --minimized", Some(&icon))?;
        }
        Ok(desktop_integration_status())
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (exe, enable_autostart);
        anyhow::bail!(
            "Desktop shortcut installation is not implemented for {}",
            std::env::consts::OS
        )
    }
}

pub fn uninstall_desktop_entry() -> Result<DesktopIntegrationStatus> {
    #[cfg(target_os = "linux")]
    {
        let (desktop, icon, autostart) = linux_paths()?;
        for p in [&desktop, &icon, &autostart] {
            if p.exists() {
                let _ = fs::remove_file(p);
            }
        }
        if let Some(apps_dir) = desktop.parent() {
            let _ = std::process::Command::new("update-desktop-database")
                .arg(apps_dir)
                .status();
        }
        Ok(desktop_integration_status())
    }

    #[cfg(target_os = "windows")]
    {
        let (launcher, icon, autostart) = windows_shortcut_paths()?;
        for p in [&launcher, &icon, &autostart] {
            if p.exists() {
                let _ = fs::remove_file(p);
            }
        }
        Ok(desktop_integration_status())
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Ok(desktop_integration_status())
    }
}

#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub fn set_autostart(enabled: bool) -> Result<DesktopIntegrationStatus> {
    let exe = std::env::current_exe().context("Could not determine current executable path")?;

    #[cfg(target_os = "linux")]
    {
        let (_desktop, _icon, autostart) = linux_paths()?;
        if enabled {
            if let Some(parent) = autostart.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&autostart, render_linux_desktop_entry(&exe, true))?;
        } else if autostart.exists() {
            let _ = fs::remove_file(&autostart);
        }
        Ok(desktop_integration_status())
    }

    #[cfg(target_os = "windows")]
    {
        let (_launcher, icon, autostart) = windows_shortcut_paths()?;
        if enabled {
            let _ = write_windows_icon(&icon);
            create_windows_shortcut(
                &autostart,
                &exe,
                "gui --minimized",
                icon.exists().then_some(icon.as_path()),
            )?;
        } else if autostart.exists() {
            let _ = fs::remove_file(&autostart);
        }
        Ok(desktop_integration_status())
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (exe, enabled);
        anyhow::bail!("Autostart is not implemented for {}", std::env::consts::OS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn quotes_linux_desktop_exec_paths_with_spaces_and_special_chars() {
        assert_eq!(
            quote_desktop_exec_path(Path::new("/home/user/.local/bin/pathofbuttplug2")),
            "/home/user/.local/bin/pathofbuttplug2"
        );
        assert_eq!(
            quote_desktop_exec_path(Path::new("/home/My User/bin/pathofbuttplug2")),
            "\"/home/My User/bin/pathofbuttplug2\""
        );
        assert_eq!(
            quote_desktop_exec_path(Path::new("/tmp/100%$test/app")),
            "\"/tmp/100%%\\$test/app\""
        );
    }

    #[test]
    fn writes_valid_linux_desktop_entry_icon_and_autostart_files() {
        let dir = tempdir().unwrap();
        let desktop = dir.path().join("apps").join("pathofbuttplug2.desktop");
        let icon = dir.path().join("icons").join("pathofbuttplug2.png");
        let autostart = dir.path().join("autostart").join("pathofbuttplug2.desktop");
        let fake_exe = Path::new("/home/user/.local/bin/pathofbuttplug2");

        install_linux_files_into(fake_exe, &desktop, &icon, Some(&autostart)).unwrap();

        let desktop_txt = fs::read_to_string(&desktop).unwrap();
        assert!(desktop_txt.contains("Name=Path of Buttplug 2"));
        assert!(desktop_txt.contains("Exec=/home/user/.local/bin/pathofbuttplug2 gui\n"));
        assert!(desktop_txt.contains("Terminal=false"));
        assert!(desktop_txt.contains("StartupWMClass=pathofbuttplug2"));
        assert!(desktop_txt.contains("[Desktop Action tray]"));

        let auto_txt = fs::read_to_string(&autostart).unwrap();
        assert!(auto_txt.contains("Exec=/home/user/.local/bin/pathofbuttplug2 gui --minimized\n"));

        let png = fs::read(&icon).unwrap();
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }
}
