import json
from pathlib import Path
import shutil
import sys

source, out = map(Path, sys.argv[1:3])
allowed = {
    "light": {"01-pairing", "02-inbox", "03-pending", "04-approval", "05-bots"},
    "pairing": {"01-pairing"},
    "dark": {"09-ios-dark"},
    "MelodyMac": {"06-mac-approval", "07-mac-pairing", "08-mac-dark"},
}[sys.argv[3]]
for test in json.loads((source / "manifest.json").read_text()):
    for entry in test.get("attachments", []):
        name = entry["suggestedHumanReadableName"]
        for allowed_name in sorted(allowed):
            if not name.startswith(allowed_name):
                continue
            screenshot = source / Path(entry["exportedFileName"]).name
            if screenshot.read_bytes()[:8] != b"\x89PNG\r\n\x1a\n":
                raise ValueError("Expected a PNG screenshot")
            shutil.copyfile(screenshot, out / (allowed_name + ".png"))
            allowed.remove(allowed_name)
if allowed:
    raise ValueError("Missing expected screenshots: " + ", ".join(sorted(allowed)))
