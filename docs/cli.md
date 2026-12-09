# CLI commands, PoE2 filter setup, and HTTP API

## CLI commands

```bash
poe2-buttplug                                      # unified TUI dashboard (audio + log + HTTP + Intiface)
poe2-buttplug run --headless                       # unified mode with JSON stdout instead of TUI
poe2-buttplug serve --port 36401                   # local HTTP bridge server only
poe2-buttplug detect --mode all                    # headless audio + Client.txt + screen detection
poe2-buttplug detect --mode screen --dry-run       # test silent screen box detection without Intiface
poe2-buttplug sounds --out-dir ./sounds            # generate lossless WAV dual-tone cue pack
poe2-buttplug sounds --mode ultrasonic             # generate stealth 16.3-19.0 kHz WAV cue pack
poe2-buttplug sounds --install-poe2                # generate and copy cues into your PoE2 filter folder
poe2-buttplug embed -i tink.mp3 -t jackpot -o 6jackpot.wav
poe2-buttplug filter --mode audio --install-poe2   # write PathOfButtplug2.filter into PoE2 filter folder
poe2-buttplug test-audio ./sounds/6jackpot.wav --noise 0.30
poe2-buttplug emit --tier rare                     # trigger a tier manually
poe2-buttplug devices                              # list audio sources, PoE2 logs, and filter folders
poe2-buttplug status                               # print config, bridge status, and service state
poe2-buttplug config --toml                        # print resolved TOML config
poe2-buttplug update                               # download, verify SHA-256, and install latest release
poe2-buttplug completions bash                     # also zsh, fish, powershell
```

## Wiring up your Path of Exile 2 loot filter

1. Generate the cue pack (audible or ultrasonic) and install it into your PoE2 filter folder:
   ```bash
   poe2-buttplug sounds --mode audible --install-poe2
   ```
   To keep your own FilterBlade or NeverSink sounds instead, watermark each file with an ultrasonic tag:
   ```bash
   poe2-buttplug embed --input DivineOrb.mp3 --tier jackpot --output 6jackpot.wav
   ```
2. Generate a starter `.filter` file (automatically pointing to `pob2/*.wav` to match `sounds --install-poe2`), or copy its `CustomAlertSound` lines into your existing `.filter`:
   ```bash
   poe2-buttplug filter --mode audio --install-poe2
   ```
3. Verify offline before entering a map:
   ```bash
   poe2-buttplug test-audio ./sounds/6jackpot.wav --noise 0.30
   ```
4. Reload the filter inside Path of Exile 2 (Options -> Game -> Item Filter), start Intiface Central, and run `poe2-buttplug`.

## HTTP endpoints

When running `serve` or `run` (unless `--no-http` is set), `poe2-buttplug` listens on `127.0.0.1:36401` by default:

- `GET /`: Route overview and version.
- `GET /health`: Liveness check (`{"ok": true}`).
- `GET /status`: Active config, Intiface connection and device status, and trigger counters.
- `GET /config`: Active configuration JSON.
- `GET /events`: Recent trigger history (up to 200 entries).
- `POST /event`: Trigger a tier with `{"tier": "rare", "label": "Waystone", "source": "http"}`. Returns `202` when accepted, `409` if cancelled by emergency stop, `429` when cooling down or another tier is active, `422` for unknown tiers, and `503` when Intiface has no device ready.
- `POST /stop`: Emergency stop all connected devices immediately.
- `POST /intiface/connect` and `POST /intiface/disconnect`: Manage the Intiface WebSocket connection.
