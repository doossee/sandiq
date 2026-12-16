#!/usr/bin/env bash
# Uploads the Chrome Web Store package and submits it for review (Chrome Web
# Store API v2). The release workflow runs it after a release is published:
# Chrome then updates the extension by itself wherever it was installed from
# the store. Without the keys it says so and does nothing.
#
#   CWS_CLIENT_ID, CWS_CLIENT_SECRET, CWS_REFRESH_TOKEN   OAuth client and its refresh token
#   CWS_PUBLISHER_ID   the developer account (in the dashboard address, before the item ID)
#   CWS_EXTENSION_ID   the store item (default: Sandiq's)
#
# Usage: extension/scripts/cws-publish.sh sandiq-extension_<version>_chrome-web-store.zip
#        extension/scripts/cws-publish.sh --status   only check the keys: show the item's state
# Setup: extension/store/README.md, "Новые версии в магазин — сами".
set -euo pipefail

zip="${1:?usage: cws-publish.sh <…_chrome-web-store.zip> | --status}"
status_only=""
if [ "$zip" = "--status" ]; then
  status_only=1
elif [ ! -f "$zip" ]; then
  echo "Chrome Web Store: no file $zip" >&2
  exit 1
fi
: "${CWS_EXTENSION_ID:=kclejbiihamgljojkfmoghpddhgjkjke}"
for v in CWS_CLIENT_ID CWS_CLIENT_SECRET CWS_REFRESH_TOKEN CWS_PUBLISHER_ID; do
  if [ -z "${!v:-}" ]; then
    echo "Chrome Web Store: $v is not set, the new version is not uploaded (see extension/store/README.md)"
    # a check of the keys must say they are missing
    [ -n "$status_only" ] && exit 1
    exit 0
  fi
done

api="https://chromewebstore.googleapis.com"
item="publishers/$CWS_PUBLISHER_ID/items/$CWS_EXTENSION_ID"

# body to $out, HTTP status to stdout
out="$(mktemp)"
trap 'rm -f "$out"' EXIT
call() { curl -sS -o "$out" -w '%{http_code}' "$@"; }
fail() {
  # the API answers {"error": {"message": …}}, the token endpoint {"error": "…", "error_description": …}
  echo "Chrome Web Store: $1 (HTTP $2): $(jq -r 'if (.error | type) == "object" then .error.message else (.error_description // .error // .) end' "$out" 2>/dev/null)" >&2
  exit 1
}

code="$(call https://oauth2.googleapis.com/token \
  --data-urlencode "client_id=$CWS_CLIENT_ID" \
  --data-urlencode "client_secret=$CWS_CLIENT_SECRET" \
  --data-urlencode "refresh_token=$CWS_REFRESH_TOKEN" \
  --data-urlencode "grant_type=refresh_token")"
[ "$code" = 200 ] || fail "no access token (an expired refresh token? see the README)" "$code"
token="$(jq -r .access_token "$out")"
[ -n "${GITHUB_ACTIONS:-}" ] && echo "::add-mask::$token"
auth=(-H "Authorization: Bearer $token")

if [ -n "$status_only" ]; then
  code="$(call "$api/v2/$item:fetchStatus" "${auth[@]}")"
  [ "$code" = 200 ] || fail "the keys work, but the item is not reachable (publisher or extension ID?)" "$code"
  echo "Chrome Web Store: the keys work. The item:"
  jq . "$out"
  exit 0
fi

code="$(call -X POST "$api/upload/v2/$item:upload" "${auth[@]}" \
  -H "X-Goog-Upload-Protocol: raw" -H "X-Goog-Upload-File-Name: extension.zip" \
  --data-binary @"$zip")"
[ "$code" = 200 ] || fail "upload refused (is the previous version still in review?)" "$code"
state="$(jq -r '.uploadState // empty' "$out")"
version="$(jq -r '.crxVersion // empty' "$out")"
# a large upload is checked in the background: wait for it
for _ in $(seq 1 30); do
  [ "$state" = IN_PROGRESS ] || break
  sleep 2
  code="$(call "$api/v2/$item:fetchStatus" "${auth[@]}")"
  [ "$code" = 200 ] || fail "status unavailable" "$code"
  state="$(jq -r '.lastAsyncUploadState // empty' "$out")"
done
[ "$state" = SUCCEEDED ] || fail "upload ended as ${state:-unknown}" "$code"
echo "Chrome Web Store: version ${version:-?} uploaded"

code="$(call -X POST "$api/v2/$item:publish" "${auth[@]}" \
  -H "Content-Type: application/json" -d '{"publishType":"DEFAULT_PUBLISH"}')"
[ "$code" = 200 ] || fail "not submitted for review" "$code"
echo "Chrome Web Store: submitted for review ($(jq -r '.state // "ok"' "$out")); Chrome updates the store copies after approval"
