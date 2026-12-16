#!/usr/bin/env bash
# Registers sandiq-native-host as the Native Messaging host "app.sandiq.host"
# for the Sandiq extension in Chrome, Chromium and Edge (macOS and Linux).
#
#   ./install-host.sh /path/to/sandiq-native-host          browsers found on this computer
#   ./install-host.sh --all /path/to/sandiq-native-host    every known browser folder
#   ./install-host.sh --dir DIR /path/to/sandiq-native-host
#                                                         only DIR (e.g. <profile>/NativeMessagingHosts)
#   ./install-host.sh --uninstall                         remove the manifests again
#
# The manifest only lets the Sandiq extensions (IDs below) start the host.
set -euo pipefail

HOST_NAME="app.sandiq.host"
# the unpacked extension first, then the stores' copies (same list as EXTENSION_IDS
# in crates/sandiq-bridge/src/install.rs)
EXTENSION_IDS=(bhlpibdigffbkniamnjlcohffbebnhfo kclejbiihamgljojkfmoghpddhgjkjke)

usage() {
  sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
  exit "${1:-2}"
}

mode=install
all=0
custom_dir=""
host_path=""
while [ $# -gt 0 ]; do
  case "$1" in
    --uninstall) mode=uninstall ;;
    --all) all=1 ;;
    --dir)
      [ $# -ge 2 ] || usage
      custom_dir="$2"
      shift
      ;;
    -h | --help) usage 0 ;;
    -*) echo "неизвестный параметр: $1" >&2; usage ;;
    *)
      [ -z "$host_path" ] || usage
      host_path="$1"
      ;;
  esac
  shift
done

if [ "$mode" = install ]; then
  [ -n "$host_path" ] || usage
  if [ ! -f "$host_path" ] || [ ! -x "$host_path" ]; then
    echo "Нет исполняемого файла: $host_path (соберите: cargo build -p sandiq-bridge --bins)" >&2
    exit 1
  fi
  # Chrome needs an absolute path
  host_abs="$(cd "$(dirname "$host_path")" && pwd -P)/$(basename "$host_path")"
  case "$host_abs" in
    *'"'* | *'\'* | *$'\n'*)
      echo "Путь к sandiq-native-host не должен содержать кавычки, обратную косую черту или перевод строки." >&2
      exit 1
      ;;
  esac
fi

# browser root folder | NativeMessagingHosts folder
case "$(uname -s)" in
  Darwin)
    base="$HOME/Library/Application Support"
    targets=(
      "$base/Google/Chrome|$base/Google/Chrome/NativeMessagingHosts"
      "$base/Chromium|$base/Chromium/NativeMessagingHosts"
      "$base/Microsoft Edge|$base/Microsoft Edge/NativeMessagingHosts"
      "$base/BraveSoftware/Brave-Browser|$base/BraveSoftware/Brave-Browser/NativeMessagingHosts"
      "$base/Vivaldi|$base/Vivaldi/NativeMessagingHosts"
    )
    ;;
  Linux)
    base="${XDG_CONFIG_HOME:-$HOME/.config}"
    targets=(
      "$base/google-chrome|$base/google-chrome/NativeMessagingHosts"
      "$base/chromium|$base/chromium/NativeMessagingHosts"
      "$base/microsoft-edge|$base/microsoft-edge/NativeMessagingHosts"
      "$base/BraveSoftware/Brave-Browser|$base/BraveSoftware/Brave-Browser/NativeMessagingHosts"
      "$base/vivaldi|$base/vivaldi/NativeMessagingHosts"
    )
    ;;
  *)
    echo "Поддерживаются только macOS и Linux." >&2
    exit 1
    ;;
esac

dirs=()
if [ -n "$custom_dir" ]; then
  dirs=("$custom_dir")
else
  for t in "${targets[@]}"; do
    root="${t%%|*}"
    dir="${t#*|}"
    if [ "$all" = 1 ] || [ -d "$root" ] || [ "$mode" = uninstall ]; then
      dirs+=("$dir")
    fi
  done
  if [ ${#dirs[@]} -eq 0 ]; then
    echo "Не найдено ни Chrome, ни Chromium, ни Edge. Запустите браузер один раз или укажите --all / --dir." >&2
    exit 1
  fi
fi

if [ "$mode" = uninstall ]; then
  for dir in "${dirs[@]}"; do
    if [ -f "$dir/$HOST_NAME.json" ]; then
      rm -f "$dir/$HOST_NAME.json"
      echo "удалён: $dir/$HOST_NAME.json"
    fi
  done
  exit 0
fi

origins=""
for id in "${EXTENSION_IDS[@]}"; do
  origins+="${origins:+, }\"chrome-extension://$id/\""
done

manifest=$(
  cat <<EOF
{
  "name": "$HOST_NAME",
  "description": "Sandiq: связь расширения браузера с приложением Sandiq",
  "path": "$host_abs",
  "type": "stdio",
  "allowed_origins": [$origins]
}
EOF
)

for dir in "${dirs[@]}"; do
  mkdir -p "$dir"
  printf '%s\n' "$manifest" >"$dir/$HOST_NAME.json"
  chmod 644 "$dir/$HOST_NAME.json"
  echo "записан: $dir/$HOST_NAME.json"
done
echo "Хост: $host_abs"
echo "Расширение: ${EXTENSION_IDS[*]}"
