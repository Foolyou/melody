import os
from pathlib import Path
import subprocess
import sys
import tempfile

project = Path("ios/Melody.xcodeproj/project.pbxproj")
source = project.read_text()
tool = "ios/ci_scripts/configure_signing.py"
bundle, team = "org.example.melody", "EXAMPLE123"
with tempfile.TemporaryDirectory() as directory:
    copy = Path(directory) / project
    copy.parent.mkdir(parents=True)
    for cloud, product, owner, valid in [
        ("TRUE", bundle, team, True),
        ("", bundle, team, False),
        ("TRUE", "", team, False),
        ("TRUE", bundle, "", False),
        ("TRUE", bundle + ";", team, False),
        ("TRUE", bundle, team + "\n", False),
    ]:
        copy.write_text(source)
        env = dict(os.environ, CI_XCODE_CLOUD=cloud, CI_PRIMARY_REPOSITORY_PATH=directory,
                   CI_BUNDLE_ID=product, CI_TEAM_ID=owner)
        result = subprocess.run([sys.executable, tool], env=env, capture_output=True, text=True)
        assert (result.returncode == 0) == valid
        assert all(value not in result.stdout + result.stderr for value in (bundle, team))
        updated = copy.read_text()
        if valid:
            assert updated.count(f"PRODUCT_BUNDLE_IDENTIFIER = {bundle};") == 2
            assert updated.count(f"DEVELOPMENT_TEAM = {team};") == 2
            assert updated.count("PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios.tests;") == 2
            assert updated.count("PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios.uitests;") == 2
            if sys.platform == "darwin":
                subprocess.run(["plutil", "-lint", "-s", copy], check=True)
        else:
            assert updated == source
assert project.read_text() == source
print("Verified isolated signing configuration")
