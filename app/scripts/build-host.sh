#!/usr/bin/env bash
# Builds sandiq-native-host for this machine and puts it where Tauri bundles
# sidecar binaries (src-tauri/binaries/sandiq-native-host-<target-triple>).
set -euo pipefail
cd "$(dirname "$0")/../.."
triple="$(rustc -vV | sed -n 's/^host: //p')"
cargo build --release -p sandiq-bridge --bin sandiq-native-host
mkdir -p app/src-tauri/binaries
cp "target/release/sandiq-native-host" "app/src-tauri/binaries/sandiq-native-host-${triple}"
echo "app/src-tauri/binaries/sandiq-native-host-${triple}"
