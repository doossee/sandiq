#!/usr/bin/env bash
# Collects one platform's release files into a folder with stable names:
#   Sandiq_<version>_<platform>.<dmg|deb|rpm|AppImage|msi|exe>
#   Sandiq_<version>_<platform>.app.tar.gz          (macOS: the in-app update, docs/updates.md)
#   sandiq-cli_<version>_<platform>.<tar.gz|zip>   (sandiq + sandiq-native-host)
# Usage: scripts/release/collect.sh <rust-target> <platform-id> <out-dir>
set -euo pipefail
target="$1"
platform="$2"
mkdir -p "$3"
out="$(cd "$3" && pwd)"
cd "$(dirname "$0")/../.."
version="$(sed -n 's/^ *"version": "\([^"]*\)".*/\1/p' app/src-tauri/tauri.conf.json | head -1)"
bundle="target/$target/release/bundle"
copy() { # <glob> <extension>
  local f
  for f in $1; do
    [ -e "$f" ] || continue
    cp "$f" "$out/Sandiq_${version}_${platform}.$2"
    echo "  $f -> Sandiq_${version}_${platform}.$2"
  done
}
copy "$bundle/dmg/*.dmg" dmg
copy "$bundle/deb/*.deb" deb
copy "$bundle/rpm/*.rpm" rpm
copy "$bundle/appimage/*.AppImage" AppImage
copy "$bundle/msi/*.msi" msi
copy "$bundle/nsis/*-setup.exe" setup.exe
if [ -d "$bundle/macos/Sandiq.app" ]; then
  # the updater skips the first path component: entries must be Sandiq.app/…
  COPYFILE_DISABLE=1 tar -czf "$out/Sandiq_${version}_${platform}.app.tar.gz" -C "$bundle/macos" Sandiq.app
  echo "  $bundle/macos/Sandiq.app -> Sandiq_${version}_${platform}.app.tar.gz"
fi

# the app carries the sandiq command (Settings → Terminal links it)
if [ -d "$bundle/macos/Sandiq.app" ] && [ ! -x "$bundle/macos/Sandiq.app/Contents/MacOS/sandiq-cli" ]; then
  echo "Sandiq.app has no Contents/MacOS/sandiq-cli" >&2
  exit 1
fi
for deb in "$bundle"/deb/*.deb; do
  [ -e "$deb" ] || continue
  # the whole listing first: grep -q stops reading early and dpkg-deb would die of SIGPIPE
  files="$(dpkg-deb -c "$deb")"
  # dpkg-deb lists "usr/bin/…" or "./usr/bin/…" depending on the version
  grep -qE '(^|[ /])usr/bin/sandiq-cli$' <<<"$files" || { echo "$deb has no /usr/bin/sandiq-cli:" >&2; echo "$files" >&2; exit 1; }
done

# command line tools
ext=""
case "$target" in *windows*) ext=".exe" ;; esac
stage="$(mktemp -d)/sandiq-cli_${version}_${platform}"
mkdir -p "$stage"
cp "target/$target/release/sandiq$ext" "target/$target/release/sandiq-native-host$ext" "$stage/"
cp LICENSE NOTICE.md README.md "$stage/"
(
  cd "$(dirname "$stage")"
  name="$(basename "$stage")"
  if [ -n "$ext" ]; then
    if command -v 7z >/dev/null; then
      7z a -tzip "$name.zip" "$name" >/dev/null
    else
      pwsh -NoProfile -Command "Compress-Archive -Path '$name' -DestinationPath '$name.zip'"
    fi
    mv "$name.zip" "$out/"
  else
    tar -czf "$out/$name.tar.gz" "$name"
  fi
)
ls -la "$out"
