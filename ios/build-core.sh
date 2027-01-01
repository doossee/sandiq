#!/bin/sh
# Builds the Rust core for the platform Xcode is building for.
set -eu
cd "$(dirname "$0")/.."
PATH="$HOME/.cargo/bin:$PATH"
case "${PLATFORM_NAME:-iphonesimulator}" in
  iphoneos) target=aarch64-apple-ios ;;
  *) target=aarch64-apple-ios-sim ;;
esac
case "${CONFIGURATION:-Debug}" in
  Release) profile=release; dir=release ;;
  *) profile=dev; dir=debug ;;
esac
out="ios/build/core/${PLATFORM_NAME:-iphonesimulator}"
# Xcode's own SDK variables point the build scripts of the C libraries at iOS
# while they need the Mac: start from a clean environment
env -i HOME="$HOME" PATH="$PATH" IPHONEOS_DEPLOYMENT_TARGET=17.0 \
  ${DEVELOPER_DIR:+DEVELOPER_DIR="$DEVELOPER_DIR"} \
  cargo build --locked --profile "$profile" -p sandiq-mobile --target "$target"
mkdir -p "$out"
cp "target/$target/$dir/libsandiq_mobile.a" "$out/"
