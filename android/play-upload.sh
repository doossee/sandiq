#!/bin/bash
# Sends a signed bundle to the internal testing track of Google Play.
#   PLAY_SERVICE_ACCOUNT_JSON='{…}' play-upload.sh app.aab
# Only curl, jq and openssl: the key is not given to anyone else's code.
set -euo pipefail
bundle="$1"
package=app.sandiq
track=internal
api="https://androidpublisher.googleapis.com"

field() { jq -er "$1" <<<"$PLAY_SERVICE_ACCOUNT_JSON"; }
b64() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

now="$(date +%s)"
claims="$(jq -nc --arg iss "$(field .client_email)" --argjson now "$now" \
  '{iss:$iss, scope:"https://www.googleapis.com/auth/androidpublisher", aud:"https://oauth2.googleapis.com/token", iat:$now, exp:($now+900)}')"
unsigned="$(printf '{"alg":"RS256","typ":"JWT"}' | b64).$(printf '%s' "$claims" | b64)"
signature="$(printf '%s' "$unsigned" | openssl dgst -sha256 -sign <(field .private_key) -binary | b64)"
token="$(curl -fsS https://oauth2.googleapis.com/token --data-urlencode "grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer" \
  --data-urlencode "assertion=$unsigned.$signature" | jq -er .access_token)"
echo "::add-mask::$token"

# method, address, more curl arguments; the answer goes to $answer, an error stops the script
call() {
  local method="$1" url="$2" code
  shift 2
  code="$(curl -sS -o answer.json -w '%{http_code}' -X "$method" -H @<(printf 'Authorization: Bearer %s' "$token") "$@" "$url")"
  answer="$(cat answer.json)"
  rm -f answer.json
  [ "$code" -lt 300 ]
}
stop() {
  echo "::error::Google Play: $(jq -r '.error.message // .' <<<"$answer")"
  exit 1
}

base="$api/androidpublisher/v3/applications/$package/edits"
call POST "$base" -H 'Content-Type: application/json' -d '{}' || stop
edit="$(jq -er .id <<<"$answer")"
call POST "$api/upload/androidpublisher/v3/applications/$package/edits/$edit/bundles?uploadType=media" \
  -H 'Content-Type: application/octet-stream' --data-binary "@$bundle" || stop
version="$(jq -er .versionCode <<<"$answer")"

release() {
  call PUT "$base/$edit/tracks/$track" -H 'Content-Type: application/json' \
    -d "$(jq -nc --arg track "$track" --arg v "$version" --arg status "$1" '{track:$track, releases:[{status:$status, versionCodes:[$v]}]}')" &&
    call POST "$base/$edit:commit"
}
if release completed; then
  echo "Сборка $version доступна тестировщикам."
elif grep -qi 'draft app' <<<"$answer"; then
  # until the first release is rolled out by hand Google takes drafts only
  release draft || stop
  echo "::warning::Сборка $version загружена черновиком: выпустите её в Play Console › Internal testing."
else
  stop
fi
