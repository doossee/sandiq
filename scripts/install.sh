#!/bin/sh
# Installs the `sandiq` command from GitHub Releases:
#
#   curl -fsSL https://github.com/doossee/sandiq/releases/latest/download/install.sh | sh
#
# Linux gets the static build (any distribution, Alpine, containers), macOS the
# build for its processor. The archive is checked against the release's
# SHA256SUMS.txt. With the desktop app there is no need for this: Settings →
# Terminal → Install (the command then updates together with the app).
#
#   SANDIQ_VERSION=0.5.0     a particular version (default: the latest)
#   SANDIQ_INSTALL_DIR=dir   where to put it (default: /usr/local/bin if it is
#                            writable, e.g. as root in Docker, else ~/.local/bin)
#   SANDIQ_DOWNLOAD_URL=url  a mirror of the release files
set -eu

repo="doossee/sandiq"
say() { printf '%s\n' "$*" >&2; }
fail() {
  say "sandiq: $*"
  exit 1
}

os="$(uname -s)"
arch="$(uname -m)"
# a shell under Rosetta reports x86_64 on an Apple Silicon Mac
if [ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then arch=arm64; fi
case "$os-$arch" in
  Linux-x86_64 | Linux-amd64) platform=linux-x64-musl ;;
  Linux-aarch64 | Linux-arm64) platform=linux-arm64-musl ;;
  Darwin-arm64) platform=macos-arm64 ;;
  Darwin-x86_64) platform=macos-x64 ;;
  *) fail "нет готовой сборки для $os $arch. Соберите из исходников (нужен Rust): cargo install --locked --git https://github.com/$repo sandiq-cli" ;;
esac

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL --retry 3 -o "$1" "$2"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -q -O "$1" "$2"; }
else
  fail "нужен curl или wget"
fi
if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum "$1" | cut -d ' ' -f 1; }
elif command -v shasum >/dev/null 2>&1; then
  sha256() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
else
  fail "нужен sha256sum или shasum"
fi

if [ -n "${SANDIQ_DOWNLOAD_URL:-}" ]; then
  base="${SANDIQ_DOWNLOAD_URL%/}"
elif [ -n "${SANDIQ_VERSION:-}" ]; then
  base="https://github.com/$repo/releases/download/v${SANDIQ_VERSION#v}"
else
  # GitHub redirects these to the files of the latest release
  base="https://github.com/$repo/releases/latest/download"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM
fetch "$tmp/SHA256SUMS.txt" "$base/SHA256SUMS.txt" || fail "не удалось скачать $base/SHA256SUMS.txt"
line="$(grep "sandiq-cli_[^ ]*_${platform}\.tar\.gz\$" "$tmp/SHA256SUMS.txt" | head -n 1 || true)"
[ -n "$line" ] || fail "в выпуске нет сборки $platform (статическая сборка для Linux — с версии 0.5.0)"
name="${line##*[ *]}"
want="${line%% *}"
fetch "$tmp/$name" "$base/$name" || fail "не удалось скачать $base/$name"
[ "$(sha256 "$tmp/$name")" = "$want" ] || fail "контрольная сумма $name не совпала: файл повреждён или подменён"
tar -xzf "$tmp/$name" -C "$tmp"
bin="$tmp/${name%.tar.gz}/sandiq"
[ -f "$bin" ] || fail "в архиве $name нет sandiq"

dir="${SANDIQ_INSTALL_DIR:-}"
if [ -z "$dir" ]; then
  if [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
    dir=/usr/local/bin
  elif [ -n "${HOME:-}" ]; then
    dir="$HOME/.local/bin"
  else
    fail "некуда поставить: задайте SANDIQ_INSTALL_DIR"
  fi
fi
case "$(readlink "$dir/sandiq" 2>/dev/null || true)" in
  *.app/Contents/MacOS/sandiq-cli)
    say "Команда sandiq уже установлена приложением Sandiq ($dir/sandiq) и обновляется вместе с ним."
    exit 0
    ;;
esac
mkdir -p "$dir"
cp "$bin" "$dir/.sandiq.new"
chmod 755 "$dir/.sandiq.new"
mv -f "$dir/.sandiq.new" "$dir/sandiq"

say "Готово: $dir/sandiq — $("$dir/sandiq" --version)"
case ":${PATH:-}:" in
  *":$dir:"*) ;;
  *)
    profile="$HOME/.profile"
    case "${SHELL:-}" in
      */zsh) profile="$HOME/.zprofile" ;;
      */bash) if [ "$os" = Darwin ]; then profile="$HOME/.bash_profile"; fi ;;
    esac
    say "Папки $dir нет в PATH. Добавьте её и откройте новое окно терминала:"
    say "  echo 'export PATH=\"$dir:\$PATH\"' >> $profile"
    ;;
esac
say "Дальше: sandiq --help"
