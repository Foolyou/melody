import json
from pathlib import Path
import sys

bundle, fixture = map(Path, sys.argv[1:])
blocked = [v.encode() for v in json.loads(fixture.read_text()).values()]
blocked.extend([b"--fixture", b"BEGIN PRIVATE KEY", b"BEGIN EC PRIVATE KEY", b"BEGIN RSA PRIVATE KEY"])
for path in bundle.rglob("*"):
    if path.is_symlink() or path.suffix in (".key", ".p12", ".p8", ".mobileprovision", ".sqlite", ".log"):
        raise ValueError("Unexpected file in app")
    if path.is_file():
        raw = path.read_bytes()
        if any(value in raw for value in blocked):
            raise ValueError("Found test or key material in app")
