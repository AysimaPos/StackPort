#!/bin/sh
# Verifies the local toolchain required to build StackPort. Exit 1 on any missing tool.
set -u
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
fail=0
check() { if command -v "$1" >/dev/null 2>&1; then printf '%-8s %s\n' "$1" "$($1 --version 2>&1 | head -1)"; else printf '%-8s MISSING\n' "$1"; fail=1; fi; }
check rustc; check cargo; check node; check pnpm; check clang; check make; check perl
[ -d /Library/Developer/CommandLineTools ] || { echo "Xcode Command Line Tools MISSING (xcode-select --install)"; fail=1; }
exit $fail
