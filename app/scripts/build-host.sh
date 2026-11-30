#!/usr/bin/env bash
# Builds sandiq-native-host and puts it where Tauri bundles sidecar binaries
# (src-tauri/binaries/sandiq-native-host-<target-triple>).
#   app/scripts/build-host.sh                     for this machine
#   TARGET=x86_64-apple-darwin app/scripts/build-host.sh   for another target
set -euo pipefail
cd "$(dirname "$0")/../.."
triple="${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
cargo build --release --locked --target "$triple" -p sandiq-bridge --bin sandiq-native-host
mkdir -p app/src-tauri/binaries
ext=""
case "$triple" in *windows*) ext=".exe" ;; esac
cp "target/$triple/release/sandiq-native-host$ext" "app/src-tauri/binaries/sandiq-native-host-${triple}$ext"
echo "app/src-tauri/binaries/sandiq-native-host-${triple}$ext"
