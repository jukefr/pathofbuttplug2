# Configuration and TUI controls

`pathofbuttplug2` stores its configuration as versioned TOML in the platform config directory:

- Linux: `~/.config/pathofbuttplug2/config.toml` (respects `XDG_CONFIG_HOME`)
- Windows: `%APPDATA%\pathofbuttplug2\config.toml`

If a previous `poe2-buttplug` `config.toml` or legacy v0.1 `config.json` exists, `pathofbuttplug2` reads and migrates it into `config.toml` automatically, including `audioSource`, custom tier patterns, and legacy single-tone signatures.

You can pass `--config <path>` (or set `PATHOFBUTTPLUG2_CONFIG`) to use a different file.

## Example `config.toml`

```toml
schema_version = 1
server_mode = "external" # or "embedded" for the built-in Buttplug v4 server
intiface_url = "ws://127.0.0.1:12345"
http_port = 36401
theme = "adaptive"

[embedded]
bluetooth_le = true
websocket_devices = false
device_websocket_port = 54817
websocket_listen_all = false
simulated_device = false
# device_config_path = "/path/to/buttplug-device-config-v5.json"
# user_device_config_path = "/path/to/user-device-config.json"

[desktop]
minimize_to_tray = true
start_minimized = false
show_tray_icon = true
check_updates_on_startup = true

[safety]
max_intensity = 1.0
intensity_scale = 1.0
preempt_higher_priority = true

[audio]
source = "auto"
sample_rate = 48000
min_rms = 0.0025
min_snr_ratio = 6.5
mode = "audible"
dual_band = true

[log_watcher]
enabled = true
on_death = true
on_level_up = true
on_whisper = false
on_area_entered = false

[screen]
enabled = false
interval_ms = 250
```

## Audio source values

- `"auto"` (default): Targets Path of Exile 2's own audio stream when available (WASAPI Application Process Loopback on Windows 10/11, native PipeWire/PulseAudio per-stream capture on Linux), falling back to the default system playback loopback and automatically reattaching when PoE2 starts or your default output changes.
- `"default"`: Captures the system default output monitor (native PipeWire/PulseAudio default sink monitor on Linux, default render loopback on Windows).
- `"process:<name>"`: Targets a specific process or audio stream name (for example `"process:PathOfExile"`).
- Exact monitor, device, or stream ID (`source:<id>`, `sink-input:<id>`, `wasapi:<idx>`, `pid:<pid>`): Run `pathofbuttplug2 devices` to list available names on your machine.

## Safety and priority settings

- `safety.max_intensity`: Hard ceiling from `0.05` to `1.0` applied to every haptic command.
- `safety.intensity_scale`: Global multiplier from `0.05` to `2.0` applied before the ceiling clamp.
- `safety.preempt_higher_priority`: When `true`, a higher-priority drop (such as `jackpot`, priority 10) cancels an in-progress lower-priority pattern (such as `trash`, priority 1) immediately instead of waiting or skipping.
- Failed bridge writes never consume a tier's cooldown.

## Built-in tiers and configurable vibrations

Every tier supports `enabled`, `priority`, `cooldown_ms`, and an editable sequence of `steps` (`intensity`, `duration_ms`, `pause_ms`). You can edit patterns live inside the TUI (`v` or `Ctrl+,` -> `Vibrations` tab) with sparkline previews, built-in presets (`tap`, `double-tap`, `ramp`, `heartbeat`, `rumble`, `wave`, `jackpot`), live preview (`t`), and instant hot-reload, or from the CLI via `pathofbuttplug2 vibes`.

Loot tiers (each ships with dual-tone audible, ultrasonic, and screen color signatures):

- `trash` (`1trash.wav`, priority 1)
- `normal` (`2currency.wav`, priority 2)
- `magic` (`3magic.wav`, priority 3)
- `rare` (`4maps.wav`, priority 4)
- `unique` (`5uniques.wav`, priority 6)
- `jackpot` (`6jackpot.wav`, priority 10)

Optional `Client.txt` game event tiers:

- `death` (priority 7, enabled by default)
- `level_up` (priority 8, enabled by default)
- `whisper` (priority 3, disabled by default)
- `area_entered` (priority 1, disabled by default)

## Desktop app, tray icon, and TUI controls

Running `pathofbuttplug2` on a graphical desktop opens the native Desktop App with a live audio DSP meter, Devices & Bluetooth pairing, Vibration Studio, Guided Setup Wizard, Sound Pack & Watermark Studio, Offline Audio Tester, full Settings, and a live taskbar or system tray icon. Closing the window parks the daemon in the system tray while keeping PoE2 detection and haptics active; right-click the tray icon to inspect status, test tiers, trigger Emergency Stop, or select Quit Daemon.

Running `pathofbuttplug2 tui` (or `pathofbuttplug2 --tui`, or running over SSH without a GUI display) opens the fullscreen terminal TUI dashboard:

| Key | Action |
| --- | --- |
| `1` through `6` | Test tiers `trash` through `jackpot` |
| `d` or `F4` | Open Devices & Pairing modal (switch Built-in Server / Intiface Central, scan `s`, pair/select `Enter`, test `t`, auto-pick `c`) |
| `v` | Open Vibration Editor (per-tier enable/disable, steps, intensity/duration/pause, presets, live test `t`) |
| `w` or `F3` | Open Setup Wizard (auto-detects PoE2 folder, installs WAV cues, generates or safely clones & patches existing `.filter` files, runs offline DSP self-test) |
| `Space` or `x` | Emergency stop all connected devices |
| `r` | Reconnect / restart active haptic server |
| `Ctrl+,`, `Alt+,`, or `F2` | Open Settings modal (`General`, `Vibrations`, `Detectors` tabs with live theme preview; `s` saves atomically and hot-reloads live, `Esc` rolls back) |
| `Ctrl+U` | Open update confirmation modal when a newer GitHub release is found |
| `Up`/`Down`, `PageUp`/`PageDown`, mouse wheel | Scroll event history without yanking back to bottom on new events |
| `q` or `Ctrl+C` | Stop all devices and exit cleanly |

Built-in themes: `adaptive` (default), `tokyo-night`, `catppuccin-mocha`, `dracula`, `gruvbox-dark`, `rose-pine`, and `light`.
