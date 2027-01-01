#!/bin/bash
# Кладёт ключи Apple в секреты репозитория — ими GitHub подписывает Sandiq для
# iPhone и Mac. Запускается на Mac владельца аккаунта Apple Developer:
#
#   scripts/release/apple-secrets.sh
#
# До запуска: ключ App Store Connect (AuthKey_….p8) скачан в «Загрузки».
# По дороге скрипт попросит выпустить сертификат «Developer ID Application».
# Ключи никуда, кроме секретов GitHub, не уходят и на экран не выводятся.
set -euo pipefail
repo="doossee/sandiq"
downloads="$HOME/Downloads"
home="$HOME/.sandiq-apple"
openssl=/usr/bin/openssl
say() { printf '\n%s\n' "$*"; }
fail() { printf '\nНе получилось: %s\n' "$*" >&2; exit 1; }
[ "$(uname -s)" = Darwin ] || fail "этот скрипт — для Mac"
umask 077
mkdir -p "$home"
chmod 700 "$home"

say "1. Ключ App Store Connect"
p8="$(ls -t "$downloads"/AuthKey_*.p8 "$home"/AuthKey_*.p8 2>/dev/null | head -1 || true)"
[ -n "$p8" ] || fail "в «Загрузках» нет файла AuthKey_….p8. Скачайте ключ: https://appstoreconnect.apple.com/access/integrations/api"
$openssl pkey -in "$p8" -noout 2>/dev/null || fail "$p8 — не ключ"
key_id="$(basename "$p8" .p8)"
key_id="${key_id#AuthKey_}"
# повторная загрузка файла даёт имя «AuthKey_ABC (1).p8»
key_id="${key_id%% *}"
echo "Нашёл ключ $key_id."
issuer=""
while ! [[ "$issuer" =~ ^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$ ]]; do
  printf 'Вставьте Issuer ID (на той же странице, над списком ключей) и нажмите Enter: '
  read -r issuer || fail "нет Issuer ID"
  issuer="$(printf %s "$issuer" | tr 'A-F' 'a-f' | tr -d '[:space:]')"
done

say "2. Сертификат для приложения на Mac"
[ -s "$home/developer-id.key" ] || $openssl genrsa -out "$home/developer-id.key" 2048 2>/dev/null
public="$($openssl pkey -in "$home/developer-id.key" -pubout)"
cert="$home/developer-id.pem"
find_cert() { # сертификат именно для этого ключа
  local file
  for file in "$downloads"/*.cer; do
    [ -f "$file" ] || continue
    $openssl x509 -inform DER -in "$file" -out "$cert.new" 2>/dev/null || continue
    if [ "$($openssl x509 -in "$cert.new" -noout -pubkey)" = "$public" ] &&
      grep -q "Developer ID Application" <<<"$($openssl x509 -in "$cert.new" -noout -subject)"; then
      mv "$cert.new" "$cert"
      return 0
    fi
  done
  rm -f "$cert.new"
  return 1
}
if [ ! -s "$cert" ] && ! find_cert; then
  request="$downloads/Sandiq.certSigningRequest"
  $openssl req -new -key "$home/developer-id.key" -subj "/CN=Sandiq Developer ID" -out "$request"
  echo "Сейчас откроется страница Apple. На ней:"
  echo "  • выберите «Developer ID Application», нажмите Continue;"
  echo "  • если спросит, оставьте «G2 Sub-CA»;"
  echo "  • Choose File → «Загрузки» → Sandiq.certSigningRequest → Continue → Download."
  open "https://developer.apple.com/account/resources/certificates/add"
  until find_cert; do
    printf 'Когда файл .cer скачается, нажмите Enter: '
    read -r _ || fail "нет сертификата"
  done
  rm -f "$request"
fi
echo "Сертификат на месте."

say "3. Секреты GitHub"
if command -v gh >/dev/null 2>&1 && gh auth status -h github.com >/dev/null 2>&1; then
  put() { gh secret set "$1" -R "$repo"; }
else
  page="https://github.com/$repo/settings/secrets/actions/new"
  echo "Для каждого секрета откроется страница GitHub: имя напечатано здесь, значение уже"
  echo "скопировано — вставьте его в поле Secret (⌘V) и нажмите Add secret."
  put() {
    pbcopy
    printf '\nИмя: %s\n' "$1"
    open "$page"
    printf 'Добавили? Нажмите Enter: '
    read -r _ </dev/tty
    printf '' | pbcopy
  }
fi
printf %s "$key_id" | put ASC_KEY_ID
printf %s "$issuer" | put ASC_ISSUER_ID
put ASC_KEY_P8 <"$p8"
cat "$home/developer-id.key" "$cert" | put APPLE_DEVELOPER_ID

say "Готово. Сохраните в Sandiq вложениями файл $p8 и папку $home, затем удалите их с диска."
