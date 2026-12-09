---
name: release
description: Cuts, tags, publishes, and verifies a GitHub Release for pathofbuttplug2 (Cargo.toml, Cargo.lock, .github/workflows/release.yml, Linux musl, Windows MSVC, SHA256SUMS.txt). Use when bumping versions, pushing v* tags, editing GitHub release notes, or validating published release assets and installers.
---

# Release Workflow for `pathofbuttplug2`

## 1. Bump version and verify locally

1. Bump `package.version` in `Cargo.toml` and sync `Cargo.lock`:
   ```bash
   cargo check --workspace
   ```
2. Run every CI gate locally:
   ```bash
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
3. Commit `Cargo.toml` and `Cargo.lock` together, push `main`, and wait for `.github/workflows/ci.yml` to pass on both `ubuntu-latest` and `windows-latest`:
   ```bash
   gh run watch --exit-status
   ```

## 2. Create an annotated release tag and publish

`.github/workflows/release.yml` triggers on `v*` tag pushes. When the tag is a multi-line **annotated tag**, the `publish` job reads its message via `gh api` and publishes it with `--notes-file`; lightweight or single-line tags fall back to `--generate-notes` (which omits direct pushes to `main`).

1. Write release notes (summarizing changes, Linux/Windows support, detection methods, and install commands) to a temporary file outside the git tree, then create an annotated tag with `--cleanup=verbatim` so Markdown `#` headings are preserved:
   ```bash
   git tag -a vX.Y.Z --cleanup=verbatim -F /tmp/release-notes.md
   git push origin vX.Y.Z
   ```
2. Watch `.github/workflows/release.yml` until all 5 jobs pass (`Test and lint` on Ubuntu and Windows, `Build static Linux musl`, `Build Windows native`, `Publish GitHub Release`):
   ```bash
   gh run list --workflow release.yml --limit 1
   gh run watch <run-id> --exit-status
   ```
3. If notes need edits after publishing, update them with `gh release edit vX.Y.Z --notes-file /tmp/release-notes.md`.

## 3. Verify published assets and installers

Download the live release assets into a temporary directory and confirm checksums, static Linux linking, Windows zip contents, and `install.sh`:

```bash
tmp="$(mktemp -d)" && trap 'rm -rf "$tmp"' EXIT
gh release download vX.Y.Z --dir "$tmp"
(cd "$tmp" && sha256sum -c SHA256SUMS.txt)
tar -xzf "$tmp/pathofbuttplug2-vX.Y.Z-x86_64-unknown-linux-musl.tar.gz" -C "$tmp"
"$tmp/pathofbuttplug2" --version
! readelf -lW "$tmp/pathofbuttplug2" | grep -q INTERP
! readelf -dW "$tmp/pathofbuttplug2" | grep -q NEEDED
unzip -l "$tmp/pathofbuttplug2-vX.Y.Z-x86_64-pc-windows-msvc.zip"
PATHOFBUTTPLUG2_INSTALL_DIR="$tmp/inst" sh ./install.sh
"$tmp/inst/pathofbuttplug2" --version
```
