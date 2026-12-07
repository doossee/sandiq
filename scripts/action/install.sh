#!/usr/bin/env bash
# Installs the sandiq command line tool for the GitHub Action (action.yml):
# the release of the action's own version (or SANDIQ_VERSION), checked against
# that release's SHA256SUMS.txt, and puts it on PATH for the next steps.
# On Linux it takes the static build, which runs on any distribution.
set -euo pipefail
repo="${SANDIQ_REPO:-doossee/sandiq}"
version="${SANDIQ_VERSION:-}"
if [ -z "$version" ]; then
  version="$(sed -n 's/^ *"version": "\([^"]*\)".*/\1/p' "$GITHUB_ACTION_PATH/app/src-tauri/tauri.conf.json" | head -1)"
fi
version="${version#v}"

case "${RUNNER_OS}-${RUNNER_ARCH}" in
  Linux-X64) platform=linux-x64-musl ;;
  Linux-ARM64) platform=linux-arm64-musl ;;
  macOS-ARM64) platform=macos-arm64 ;;
  macOS-X64) platform=macos-x64 ;;
  Windows-X64) platform=windows-x64 ;;
  Windows-ARM64) platform=windows-arm64 ;;
  *) echo "::error::Sandiq: нет сборки для ${RUNNER_OS} ${RUNNER_ARCH}"; exit 1 ;;
esac
ext=tar.gz
exe=sandiq
if [ "$RUNNER_OS" = Windows ]; then ext=zip; exe=sandiq.exe; fi

fetch() { curl -fsSL --retry 3 --retry-delay 2 -o "$1" "$2"; }
dir="${RUNNER_TEMP:-/tmp}/sandiq-action"
mkdir -p "$dir"
name="sandiq-cli_${version}_${platform}"
if ! fetch "$dir/SHA256SUMS.txt" "https://github.com/$repo/releases/download/v$version/SHA256SUMS.txt"; then
  # this version is not released yet (the action used from a branch): the latest release
  latest="$(curl -fsSLI --retry 3 -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest")"
  version="${latest##*/v}"
  name="sandiq-cli_${version}_${platform}"
  echo "Sandiq: версия из действия не выпущена, беру последнюю — $version"
  fetch "$dir/SHA256SUMS.txt" "https://github.com/$repo/releases/download/v$version/SHA256SUMS.txt"
fi
if ! grep -q " $name.$ext\$" "$dir/SHA256SUMS.txt"; then
  echo "::error::Sandiq $version: в выпуске нет $name.$ext (запечатанные окружения — с версии 0.5.0)"
  exit 1
fi
fetch "$dir/$name.$ext" "https://github.com/$repo/releases/download/v$version/$name.$ext"
(
  cd "$dir"
  grep " $name.$ext\$" SHA256SUMS.txt > check.txt
  if command -v sha256sum >/dev/null; then sha256sum -c check.txt; else shasum -a 256 -c check.txt; fi
  rm -rf "$name"
  if [ "$ext" = zip ]; then
    if command -v unzip >/dev/null; then unzip -q "$name.zip"; else 7z x -y "$name.zip" >/dev/null; fi
  else
    tar -xzf "$name.tar.gz"
  fi
)
bin="$dir/$name/$exe"
"$bin" --version
echo "$dir/$name" >> "$GITHUB_PATH"
echo "bin=$bin" >> "$GITHUB_OUTPUT"
