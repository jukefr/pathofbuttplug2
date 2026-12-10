#!/usr/bin/env sh
set -eu

REPO="jukefr/pathofbuttplug2"
APP="pathofbuttplug2"
INSTALL_DIR="${PATHOFBUTTPLUG2_INSTALL_DIR:-${POE2_BUTTPLUG_INSTALL_DIR:-${APP_INSTALL_DIR:-${HOME}/.local/bin}}}"

os="$(uname -s)"
arch="$(uname -m)"

if [ "$os" != "Linux" ]; then
    echo "${APP} install.sh supports Linux (detected: $os)." >&2
    echo "On Windows, use install.ps1 instead:" >&2
    echo "  irm https://raw.githubusercontent.com/${REPO}/main/install.ps1 | iex" >&2
    exit 1
fi

use_headless=0
if [ "${PATHOFBUTTPLUG2_HEADLESS:-0}" = "1" ]; then
    use_headless=1
elif [ "${PATHOFBUTTPLUG2_DESKTOP:-0}" != "1" ]; then
    if command -v ldd >/dev/null 2>&1 && ldd --version 2>&1 | grep -qi musl; then
        use_headless=1
    elif [ "$arch" = "x86_64" ] || [ "$arch" = "amd64" ]; then
        if [ ! -e /lib64/ld-linux-x86-64.so.2 ] && [ ! -e /lib/x86_64-linux-gnu/ld-linux-x86-64.so.2 ]; then
            use_headless=1
        fi
    fi
fi

case "$arch" in
    x86_64|amd64)
        if [ "$use_headless" = "1" ]; then
            primary_target="x86_64-unknown-linux-musl"
            fallback_target="x86_64-unknown-linux-gnu"
        else
            primary_target="x86_64-unknown-linux-gnu"
            fallback_target="x86_64-unknown-linux-musl"
        fi
        ;;
    aarch64|arm64)
        if [ "$use_headless" = "1" ]; then
            primary_target="aarch64-unknown-linux-musl"
            fallback_target="aarch64-unknown-linux-gnu"
        else
            primary_target="aarch64-unknown-linux-gnu"
            fallback_target="aarch64-unknown-linux-musl"
        fi
        ;;
    *)
        echo "No prebuilt binary for $arch yet. Build from source instead:" >&2
        echo "  cargo install --git https://github.com/${REPO}.git --root ~/.local" >&2
        exit 1
        ;;
esac

if ! command -v curl >/dev/null 2>&1 || ! command -v tar >/dev/null 2>&1 || ! command -v awk >/dev/null 2>&1; then
    echo "error: curl, tar, and awk are required to install ${APP}" >&2
    exit 1
fi

echo "Finding latest ${APP} release for ${arch}..."

find_asset() {
    printf '%s\n' "$1" | awk \
        -v prefix="https://github.com/${REPO}/releases/download/" \
        -v app="${APP}" \
        -v primary_suffix="${2}.tar.gz" \
        -v fallback_suffix="${3:+$3.tar.gz}" '
        function ends_with(str, suf) {
            return length(str) >= length(suf) && substr(str, length(str) - length(suf) + 1) == suf
        }
        function matches_target(fname, suf) {
            return suf != "" && (fname == suf || ends_with(fname, "-" suf) || ends_with(fname, "_" suf))
        }
        function matches_app(fname, name) {
            return name != "" && (index(fname, name "-") == 1 || index(fname, name "_") == 1 || index(fname, name ".") == 1)
        }
        BEGIN {
            best_tag = ""
            best_url = ""
            best_prio = 0
        }
        {
            line = $0
            while (match(line, /"browser_download_url"[ \t]*:[ \t]*"[^"]*"/)) {
                m = substr(line, RSTART, RLENGTH)
                if (RSTART + RLENGTH <= length(line)) {
                    line = substr(line, RSTART + RLENGTH)
                } else {
                    line = ""
                }
                sub(/^"browser_download_url"[ \t]*:[ \t]*"/, "", m)
                sub(/"$/, "", m)
                if (index(m, prefix) != 1 || length(m) <= length(prefix)) {
                    continue
                }
                rest = substr(m, length(prefix) + 1)
                slash = index(rest, "/")
                if (slash <= 1 || slash >= length(rest)) {
                    continue
                }
                tag = substr(rest, 1, slash - 1)
                file = substr(rest, slash + 1)
                if (index(file, "/") != 0) {
                    continue
                }
                is_primary = matches_target(file, primary_suffix)
                is_fallback = matches_target(file, fallback_suffix)
                if (!is_primary && !is_fallback) {
                    continue
                }
                if (best_tag != "" && tag != best_tag) {
                    exit
                }
                if (is_primary && file == app "-" tag "-" primary_suffix) {
                    prio = 6
                } else if (is_fallback && file == app "-" tag "-" fallback_suffix) {
                    prio = 5
                } else {
                    prio = (matches_app(file, app) ? 2 : 0) + (is_primary ? 2 : 1)
                }
                if (best_tag == "" || prio > best_prio) {
                    best_tag = tag
                    best_url = m
                    best_prio = prio
                }
                if (best_prio == 6) {
                    exit
                }
            }
        }
        END {
            if (best_url != "") {
                print best_url
            }
        }
    '
}

latest_json="$(curl -fsSL -H "Accept: application/vnd.github+json" "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null || true)"
asset_url="$(find_asset "$latest_json" "$primary_target" "$fallback_target")"

if [ -z "$asset_url" ]; then
    releases_json="$(curl -fsSL -H "Accept: application/vnd.github+json" "https://api.github.com/repos/${REPO}/releases")"
    asset_url="$(find_asset "$releases_json" "$primary_target" "$fallback_target")"
fi

if [ -z "$asset_url" ]; then
    echo "error: could not find a prebuilt release asset for ${arch} on GitHub" >&2
    exit 1
fi

tarball_name="${asset_url##*/}"
release_base="${asset_url%/*}"
tag="${release_base##*/}"
sums_url="${release_base}/SHA256SUMS.txt"

tmp_dir="$(mktemp -d)"
tmp_dest=""
cleanup() {
    rm -rf "$tmp_dir"
    if [ -n "$tmp_dest" ]; then
        rm -f "$tmp_dest"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

echo "Downloading ${APP} ${tag}..."
curl -fL --progress-bar "$asset_url" -o "${tmp_dir}/${tarball_name}"

if ! curl -fsSL "$sums_url" -o "${tmp_dir}/SHA256SUMS.txt"; then
    echo "error: failed to download SHA256SUMS.txt from ${sums_url}" >&2
    exit 1
fi

expected_sum="$(awk -v file="$tarball_name" '
    {
        sub(/\r$/, "")
        if (NF < 2) {
            next
        }
        name = $2
        sub(/^\*/, "", name)
        sub(/^\.\//, "", name)
        if (name == file) { print $1; exit }
    }
' "${tmp_dir}/SHA256SUMS.txt")"

if [ -z "$expected_sum" ]; then
    echo "error: ${tarball_name} not found in SHA256SUMS.txt" >&2
    exit 1
fi

expected_sum="$(printf '%s' "$expected_sum" | LC_ALL=C tr 'A-F' 'a-f')"
case "$expected_sum" in
    *[!0123456789abcdef]*)
        echo "error: invalid SHA-256 digest for ${tarball_name} in SHA256SUMS.txt" >&2
        exit 1
        ;;
esac
if [ "${#expected_sum}" -ne 64 ]; then
    echo "error: invalid SHA-256 digest length for ${tarball_name} in SHA256SUMS.txt" >&2
    exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
    actual_sum="$(sha256sum "${tmp_dir}/${tarball_name}" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
    actual_sum="$(shasum -a 256 "${tmp_dir}/${tarball_name}" | awk '{print $1}')"
else
    echo "error: sha256sum or shasum is required to verify ${tarball_name}" >&2
    exit 1
fi

actual_sum="$(printf '%s' "$actual_sum" | LC_ALL=C tr 'A-F' 'a-f')"

if [ "$actual_sum" != "$expected_sum" ]; then
    echo "error: SHA-256 checksum mismatch for ${tarball_name}" >&2
    echo "  expected: ${expected_sum}" >&2
    echo "  actual:   ${actual_sum}" >&2
    exit 1
fi

mkdir -p "${tmp_dir}/extract"
tar -xzf "${tmp_dir}/${tarball_name}" -C "${tmp_dir}/extract"
bin_src="$(find "${tmp_dir}/extract" -maxdepth 2 -type f -name "$APP" | head -n 1)"
if [ -z "$bin_src" ]; then
    echo "error: ${APP} binary not found inside archive" >&2
    exit 1
fi

mkdir -p "$INSTALL_DIR"
tmp_dest="${INSTALL_DIR}/.${APP}.new.$$"
cp "$bin_src" "$tmp_dest"
chmod 755 "$tmp_dest"
mv -f "$tmp_dest" "${INSTALL_DIR}/${APP}"
tmp_dest=""

echo "Installed $("${INSTALL_DIR}/${APP}" --version) to ${INSTALL_DIR}/${APP}"

if [ "$use_headless" != "1" ] && [ "${PATHOFBUTTPLUG2_NO_DESKTOP_ENTRY:-0}" != "1" ]; then
    if "${INSTALL_DIR}/${APP}" desktop-entry install >/dev/null 2>&1; then
        echo "Registered desktop app menu entry & icon (Path of Buttplug 2)."
    else
        echo "Note: could not register desktop app menu entry (you can retry with: ${APP} desktop-entry install)." >&2
    fi
fi

case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
        echo ""
        echo "Add ${INSTALL_DIR} to your PATH to run \`${APP}\` from anywhere:"
        echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
        ;;
esac
