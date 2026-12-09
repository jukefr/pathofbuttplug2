# Path of Buttplug 2

Cross-platform Rust Intiface Central bridge for Path of Exile 2 that reacts to loot drops and game events on Linux and Windows and triggers haptic patterns via Buttplug v4.

[![Release](https://img.shields.io/github/v/release/jukefr/pathofbuttplug2?style=flat-square&color=2EA44F)](https://github.com/jukefr/pathofbuttplug2/releases)
[![Rust](https://img.shields.io/badge/Rust-2024-DEA584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Linux%20%7C%20Windows-3B82F6?style=flat-square)](https://github.com/jukefr/pathofbuttplug2/releases)
[![License](https://img.shields.io/badge/License-GPL--3.0-blue?style=flat-square)](https://github.com/jukefr/pathofbuttplug2/blob/main/LICENSE)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-Support-FF5E5B?style=flat-square&logo=ko-fi&logoColor=white)](https://ko-fi.com/cmoswipe)

## Install

Linux (static binary, SHA-256 verified):

```bash
curl -fsSL https://raw.githubusercontent.com/jukefr/pathofbuttplug2/main/install.sh | sh
```

Windows PowerShell (native executable, SHA-256 verified):

```powershell
irm https://raw.githubusercontent.com/jukefr/pathofbuttplug2/main/install.ps1 | iex
```

Build from source (Linux or Windows):

```bash
cargo install --git https://github.com/jukefr/pathofbuttplug2.git
```

## What it does

- Detects Path of Exile 2 loot drops with an overlapping Hann-windowed dual-tone DSP detector that uses flanking guard-band SNR to stay accurate under combat noise, explosions, and music.
- Captures audio natively on Windows (WASAPI loopback and per-process PoE2 loopback) and Linux (PipeWire or PulseAudio monitor and per-app stream capture), with automatic stream recovery.
- Generates lossless `.wav` filter sound packs in audible dual-tone or stealth ultrasonic (`16.3-19.0 kHz`) modes, and embeds ultrasonic watermarks into existing NeverSink or FilterBlade drop sounds.
- Includes non-audio detectors: a `Client.txt` log watcher for deaths, level ups, whispers, and zone changes, plus an optional silent screen RGB label scanner for custom loot filter borders.
- Connects to Intiface Central over Buttplug v4 with automatic reconnect, higher-priority preemption (a `jackpot` cuts off a `trash` pulse), safety intensity caps, emergency stop, a local HTTP API, and a fullscreen TUI.

## Quick start

```bash
poe2-buttplug sounds --install-poe2              # generate WAV cues into your PoE2 filter folder
poe2-buttplug filter --install-poe2              # generate starter PathOfButtplug2.filter rules
poe2-buttplug test-audio ./sounds/6jackpot.wav   # verify detection offline before mapping
poe2-buttplug                                    # launch the TUI dashboard + detectors + HTTP API
```

Inside the TUI, press `1` through `6` to test tiers, `Space` for emergency stop, and `Ctrl+,` or `F2` to edit settings live.

## Docs

- [Detection methods and non-audio alternatives](./docs/detection-methods.md)
- [Configuration, safety limits, and TUI controls](./docs/configuration.md)
- [CLI commands, loot filter setup, and HTTP API](./docs/cli.md)

## Requirements

- [Intiface Central](https://intiface.com/central/) running locally (default `ws://127.0.0.1:12345`)
- Linux: PipeWire or PulseAudio (`parec` or `pw-record`) for audio mode; `grim` (Wayland) or ImageMagick `import` (X11) for optional `screen` mode
- Windows 10 or 11: built-in WASAPI and GDI (no extra tools needed)

## License

GNU General Public License v3.0 or later (`GPL-3.0-or-later`). See [LICENSE](./LICENSE).
