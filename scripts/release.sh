#!/usr/bin/env bash
# Builds the macOS app at the version in Cargo.toml and uploads a draft GitHub release holding
# the DMG, the signed update and latest.json, which installed apps read to find the update.
set -euo pipefail

cd "$(dirname "$0")/.."

repo="hoangman1108/Wiretrace"
key="${TAURI_SIGNING_PRIVATE_KEY_PATH:-$HOME/.tauri/wiretrace.key}"
version="$(cargo metadata --no-deps --format-version 1 |
  jq -r '.packages[] | select(.name == "wiretrace-app") | .version')"
tag="v$version"

if [[ ! -f "$key" ]]; then
  echo "No update signing key at $key. Without it, installed apps reject the update." >&2
  exit 1
fi
git fetch --quiet origin master
if [[ -n "$(git status --porcelain)" || "$(git rev-parse HEAD)" != "$(git rev-parse origin/master)" ]]; then
  echo "Release from a clean checkout of origin/master." >&2
  exit 1
fi
if gh release view "$tag" --repo "$repo" >/dev/null 2>&1; then
  echo "Release $tag already exists. Raise the version in Cargo.toml." >&2
  exit 1
fi

# Keep this machine's paths out of the published binary.
export RUSTFLAGS="--remap-path-prefix=$PWD=/wiretrace --remap-path-prefix=$HOME=/home"
TAURI_SIGNING_PRIVATE_KEY="$(cat "$key")"
export TAURI_SIGNING_PRIVATE_KEY
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}"
(cd crates/app && cargo tauri build --bundles app,dmg --config tauri.release.conf.json)

bundle="target/release/bundle"
out="target/release/upload"
update="Wiretrace_${version}_aarch64.app.tar.gz"
mkdir -p "$out"
cp "$bundle/macos/Wiretrace.app.tar.gz" "$out/$update"
jq -n --arg version "$version" \
  --arg signature "$(cat "$bundle/macos/Wiretrace.app.tar.gz.sig")" \
  --arg url "https://github.com/$repo/releases/download/$tag/$update" \
  '{version: $version, platforms: {"darwin-aarch64": {signature: $signature, url: $url}}}' \
  >"$out/latest.json"

gh release create "$tag" --repo "$repo" --draft --target "$(git rev-parse HEAD)" \
  --title "Wiretrace $version" --generate-notes \
  "$bundle/dmg/Wiretrace_${version}_aarch64.dmg" "$out/$update" "$out/latest.json"
echo "Review the draft, then publish it: gh release edit $tag --repo $repo --draft=false --latest"
