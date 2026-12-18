import json
import plistlib
import re
import subprocess
import sys
import tempfile
from pathlib import Path
from xml.etree import ElementTree

root = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(root / "ci_scripts"))
from configure_signing import configure
from test_results import verified


def require(value, message):
    if not value:
        raise SystemExit(message)


complete = {"passedTests": 3, "failedTests": 0, "skippedTests": 0}
require(verified(complete), "Valid simulator results rejected")
require(verified({**complete, "totalTestCount": 3}), "Complete simulator run rejected")
for change in (
    {"passedTests": 0}, {"passedTests": 1}, {"passedTests": 2}, {"passedTests": True}, {"failedTests": False}, {"skippedTests": 1},
    {"failedTests": 1}, {"expectedFailures": 1}, {"testFailures": [{}]}, {"totalTestCount": 4},
):
    require(not verified({**complete, **change}), "Incomplete simulator results accepted")
require(not verified({}) and not verified(None), "Missing simulator results accepted")

xcode = root / "Melody.xcodeproj"
project = (xcode / "project.pbxproj").read_text(encoding="utf-8")
scheme = ElementTree.parse(xcode / "xcshareddata/xcschemes/Melody.xcscheme")
for item in scheme.findall(".//BuildableReference"):
    identifier = item.attrib["BlueprintIdentifier"]
    require(f"{identifier} = {{\n\t\t\tisa = PBXNativeTarget;" in project, "Unknown scheme target")
tests = scheme.find("./TestAction[@buildConfiguration='Debug']")
require(tests is not None, "Missing Debug test action")
enabled = tests.findall("./Testables/TestableReference[@skipped='NO']/BuildableReference")
require(any(item.get("BuildableName") == "MelodyUITests.xctest" for item in enabled), "UI tests disabled")
if sys.platform != "win32":
    for script in ("ci_post_clone.sh", "ci_post_xcodebuild.sh"):
        require((root / "ci_scripts" / script).stat().st_mode & 0o100, "Xcode Cloud hook not executable")
require("CODE_SIGN_STYLE = Automatic;" in project, "Unexpected signing mode")
require("DEVELOPMENT_TEAM" not in project, "Team settings must stay outside the project")
require(not re.search(r"PROVISIONING_PROFILE|CODE_SIGN_IDENTITY", project), "Signing override detected")
require(project.count("PRODUCT_BUNDLE_IDENTIFIER = app.melody.ios.uitests;") == 2, "Missing UI test ID")
with tempfile.TemporaryDirectory() as directory:
    log = Path(directory) / "xcode.log"
    fixture = (
        b"PhaseScriptExecution Build /private/example\nSwiftCompile synthetic\nTest Suite 'Example'\n"
        b"Test Case '-[MelodyUITests.MelodyUITests testInvitationSurvivesSwitchAndClearsOnExit]' started.\n"
        b"Test Case '-[MelodyUITests.MelodyUITests testServerConstraintKeepsInvitationSeparate]' started.\n"
        b"Test Case '-[MelodyUITests.MelodyUITests testRelaunchLocksVaultAndClearsInvitation]' started.\n"
    )
    progress = subprocess.run(
        [sys.executable, str(root / "Scripts/progress.py"), str(log)],
        input=fixture, capture_output=True, check=True,
    )
    require(log.read_bytes() == fixture, "Incomplete build log")
    require(not progress.stderr and b"Running iPhone tests" in progress.stdout, "No test progress")
    require(b"Checking invitation after app switch" in progress.stdout, "No switching test progress")
    require(b"Checking optional server address" in progress.stdout, "No address test progress")
    require(b"Checking locked relaunch" in progress.stdout, "No relaunch test progress")
    require(not re.search(rb"example|synthetic|MelodyUITests", progress.stdout, re.I), "Build data in public progress")
    temporary = Path(directory) / "project.pbxproj"
    temporary.write_text(project, encoding="utf-8")
    for invalid in ("", "example", "org.example;extra", "org..app", "org.example\n"):
        try:
            configure(temporary, invalid)
        except ValueError:
            continue
        raise SystemExit("Invalid bundle ID accepted")
    configure(temporary, "org.example.ios")
    updated = temporary.read_text(encoding="utf-8")
    require(updated.count("PRODUCT_BUNDLE_IDENTIFIER = org.example.ios;") == 2, "Cloud ID mismatch")
    require(updated.count("PRODUCT_BUNDLE_IDENTIFIER = org.example.ios.uitests;") == 2, "Test ID mismatch")
privacy = plistlib.loads((root / "Melody/PrivacyInfo.xcprivacy").read_bytes())
require(privacy["NSPrivacyTracking"] is False, "Unexpected tracking")
catalog = root / "Melody/Assets.xcassets/AppIcon.appiconset/Contents.json"
require(json.loads(catalog.read_text())["images"][0]["size"] == "1024x1024", "Missing app icon")
note = root.parent / "apps/melody/assets/Note.png"
require(note.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"), "Missing or invalid privacy screen image")
for path, phase in (
    ("../apps/melody/assets/Note.png", "PBXResourcesBuildPhase"),
    ("PrivacyInfo.xcprivacy", "PBXResourcesBuildPhase"),
    ("Assets.xcassets", "PBXResourcesBuildPhase"),
    ("ClientLifetime.swift", "PBXSourcesBuildPhase"),
    ("InvitationCamera.swift", "PBXSourcesBuildPhase"),
    ("MelodyUITests.swift", "PBXSourcesBuildPhase"),
):
    reference = re.search(r'(\w+) = \{ isa = PBXFileReference;[^\n]*path = "' + re.escape(path) + r'";', project)
    require(reference, f"Project reference missing for {path}")
    entry = re.search(r"(\w+) = \{ isa = PBXBuildFile; fileRef = " + reference[1] + r";", project)
    require(entry and re.search(r"isa = " + phase + r";[^}]*files = \([^)]*\b" + entry[1] + r"\b", project),
            f"Build phase missing for {path}")
    if path != "../apps/melody/assets/Note.png":
        directory = "MelodyUITests" if path == "MelodyUITests.swift" else "Melody"
        require((root / directory / path).exists(), f"Missing input {path}")
print("Checked scheme, simulator tests, signing isolation, privacy manifest, assets, build phases and progress")
