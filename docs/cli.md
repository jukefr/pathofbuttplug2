# CLI commands, PoE2 filter setup, and HTTP API

## CLI commands

```bash
pathofbuttplug2                                      # native Desktop App + taskbar/tray icon (falls back to TUI over SSH)
pathofbuttplug2 gui --minimized                      # launch Desktop App directly into the system tray (aliases: desktop, app)
pathofbuttplug2 tui                                  # fullscreen terminal TUI dashboard (or `pathofbuttplug2 --tui`)
pathofbuttplug2 daemon                               # start background tray daemon (or `daemon show` / `daemon stop`)
pathofbuttplug2 desktop-entry install --autostart    # install App Menu / Start Menu shortcut & launch-at-login (aliases: shortcut, launcher)
pathofbuttplug2 wizard                               # interactive Setup Wizard (TUI modal; alias: --init, setup)
pathofbuttplug2 wizard --classic                     # plain-terminal prompt wizard (headless / SSH)
pathofbuttplug2 wizard --yes --mode ultrasonic       # non-interactive setup using auto-detected PoE2 paths
pathofbuttplug2 pair                                 # scan, pair, test, and save a haptic device (alias: scan)
pathofbuttplug2 pair --embedded                      # enable built-in Buttplug server and pair over Bluetooth LE
pathofbuttplug2 server status                        # show server mode, transports, Bluetooth adapter probe & toys (aliases: bridge, intiface)
pathofbuttplug2 server mode embedded                 # switch to built-in Buttplug server (or `external --url ws://...`)
pathofbuttplug2 server config --bluetooth true --websocket-devices false
pathofbuttplug2 server devices                       # scan and list discovered devices
pathofbuttplug2 server select "Lovense Lush"         # set preferred device (or `--clear` for auto-pick)
pathofbuttplug2 vibes                                # list all vibration tiers, sparklines, and safety limits
pathofbuttplug2 vibes presets                        # list built-in vibration presets
pathofbuttplug2 vibes set rare --steps "40%:100:30,80%:150" --cooldown 900
pathofbuttplug2 vibes set jackpot --preset jackpot   # apply a built-in pattern preset
pathofbuttplug2 vibes set trash --disable            # mute a specific tier
pathofbuttplug2 vibes safety --feel balanced         # apply Gentle / Balanced / Intense feel (or --max-intensity / --intensity-scale)
pathofbuttplug2 vibes test rare                      # test-fire a tier pattern immediately (built-in server or Intiface)
pathofbuttplug2 vibes reset --all                    # restore default vibration patterns & safety settings
pathofbuttplug2 run --headless                       # unified mode with JSON stdout instead of TUI
pathofbuttplug2 serve --port 36401                   # local HTTP bridge server only
pathofbuttplug2 detect --mode all                    # headless audio + Client.txt + screen detection
pathofbuttplug2 detect --mode screen --dry-run       # test silent screen box detection without Intiface
pathofbuttplug2 sounds                                # generate cues directly in PoE2 root filter folder (FilterBlade default, or ./sounds)
pathofbuttplug2 sounds --mode ultrasonic             # generate stealth 16.3-19.0 kHz WAV cue pack
pathofbuttplug2 sounds --install-poe2                # generate and install cues into your PoE2 root filter folder
pathofbuttplug2 embed -i tink.mp3 -t jackpot -o 6jackpot.wav
pathofbuttplug2 filter --mode audio --install-poe2   # write PathOfButtplug2.filter into PoE2 filter folder
pathofbuttplug2 filter --patch NeverSink.filter      # safely clone & patch an existing .filter (adds --watermark-custom for custom sounds)
pathofbuttplug2 test-audio ./sounds/6jackpot.wav --noise 0.30
pathofbuttplug2 emit --tier rare                     # trigger a tier manually
pathofbuttplug2 devices                              # list audio sources, PoE2 logs, and filter folders
pathofbuttplug2 status                               # print config, bridge status, and service state
pathofbuttplug2 config --toml                        # print resolved TOML config
pathofbuttplug2 update                               # download, verify SHA-256, and install latest release
pathofbuttplug2 completions bash                     # also zsh, fish, powershell
```

## Wiring up your Path of Exile 2 loot filter

The fastest way is running the guided Setup Wizard (auto-opens on first launch, or run `pathofbuttplug2 wizard`, or press `w` inside the TUI). It auto-detects your PoE2 filter folder and existing `.filter` files (such as NeverSink/FilterBlade), installs lossless audible or ultrasonic WAV cues directly into the standard PoE2 root filter folder, optionally watermarks your existing custom sounds, writes or safely clones & patches your `.filter` file, and verifies all generated WAV cues offline with the DSP detector.

### Using FilterBlade (enable Custom Sounds)

Generated cues (`1trash.wav`, `2currency.wav`, `3magic.wav`, `4maps.wav`, `5uniques.wav`, `6jackpot.wav`) install directly into the PoE2 root filter folder (`%USERPROFILE%\Documents\My Games\Path of Exile 2\` on Windows, or your Steam Proton `compatdata/2694490/pfx/drive_c/users/steamuser/Documents/My Games/Path of Exile 2/` folder on Linux) with no subfolder. That matches the exact folder FilterBlade filters expect when Custom Sounds are enabled.

1. Open [FilterBlade](https://www.filterblade.xyz/) and switch the game selector to **PoE 2**.
2. **Enable Custom Sounds** in FilterBlade: pick **Custom Sounds** under **Overview / Style**, or open **Customize** and switch each tier's **Sound** option to **Custom**.
3. Pick one of the two FilterBlade workflows:
   - **Use Path of Buttplug 2's generated WAV cues (works with FilterBlade Sync or Download):** run `pathofbuttplug2 sounds` (or the Setup Wizard / Filter Studio) to install the 6 WAV files into your PoE2 root filter folder, assign `1trash.wav`, `2currency.wav`, `3magic.wav`, `4maps.wav`, `5uniques.wav`, and `6jackpot.wav` to your tiers in FilterBlade, then **Sync** or **Download** your filter.
   - **Keep your own FilterBlade drop sounds with ultrasonic watermarks:** enable **Custom Sounds** in FilterBlade with your preferred sound files, download the `.filter` into your PoE2 filter folder, and run `pathofbuttplug2 filter --patch <your-filter>.filter --watermark-custom` (or use **Clone & Patch** / the Setup Wizard).
4. In Path of Exile 2, open **Options -> Game -> Item Filter**, select your filter, and click **Reload**.

### Manual CLI steps

1. Generate the cue pack (audible or ultrasonic) directly into your PoE2 root filter folder (falls back to `./sounds` if PoE2 is not detected):
   ```bash
   pathofbuttplug2 sounds --mode audible --install-poe2
   ```
   To keep your own FilterBlade or NeverSink sounds instead, watermark each file with an ultrasonic tag:
   ```bash
   pathofbuttplug2 embed --input DivineOrb.mp3 --tier jackpot --output 6jackpot.wav
   ```
2. Generate a starter `.filter` file pointing to the PoE2 root filter folder (matching FilterBlade's default custom sound location), or clone and patch an existing FilterBlade `.filter`:
   ```bash
   pathofbuttplug2 filter --mode audio --install-poe2
   ```
3. Verify offline before entering a map (point to `6jackpot.wav` in your PoE2 filter folder or `./sounds/6jackpot.wav`):
   ```bash
   pathofbuttplug2 test-audio ./sounds/6jackpot.wav --noise 0.30
   ```
4. Reload the filter inside Path of Exile 2 (Options -> Game -> Item Filter), pair a toy with `pathofbuttplug2 pair --embedded` (or start Intiface Central), and run `pathofbuttplug2`.

## HTTP endpoints

When running `serve` or `run` (unless `--no-http` is set), `pathofbuttplug2` listens on `127.0.0.1:36401` by default:

- `GET /`: Route overview and version.
- `GET /health`: Liveness check (`{"ok": true}`).
- `GET /status`: Active config, haptic server connection and device status, and trigger counters.
- `GET /config`: Active configuration JSON.
- `POST /config/reload`: Reload configuration from disk, hot-reloading detectors, TUI state, and haptic server target live.
- `GET /events`: Recent trigger history (up to 200 entries).
- `POST /event`: Trigger a tier with `{"tier": "rare", "label": "Waystone", "source": "http"}`. Returns `202` when accepted, `409` if cancelled by emergency stop, `429` when cooling down or another tier is active, `422` for unknown tiers, and `503` when no haptic device is ready.
- `POST /stop`: Emergency stop all connected devices immediately.
- `POST /intiface/connect` and `POST /intiface/disconnect`: Connect or disconnect the active haptic server (external Intiface Central or built-in Buttplug server).
- `POST /bridge/scan/start` and `POST /bridge/scan/stop`: Start/restart or stop device scanning.
- `POST /bridge/select`: Update and persist preferred device name (`{"device_name": "Lovense Lush"}` or `{"device_name": null}` for auto-pick).
- `POST /bridge/test`: Send a gentle safety-clamped confirmation pulse, or pass `{"tier": "rare"}` to preview a configured tier pattern (ignores tier cooldowns and disabled tiers while enforcing safety caps).
- `POST /ui/show`: Focus and present a running Desktop App dashboard window (used for single-instance launches and `pathofbuttplug2 daemon show`).
- `POST /shutdown`: Emergency-stop all toys and trigger graceful daemon shutdown (used by `pathofbuttplug2 daemon stop`).
