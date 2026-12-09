use crate::config::{SoundMode, default_config_path};
use crate::filter::FilterMode;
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

#[derive(Debug, Parser)]
#[command(
    name = "poe2-buttplug",
    version,
    about = "Cross-platform Intiface Central bridge for Path of Exile 2 loot drops and game events"
)]
pub struct Cli {
    /// Path to config file (TOML, or legacy JSON for automatic migration)
    #[arg(
        short = 'c',
        long = "config",
        global = true,
        env = "POE2_BUTTPLUG_CONFIG"
    )]
    pub config: Option<PathBuf>,

    /// Check GitHub Releases and update the binary in-place
    #[arg(long = "update")]
    pub update: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    pub fn resolved_config_path(&self) -> PathBuf {
        self.config.clone().unwrap_or_else(default_config_path)
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the unified bridge (TUI dashboard + audio/log/screen detectors + local HTTP API)
    Run {
        /// Run without fullscreen TUI (emit structured JSON lines to stdout)
        #[arg(long)]
        headless: bool,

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

        /// Detect events without connecting to Intiface Central
        #[arg(long)]
        dry_run: bool,
    },

    /// Generate the lossless WAV loot-filter cue pack and manifest
    Sounds {
        /// Output directory for generated WAV files
        #[arg(short = 'o', long = "out-dir", default_value = "./sounds")]
        out_dir: PathBuf,

        /// Cue mode: audible (dual-tone chimes), ultrasonic (16.3-19.0 kHz stealth), or legacy
        #[arg(short = 'm', long, value_enum, default_value_t = CliSoundMode::Audible)]
        mode: CliSoundMode,

        /// Output WAV sample rate in Hz
        #[arg(short = 'r', long = "sample-rate", default_value_t = 48_000)]
        sample_rate: u32,

        /// Also copy generated sounds into your auto-detected Path of Exile 2 filter folder
        #[arg(long = "install-poe2")]
        install_poe2: bool,

        /// Relative sound subfolder used with --install-poe2 (defaults to "pob2")
        #[arg(long = "sound-subdir", default_value = "pob2")]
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

    /// Generate a Path of Exile 2 .filter snippet wired to your audio cues and/or screen colors
    Filter {
        /// Write filter snippet to this file (prints to stdout if omitted)
        #[arg(short = 'o', long)]
        out: Option<PathBuf>,

        /// Include audio CustomAlertSound rules, screen RGB color rules, or both
        #[arg(short = 'm', long, value_enum, default_value_t = CliFilterMode::Audio)]
        mode: CliFilterMode,

        /// Optional relative sound subfolder inside PoE2 filter dir (e.g. "pob2")
        #[arg(long = "sound-subdir")]
        sound_subdir: Option<String>,

        /// Write directly to PathOfButtplug2.filter inside auto-detected PoE2 filter folder
        #[arg(long = "install-poe2")]
        install_poe2: bool,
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

    /// Print resolved config, Intiface status, and service state
    Status,

    /// Print resolved configuration
    Config {
        /// Print as TOML instead of JSON
        #[arg(long)]
        toml: bool,
    },

    /// Check GitHub Releases and update poe2-buttplug in-place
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
            "poe2-buttplug",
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
            "poe2-buttplug",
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
            "poe2-buttplug",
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
                assert_eq!(out_dir, PathBuf::from("./sounds"));
                assert_eq!(mode, CliSoundMode::Ultrasonic);
                assert_eq!(sample_rate, 48_000);
            }
            _ => panic!("expected Sounds"),
        }
    }
}
