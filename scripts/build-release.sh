#!/bin/bash
# Builds the app and the DMG that are handed to other people (`pnpm dmg`).
#
# Two things differ from a plain `tauri build`:
#
# - Rust writes the path of every source file into the program for its panic messages, and for the
#   dependencies that is a path inside the home folder: the name of the person who built it would
#   be readable in every copy. The paths are shortened, and the result is checked.
# - The bundle is sealed with an ad-hoc signature. Without the seal macOS calls a downloaded copy
#   damaged and offers no way to open it. It is not a Developer ID: the first start still has to be
#   allowed in System Settings.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo_home="${CARGO_HOME:-$HOME/.cargo}"
separator=$'\x1f'
flags="--remap-path-prefix=$HOME=/home"
flags+="${separator}--remap-path-prefix=$cargo_home=/cargo"
flags+="${separator}--remap-path-prefix=$PWD=/stackport"
export CARGO_ENCODED_RUSTFLAGS="$flags"
# The C code some dependencies compile puts its own paths in.
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME=/home"

pnpm tauri build

app="src-tauri/target/release/bundle/macos/StackPort.app"
identifier="$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")"
# 4 KB pages: macOS 26.5 and later can kill a large program that was signed with 16 KB ones.
codesign --force --sign - --pagesize 4096 --identifier "$identifier" "$app"
codesign --verify --deep --strict "$app"

if grep -rqaF "$HOME" "$app"; then
  echo "error: the app contains the path of this home folder" >&2
  exit 1
fi

bash scripts/make-dmg.sh
