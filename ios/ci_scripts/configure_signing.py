import os
from pathlib import Path
import re


def configure(project, bundle):
    if not re.fullmatch(r"[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)+", bundle):
        raise SystemExit("Invalid Xcode Cloud product identifier")
    source = project.read_text()
    default = "PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios;"
    if source.count(default) != 2 or "DEVELOPMENT_TEAM =" in source:
        raise SystemExit("Unexpected signing settings in Melody project")
    project.write_text(source.replace(default, f"PRODUCT_BUNDLE_IDENTIFIER = {bundle};"))


if __name__ == "__main__":
    if os.environ.get("CI_XCODE_CLOUD", "").lower() != "true":
        raise SystemExit("Signing settings apply only in Xcode Cloud")
    root = Path(os.environ["CI_PRIMARY_REPOSITORY_PATH"])
    configure(root / "ios/Melody.xcodeproj/project.pbxproj", os.environ["CI_BUNDLE_ID"])
