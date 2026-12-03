# Path of Buttplug 2

**Intiface bridge for Path of Exile 2 that reacts to loot sound cues and HTTP/CLI triggers.**

![Bun](https://img.shields.io/badge/Bun-000000?style=flat-square&logo=bun&logoColor=white)
![TypeScript](https://img.shields.io/badge/TypeScript-3178C6?style=flat-square&logo=typescript&logoColor=white)
![Linux](https://img.shields.io/badge/Audio%20Detect-Linux-FCC624?style=flat-square&logo=linux&logoColor=black)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)](https://github.com/jukefr/pathofbuttplug2/blob/main/LICENSE)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-Support-FF5E5B?style=flat-square&logo=ko-fi&logoColor=white)](https://ko-fi.com/cmoswipe)

Connects to [Intiface Central](https://intiface.com/central/) via `buttplug` and triggers haptic profiles by tier when Path of Exile 2 loot filter tones are detected on Linux or emitted manually.

## Quick start

Requires [Bun](https://bun.sh) and Intiface Central running locally.

```bash
bun install
bun run start
```

### CLI commands

```bash
bun run ./src/cli.ts serve              # run the HTTP bridge server
bun run ./src/cli.ts detect             # listen to Linux monitor audio for loot tones
bun run ./src/cli.ts sounds             # generate the MP3 tone pack in ./sounds
bun run ./src/cli.ts emit --tier <name> # trigger a tier manually
bun run ./src/cli.ts status             # inspect current config and bridge status
bun test                                # run unit tests
```
