#!/usr/bin/env bash
# Packs the Anna Chrome extension for Chrome Web Store upload (strips dev "key", adds icons & patched picker.js).
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
VERSION=$(awk -F'"' '/"version"/{print $4; exit}' "$ROOT/Chrome/manifest.json")
STAGE="$ROOT/.build/cws-stage"
OUT="$ROOT/.build/anna-chrome-extension-${VERSION}.zip"

rm -rf "$STAGE" "$OUT"
mkdir -p "$STAGE/icons"

python3 - "$ROOT/Chrome/manifest.json" "$STAGE/manifest.json" <<'PY'
import json, pathlib, sys
src, dst = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
manifest = json.loads(src.read_text(encoding="utf-8"))
manifest.pop("key", None)
manifest["icons"] = {
    "16": "icons/icon-16.png",
    "48": "icons/icon-48.png",
    "128": "icons/icon-128.png",
}
dst.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
PY

cp "$ROOT/Chrome/background.js" "$STAGE/background.js"
cp "$ROOT/Chrome/icons/icon-16.png" "$ROOT/Chrome/icons/icon-48.png" "$ROOT/Chrome/icons/icon-128.png" "$STAGE/icons/"
sed 's/browser\.runtime/chrome.runtime/g' "$ROOT/Safari/picker.js" > "$STAGE/picker.js"

(cd "$STAGE" && zip -q -r "$OUT" .)
echo "Packed Chrome Web Store zip: $OUT"
