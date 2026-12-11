#!/usr/bin/env bash
# Packs extension/dist (build it first: npm run build) into two zips in OUTDIR:
#
#   sandiq-extension_<version>.zip                   load it by hand; keeps the fixed ID
#   sandiq-extension_<version>_chrome-web-store.zip  upload to the Chrome Web Store: the
#                                                    same files without the manifest "key",
#                                                    which the store refuses (it gives the
#                                                    item an ID of its own)
#
#   scripts/package.sh OUTDIR
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
dist="$root/dist"
mkdir -p "${1:?usage: scripts/package.sh OUTDIR}"
out=$(cd "$1" && pwd)
if [ ! -f "$dist/manifest.json" ]; then
  echo "no dist/manifest.json: run npm run build first" >&2
  exit 1
fi
version=$(node -p 'require(process.argv[1]).version' "$dist/manifest.json")
plain="$out/sandiq-extension_${version}.zip"
store="$out/sandiq-extension_${version}_chrome-web-store.zip"

rm -f -- "$plain" "$store"
(cd "$dist" && zip -q -r -X "$plain" .)

# the store copy: the same zip with manifest.json replaced by one without "key"
tmp=$(mktemp -d)
node -e '
  const fs = require("fs");
  const [from, to] = process.argv.slice(1);
  const m = JSON.parse(fs.readFileSync(from, "utf8"));
  delete m.key;
  fs.writeFileSync(to, JSON.stringify(m, null, 2) + "\n");
' "$dist/manifest.json" "$tmp/manifest.json"
cp "$plain" "$store"
(cd "$tmp" && zip -q -X "$store" manifest.json)
rm -f -- "$tmp/manifest.json"
rmdir -- "$tmp"

# both must hold the same files, and only the store one must lack the key
unzip -p "$plain" manifest.json | grep -q '"key"' || { echo "the plain zip lost its key" >&2; exit 1; }
if unzip -p "$store" manifest.json | grep -q '"key"'; then
  echo "the store zip still has a key" >&2
  exit 1
fi
if [ "$(unzip -Z1 "$plain" | sort)" != "$(unzip -Z1 "$store" | sort)" ]; then
  echo "the zips hold different files" >&2
  exit 1
fi
echo "$plain"
echo "$store"
