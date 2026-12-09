# AGENTS.md

## Commands
- Targeted test: `cargo test <test_name>`
- Format check: `cargo fmt --check`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Full test suite: `cargo test --workspace`
- Release build: `cargo build --release`

## Guardrails
- Keep PoE2 detection strictly passive (audio, `Client.txt`, screen RGB); never add memory reading, injection, or packet sniffing.
- Keep `#[cfg(windows)]` and `#[cfg(target_os = "linux")]` paths (`src/audio_capture.rs`, `src/screen.rs`, `src/filter.rs`, `src/updater.rs`) compiling and clippy-clean on both `ubuntu-latest` and `windows-latest`.
- Preserve safety intensity clamping, emergency stop behavior, and SHA-256 checksum checks in `src/updater.rs`, `install.sh`, and `install.ps1`.
- Never commit secrets or personal config/log files; bump `Cargo.toml` and `Cargo.lock` together before pushing a `v*` tag (`.github/workflows/release.yml` publishes on tag push, and direct pushes need `gh release edit` for release notes).
