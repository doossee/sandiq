#!/bin/bash
# Builds the Rust core for Android into app/src/main/jniLibs.
#   build-core.sh [dev|release] [arm64-v8a] [x86_64]
# Needs ANDROID_NDK_HOME (NDK 27 or newer) and Rust 1.98 or newer: older
# versions have no file locks on Android.
set -euo pipefail
cd "$(dirname "$0")/.."
profile="${1:-dev}"
shift || true
if [ $# -eq 0 ]; then set -- arm64-v8a x86_64; fi
: "${ANDROID_NDK_HOME:?путь к Android NDK}"
export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
bin="$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)"
# the scripts of the C libraries (OpenSSL) look for the compiler here
export PATH="$bin:$PATH"
[ "$profile" = release ] && dir=release || dir=debug
for abi in "$@"; do
  case "$abi" in
    arm64-v8a) target=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android ;;
    *) echo "unknown ABI: $abi" >&2; exit 1 ;;
  esac
  under="${target//-/_}"
  upper="$(echo "$under" | tr '[:lower:]' '[:upper:]')"
  export "CC_$under=$bin/${target}30-clang" "CXX_$under=$bin/${target}30-clang++" \
    "AR_$under=$bin/llvm-ar" "RANLIB_$under=$bin/llvm-ranlib" \
    "CARGO_TARGET_${upper}_LINKER=$bin/${target}30-clang" \
    "CARGO_TARGET_${upper}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384"
  cargo build --locked --profile "$profile" -p sandiq-android --lib --target "$target"
  out="android/app/src/main/jniLibs/$abi"
  mkdir -p "$out"
  "$bin/llvm-strip" -o "$out/libsandiq_android.so" "target/$target/$dir/libsandiq_android.so"
done
