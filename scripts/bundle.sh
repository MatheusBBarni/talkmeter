#!/bin/bash
# Builds Talkmeter and packs it as target/Talkmeter.app, or in CARGO_TARGET_DIR
# when it is set.
#
#   scripts/bundle.sh             debug build
#   scripts/bundle.sh --release   release build
#
# The app gets an ad hoc signature, which needs no certificate.
# macOS then sees every build as a new app and may ask for the Accessibility
# permission again. To avoid that, sign with a certificate you already have:
# put its SHA-1 hash, from `security find-identity -v -p codesigning`, in
# TALKMETER_SIGN_IDENTITY or in a file called signing.local at the root of the
# repository. Git ignores that file.

set -euo pipefail
cd "$(dirname "$0")/.."

profile=debug
cargo_args=(build --bin talkmeter -j "${TALKMETER_JOBS:-4}")
case "${1:-}" in
  "") ;;
  --release) profile=release; cargo_args+=(--release) ;;
  *) echo "usage: scripts/bundle.sh [--release]" >&2; exit 2 ;;
esac

identity="${TALKMETER_SIGN_IDENTITY:-}"
if [[ -z "$identity" && -f signing.local ]]; then
  identity="$(tr -d '[:space:]' < signing.local)"
fi
if [[ -n "$identity" && ! "$identity" =~ ^[0-9A-Fa-f]{40}$ ]]; then
  echo "The signing identity must be the 40-character SHA-1 hash of the certificate." >&2
  exit 1
fi

cargo "${cargo_args[@]}"

target="${CARGO_TARGET_DIR:-target}"
app="$target/Talkmeter.app"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$target/$profile/talkmeter" "$app/Contents/MacOS/talkmeter"
cp resources/Talkmeter.icns "$app/Contents/Resources/Talkmeter.icns"
cp resources/Info.plist "$app/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"

if [[ -n "$identity" ]]; then
  # codesign can print the certificate name when it fails, so its output stays hidden.
  if ! codesign --force --timestamp=none --sign "$identity" "$app" >/dev/null 2>&1; then
    echo "Could not sign with the configured identity. Check signing.local." >&2
    exit 1
  fi
  signature="your certificate"
else
  codesign --force --sign - "$app"
  signature="an ad hoc signature"
fi

codesign --verify --strict "$app"
echo "Built $app ($profile) with $signature."
