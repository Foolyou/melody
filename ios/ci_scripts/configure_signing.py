import os
import re
from pathlib import Path


def configure(project, bundle):
    if not re.fullmatch(r"[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+", bundle):
        raise ValueError("Invalid Xcode Cloud product identifier")
    text = project.read_text(encoding="utf-8")
    default = "PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios;"
    if text.count(default) != 2 or "DEVELOPMENT_TEAM =" in text:
        raise ValueError("Unexpected signing settings")
    updated = text.replace(default, f"PRODUCT_BUNDLE_IDENTIFIER = {bundle};")
    updated = updated.replace("app.melody.ios.uitests;", f"{bundle}.uitests;")
    project.write_text(updated, encoding="utf-8")


if __name__ == "__main__":
    if os.environ.get("CI_XCODE_CLOUD", "").lower() != "true":
        raise SystemExit("Only enabled in Xcode Cloud")
    root = Path(os.environ["CI_PRIMARY_REPOSITORY_PATH"])
    configure(root / "ios/Melody.xcodeproj/project.pbxproj", os.environ["CI_BUNDLE_ID"])
