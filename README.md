# Path of Buttplug 2

Intiface Central bridge for Path of Exile 2 that listens for loot filter tones on Linux audio monitors (or HTTP/CLI events) and triggers haptic patterns via `buttplug`.

![Bun](https://img.shields.io/badge/Bun-000000?style=flat-square&logo=bun&logoColor=white)
![TypeScript](https://img.shields.io/badge/TypeScript-3178C6?style=flat-square&logo=typescript&logoColor=white)
![Linux](https://img.shields.io/badge/Audio%20Detect-Linux-FCC624?style=flat-square&logo=linux&logoColor=black)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)](https://github.com/jukefr/pathofbuttplug2/blob/main/LICENSE)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-Support-FF5E5B?style=flat-square&logo=ko-fi&logoColor=white)](https://ko-fi.com/cmoswipe)

## How it works

The bridge maps loot tiers (`trash`, `normal`, `magic`, `rare`, `unique`, `jackpot`) to distinct frequency signatures and haptic pulse sequences. You can generate the matching MP3 sound pack for your Path of Exile 2 loot filter, then run the Linux monitor listener to trigger connected devices whenever those tones play.

## Requirements

- [Bun](https://bun.sh)
- [Intiface Central](https://intiface.com/central/) running locally
- Linux PulseAudio or PipeWire monitor source (for `detect` mode)

## Quick start

```bash
git clone https://github.com/jukefr/pathofbuttplug2.git
cd pathofbuttplug2
bun install
bun run start
```

## CLI commands

```bash
bun run ./src/cli.ts serve              # start the local HTTP bridge server
bun run ./src/cli.ts detect             # listen to Linux monitor audio for loot tones
bun run ./src/cli.ts sounds             # generate the MP3 loot-filter tone pack in ./sounds
bun run ./src/cli.ts emit --tier rare   # trigger a tier manually
bun run ./src/cli.ts status             # print config, bridge status, and service state
bun run ./src/cli.ts config             # print resolved configuration
```

## HTTP endpoints

When running `serve`:

- `GET /` route overview
- `GET /status` current bridge and service status
- `GET /config` active configuration
- `POST /event` trigger a loot tier event
- `POST /intiface/connect` and `POST /intiface/disconnect` manage the Intiface connection

## Tests and checks

```bash
bun test
bun run check
```

## License

GPL-3.0-or-later. See [LICENSE](./LICENSE).
