#!/bin/bash
# Makes the key that signs uploads to Google Play and puts it into the secrets
# of the GitHub repository. Run once, on your own computer. Needs openssl (macOS
# and Linux have it) and the GitHub command line tool, signed in: gh auth login.
#
# Google keeps the key the app itself is signed with. If this one is lost, ask
# for a new upload key in Play Console; nothing on phones changes.
set -euo pipefail
repo="${1:-doossee/sandiq}"
file="${2:-$HOME/sandiq-upload-key.p12}"
command -v gh >/dev/null || { echo "Нужна программа gh: https://cli.github.com" >&2; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "Сначала войдите: gh auth login" >&2; exit 1; }
if [ -e "$file" ] || gh secret list --repo "$repo" | grep -q '^ANDROID_KEYSTORE_BASE64'; then
  echo "Ключ уже есть (файл $file или секрет в $repo). Второй не нужен." >&2
  exit 1
fi
umask 077
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
password="$(openssl rand -hex 24)"
openssl req -x509 -newkey rsa:4096 -sha256 -days 10950 -nodes -subj "/CN=Sandiq upload" \
  -keyout "$tmp/key.pem" -out "$tmp/cert.pem" 2>/dev/null
PASS="$password" openssl pkcs12 -export -name upload -inkey "$tmp/key.pem" -in "$tmp/cert.pem" -passout env:PASS -out "$file"
openssl base64 -A -in "$file" | gh secret set ANDROID_KEYSTORE_BASE64 --repo "$repo"
printf '%s' "$password" | gh secret set ANDROID_KEYSTORE_PASSWORD --repo "$repo"
echo
echo "Готово: ключ в секретах $repo, копия в файле $file."
echo "Сохраните файл и его пароль в Sandiq (больше пароль нигде не показывается):"
echo "$password"
