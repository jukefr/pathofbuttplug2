# Path of Buttplug 2

Cross-platform Rust Buttplug v4 haptic bridge for Path of Exile 2 that reacts to loot drops and game events on Linux and Windows. Includes a built-in Buttplug server for direct Bluetooth LE and WiFi/WebSocket toys alongside external Intiface Central support.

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
- Captures audio natively in-app on Windows (WASAPI loopback and per-process PoE2 loopback) and Linux (native PipeWire/PulseAudio socket monitor and per-app stream capture without external `parec`, `pw-record`, or `pactl` tools), with automatic stream recovery.
- Generates lossless `.wav` filter sound packs in audible dual-tone or stealth ultrasonic (`16.3-19.0 kHz`) modes, and embeds ultrasonic watermarks into existing NeverSink or FilterBlade drop sounds.
- Includes non-audio detectors: a `Client.txt` log watcher for deaths, level ups, whispers, and zone changes, plus an optional silent screen RGB label scanner for custom loot filter borders.
- Includes a built-in Buttplug v4 server (direct Bluetooth LE via `btleplug` and optional WiFi/DIY WebSocket devices, using the compiled-in Buttplug device database) so you do not need Intiface Central installed, while keeping full support for external Intiface Central (`ws://127.0.0.1:12345`).
- Supports automatic reconnect, higher-priority preemption (a `jackpot` cuts off a `trash` pulse), safety intensity caps, emergency stop, a local HTTP API, CLI pairing (`pathofbuttplug2 pair`), and a fullscreen TUI.

## Quick start

```bash
pathofbuttplug2                                    # first launch opens the Setup Wizard (loot filter, WAV cues, server, vibrations)
pathofbuttplug2 pair --embedded                    # switch to built-in Buttplug server, scan Bluetooth LE, pair & test a toy
pathofbuttplug2 server status                      # check server mode, Bluetooth adapter readiness, and connected toys
pathofbuttplug2 wizard                             # re-run the Setup Wizard anytime (or --classic / --yes)
pathofbuttplug2 vibes                              # view/edit per-tier vibration patterns and safety limits
pathofbuttplug2 test-audio ./sounds/6jackpot.wav   # verify detection offline before mapping
```

Inside the TUI, press `d` for Devices & Pairing (switch Built-in Server / Intiface Central, scan, pick a toy, test), `w` for the Setup Wizard, `v` for the Vibration Editor (edit steps, presets, cooldowns, live-test), `1` through `6` to test tiers, `Space` for emergency stop, and `Ctrl+,` or `F2` for Settings.

## Docs

- [Detection methods and non-audio alternatives](./docs/detection-methods.md)
- [Configuration, safety limits, and TUI controls](./docs/configuration.md)
- [CLI commands, loot filter setup, and HTTP API](./docs/cli.md)

## Requirements

- Haptics: use the built-in Buttplug server (`pathofbuttplug2 pair --embedded`, requires Bluetooth LE via BlueZ on Linux or built-in Bluetooth on Windows) or connect to [Intiface Central](https://intiface.com/central/) (`ws://127.0.0.1:12345`) if you already run it or share toys across multiple apps.
- Linux: PipeWire (`pipewire-pulse`) or PulseAudio running locally (audio capture is built into the binary with no extra CLI tools needed), plus `grim` (Wayland) or ImageMagick `import` (X11) only if using optional `screen` mode
- Windows 10 or 11: built-in WASAPI and GDI (no extra tools needed)

## License

GNU General Public License v3.0 or later (`GPL-3.0-or-later`). See [LICENSE](./LICENSE).
