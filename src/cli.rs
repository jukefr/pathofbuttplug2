use crate::config::{ServerMode, SoundMode, default_config_path};
use crate::filter::FilterMode;
use crate::vibes::VibrationFeel;
use crate::wizard::WizardDetectionChoice;
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{Shell, generate};
use std::io;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliSoundMode {
    Audible,
    Ultrasonic,
    Legacy,
}

impl From<CliSoundMode> for SoundMode {
    fn from(value: CliSoundMode) -> Self {
        match value {
            CliSoundMode::Audible => SoundMode::Audible,
            CliSoundMode::Ultrasonic => SoundMode::Ultrasonic,
            CliSoundMode::Legacy => SoundMode::Legacy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DetectMode {
    Audio,
    Log,
    Screen,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliFilterMode {
    Audio,
    Screen,
    Both,
}

impl From<CliFilterMode> for FilterMode {
    fn from(value: CliFilterMode) -> Self {
        match value {
            CliFilterMode::Audio => FilterMode::Audio,
            CliFilterMode::Screen => FilterMode::Screen,
            CliFilterMode::Both => FilterMode::Both,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliWizardMode {
    Audible,
    Ultrasonic,
    Screen,
    Both,
}

impl From<CliWizardMode> for WizardDetectionChoice {
    fn from(value: CliWizardMode) -> Self {
        match value {
            CliWizardMode::Audible => WizardDetectionChoice::Audible,
            CliWizardMode::Ultrasonic => WizardDetectionChoice::Ultrasonic,
            CliWizardMode::Screen => WizardDetectionChoice::ScreenOnly,
            CliWizardMode::Both => WizardDetectionChoice::AudioAndScreen,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliVibrationFeel {
    Gentle,
    Balanced,
    Intense,
}

impl From<CliVibrationFeel> for VibrationFeel {
    fn from(value: CliVibrationFeel) -> Self {
        match value {
            CliVibrationFeel::Gentle => VibrationFeel::Gentle,
            CliVibrationFeel::Balanced => VibrationFeel::Balanced,
            CliVibrationFeel::Intense => VibrationFeel::Intense,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliServerMode {
    External,
    Embedded,
}

impl From<CliServerMode> for ServerMode {
    fn from(value: CliServerMode) -> Self {
        match value {
            CliServerMode::External => ServerMode::External,
            CliServerMode::Embedded => ServerMode::Embedded,
        }
    }
}

#[derive(Debug, clap::Args)]
pub struct PairArgs {
    /// Use and save the built-in Buttplug server (no external Intiface Central required)
    #[arg(long = "embedded", conflicts_with = "external")]
    pub embedded: bool,

    /// Use and save an external Intiface Central WebSocket server
    #[arg(long = "external", conflicts_with = "embedded")]
    pub external: bool,

    /// External Intiface Central WebSocket URL (ws://...)
    #[arg(long = "url", conflicts_with = "embedded")]
    pub url: Option<String>,

    /// Maximum scan duration in seconds
    #[arg(short = 't', long = "timeout", default_value_t = 15)]
    pub timeout: u64,

    /// Select the first discovered device whose name contains this substring
    #[arg(long = "select")]
    pub select: Option<String>,

    /// Send a gentle confirmation pulse to the paired device
    #[arg(long = "test", conflicts_with = "no_test")]
    pub test: bool,

    /// Skip sending a confirmation pulse after pairing
    #[arg(long = "no-test", conflicts_with = "test")]
    pub no_test: bool,

    /// Non-interactive mode: automatically save the first matching device
    #[arg(short = 'y', long = "yes")]
    pub yes: bool,

    /// Emit machine-readable JSON output
    #[arg(long = "json")]
    pub json: bool,
}

#[derive(Debug, Parser)]
#[command(
    name = "pathofbuttplug2",
    version,
    about = "Cross-platform Buttplug haptic bridge for Path of Exile 2 (built-in server + Intiface Central)"
)]
pub struct Cli {
    /// Path to config file (TOML, or legacy JSON for automatic migration)
    #[arg(
        short = 'c',
        long = "config",
        global = true,
        env = "PATHOFBUTTPLUG2_CONFIG"
    )]
    pub config: Option<PathBuf>,

    /// Launch the interactive setup wizard (loot filter, WAV cues, audio & vibrations)
    #[arg(long = "init")]
    pub init: bool,

    /// Use plain-terminal prompts with `--init` (headless / SSH fallback)
    #[arg(long = "classic")]
    pub classic: bool,

    /// Launch the fullscreen terminal TUI dashboard instead of the Desktop App
    #[arg(long = "tui", conflicts_with = "gui")]
    pub tui: bool,

    /// Launch the native Desktop App with taskbar / system tray icon
    #[arg(long = "gui", alias = "desktop", conflicts_with = "tui")]
    pub gui: bool,

    /// Start minimized in the taskbar / system tray without opening the dashboard window
    #[arg(long = "minimized", alias = "start-in-tray", conflicts_with = "tui")]
    pub minimized: bool,

    /// Check GitHub Releases and update the binary in-place
    #[arg(long = "update")]
    pub update: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    pub fn resolved_config_path(&self) -> PathBuf {
        if let Some(ref p) = self.config {
            return p.clone();
        }
        // Backwards-compatible fallback for users who previously exported POE2_BUTTPLUG_CONFIG.
        if let Ok(legacy) = std::env::var("POE2_BUTTPLUG_CONFIG")
            && !legacy.trim().is_empty()
        {
            return PathBuf::from(legacy);
        }
        default_config_path()
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Launch the native Desktop App with taskbar / system tray icon
    #[command(visible_aliases = ["desktop", "app"])]
    Gui {
        /// Start hidden in the system tray without opening the window immediately
        #[arg(long = "minimized", alias = "start-in-tray")]
        minimized: bool,

        /// Disable the taskbar / system tray icon
        #[arg(long = "no-tray")]
        no_tray: bool,

        /// Disable local HTTP server
        #[arg(long)]
        no_http: bool,

        /// Override HTTP listen port
        #[arg(short = 'p', long)]
        port: Option<u16>,

        /// Override audio loopback source ("auto", "default", "process:<name>", or source name)
        #[arg(long = "audio-source", alias = "monitor")]
        audio_source: Option<String>,

        /// Override Path of Exile 2 Client.txt path
        #[arg(long = "log-path")]
        log_path: Option<PathBuf>,

        /// Enable experimental silent screen loot-label color detector
        #[arg(long)]
        screen: bool,

        /// Open directly on the Guided Setup Wizard
        #[arg(long)]
        wizard: bool,
    },

    /// Launch the fullscreen terminal TUI dashboard (audio/log/screen detectors + local HTTP API)
    Tui {
        /// Disable local HTTP server
        #[arg(long)]
        no_http: bool,

        /// Override HTTP listen port
        #[arg(short = 'p', long)]
        port: Option<u16>,

        /// Override audio loopback source ("auto", "default", "process:<name>", or source name)
        #[arg(long = "audio-source", alias = "monitor")]
        audio_source: Option<String>,

        /// Override Path of Exile 2 Client.txt path
        #[arg(long = "log-path")]
        log_path: Option<PathBuf>,

        /// Enable experimental silent screen loot-label color detector
        #[arg(long)]
        screen: bool,
    },

    /// Run or control the background tray daemon (start in tray, show window, or stop/quit cleanly)
    Daemon {
        #[command(subcommand)]
        action: Option<DaemonCommand>,
    },

    /// Install, remove, or check OS app launcher shortcuts & launch-at-login autostart
    #[command(visible_aliases = ["shortcut", "launcher"])]
    DesktopEntry {
        #[command(subcommand)]
        action: Option<DesktopEntryCommand>,
    },

    /// Run the unified bridge (Desktop App, fullscreen TUI, or headless JSON + detectors + local HTTP API)
    Run {
        /// Run without GUI or fullscreen TUI (emit structured JSON lines to stdout)
        #[arg(long, conflicts_with_all = ["tui", "gui"])]
        headless: bool,

        /// Force fullscreen terminal TUI dashboard
        #[arg(long, conflicts_with_all = ["headless", "gui"])]
        tui: bool,

        /// Force native Desktop App with system tray icon
        #[arg(long, alias = "desktop", conflicts_with_all = ["headless", "tui"])]
        gui: bool,

        /// Start Desktop App minimized in the taskbar / system tray
        #[arg(
            long = "minimized",
            alias = "start-in-tray",
            conflicts_with_all = ["headless", "tui"]
        )]
        minimized: bool,

        /// Disable taskbar / system tray icon when running Desktop App
        #[arg(long = "no-tray", conflicts_with_all = ["headless", "tui"])]
        no_tray: bool,

        /// Disable local HTTP server in unified mode
        #[arg(long)]
        no_http: bool,

        /// Override HTTP listen port
        #[arg(short = 'p', long)]
        port: Option<u16>,

        /// Override audio loopback source ("auto", "default", "process:<name>", or source name)
        #[arg(long = "audio-source", alias = "monitor")]
        audio_source: Option<String>,

        /// Override Path of Exile 2 Client.txt path
        #[arg(long = "log-path")]
        log_path: Option<PathBuf>,

        /// Enable experimental silent screen loot-label color detector
        #[arg(long)]
        screen: bool,
    },

    /// Start the local HTTP bridge server only
    Serve {
        /// Override HTTP listen port
        #[arg(short = 'p', long)]
        port: Option<u16>,
    },

    /// Run headless loot and event detection (audio, Client.txt log, screen, or all)
    Detect {
        /// Detection backend(s) to run
        #[arg(short = 'm', long, value_enum, default_value_t = DetectMode::Audio)]
        mode: DetectMode,

        /// Override audio loopback source
        #[arg(long = "audio-source", alias = "monitor")]
        audio_source: Option<String>,

        /// Override Path of Exile 2 Client.txt path
        #[arg(long = "log-path")]
        log_path: Option<PathBuf>,

        /// Print per-frame DSP diagnostics as JSON
        #[arg(short = 'v', long)]
        trace: bool,

        /// Detect events without connecting to the haptic server
        #[arg(long)]
        dry_run: bool,
    },

    /// Generate the lossless WAV loot-filter cue pack and manifest
    Sounds {
        /// Output directory for generated WAV files
        /// Output directory (defaults to your auto-detected PoE2 filter folder for FilterBlade compatibility, or ./sounds if not found)
        #[arg(short = 'o', long = "out-dir")]
        out_dir: Option<PathBuf>,

        /// Cue mode: audible (dual-tone chimes), ultrasonic (16.3-19.0 kHz stealth), or legacy
        #[arg(short = 'm', long, value_enum, default_value_t = CliSoundMode::Audible)]
        mode: CliSoundMode,

        /// Output WAV sample rate in Hz
        #[arg(short = 'r', long = "sample-rate", default_value_t = 48_000)]
        sample_rate: u32,

        /// Also copy generated sounds into your auto-detected Path of Exile 2 filter folder
        #[arg(long = "install-poe2")]
        install_poe2: bool,

        /// Optional relative sound subfolder inside PoE2 filter dir (empty = root folder, matching FilterBlade default)
        #[arg(long = "sound-subdir", default_value = "")]
        sound_subdir: String,
    },

    /// Embed an ultrasonic or audible detection signature into an existing PoE2 loot filter sound
    Embed {
        /// Source sound file (WAV, MP3, or OGG)
        #[arg(short = 'i', long)]
        input: PathBuf,

        /// Loot tier signature to embed (trash, normal, magic, rare, unique, jackpot)
        #[arg(short = 't', long)]
        tier: String,

        /// Output watermarked WAV file path
        #[arg(short = 'o', long)]
        output: PathBuf,

        /// Signature band to embed (ultrasonic recommended for stealth)
        #[arg(short = 'm', long, value_enum, default_value_t = CliSoundMode::Ultrasonic)]
        mode: CliSoundMode,

        /// Watermark amplitude (0.05 to 0.60)
        #[arg(short = 'a', long, default_value_t = 0.22)]
        amplitude: f32,
    },

    /// Generate or patch a Path of Exile 2 .filter wired to your audio cues and/or screen colors
    Filter {
        /// Write filter snippet to this file (prints to stdout if omitted)
        #[arg(short = 'o', long)]
        out: Option<PathBuf>,

        /// Include audio CustomAlertSound rules, screen RGB color rules, or both
        #[arg(short = 'm', long, value_enum, default_value_t = CliFilterMode::Audio)]
        mode: CliFilterMode,

        /// Optional relative sound subfolder inside PoE2 filter dir (omit for PoE2 root folder, matching FilterBlade default)
        #[arg(long = "sound-subdir")]
        sound_subdir: Option<String>,

        /// Write directly to PathOfButtplug2.filter inside auto-detected PoE2 filter folder
        #[arg(long = "install-poe2")]
        install_poe2: bool,

        /// Clone and patch an existing .filter file (e.g. NeverSink) without modifying the original
        #[arg(long = "patch")]
        patch: Option<PathBuf>,

        /// Watermark custom sound files referenced by `--patch` in ultrasonic mode
        #[arg(long = "watermark-custom")]
        watermark_custom: bool,
    },

    /// Interactive setup wizard for loot filter, WAV sounds, audio capture, and vibrations
    #[command(visible_aliases = ["setup", "init"])]
    Wizard {
        /// Run plain terminal prompts instead of the fullscreen TUI wizard
        #[arg(long = "classic")]
        classic: bool,

        /// Accept auto-detected defaults non-interactively
        #[arg(short = 'y', long = "yes")]
        yes: bool,

        /// Override target Path of Exile 2 filter directory
        #[arg(long = "poe2-dir")]
        poe2_dir: Option<PathBuf>,

        /// Preset detection mode (audible, ultrasonic, screen, both)
        #[arg(short = 'm', long = "mode", value_enum)]
        mode: Option<CliWizardMode>,

        /// Preset haptic server mode (embedded built-in server or external Intiface Central)
        #[arg(long = "server-mode", value_enum)]
        server_mode: Option<CliServerMode>,
    },

    /// Scan, pair, test, and save a haptic device (built-in server or external Intiface Central)
    #[command(visible_alias = "scan")]
    Pair(PairArgs),

    /// Configure the built-in Buttplug server vs external Intiface Central and manage paired devices
    #[command(visible_aliases = ["bridge", "intiface"])]
    Server {
        #[command(subcommand)]
        action: Option<ServerCommand>,
    },

    /// Inspect and configure per-tier vibration patterns, presets, and safety limits
    #[command(visible_aliases = ["vibrations", "tiers"])]
    Vibes {
        #[command(subcommand)]
        action: Option<VibesCommand>,
    },

    /// Trigger a loot tier manually
    Emit {
        /// Loot tier name (e.g. rare, unique, jackpot)
        #[arg(short = 't', long)]
        tier: Option<String>,

        /// Optional label for logs
        #[arg(short = 'l', long)]
        label: Option<String>,

        /// Optional event source tag
        #[arg(short = 's', long)]
        source: Option<String>,

        /// Positional fallback for tier name
        positional: Option<String>,
    },

    /// Test the DSP detector offline against any WAV, MP3, or OGG sound file
    TestAudio {
        /// Audio file to decode and run through the live TonePatternDetector
        file: PathBuf,

        /// Mix synthetic broadband combat noise (0.0 = clean, 0.35 = heavy combat noise)
        #[arg(long = "noise", default_value_t = 0.0)]
        noise_amplitude: f32,

        /// Emit per-frame DSP trace output
        #[arg(short = 'v', long)]
        trace: bool,
    },

    /// List audio loopback sources, running PoE2 streams, and auto-detected PoE2 paths
    Devices,

    /// Print resolved config, haptic server status, and service state
    Status,

    /// Print resolved configuration
    Config {
        /// Print as TOML instead of JSON
        #[arg(long)]
        toml: bool,
    },

    /// Check GitHub Releases and update pathofbuttplug2 in-place
    Update {
        /// Only check for updates without installing
        #[arg(long)]
        check: bool,
    },

    /// Generate shell completion scripts
    Completions {
        /// Target shell
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Debug, Subcommand)]
pub enum DaemonCommand {
    /// Start the daemon minimized in the system tray (or headless when no GUI display is present)
    Start {
        /// Disable the taskbar / system tray icon (headless background mode)
        #[arg(long = "no-tray")]
        no_tray: bool,

        /// Disable local HTTP server
        #[arg(long)]
        no_http: bool,

        /// Override HTTP listen port
        #[arg(short = 'p', long)]
        port: Option<u16>,

        /// Override audio loopback source
        #[arg(long = "audio-source", alias = "monitor")]
        audio_source: Option<String>,

        /// Override Path of Exile 2 Client.txt path
        #[arg(long = "log-path")]
        log_path: Option<PathBuf>,

        /// Enable experimental silent screen loot-label color detector
        #[arg(long)]
        screen: bool,
    },

    /// Gracefully stop all toys and shut down a running local daemon
    #[command(visible_alias = "quit")]
    Stop,

    /// Bring a running Desktop App dashboard window to the front
    Show,
}

#[derive(Debug, Subcommand)]
pub enum DesktopEntryCommand {
    /// Install app launcher entry & icon (Linux .desktop + PNG, Windows Start Menu shortcut)
    Install {
        /// Also enable launch-at-login autostart (starts minimized in tray)
        #[arg(long)]
        autostart: bool,
    },

    /// Remove app launcher shortcut, icon, and autostart entry
    Uninstall,

    /// Show whether app launcher & autostart entries are installed
    Status {
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum VibesCommand {
    /// List all vibration tiers, sparklines, and global safety settings
    List {
        /// Emit JSON instead of formatted table
        #[arg(long)]
        json: bool,
    },

    /// Configure a tier's vibration pattern, preset, cooldown, priority, or enabled state
    Set {
        /// Tier name (e.g. trash, normal, magic, rare, unique, jackpot, death, level_up)
        tier: String,

        /// Pattern steps as comma-separated `intensity:duration_ms[:pause_ms]` (e.g. "40%:100:30,80%:150")
        #[arg(long = "steps")]
        steps: Option<String>,

        /// Apply a built-in pattern preset (tap, double-tap, ramp, heartbeat, rumble, wave, jackpot)
        #[arg(long = "preset")]
        preset: Option<String>,

        /// Tier cooldown in milliseconds
        #[arg(long = "cooldown")]
        cooldown: Option<u64>,

        /// Tier preemption priority (1-20)
        #[arg(long = "priority")]
        priority: Option<u8>,

        /// Enable vibrations for this tier
        #[arg(long = "enable", conflicts_with = "disable")]
        enable: bool,

        /// Disable vibrations for this tier
        #[arg(long = "disable", conflicts_with = "enable")]
        disable: bool,

        /// Display label for this tier
        #[arg(long = "label")]
        label: Option<String>,
    },

    /// Configure global vibration safety cap, intensity scale, feel preset, and preemption
    Safety {
        /// Apply a global feel preset (gentle, balanced, intense)
        #[arg(long = "feel", value_enum)]
        feel: Option<CliVibrationFeel>,

        /// Maximum intensity ceiling (0.05..=1.0 or 5%..=100%)
        #[arg(long = "max-intensity")]
        max_intensity: Option<String>,

        /// Global intensity multiplier (0.05..=2.0 or 5%..=200%)
        #[arg(long = "intensity-scale")]
        intensity_scale: Option<String>,

        /// Allow higher-priority drops to preempt active vibrations (true/false)
        #[arg(long = "preempt")]
        preempt: Option<bool>,
    },

    /// List built-in vibration pattern presets
    Presets,

    /// Reset a single tier or all tiers back to default vibration patterns
    Reset {
        /// Tier name to reset (omit when using --all)
        tier: Option<String>,

        /// Reset all built-in tiers back to defaults
        #[arg(long = "all")]
        all: bool,
    },

    /// Test-fire a tier's vibration pattern immediately (built-in server or Intiface Central)
    Test {
        /// Tier name to test (e.g. rare, unique, jackpot)
        tier: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ServerCommand {
    /// Show current haptic server mode, transports, Bluetooth adapter probe, and active devices
    Status {
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },

    /// Switch between the built-in Buttplug server (embedded) and external Intiface Central
    Mode {
        /// Target server mode: embedded (built-in) or external (Intiface Central)
        #[arg(value_enum)]
        mode: CliServerMode,

        /// Optional Intiface Central WebSocket URL (used with external mode)
        #[arg(long)]
        url: Option<String>,
    },

    /// Configure built-in Buttplug server transports, custom device configs, or external URL/device
    Config {
        /// Enable or disable Bluetooth LE device scanning (true/false)
        #[arg(long = "bluetooth")]
        bluetooth_le: Option<bool>,

        /// Enable or disable WebSocket Device Server for WiFi/DIY toys (true/false)
        #[arg(long = "websocket-devices")]
        websocket_devices: Option<bool>,

        /// TCP port for WebSocket Device Server (default: 54817)
        #[arg(long = "websocket-port")]
        websocket_port: Option<u16>,

        /// Bind WebSocket Device Server on 0.0.0.0 instead of 127.0.0.1 (true/false)
        #[arg(long = "websocket-listen-all")]
        websocket_listen_all: Option<bool>,

        /// Enable or disable a built-in simulated vibrator for offline testing (true/false)
        #[arg(long = "simulated")]
        simulated_device: Option<bool>,

        /// Path to a custom Buttplug v5 base device-config JSON file
        #[arg(long = "device-config", conflicts_with = "clear_device_config")]
        device_config: Option<PathBuf>,

        /// Clear custom base device-config path (revert to compiled-in Buttplug database)
        #[arg(long = "clear-device-config")]
        clear_device_config: bool,

        /// Path to a custom Buttplug user-device-config JSON file
        #[arg(
            long = "user-device-config",
            conflicts_with = "clear_user_device_config"
        )]
        user_device_config: Option<PathBuf>,

        /// Clear custom user-device-config path
        #[arg(long = "clear-user-device-config")]
        clear_user_device_config: bool,

        /// External Intiface Central WebSocket URL (ws://...)
        #[arg(long = "url")]
        url: Option<String>,

        /// Set preferred paired device name substring
        #[arg(long = "device", conflicts_with = "clear_device")]
        device: Option<String>,

        /// Clear preferred device name (auto-select first available device)
        #[arg(long = "clear-device")]
        clear_device: bool,
    },

    /// Scan, pair, test, and save a haptic device
    Pair(PairArgs),

    /// Scan briefly and list discovered haptic devices
    Devices {
        /// Scan duration in seconds
        #[arg(short = 't', long = "timeout", default_value_t = 6)]
        timeout: u64,

        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },

    /// Save or clear the preferred haptic device name without rescanning
    Select {
        /// Preferred device name substring (omit with --clear)
        device: Option<String>,

        /// Clear preferred device name (auto-select first available device)
        #[arg(long)]
        clear: bool,
    },
}

pub fn print_completions(shell: Shell) {
    let mut cmd = Cli::command();
    let name = cmd.get_name().to_string();
    generate(shell, &mut cmd, name, &mut io::stdout());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_emit_positional_and_flags() {
        let cli = Cli::try_parse_from([
            "pathofbuttplug2",
            "emit",
            "--config",
            "/tmp/config.toml",
            "--label",
            "Divine Orb",
            "jackpot",
        ])
        .unwrap();
        assert_eq!(
            cli.resolved_config_path(),
            PathBuf::from("/tmp/config.toml")
        );
        match cli.command.unwrap() {
            Command::Emit {
                tier,
                label,
                positional,
                ..
            } => {
                assert!(tier.is_none());
                assert_eq!(label.as_deref(), Some("Divine Orb"));
                assert_eq!(positional.as_deref(), Some("jackpot"));
            }
            _ => panic!("expected Emit"),
        }
    }

    #[test]
    fn parses_detect_audio_source_and_trace() {
        let cli = Cli::try_parse_from([
            "pathofbuttplug2",
            "detect",
            "--mode",
            "all",
            "--audio-source",
            "alsa_output.monitor",
            "--trace",
        ])
        .unwrap();
        match cli.command.unwrap() {
            Command::Detect {
                mode,
                audio_source,
                trace,
                ..
            } => {
                assert_eq!(mode, DetectMode::All);
                assert_eq!(audio_source.as_deref(), Some("alsa_output.monitor"));
                assert!(trace);
            }
            _ => panic!("expected Detect"),
        }
    }

    #[test]
    fn parses_sounds_and_embed_options() {
        let cli = Cli::try_parse_from([
            "pathofbuttplug2",
            "sounds",
            "--out-dir",
            "./sounds",
            "--mode",
            "ultrasonic",
            "--sample-rate",
            "48000",
        ])
        .unwrap();
        match cli.command.unwrap() {
            Command::Sounds {
                out_dir,
                mode,
                sample_rate,
                ..
            } => {
                assert_eq!(out_dir, Some(PathBuf::from("./sounds")));
                assert_eq!(mode, CliSoundMode::Ultrasonic);
                assert_eq!(sample_rate, 48_000);
            }
            _ => panic!("expected Sounds"),
        }

        let default_sounds = Cli::try_parse_from(["pathofbuttplug2", "sounds"]).unwrap();
        match default_sounds.command.unwrap() {
            Command::Sounds {
                out_dir,
                sound_subdir,
                ..
            } => {
                assert!(out_dir.is_none());
                assert!(sound_subdir.is_empty());
            }
            _ => panic!("expected Sounds"),
        }
    }

    #[test]
    fn parses_wizard_init_and_vibes_subcommands() {
        let init_cli = Cli::try_parse_from(["pathofbuttplug2", "--init", "--classic"]).unwrap();
        assert!(init_cli.init);
        assert!(init_cli.classic);

        let wiz = Cli::try_parse_from([
            "pathofbuttplug2",
            "wizard",
            "--yes",
            "--mode",
            "ultrasonic",
            "--poe2-dir",
            "/tmp/poe2",
        ])
        .unwrap();
        match wiz.command.unwrap() {
            Command::Wizard {
                yes,
                mode,
                poe2_dir,
                ..
            } => {
                assert!(yes);
                assert_eq!(mode, Some(CliWizardMode::Ultrasonic));
                assert_eq!(poe2_dir, Some(PathBuf::from("/tmp/poe2")));
            }
            _ => panic!("expected Wizard"),
        }

        let vibes = Cli::try_parse_from([
            "pathofbuttplug2",
            "vibes",
            "set",
            "jackpot",
            "--steps",
            "50%:100:25,100%:200",
            "--cooldown",
            "900",
            "--priority",
            "12",
        ])
        .unwrap();
        match vibes.command.unwrap() {
            Command::Vibes {
                action:
                    Some(VibesCommand::Set {
                        tier,
                        steps,
                        cooldown,
                        priority,
                        ..
                    }),
            } => {
                assert_eq!(tier, "jackpot");
                assert_eq!(steps.as_deref(), Some("50%:100:25,100%:200"));
                assert_eq!(cooldown, Some(900));
                assert_eq!(priority, Some(12));
            }
            _ => panic!("expected Vibes::Set"),
        }

        let filter = Cli::try_parse_from([
            "pathofbuttplug2",
            "filter",
            "--patch",
            "NeverSink.filter",
            "--watermark-custom",
        ])
        .unwrap();
        match filter.command.unwrap() {
            Command::Filter {
                patch,
                watermark_custom,
                ..
            } => {
                assert_eq!(patch, Some(PathBuf::from("NeverSink.filter")));
                assert!(watermark_custom);
            }
            _ => panic!("expected Filter"),
        }
    }

    #[test]
    fn parses_pair_and_server_subcommands() {
        let pair = Cli::try_parse_from([
            "pathofbuttplug2",
            "pair",
            "--embedded",
            "--timeout",
            "10",
            "--select",
            "Lush",
            "--yes",
            "--json",
        ])
        .unwrap();
        match pair.command.unwrap() {
            Command::Pair(args) => {
                assert!(args.embedded);
                assert!(!args.external);
                assert_eq!(args.timeout, 10);
                assert_eq!(args.select.as_deref(), Some("Lush"));
                assert!(args.yes);
                assert!(args.json);
            }
            _ => panic!("expected Pair"),
        }

        let srv_mode =
            Cli::try_parse_from(["pathofbuttplug2", "server", "mode", "embedded"]).unwrap();
        match srv_mode.command.unwrap() {
            Command::Server {
                action: Some(ServerCommand::Mode { mode, url }),
            } => {
                assert_eq!(mode, CliServerMode::Embedded);
                assert!(url.is_none());
            }
            _ => panic!("expected Server::Mode"),
        }

        let srv_cfg = Cli::try_parse_from([
            "pathofbuttplug2",
            "bridge",
            "config",
            "--bluetooth",
            "true",
            "--websocket-devices",
            "true",
            "--websocket-port",
            "54818",
            "--simulated",
            "true",
        ])
        .unwrap();
        match srv_cfg.command.unwrap() {
            Command::Server {
                action:
                    Some(ServerCommand::Config {
                        bluetooth_le,
                        websocket_devices,
                        websocket_port,
                        simulated_device,
                        ..
                    }),
            } => {
                assert_eq!(bluetooth_le, Some(true));
                assert_eq!(websocket_devices, Some(true));
                assert_eq!(websocket_port, Some(54818));
                assert_eq!(simulated_device, Some(true));
            }
            _ => panic!("expected Server::Config"),
        }

        // `--url` is for external Intiface and must conflict with `--embedded`.
        assert!(
            Cli::try_parse_from([
                "pathofbuttplug2",
                "pair",
                "--embedded",
                "--url",
                "ws://127.0.0.1:12345",
            ])
            .is_err()
        );
    }

    #[test]
    fn parses_desktop_gui_tui_daemon_and_shortcut_commands() {
        let top_tui = Cli::try_parse_from(["pathofbuttplug2", "--tui"]).unwrap();
        assert!(top_tui.tui);
        assert!(!top_tui.gui);

        let top_min = Cli::try_parse_from(["pathofbuttplug2", "--minimized"]).unwrap();
        assert!(top_min.minimized);

        assert!(Cli::try_parse_from(["pathofbuttplug2", "--tui", "--gui"]).is_err());

        let gui = Cli::try_parse_from([
            "pathofbuttplug2",
            "desktop",
            "--minimized",
            "--wizard",
            "--port",
            "36405",
        ])
        .unwrap();
        match gui.command.unwrap() {
            Command::Gui {
                minimized,
                wizard,
                port,
                ..
            } => {
                assert!(minimized);
                assert!(wizard);
                assert_eq!(port, Some(36405));
            }
            _ => panic!("expected Gui"),
        }

        let tui = Cli::try_parse_from(["pathofbuttplug2", "tui", "--screen"]).unwrap();
        match tui.command.unwrap() {
            Command::Tui { screen, .. } => assert!(screen),
            _ => panic!("expected Tui"),
        }

        let stop = Cli::try_parse_from(["pathofbuttplug2", "daemon", "quit"]).unwrap();
        assert!(matches!(
            stop.command,
            Some(Command::Daemon {
                action: Some(DaemonCommand::Stop)
            })
        ));

        let show = Cli::try_parse_from(["pathofbuttplug2", "daemon", "show"]).unwrap();
        assert!(matches!(
            show.command,
            Some(Command::Daemon {
                action: Some(DaemonCommand::Show)
            })
        ));

        let entry =
            Cli::try_parse_from(["pathofbuttplug2", "shortcut", "install", "--autostart"]).unwrap();
        assert!(matches!(
            entry.command,
            Some(Command::DesktopEntry {
                action: Some(DesktopEntryCommand::Install { autostart: true })
            })
        ));

        let run_min = Cli::try_parse_from(["pathofbuttplug2", "run", "--minimized"]).unwrap();
        assert!(matches!(
            run_min.command,
            Some(Command::Run {
                minimized: true,
                headless: false,
                tui: false,
                ..
            })
        ));
        assert!(Cli::try_parse_from(["pathofbuttplug2", "run", "--tui", "--minimized"]).is_err());
        assert!(
            Cli::try_parse_from(["pathofbuttplug2", "run", "--headless", "--no-tray"]).is_err()
        );
    }
}
