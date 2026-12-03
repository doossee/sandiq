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
# What the secret holds, without printing any of it: the content of the .key
# file is base64 of "untrusted comment: rsign encrypted secret key" and a
# 158-byte key box. The usual mistakes are the public key (.key.pub) and a
# key copied incompletely.
secret="$(printf %s "$TAURI_SIGNING_PRIVATE_KEY" | tr -d ' \r\n')"
comment="$(base64 -d <<<"$secret" 2>/dev/null | head -1 || true)"
box="$(base64 -d <<<"$secret" 2>/dev/null | sed -n 2p | base64 -d 2>/dev/null | wc -c || true)"
case "$comment" in
  *"public key"*)
    echo "::error::TAURI_SIGNING_PRIVATE_KEY holds the PUBLIC key (the .key.pub file). Put the content of sandiq-updater.key there (on a Mac: pbcopy < ~/.tauri/sandiq-updater.key)"
    exit 1 ;;
  *"secret key"*)
    if [ "$box" -ne 158 ]; then
      echo "::error::TAURI_SIGNING_PRIVATE_KEY is cut short ($box of 158 bytes of the key): copy the whole file (pbcopy < ~/.tauri/sandiq-updater.key)"
      exit 1
    fi ;;
  *)
    echo "::error::TAURI_SIGNING_PRIVATE_KEY is not the content of a key file from 'tauri signer generate' (copied incompletely?): pbcopy < ~/.tauri/sandiq-updater.key"
    exit 1 ;;
esac
# a pasted secret often ends with a newline, which the Tauri CLI does not accept
export TAURI_SIGNING_PRIVATE_KEY="$secret"
if [ -z "${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}" ]; then
  echo "::warning::TAURI_SIGNING_PRIVATE_KEY_PASSWORD is empty"
fi

key_id() { base64 -d | sed -n 2p | base64 -d | od -An -tx1 -j2 -N8 | tr -s ' ' '\n' | grep . | tac | tr -d '\n' | tr a-f A-F; }
pubkey="$(sed -n 's/^ *"pubkey": "\([^"]*\)".*/\1/p' app/src-tauri/tauri.conf.json | head -1)"
if [ -z "$pubkey" ]; then
  echo "::warning::tauri.conf.json has no updater pubkey: this version will not check updates"
else
  want="$(key_id <<<"$pubkey")"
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
  if [ -n "${want:-}" ] && [ "$(key_id <"$f.sig")" != "$want" ]; then
    echo "::error::TAURI_SIGNING_PRIVATE_KEY is key $(key_id <"$f.sig"), but the app trusts $want (tauri.conf.json pubkey)"
    exit 1
  fi
  echo "  signed $(basename "$f")"
done
