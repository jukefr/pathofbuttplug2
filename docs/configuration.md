# Configuration and TUI controls

`poe2-buttplug` stores its configuration as versioned TOML in the platform config directory:

- Linux: `~/.config/poe2-buttplug/config.toml` (respects `XDG_CONFIG_HOME`)
- Windows: `%APPDATA%\poe2-buttplug\config.toml`

If a legacy v0.1 `config.json` exists in that folder, `poe2-buttplug` reads and migrates it into `config.toml` automatically, including `audioSource`, custom tier patterns, and legacy single-tone signatures.

You can pass `--config <path>` (or set `POE2_BUTTPLUG_CONFIG`) to use a different file.

## Example `config.toml`

```toml
schema_version = 1
intiface_url = "ws://127.0.0.1:12345"
http_port = 36401
theme = "adaptive"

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

- `"auto"` (default): Targets Path of Exile 2's own audio stream when available (WASAPI Application Process Loopback on Windows 10/11, PipeWire application stream node on Linux), falling back to the default system playback loopback.
- `"default"`: Captures the system default output monitor (`@DEFAULT_MONITOR@` on Linux, default render loopback on Windows).
- `"process:<name>"`: Targets a specific process name (for example `"process:PathOfExile"`).
- Exact monitor or device name: Run `poe2-buttplug devices` to list available names on your machine.

## Safety and priority settings

- `safety.max_intensity`: Hard ceiling from `0.05` to `1.0` applied to every haptic command.
- `safety.intensity_scale`: Global multiplier from `0.05` to `2.0` applied before the ceiling clamp.
- `safety.preempt_higher_priority`: When `true`, a higher-priority drop (such as `jackpot`, priority 10) cancels an in-progress lower-priority pattern (such as `trash`, priority 1) immediately instead of waiting or skipping.
- Failed bridge writes never consume a tier's cooldown.

## Built-in tiers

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

## TUI controls and themes

Running `poe2-buttplug` in an interactive terminal opens the fullscreen dashboard:

| Key | Action |
| --- | --- |
| `1` through `6` | Test tiers `trash` through `jackpot` |
| `Space` or `x` | Emergency stop all connected devices |
| `r` | Reconnect to Intiface Central |
| `Ctrl+,`, `Alt+,`, or `F2` | Open Settings modal with live theme preview (`s` saves atomically and hot-reloads detectors live, `Esc` rolls back) |
| `Ctrl+U` | Open update confirmation modal when a newer GitHub release is found |
| `Up`/`Down`, `PageUp`/`PageDown`, mouse wheel | Scroll event history without yanking back to bottom on new events |
| `q` or `Ctrl+C` | Stop all devices and exit cleanly |

Built-in themes: `adaptive` (default), `tokyo-night`, `catppuccin-mocha`, `dracula`, `gruvbox-dark`, `rose-pine`, and `light`.
