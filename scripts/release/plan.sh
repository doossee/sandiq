#!/usr/bin/env bash
# Decides what this run of the release workflow does (written to $GITHUB_OUTPUT):
#   build=true|false   build the platforms at all
#   tag=v<version>     publish this release at the end (empty: a test build)
#
#   push of a tag v*                 → build, release that tag (created on github.com)
#   push to main, version not tagged → build, release v<version> (tag made at the end)
#   push to main, version tagged     → nothing to do
#   release/** branch, Run workflow  → test build, no release
# Every file that carries the version must agree, or the run stops.
# Usage: scripts/release/plan.sh   (needs GH_TOKEN, GITHUB_REF, GITHUB_REPOSITORY)
set -euo pipefail
cd "$(dirname "$0")/../.."
json_version() { sed -n 's/^ *"version": "\([^"]*\)".*/\1/p' "$1" | head -1; }
version="$(json_version app/src-tauri/tauri.conf.json)"
declare -A others=(
  [Cargo.toml]="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)"
  [app/src-tauri/Cargo.toml]="$(sed -n 's/^version = "\([^"]*\)"/\1/p' app/src-tauri/Cargo.toml | head -1)"
  [app/package.json]="$(json_version app/package.json)"
  [extension/package.json]="$(json_version extension/package.json)"
  [extension/static/manifest.json]="$(json_version extension/static/manifest.json)"
)
for f in "${!others[@]}"; do
  if [ "${others[$f]}" != "$version" ]; then
    echo "::error::$f says ${others[$f]}, tauri.conf.json says $version: bump every version file"
    exit 1
  fi
done

build=true
tag=""
case "$GITHUB_REF" in
  refs/tags/v*)
    tag="${GITHUB_REF#refs/tags/}"
    ;;
  refs/heads/main)
    # an API error stops the run here: never guess that a version is unreleased
    n="$(gh api "repos/$GITHUB_REPOSITORY/git/matching-refs/tags/v$version" \
      --jq "map(select(.ref == \"refs/tags/v$version\")) | length")"
    if [ "$n" = "0" ]; then
      tag="v$version"
      echo "::notice::v$version is not released yet: building and publishing it"
    else
      build=false
      echo "::notice::v$version is already released: nothing to build"
    fi
    ;;
esac
echo "build=$build"
echo "tag=$tag"
