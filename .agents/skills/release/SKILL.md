---
name: release
description: Cuts, tags, publishes, and verifies a GitHub Release for pathofbuttplug2 (Cargo.toml, Cargo.lock, .github/workflows/release.yml, Windows MSVC via Actions, local Linux builds, SHA256SUMS.txt). Use when bumping versions, pushing v* tags, editing GitHub release notes, or validating published release assets and installers.
---

# Release Workflow for `pathofbuttplug2`

GitHub Actions is kept minimal to conserve Actions minutes: `.github/workflows/ci.yml` runs only the Windows build check, and `.github/workflows/release.yml` builds and publishes the Windows MSVC artifact. All formatting, clippy, tests, and Linux release builds run locally.

## 1. Bump version and verify locally

1. Bump `package.version` in `Cargo.toml` and sync `Cargo.lock`:
   ```bash
   cargo check --workspace
   ```
2. Run every test and lint gate locally:
   ```bash
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo clippy --workspace --all-targets --no-default-features -- -D warnings
   cargo test --workspace
   cargo test --workspace --no-default-features
   ```
3. Commit `Cargo.toml` and `Cargo.lock` together, push `main`, and confirm the Windows CI build passes:
   ```bash
   gh run watch --exit-status
   ```

## 2. Create an annotated release tag and publish Windows build

`.github/workflows/release.yml` triggers on `v*` tag pushes, builds `x86_64-pc-windows-msvc`, and publishes the GitHub Release using the annotated tag message as release notes.

1. Write release notes to a temporary file outside the git tree, then create and push an annotated tag with `--cleanup=verbatim`:
   ```bash
   git tag -a vX.Y.Z --cleanup=verbatim -F /tmp/release-notes.md
   git push origin vX.Y.Z
   ```
2. Watch `.github/workflows/release.yml` until `build-windows` and `publish` pass:
   ```bash
   gh run list --workflow release.yml --limit 1
   gh run watch <run-id> --exit-status
   ```

## 3. Build Linux release tarballs locally and upload with updated `SHA256SUMS.txt`

Build the Linux Desktop binary (prefer an `ubuntu:22.04` container for broad glibc 2.35 compatibility, or host `cargo build --release` when targeting your host glibc) and optional static musl binary (`--no-default-features --target x86_64-unknown-linux-musl`), then upload them alongside a merged `SHA256SUMS.txt`:

```bash
tmp="$(mktemp -d)" && trap 'rm -rf "$tmp"' EXIT
gh release download vX.Y.Z --dir "$tmp"

# Example: package local Linux GNU Desktop release binary
cargo build --release --target x86_64-unknown-linux-gnu
cp target/x86_64-unknown-linux-gnu/release/pathofbuttplug2 "$tmp/pathofbuttplug2"
chmod 755 "$tmp/pathofbuttplug2"
tar -C "$tmp" -czf "$tmp/pathofbuttplug2-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz" pathofbuttplug2
rm -f "$tmp/pathofbuttplug2"

# Recompute SHA256SUMS.txt across all release archives and upload
(cd "$tmp" && sha256sum pathofbuttplug2-vX.Y.Z-*.tar.gz pathofbuttplug2-vX.Y.Z-*.zip > SHA256SUMS.txt)
(cd "$tmp" && sha256sum -c SHA256SUMS.txt)
gh release upload vX.Y.Z "$tmp"/pathofbuttplug2-vX.Y.Z-*.tar.gz "$tmp/SHA256SUMS.txt" --clobber
```

## 4. Verify published assets and installers

```bash
tmp="$(mktemp -d)" && trap 'rm -rf "$tmp"' EXIT
gh release download vX.Y.Z --dir "$tmp"
(cd "$tmp" && sha256sum -c SHA256SUMS.txt)
unzip -l "$tmp/pathofbuttplug2-vX.Y.Z-x86_64-pc-windows-msvc.zip"
PATHOFBUTTPLUG2_NO_DESKTOP_ENTRY=1 PATHOFBUTTPLUG2_INSTALL_DIR="$tmp/inst" sh ./install.sh
"$tmp/inst/pathofbuttplug2" --version
```
