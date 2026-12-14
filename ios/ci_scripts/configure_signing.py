import os
from pathlib import Path
import re


def configure(project, bundle, team):
    if not re.fullmatch(r"[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)+", bundle):
        raise SystemExit("Invalid Xcode Cloud product identifier")
    if not re.fullmatch(r"[A-Z0-9]{10}", team):
        raise SystemExit("Invalid Xcode Cloud signing team")
    source = project.read_text()
    default = "PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios;"
    if source.count(default) != 2 or "DEVELOPMENT_TEAM =" in source:
        raise SystemExit("Unexpected signing settings in Melody project")
    settings = f"PRODUCT_BUNDLE_IDENTIFIER = {bundle};\n\t\t\t\tDEVELOPMENT_TEAM = {team};"
    project.write_text(source.replace(default, settings))


if __name__ == "__main__":
    if os.environ.get("CI_XCODE_CLOUD", "").lower() != "true":
        raise SystemExit("Signing settings apply only in Xcode Cloud")
    root = Path(os.environ["CI_PRIMARY_REPOSITORY_PATH"])
    configure(root / "ios/Melody.xcodeproj/project.pbxproj", os.environ["CI_BUNDLE_ID"], os.environ["CI_TEAM_ID"])
