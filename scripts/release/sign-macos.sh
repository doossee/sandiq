#!/usr/bin/env bash
# Signs the Mac files of one platform with the project's Developer ID and has
# Apple check them (notarization), so macOS opens Sandiq without warnings:
#   Sandiq_<version>_<platform>.app.tar.gz      (the in-app update)
#   Sandiq_<version>_<platform>.dmg
#   sandiq-cli_<version>_<platform>.tar.gz
# The files are replaced in place. Runs in its own CI job on a fresh runner that
# installs nothing: no npm package shares a machine with the keys.
#
#   APPLE_DEVELOPER_ID   private key and "Developer ID Application" certificate,
#                        both PEM, one after the other (scripts/release/apple-secrets.sh)
#   ASC_KEY_ID, ASC_ISSUER_ID, ASC_KEY_P8   App Store Connect API key (as for the iPhone app)
#
# Without APPLE_DEVELOPER_ID the release stays as it was, with an ad-hoc
# signature; a test build (no RELEASE_TAG) rehearses the same steps on a copy,
# without Apple.
# Usage: scripts/release/sign-macos.sh <dir with the files of one platform>
set -euo pipefail
dist="$(cd "$1" && pwd)"
work="$(mktemp -d)"
chmod 700 "$work"
mount="$work/mount"
keychain="$work/sign.keychain-db"
cleanup() {
  hdiutil detach "$mount" -force >/dev/null 2>&1 || true
  security delete-keychain "$keychain" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
die() {
  echo "::error::$*"
  exit 1
}
if [ -z "${APPLE_DEVELOPER_ID:-}" ] && [ -n "${RELEASE_TAG:-}" ]; then
  echo "::warning::APPLE_DEVELOPER_ID is not set: the Mac files of $RELEASE_TAG have only an ad-hoc signature"
  exit 0
fi
# the system's own tools, not whatever a runner has in front of them
openssl=/usr/bin/openssl

one() { # <files matching a pattern>: exactly one must exist
  if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then die "expected one file, got: $*"; fi
  printf '%s' "$1"
}
update="$(one "$dist"/Sandiq_*.app.tar.gz)"
dmg="$(one "$dist"/Sandiq_*.dmg)"
cli="$(one "$dist"/sandiq-cli_*.tar.gz)"

if [ -n "${APPLE_DEVELOPER_ID:-}" ]; then
  real=true
  for name in ASC_KEY_ID ASC_ISSUER_ID ASC_KEY_P8; do
    [ -n "${!name:-}" ] || die "the secret $name is missing: Apple cannot check the Mac app without it"
  done
  printf '%s\n' "$APPLE_DEVELOPER_ID" | tr -d '\r' >"$work/id.pem"
  printf '%s\n' "$ASC_KEY_P8" | tr -d '\r' >"$work/asc.p8"
  $openssl pkey -in "$work/id.pem" -out "$work/key.pem" 2>/dev/null || die "APPLE_DEVELOPER_ID has no private key"
  $openssl x509 -in "$work/id.pem" -out "$work/cert.pem" 2>/dev/null || die "APPLE_DEVELOPER_ID has no certificate"
  [ "$($openssl pkey -in "$work/key.pem" -pubout)" = "$($openssl x509 -in "$work/cert.pem" -noout -pubkey)" ] ||
    die "APPLE_DEVELOPER_ID: the certificate belongs to another private key"
  $openssl x509 -in "$work/cert.pem" -noout -checkend 0 >/dev/null || die "APPLE_DEVELOPER_ID: the certificate has expired"
  subject="$($openssl x509 -in "$work/cert.pem" -noout -subject)"
  case "$subject" in
    *"Developer ID Application"*) ;;
    *) die "APPLE_DEVELOPER_ID is not a \"Developer ID Application\" certificate" ;;
  esac
  password="$($openssl rand -hex 24)"
  security create-keychain -p "$password" "$keychain"
  security set-keychain-settings -t 7200 "$keychain"
  security unlock-keychain -p "$password" "$keychain"
  $openssl pkcs12 -export -inkey "$work/key.pem" -in "$work/cert.pem" -out "$work/id.p12" -passout "pass:$password"
  security import "$work/id.p12" -k "$keychain" -P "$password" -T /usr/bin/codesign >/dev/null
  rm -f "$work/id.pem" "$work/key.pem" "$work/id.p12"
  # the link between the certificate and Apple's root
  curl -fsSL --retry 3 -o "$work/g2.cer" https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer
  security import "$work/g2.cer" -k "$keychain" >/dev/null
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
  # codesign builds the certificate chain from the keychains in the search list
  security list-keychains -d user -s "$keychain" login.keychain-db
  identity="$(security find-identity -v -p codesigning "$keychain" | awk '/Developer ID Application/ { print $2; exit }')"
  [ -n "$identity" ] || die "macOS does not accept the certificate for signing"
  seal=(--force --timestamp --sign "$identity" --keychain "$keychain")
else
  real=false
  echo "::notice::APPLE_DEVELOPER_ID is not set: the Mac files keep their ad-hoc signature; the signing steps are only rehearsed"
  seal=(--force --timestamp=none --sign -)
fi

sign() { codesign "${seal[@]}" --options runtime "$@"; }

apple_check() { # <zip or dmg>: waits for the verdict, shows Apple's reasons for a refusal
  $real || return 0
  local key=(--key "$work/asc.p8" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID") status id
  xcrun notarytool submit "$1" "${key[@]}" --wait --timeout 45m --output-format json >"$work/verdict.json" ||
    { cat "$work/verdict.json"; die "Apple did not take $(basename "$1")"; }
  status="$(plutil -extract status raw -o - "$work/verdict.json")"
  id="$(plutil -extract id raw -o - "$work/verdict.json")"
  echo "  $(basename "$1"): $status"
  if [ "$status" != Accepted ]; then
    xcrun notarytool log "$id" "${key[@]}" || true
    die "Apple refused $(basename "$1")"
  fi
}
staple() { if $real; then xcrun stapler staple "$1"; fi; }

echo "Signing"
mkdir "$work/app" "$work/cli" "$mount"
tar -xzf "$update" -C "$work/app"
tar -xzf "$cli" -C "$work/cli"
app="$work/app/Sandiq.app"
main="$(plutil -extract CFBundleExecutable raw -o - "$app/Contents/Info.plist")"
for file in "$app"/Contents/MacOS/*; do
  name="$(basename "$file")"
  # the app's own executable is signed with the app, after everything inside it
  [ "$name" = "$main" ] || sign --identifier "app.sandiq.desktop.$name" "$file"
done
sign "$app"
folder="$work/cli/$(basename "$cli" .tar.gz)"
sign --identifier app.sandiq.desktop.sandiq-cli "$folder/sandiq"
sign --identifier app.sandiq.desktop.sandiq-native-host "$folder/sandiq-native-host"
codesign --verify --deep --strict --verbose=2 "$app"
codesign --verify --strict "$folder/sandiq" "$folder/sandiq-native-host"

echo "Apple's check of the app and the commands"
mkdir "$work/send"
ditto "$app" "$work/send/Sandiq.app"
cp "$folder/sandiq" "$folder/sandiq-native-host" "$work/send/"
ditto -c -k "$work/send" "$work/Sandiq.zip"
apple_check "$work/Sandiq.zip"
staple "$app"

echo "Packing"
# as collect.sh: the updater skips the first path component
COPYFILE_DISABLE=1 tar -czf "$work/update.tar.gz" -C "$work/app" Sandiq.app
COPYFILE_DISABLE=1 tar -czf "$work/cli.tar.gz" -C "$work/cli" "$(basename "$folder")"
# the same disk image (window, icons, link to Applications) with the signed app in it
hdiutil convert "$dmg" -format UDRW -o "$work/rw.dmg" -quiet
hdiutil resize -size "$(($(stat -f %z "$work/rw.dmg") / 1048576 + 64))m" "$work/rw.dmg"
hdiutil attach "$work/rw.dmg" -nobrowse -noautoopen -mountpoint "$mount" -quiet
[ -d "$mount/Sandiq.app" ] || die "no Sandiq.app in $(basename "$dmg")"
rm -rf "$mount/Sandiq.app"
ditto "$app" "$mount/Sandiq.app"
for _ in 1 2 3 4 5; do
  hdiutil detach "$mount" -quiet && break
  sleep 3
done
hdiutil convert "$work/rw.dmg" -format UDZO -imagekey zlib-level=9 -o "$work/new.dmg" -quiet
codesign "${seal[@]}" "$work/new.dmg"
apple_check "$work/new.dmg"
staple "$work/new.dmg"

echo "Checking what people will download"
mkdir "$work/check"
tar -xzf "$work/update.tar.gz" -C "$work/check"
hdiutil attach "$work/new.dmg" -nobrowse -noautoopen -readonly -mountpoint "$mount" -quiet
for copy in "$work/check/Sandiq.app" "$mount/Sandiq.app"; do
  codesign --verify --deep --strict "$copy"
  grep -q 'flags=.*runtime' <<<"$(codesign -dv "$copy" 2>&1)" || die "the hardened runtime is off"
  if $real; then
    spctl --assess --type execute --verbose=2 "$copy"
    xcrun stapler validate "$copy"
  fi
done
[ -e "$mount/Applications" ] || die "the disk image lost its link to Applications"
"$mount/Sandiq.app/Contents/MacOS/sandiq-cli" --version
hdiutil detach "$mount" -quiet
if $real; then
  xcrun stapler validate "$work/new.dmg"
  mv "$work/update.tar.gz" "$update"
  mv "$work/new.dmg" "$dmg"
  mv "$work/cli.tar.gz" "$cli"
  codesign -dvv "$app" 2>&1 | grep -E '^(Identifier|Authority|TeamIdentifier|Timestamp)='
fi
if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "signed=$real" >>"$GITHUB_OUTPUT"; fi
ls -la "$dist"
