import json
import pathlib
import re
import sys

log = pathlib.Path(sys.argv[1]).read_text(errors="replace")
raw = pathlib.Path(sys.argv[2]).read_text(errors="replace")
if raw.strip():
    try:
        stats = json.loads(raw)
        for key in ("passedTests", "failedTests", "skippedTests", "totalTestCount"):
            if type(stats.get(key)) is int:
                print(key, stats[key])
    except ValueError:
        print("No readable test summary")
folders = ("MelodyMacTests",) if sys.argv[3:] == ["MelodyMac"] else ("MelodyTests", "MelodyUITests")
sources = [p for folder in folders for p in (pathlib.Path("ios") / folder).glob("*.swift")]
for source in sources:
    for name in re.findall(r"func (test\w+)\(", source.read_text()):
        matches = [line for line in log.splitlines() if name in line and ("Test Case" in line or "error:" in line)]
        state = "passed" if any("passed" in line for line in matches) else "failed" if any("failed" in line or "error:" in line for line in matches) else "incomplete"
        print(source.name, name, state)
evidence = log + "\n" + raw
for source in sources:
    for line in sorted(set(re.findall(re.escape(source.name) + r":(\d{1,5})", evidence))):
        print("Source location:", source.name, line)
if sys.argv[3:] == ["MelodyMac"]:
    for page, width in sorted(set(re.findall(r"(06-mac-approval|07-mac-pairing|08-mac-dark) width (\d{1,5})\b", evidence))):
        print("Mac window width:", page, width)
    for page, color, count in sorted(set(re.findall(r"(06-mac-approval|08-mac-dark) (ink|fill) (\d{1,6})\b", evidence))):
        print("Mac approval pixels:", page, color, count)
else:
    for status in sorted(set(re.findall(r"Session name mismatch (empty|partial|different|late)\b", evidence))):
        print("Session name mismatch:", status)
    for page, color, count in sorted(set(re.findall(r"(01-pairing|09-ios-dark) (background|ink|fill) (\d{1,7})\b", evidence))):
        print("iOS pairing pixels:", page, color, count)
checkpoints = {"pair", "inbox", "pending", "session", "approval", "approve", "confirm", "composer", "steer",
               "history", "steered", "restored", "settings", "relay", "switched", "bots", "create menu", "new session", "name",
               "create session", "created", "message", "send", "sent", "back", "logout", "confirm logout", "cleared", "signed out"}
signals = {"identity", "network", "keychain", "expired", "decode", "direct", "pending", "remote", "invalid", "loading",
           "switch", "busy", "alert", "unpaired", "tabs", "list", "editor", "conversation", "created"}
for label in sorted(checkpoints):
    for issue in ("Missing", "Disabled", "Not hittable"):
        match = re.search(issue + " " + label + r" signals-([a-z-]*)", evidence)
        if match:
            print(issue, label, "signals", sorted(signals.intersection(match.group(1).split("-"))))
for reason in ("Pairing field missing", "Pairing header missing", "Pairing keychain unavailable", "Pairing scroll view empty",
               "Pairing screen hidden", "XCTAssert", "XCTFail", "not hittable", "Timed out", "Failed to tap", "No matches found", "multiple matches",
               "Failed to get matching snapshot", "Failed to type", "keyboard focus", "Failed to launch", "Early unexpected exit",
               "app crashed", "Failed to install", "terminated due to signal", "Failed to initialize", "lost connection", "unable to boot",
               "Failed to build", "TEST BUILD FAILED", "simulator failed", "EXC_BAD_ACCESS", "Application is not running"):
    if reason.lower() in evidence.lower():
        print("Matched diagnostic:", reason)
