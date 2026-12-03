#!/usr/bin/env bash
# Writes latest.json — what the in-app updater reads from the newest release
# (docs/updates.md) — from the signed update files in <dist>. Refuses a
# signature that is not bound to this version. Without signed files (no key
# in this build) it writes nothing and the release has no in-app update.
# Usage: scripts/release/latest-json.sh <tag> <dist>
set -euo pipefail
tag="$1"
dist="$(cd "$2" && pwd)"
cd "$(dirname "$0")/../.."
version="$(sed -n 's/^ *"version": "\([^"]*\)".*/\1/p' app/src-tauri/tauri.conf.json | head -1)"
if [ "${tag#v}" != "$version" ]; then
  echo "tag $tag does not match the app version $version"
  exit 1
fi
# key id (bytes 2–10 of the decoded key or signature line, shown as minisign
# shows it): every file must be signed by the key whose public half is built
# into this version of the app
key_id() { base64 -d | sed -n 2p | base64 -d | od -An -tx1 -j2 -N8 | tr -s ' ' '\n' | grep . | tac | tr -d '\n' | tr a-f A-F; }
pubkey="$(sed -n 's/^ *"pubkey": "\([^"]*\)".*/\1/p' app/src-tauri/tauri.conf.json | head -1)"
if [ -z "$pubkey" ]; then
  echo "app/src-tauri/tauri.conf.json has no updater pubkey"
  exit 1
fi
want="$(key_id <<<"$pubkey")"
repo="${GITHUB_REPOSITORY:-doossee/sandiq}"
base="https://github.com/$repo/releases/download/$tag"

# updater target → file; "-nsis"/"-msi" are looked up first by the updater
# (it knows how the running copy was installed), the bare target is the fallback
pairs=(
  "darwin-aarch64 Sandiq_${version}_macos-arm64.app.tar.gz"
  "darwin-x86_64 Sandiq_${version}_macos-x64.app.tar.gz"
  "linux-x86_64 Sandiq_${version}_linux-x64.AppImage"
  "linux-aarch64 Sandiq_${version}_linux-arm64.AppImage"
  "windows-x86_64 Sandiq_${version}_windows-x64.setup.exe"
  "windows-x86_64-nsis Sandiq_${version}_windows-x64.setup.exe"
  "windows-x86_64-msi Sandiq_${version}_windows-x64.msi"
  "windows-aarch64 Sandiq_${version}_windows-arm64.setup.exe"
  "windows-aarch64-nsis Sandiq_${version}_windows-arm64.setup.exe"
)
platforms='{}'
for pair in "${pairs[@]}"; do
  key="${pair%% *}"
  file="${pair#* }"
  sig="$dist/$file.sig"
  if [ ! -f "$dist/$file" ] || [ ! -f "$sig" ]; then
    echo "  $key: no signed $file"
    continue
  fi
  # the trusted comment (line 3 of the decoded signature) must name this version
  if ! base64 -d "$sig" | sed -n 3p | tr '\t' '\n' | grep -qx "version:$version"; then
    echo "$file.sig is not bound to version $version"
    exit 1
  fi
  got="$(key_id <"$sig")"
  if [ "$got" != "$want" ]; then
    echo "$file.sig is made with key $got, but the app trusts $want: is TAURI_SIGNING_PRIVATE_KEY the key of tauri.conf.json's pubkey?"
    exit 1
  fi
  platforms="$(jq --arg k "$key" --arg url "$base/$file" --rawfile sig "$sig" \
    '. + {($k): {url: $url, signature: ($sig | rtrimstr("\n"))}}' <<<"$platforms")"
  echo "  $key: $file"
done
if [ "$platforms" = '{}' ]; then
  echo "::warning::no signed update files: this release has no latest.json, the app will not offer it"
  exit 0
fi
jq -n --arg v "$version" --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --arg notes "https://github.com/$repo/releases/tag/$tag" --argjson p "$platforms" \
  '{version: $v, notes: $notes, pub_date: $date, platforms: $p}' >"$dist/latest.json"
cat "$dist/latest.json"
