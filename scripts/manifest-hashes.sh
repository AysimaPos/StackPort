#!/bin/sh
# Downloads every asset in src-tauri/resources/manifest.json (cached under ~/Library/Caches/stackport-manifest)
# and prints "<sha256>  <url>" for each, ready to paste into the manifest.
set -eu
DIR=$(cd "$(dirname "$0")/.." && pwd)
MANIFEST="$DIR/src-tauri/resources/manifest.json"
CACHE="${STACKPORT_HASH_CACHE:-$HOME/Library/Caches/stackport-manifest}"
mkdir -p "$CACHE"
python3 - "$MANIFEST" <<'PY' | while read -r url; do
import json, sys
def walk(node):
    if isinstance(node, dict):
        if "url" in node and "sha256" in node:
            print(node["url"])
        for value in node.values():
            walk(value)
    elif isinstance(node, list):
        for value in node:
            walk(value)
walk(json.load(open(sys.argv[1])))
PY
  file="$CACHE/$(basename "$url")"
  [ -s "$file" ] || curl -L --fail --retry 3 -A "Mozilla/5.0 (Macintosh) StackPort/0.1" -o "$file" "$url"
  printf '%s  %s\n' "$(shasum -a 256 "$file" | cut -d' ' -f1)" "$url"
done
