#!/usr/bin/env bash
# Checks a built sandiq end to end the way a server uses it: a database,
# an environment, a sealed file, and `sandiq run --file` with only the key.
# Usage: scripts/release/smoke-cli.sh <path to sandiq>
set -euo pipefail
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export SANDIQ_HOME="$work/home" SANDIQ_NO_AGENT=1
pw="smoke test horse battery staple tavern"
printf '%s\n%s\n' "$pw" "$pw" | "$bin" --password-stdin init >/dev/null
echo "$pw" | "$bin" --password-stdin env set app/prod 'GREETING=hello world' >/dev/null
(cd "$work" && echo "$pw" | "$bin" --password-stdin env seal app/prod >/dev/null)
key="$(echo "$pw" | "$bin" --password-stdin env key app/prod)"
got="$(cd / && env -i PATH="$PATH" SANDIQ_KEY="$key" "$bin" run --file "$work/app-prod.kdbx" -- sh -c 'echo "$GREETING"')"
[ "$got" = "hello world" ] || { echo "smoke: got '$got'"; exit 1; }
echo "smoke: ok ($("$bin" --version))"
