#!/usr/bin/env bash
# Builds what the app bundles next to its own executable (Tauri sidecars,
# src-tauri/binaries/<name>-<target-triple>):
#   sandiq-native-host   the browser extension's bridge to the app
#   sandiq-cli           the `sandiq` command (Settings → Terminal links it)
#   app/scripts/build-host.sh                              for this machine
#   TARGET=x86_64-apple-darwin app/scripts/build-host.sh   for another target
set -euo pipefail
cd "$(dirname "$0")/../.."
triple="${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
cargo build --release --locked --target "$triple" -p sandiq-bridge -p sandiq-cli --bin sandiq-native-host --bin sandiq
mkdir -p app/src-tauri/binaries
ext=""
case "$triple" in *windows*) ext=".exe" ;; esac
cp "target/$triple/release/sandiq-native-host$ext" "app/src-tauri/binaries/sandiq-native-host-${triple}$ext"
# not "sandiq": on macOS it would clash with the app's own Sandiq (case-insensitive disk)
cp "target/$triple/release/sandiq$ext" "app/src-tauri/binaries/sandiq-cli-${triple}$ext"
ls -la app/src-tauri/binaries
