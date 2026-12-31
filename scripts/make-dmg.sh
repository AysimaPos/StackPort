#!/bin/bash
# Packs the built app into the DMG installer.
#
#   pnpm dmg                          builds and signs the app (build-release.sh), then runs this
#   scripts/make-dmg.sh background    redraws src-tauri/dmg/background.png after a design change
#
# Tauri's own bundler lets Finder arrange the window through AppleScript and hopes that Finder
# saves it in time. It does not always: the icon positions arrive, the background and the icon
# size do not, and the build still succeeds. scripts/dmg writes the window layout itself.
set -euo pipefail
cd "$(dirname "$0")/.."
tool="$(mktemp -d)"
trap 'rm -rf "$tool"' EXIT
# The one warning is about reading an alias record, which has no replacement.
swiftc -suppress-warnings -o "$tool/make-dmg" scripts/dmg/*.swift
"$tool/make-dmg" "$@"
