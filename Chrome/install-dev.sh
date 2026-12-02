#!/bin/zsh
set -euo pipefail

anna_root=${0:A:h:h}
anna_app=${1:-"$anna_root/.build/safari-local/Build/Products/Debug/Anna.app"}
anna_app=${anna_app:A}
anna_host="$anna_app/Contents/Helpers/anna-chrome-host"
anna_extension="$anna_root/.build/chrome-extension"

if [[ ! -x "$anna_host" ]]; then
    print -u2 "Build Anna first. Chrome host missing: $anna_host"
    exit 1
fi

mkdir -p "$anna_extension"
cp "$anna_root/Chrome/manifest.json" "$anna_root/Chrome/background.js" "$anna_extension"
sed 's/browser\.runtime/chrome.runtime/g' "$anna_root/Safari/picker.js" > "$anna_extension/picker.js"

python3 - "$anna_host" "$anna_extension" <<'PY'
import base64
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

host, extension = sys.argv[1:]
key = json.loads((Path(extension) / "manifest.json").read_text())["key"]
extension_id = hashlib.sha256(base64.b64decode(key)).hexdigest()[:32].translate(
    str.maketrans("0123456789abcdef", "abcdefghijklmnop")
)
name = "com.r13v.anna.chrome"
directory = Path.home() / "Library/Application Support/Google/Chrome/NativeMessagingHosts"
directory.mkdir(parents=True, exist_ok=True)
destination = directory / (name + ".json")
cws_extension_id = "ebljpjpjbodhhiecphcbddfcoaddlhjj"
manifest = {
    "name": name, "description": "Anna Chrome companion", "path": host, "type": "stdio",
    "allowed_origins": [
        f"chrome-extension://{extension_id}/",
        f"chrome-extension://{cws_extension_id}/",
    ],
}
with tempfile.NamedTemporaryFile(mode="w", dir=directory, delete=False) as file:
    json.dump(manifest, file, indent=2)
    file.write("\n")
os.replace(file.name, destination)
print(f"Chrome extension ID: {extension_id}")
print(f"Load unpacked: {extension}")
PY
