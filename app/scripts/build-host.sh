#!/usr/bin/env bash
# Builds vault-native-host for this machine and puts it where Tauri bundles
# sidecar binaries (src-tauri/binaries/vault-native-host-<target-triple>).
set -euo pipefail
cd "$(dirname "$0")/../.."
triple="$(rustc -vV | sed -n 's/^host: //p')"
cargo build --release -p vault-bridge --bin vault-native-host
mkdir -p app/src-tauri/binaries
cp "target/release/vault-native-host" "app/src-tauri/binaries/vault-native-host-${triple}"
echo "app/src-tauri/binaries/vault-native-host-${triple}"
