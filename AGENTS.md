# AGENTS.md

## Commands
- Targeted test: `cargo test <test_name>`
- Format check: `cargo fmt --check`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Full test suite: `cargo test --workspace`
- Release build: `cargo build --release`

## Guardrails
- Keep PoE2 detection strictly passive (audio, `Client.txt`, screen RGB); never add memory reading, injection, or packet sniffing.
- Keep platform-conditional `#[cfg(...)]` code across `src/` (`audio_capture`, `intiface`, `screen`, `filter`, `log_watcher`, `config`, `updater`, `tui`, `main`) compiling and clippy-clean on both `ubuntu-latest` and `windows-latest`.
- Preserve safety intensity clamping, emergency stop behavior, and SHA-256 checksum checks in `src/updater.rs`, `install.sh`, and `install.ps1`.
- Never commit secrets or personal config/log files, and keep `Cargo.toml` and `Cargo.lock` in sync before pushing a `v*` release tag.
