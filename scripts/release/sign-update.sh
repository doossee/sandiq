#!/usr/bin/env bash
# Signs the in-app update files of a release (docs/updates.md):
#   macOS:   Sandiq_<version>_macos-*.app.tar.gz
#   Linux:   Sandiq_<version>_linux-*.AppImage
#   Windows: Sandiq_<version>_windows-*.setup.exe and .msi
# Each gets a .sig bound to <version> (minisign, Ed25519), so a manifest cannot
# pair a new version number with an older signed file.
# Runs in its own CI job on a fresh runner with nothing installed but the Tauri
# CLI (npm ci --ignore-scripts): no build step and no package install script
# shares a machine with the key (TAURI_SIGNING_PRIVATE_KEY + _PASSWORD).
# Without the key it does nothing: the release simply has no in-app update.
# Usage: scripts/release/sign-update.sh <dir with the release files>
set -euo pipefail
dist="$(cd "$1" && pwd)"
cd "$(dirname "$0")/../.."
if [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  echo "::warning::TAURI_SIGNING_PRIVATE_KEY is not set: this release has no in-app update"
  exit 0
fi
if grep -q '"pubkey": ""' app/src-tauri/tauri.conf.json; then
  echo "::warning::tauri.conf.json has no updater pubkey: this version will not check updates"
fi
version="$(sed -n 's/^ *"version": "\([^"]*\)".*/\1/p' app/src-tauri/tauri.conf.json | head -1)"
shopt -s nullglob
files=("$dist"/Sandiq_"$version"_*.app.tar.gz "$dist"/Sandiq_"$version"_*.AppImage
       "$dist"/Sandiq_"$version"_*.setup.exe "$dist"/Sandiq_"$version"_*.msi)
if [ "${#files[@]}" -eq 0 ]; then
  echo "no update files for $version in $dist"
  exit 1
fi
for f in "${files[@]}"; do
  rm -f "$f.sig"
  (cd app && npx --no-install tauri signer sign --app-version "$version" "$f" >/dev/null)
  [ -s "$f.sig" ] || { echo "no signature for $(basename "$f")"; exit 1; }
  echo "  signed $(basename "$f")"
done
