import os
from pathlib import Path
import subprocess
import sys
import tempfile

project = Path("ios/Melody.xcodeproj/project.pbxproj")
source = project.read_text()
tool = "ios/ci_scripts/configure_signing.py"
bundle = "org.example.melody"
with tempfile.TemporaryDirectory() as directory:
    copy = Path(directory) / project
    copy.parent.mkdir(parents=True)
    for cloud, product, valid in [
        ("TRUE", bundle, True),
        ("true", "org.example.melody.ios", True),
        ("", bundle, False),
        ("TRUE", "", False),
        ("TRUE", bundle + ";", False),
        ("TRUE", bundle + "\n", False),
    ]:
        copy.write_text(source)
        env = dict(os.environ, CI_XCODE_CLOUD=cloud, CI_PRIMARY_REPOSITORY_PATH=directory, CI_BUNDLE_ID=product)
        env.pop("CI_TEAM_ID", None)
        result = subprocess.run([sys.executable, tool], env=env, capture_output=True, text=True)
        assert (result.returncode == 0) == valid
        assert bundle not in result.stdout + result.stderr
        updated = copy.read_text()
        if valid:
            assert updated.count(f"PRODUCT_BUNDLE_IDENTIFIER = {product};") == 4
            assert updated.count("PRODUCT_BUNDLE_IDENTIFIER = app.melody.mac.tests;") == 2
            assert "DEVELOPMENT_TEAM =" not in updated
            assert updated.count("PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios.tests;") == 2
            assert updated.count("PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios.uitests;") == 2
            if sys.platform == "darwin":
                subprocess.run(["plutil", "-lint", "-s", copy], check=True)
        else:
            assert updated == source
assert project.read_text() == source
print("Verified isolated signing configuration")
