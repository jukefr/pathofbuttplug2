# Loot and game event detection methods

Path of Exile 2 has no public drop API, and Grinding Gear Games does not write ground item drops to `Client.txt`. Below is every passive way to detect loot or game events on Linux and Windows, with the tradeoffs of each approach.

## Comparison

| Method | Detects ground loot | Off-screen drops | Linux and Windows | Status in pathofbuttplug2 |
| --- | --- | --- | --- | --- |
| Dual-tone audio cues (`audible`) | Yes | Yes | Yes | Built in (default) |
| Ultrasonic WAV cues or watermarks (`ultrasonic`) | Yes | Yes | Yes | Built in |
| Screen RGB label boxes (`screen`) | Yes | No | Yes | Built in (experimental) |
| `Client.txt` log tailing (`log`) | No (death, level up, whisper, zone only) | N/A | Yes | Built in |
| Filesystem read watch (`inotify` / `ReadDirectoryChangesW`) | Unreliable | N/A | No | Not used |
| Clipboard inspection (`Ctrl+C`) | Manual hover only | No | Yes | Not used |
| Memory reading or packet sniffing | Yes | Yes | Complex | Refused (ToS ban risk) |

## Why audio stays the most reliable option for ground loot

Path of Exile 2 evaluates your `.filter` rules inside the game client and fires `CustomAlertSound` whenever a matching item drops anywhere in your network bubble, including off-screen kills.

Older single-tone scripts missed drops or misfired during loud combat because they ran unwindowed non-overlapping frames across desktop-wide audio with no noise floor comparison and no timeout on partial sequences. `pathofbuttplug2` fixes those failure modes:

- Overlapping Hann-windowed Goertzel analysis runs at 75% overlap (~5 ms hops at 48 kHz), so short 65 ms cues cannot slip between frame boundaries.
- Flanking guard-band SNR compares each target frequency against nearby noise bins (+/- 135 Hz audible, +/- 185 Hz ultrasonic). Broadband combat explosions, speech, and music raise both target and guard bins together and get ignored, while narrowband cues stand out even at -10 dB beneath game audio.
- Dual-tone chord pairs (two non-harmonic frequencies per step, suffix-free across all six tiers) cut false positives compared to single tones.
- Partial sequences expire automatically after 420 ms between steps or 1.8 s total, so stray sounds minutes apart can never stitch together into a match.
- Native in-app per-application audio isolation targets Path of Exile 2 directly when available: WASAPI Application Process Loopback on Windows 10/11 and pure-Rust native PipeWire (`pipewire-pulse`) / PulseAudio Unix socket capture on Linux (zero external `parec`, `pw-record`, `pactl`, or `pw-dump` dependencies), falling back to the default system output loopback.

### Stealth ultrasonic cues and watermarking existing filter sounds

If you do not want to hear extra chimes, you have two options:

1. Generate lossless ultrasonic `.wav` cues (`16.3 kHz` to `19.0 kHz`) with `pathofbuttplug2 sounds --mode ultrasonic`. By default, `pathofbuttplug2` writes `1trash.wav`, `2currency.wav`, `3magic.wav`, `4maps.wav`, `5uniques.wav`, and `6jackpot.wav` directly into your PoE2 root filter folder (`Documents/My Games/Path of Exile 2/`), matching FilterBlade's default custom sound location. Because PoE2 plays uncompressed `.wav` files directly without MP3 low-pass filtering, those frequencies stay intact on wired audio devices and USB DACs while sitting above normal game SFX (note: some Bluetooth A2DP headsets roll off frequencies above ~15-16 kHz, in which case `audible` mode is recommended).
2. Keep your existing NeverSink or FilterBlade drop sounds and embed an ultrasonic watermark directly into them with `pathofbuttplug2 embed --input DivineOrb.mp3 --tier jackpot --output 6jackpot.wav` (or `pathofbuttplug2 filter --patch <file>.filter --watermark-custom`). Both audible and ultrasonic bands run simultaneously by default (`dual_band = true`).

When building or syncing a filter on [FilterBlade](https://www.filterblade.xyz/) (PoE 2), remember to enable **Custom Sounds** (under **Overview / Style -> Custom Sounds**, or **Customize -> Sound -> Custom** per tier) so the filter uses `CustomAlertSound` files from your PoE2 filter folder.

## Silent alternative: screen RGB loot-label detection

If you want ground loot detection with game audio muted or no audio loopback at all, `pathofbuttplug2` includes an experimental `screen` mode.

In a PoE2 `.filter` file, each tier can use a distinct `SetBorderColor` and `SetBackgroundColor` pair (`pathofbuttplug2 filter --mode screen` generates them). The scanner captures frames at 4 Hz (configurable via `screen.interval_ms`), matches rectangular label borders filled with the matching background color, and tracks visible box counts per tier so an unpicked item sitting on the ground only triggers once when it drops (or when another item of that tier drops).

Known limits of screen detection:

- It only sees item labels currently rendered on screen, so off-screen drops do not fire until they enter view.
- PoE2 must run in Borderless Windowed or Windowed mode on Windows (exclusive fullscreen blocks GDI capture). Capture is Per-Monitor DPI-aware and targets the `Path of Exile 2` window directly on multi-monitor setups.
- Linux capture uses `grim` on wlroots Wayland compositors (Hyprland, Sway) and falls back to ImageMagick `import` on X11.
- Heavy HDR tone-mapping or custom color filters may require raising `tolerance` on each tier's `screen_color` rule.

## Non-audio game events via `Client.txt`

`Client.txt` never records ground item drops, so it cannot replace audio or screen detection for loot. It does record deaths (`has been slain`), level ups (`is now level N`), incoming whispers (`@From`), and area transitions (`You have entered ...`).

`pathofbuttplug2` tails `Client.txt` alongside loot detection (auto-discovering Windows Steam/Standalone/Epic and Linux Steam/Proton installs via `libraryfolders.vdf`), seeks to EOF on launch so old lines never replay, and handles log truncation cleanly.

## Why other approaches are not used

- Filesystem access monitoring (`inotify`, `fanotify`, `ReadDirectoryChangesW`): PoE2 uses FMOD and preloads custom filter audio files into memory when loading the filter to avoid disk stutter during dense maps. File opens happen at filter load rather than on every drop. On Linux, `relatime`/`noatime` mount flags also suppress access-time updates, `fanotify` needs root, and Windows `ReadDirectoryChangesW` does not report file reads.
- Clipboard parsing (`Ctrl+C`): Only triggers when you manually hover an item and press `Ctrl+C`, so it cannot react to ground drops automatically.
- Memory reading and network packet sniffing: Explicitly forbidden by Grinding Gear Games' Terms of Service and carries permanent account ban risk. This project stays strictly passive.
