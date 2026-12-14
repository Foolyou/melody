import os
from pathlib import Path
import re


def configure(project, bundle):
    if not re.fullmatch(r"[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)+", bundle):
        raise SystemExit("Invalid Xcode Cloud product identifier")
    source = project.read_text()
    defaults = ["PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios;", "PRODUCT_BUNDLE_IDENTIFIER = app.melody.mac;"]
    if any(source.count(key) != 2 for key in defaults) or "DEVELOPMENT_TEAM =" in source:
        raise SystemExit("Unexpected signing settings in Melody project")
    pattern = "|".join(map(re.escape, defaults))
    project.write_text(re.sub(pattern, f"PRODUCT_BUNDLE_IDENTIFIER = {bundle};", source))


if __name__ == "__main__":
    if os.environ.get("CI_XCODE_CLOUD", "").lower() != "true":
        raise SystemExit("Signing settings apply only in Xcode Cloud")
    root = Path(os.environ["CI_PRIMARY_REPOSITORY_PATH"])
    configure(root / "ios/Melody.xcodeproj/project.pbxproj", os.environ["CI_BUNDLE_ID"])
