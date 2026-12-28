#!/bin/sh
# Installs or updates Scanner Map on Linux and macOS:
#   curl -fsSL https://github.com/poisonednumber/Scanner-map/releases/latest/download/install.sh | sh
# As root it goes to /opt/scanner-map, otherwise into your home folder. Your data is never touched.
set -eu

BASE="${SCANNER_MAP_DOWNLOAD:-https://github.com/poisonednumber/Scanner-map/releases/latest/download}"
say() { printf '%s\n' "$*"; }
fail() { say "Not installed: $*" >&2; exit 1; }

case "$(uname -s)" in Linux) os=linux ;; Darwin) os=macos ;; *) fail "this system isn't supported" ;; esac
case "$(uname -m)" in x86_64|amd64) arch=x64 ;; aarch64|arm64) arch=arm64 ;; *) fail "this processor isn't supported" ;; esac
file="scanner-map-$os-$arch.tar.gz"

if [ "$(id -u)" = 0 ]; then dir=/opt/scanner-map; bin=/usr/local/bin; else dir="$HOME/.local/opt/scanner-map"; bin="$HOME/.local/bin"; fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
get() { if command -v curl >/dev/null; then curl -fL --retry 3 -o "$2" "$1"; elif command -v wget >/dev/null; then wget -O "$2" "$1"; else fail "curl or wget is needed"; fi; }

say "Downloading Scanner Map"
get "$BASE/$file" "$tmp/$file" || fail "the download didn't work"
get "$BASE/SHA256SUMS" "$tmp/SHA256SUMS" || fail "the checksums couldn't be downloaded"
want=$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
if command -v sha256sum >/dev/null; then have=$(sha256sum "$tmp/$file" | cut -d' ' -f1); else have=$(shasum -a 256 "$tmp/$file" | cut -d' ' -f1); fi
[ -n "$want" ] && [ "$want" = "$have" ] || fail "the download is damaged"

tar -xzf "$tmp/$file" -C "$tmp"
new=$(find "$tmp" -type f -name scanner-map | head -n 1)
[ -n "$new" ] || fail "the download doesn't contain the program"
chmod 755 "$new"
"$new" --version >/dev/null || fail "the program doesn't run on this system"

mkdir -p "$dir" "$bin"
# Under a new name first: a running program can be replaced, but not written into.
cp "$new" "$dir/scanner-map.new"
mv -f "$dir/scanner-map.new" "$dir/scanner-map"
ln -sf "$dir/scanner-map" "$bin/scanner-map"
# With sudo, the service runs as you, so you need to own the program for one-click updates.
if [ "$(id -u)" = 0 ] && [ -n "${SUDO_USER:-}" ]; then chown -R "$SUDO_USER" "$dir"; fi

say ""
say "Scanner Map is installed."
if [ "${SCANNER_MAP_NO_SERVICE:-}" = 1 ]; then
  say "Start it with: $bin/scanner-map"
else
  if [ "$(id -u)" = 0 ]; then
    if [ -n "${SUDO_USER:-}" ]; then home=$(eval echo "~$SUDO_USER"); data="$home/.local/share/scanner-map"; mkdir -p "$data"; chown -R "$SUDO_USER" "$home/.local/share/scanner-map"; else data=/var/lib/scanner-map; fi
    "$dir/scanner-map" --data "$data" service install
  else
    "$dir/scanner-map" service install || say "Start it with: $bin/scanner-map"
  fi
  say "Open http://localhost:3000 to set it up."
fi
