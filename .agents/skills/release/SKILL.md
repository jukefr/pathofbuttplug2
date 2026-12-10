---
name: release
description: Cuts, builds locally (Linux GNU Desktop, Linux static musl, Windows MSVC via podman), tags, publishes, and verifies a GitHub Release for pathofbuttplug2 (Cargo.toml, Cargo.lock, SHA256SUMS.txt). Use when bumping versions, building release binaries locally, publishing GitHub releases, editing release notes, or validating published assets and installers.
---

# Release Workflow for `pathofbuttplug2`

All verification and release builds run **100% locally** (no GitHub Actions workflows). `podman` builds portable Linux GNU Desktop, static Linux musl, and native Windows MSVC binaries in reproducible containers, and `gh release create` publishes the assets and `SHA256SUMS.txt`.

## 1. Bump version and verify locally

1. Bump `package.version` in `Cargo.toml` and sync `Cargo.lock`:
   ```bash
   export PATH="$HOME/.cargo/bin:$PATH"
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
3. Commit `Cargo.toml` and `Cargo.lock` together and push `main`.

## 2. Build all 3 release binaries locally with `podman`

Use a staging directory outside the git working tree (`DIST_DIR`), with separate persistent cargo/target caches so rebuilds are fast:

```bash
TAG="vX.Y.Z"
DIST_DIR="/tmp/pob2-release-${TAG}"
mkdir -p "$DIST_DIR"/{gnu,musl,win,cargo-gnu,target-gnu,cargo-musl,target-musl,cargo-win,target-win}

# 1. Linux Desktop App (x86_64-unknown-linux-gnu, glibc 2.36 via Debian bookworm)
podman run --rm \
  -v "$PWD:/src:ro" -v "$DIST_DIR/gnu:/out" \
  -v "$DIST_DIR/cargo-gnu:/cargo" -v "$DIST_DIR/target-gnu:/target" \
  -w /src -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/target \
  docker.io/library/rust:1-bookworm \
  sh -eu -c '
    cargo build --release --target x86_64-unknown-linux-gnu
    cp /target/x86_64-unknown-linux-gnu/release/pathofbuttplug2 /out/pathofbuttplug2
    chmod 755 /out/pathofbuttplug2
    /out/pathofbuttplug2 --version
  '
tar -C "$DIST_DIR/gnu" -czf "$DIST_DIR/pathofbuttplug2-${TAG}-x86_64-unknown-linux-gnu.tar.gz" pathofbuttplug2

# 2. Static Linux headless/TUI (x86_64-unknown-linux-musl via rust:alpine)
podman run --rm \
  -v "$PWD:/src:ro" -v "$DIST_DIR/musl:/out" \
  -v "$DIST_DIR/cargo-musl:/cargo" -v "$DIST_DIR/target-musl:/target" \
  -w /src -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/target \
  -e RUSTFLAGS="-C target-feature=+crt-static" \
  docker.io/library/rust:alpine \
  sh -eu -c '
    apk add --no-cache musl-dev gcc
    cargo build --release --no-default-features --target x86_64-unknown-linux-musl
    cp /target/x86_64-unknown-linux-musl/release/pathofbuttplug2 /out/pathofbuttplug2
    chmod 755 /out/pathofbuttplug2
    /out/pathofbuttplug2 --version
  '
! readelf -lW "$DIST_DIR/musl/pathofbuttplug2" | grep -q INTERP
! readelf -dW "$DIST_DIR/musl/pathofbuttplug2" | grep -q NEEDED
tar -C "$DIST_DIR/musl" -czf "$DIST_DIR/pathofbuttplug2-${TAG}-x86_64-unknown-linux-musl.tar.gz" pathofbuttplug2

# 3. Windows native (x86_64-pc-windows-msvc via cargo-xwin)
mkdir -p "$DIST_DIR/cargo-win/registry" "$DIST_DIR/xwin-cache"
podman run --rm \
  -v "$PWD:/src:ro" -v "$DIST_DIR/win:/out" \
  -v "$DIST_DIR/cargo-win/registry:/usr/local/cargo/registry" \
  -v "$DIST_DIR/target-win:/target" \
  -v "$DIST_DIR/xwin-cache:/xwin" \
  -w /src -e CARGO_TARGET_DIR=/target -e XWIN_CACHE_DIR=/xwin \
  ghcr.io/rust-cross/cargo-xwin:latest \
  sh -eu -c '
    rustup toolchain install stable --profile minimal --target x86_64-pc-windows-msvc
    rustup default stable
    cargo xwin build --release --target x86_64-pc-windows-msvc
    cp /target/x86_64-pc-windows-msvc/release/pathofbuttplug2.exe /out/pathofbuttplug2.exe
  '
file "$DIST_DIR/win/pathofbuttplug2.exe" | grep -q "PE32+ executable"
python3 -c "import zipfile; z=zipfile.ZipFile('$DIST_DIR/pathofbuttplug2-${TAG}-x86_64-pc-windows-msvc.zip','w',zipfile.ZIP_DEFLATED,compresslevel=9); z.write('$DIST_DIR/win/pathofbuttplug2.exe','pathofbuttplug2.exe'); z.close()"

# 4. Generate and verify SHA256SUMS.txt
(cd "$DIST_DIR" && sha256sum \
  "pathofbuttplug2-${TAG}-x86_64-unknown-linux-gnu.tar.gz" \
  "pathofbuttplug2-${TAG}-x86_64-unknown-linux-musl.tar.gz" \
  "pathofbuttplug2-${TAG}-x86_64-pc-windows-msvc.zip" > SHA256SUMS.txt)
(cd "$DIST_DIR" && sha256sum -c SHA256SUMS.txt)
```

## 3. Create an annotated tag and publish the GitHub Release

Write release notes to a temporary file outside the git tree, push the annotated tag, and publish with `gh release create`:

```bash
git tag -a "$TAG" --cleanup=verbatim -F /tmp/release-notes.md
git push origin "$TAG"
gh release create "$TAG" \
  "$DIST_DIR/pathofbuttplug2-${TAG}-x86_64-unknown-linux-gnu.tar.gz" \
  "$DIST_DIR/pathofbuttplug2-${TAG}-x86_64-unknown-linux-musl.tar.gz" \
  "$DIST_DIR/pathofbuttplug2-${TAG}-x86_64-pc-windows-msvc.zip" \
  "$DIST_DIR/SHA256SUMS.txt" \
  --title "$TAG" \
  --notes-file /tmp/release-notes.md \
  --verify-tag
```

## 4. Verify published assets and installers

```bash
tmp="$(mktemp -d)" && trap 'rm -rf "$tmp"' EXIT
gh release download "$TAG" --dir "$tmp"
(cd "$tmp" && sha256sum -c SHA256SUMS.txt)
unzip -l "$tmp/pathofbuttplug2-${TAG}-x86_64-pc-windows-msvc.zip"
PATHOFBUTTPLUG2_NO_DESKTOP_ENTRY=1 PATHOFBUTTPLUG2_INSTALL_DIR="$tmp/inst-gnu" sh ./install.sh
"$tmp/inst-gnu/pathofbuttplug2" --version
PATHOFBUTTPLUG2_HEADLESS=1 PATHOFBUTTPLUG2_NO_DESKTOP_ENTRY=1 PATHOFBUTTPLUG2_INSTALL_DIR="$tmp/inst-musl" sh ./install.sh
"$tmp/inst-musl/pathofbuttplug2" --version
```
