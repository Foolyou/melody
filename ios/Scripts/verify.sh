#!/bin/bash
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
sandbox="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/melody-XXXXXX")"
udid=""
cleanup() {
    if [[ -n "$udid" ]]; then
        xcrun simctl shutdown "$udid" >/dev/null 2>&1 || true
        xcrun simctl delete "$udid" >/dev/null 2>&1 || true
    fi
    if [[ -d "$sandbox" && "$sandbox" == */melody-?????? ]]; then rm -rf -- "$sandbox"; fi
}
trap cleanup EXIT

probe_storage() {
    local container
    if ! container="$(xcrun simctl get_app_container "$udid" app.melody.ios data 2>/dev/null)"; then
        echo "Simulator data container unavailable"
        return 1
    fi
    python3 - "$container" <<'PY'
import sys
from pathlib import Path

storage = Path(sys.argv[1]) / "Library/Application Support/MelodyRust/client/default"
header = storage / "vault.header"
db = storage / "vault.sqlite"
if not header.is_file() or not header.stat().st_size:
    raise SystemExit("Simulator vault header missing")
if not db.is_file() or db.stat().st_size < 4096:
    raise SystemExit("Simulator vault database missing")
with db.open("rb") as data:
    if data.read(16) == b"SQLite format 3\x00":
        raise SystemExit("Plaintext SQLite header detected")
print("Simulator vault present, no plaintext SQLite header")
PY
}

run_xcode() {
    local log="$sandbox/build.log" started="$SECONDS"
    if ! xcodebuild -project ios/Melody.xcodeproj -scheme Melody -hideShellScriptEnvironment "$@" 2>&1 |
        python3 ios/Scripts/progress.py "$log"; then
        if [[ -d "$sandbox/Test.xcresult" ]]; then
            xcrun xcresulttool get test-results summary --path "$sandbox/Test.xcresult" >"$sandbox/results.json" 2>/dev/null || true
        fi
        python3 ios/Scripts/report.py "$log" "$sandbox/results.json"
        if [[ "$1" == test ]]; then probe_storage || true; fi
        return 1
    fi
    echo "Melody $1 completed in $((SECONDS - started))s"
}

xcodebuild -version
plutil -lint ios/Melody.xcodeproj/project.pbxproj ios/Melody/PrivacyInfo.xcprivacy
case "${1:-}" in
    simulator)
        runtime="$(xcrun simctl list runtimes available -j | python3 -c 'import json,sys;print(max((r for r in json.load(sys.stdin)["runtimes"] if r.get("isAvailable") and ".iOS-" in r["identifier"]),key=lambda r:tuple(map(int,r["version"].split("."))))["identifier"])')"
        echo "Using $runtime"
        udid="$(xcrun simctl create MelodyPhone com.apple.CoreSimulator.SimDeviceType.iPhone-17 "$runtime")"
        echo "Booting isolated iPhone Simulator"
        xcrun simctl boot "$udid"
        xcrun simctl bootstatus "$udid" -b >/dev/null
        if ! xcrun simctl privacy "$udid" deny camera app.melody.ios >/dev/null 2>&1; then
            echo "Camera denial unavailable. Checking the simulator fallback."
        fi
        run_xcode test -configuration Debug -destination "platform=iOS Simulator,id=$udid" \
            -test-timeouts-enabled YES -default-test-execution-time-allowance 240 \
            -derivedDataPath "$sandbox/Simulator" -enableCodeCoverage NO -parallel-testing-enabled NO \
            -resultBundlePath "$sandbox/Test.xcresult" -testLanguage en -testRegion US
        xcrun xcresulttool get test-results summary --path "$sandbox/Test.xcresult" >"$sandbox/results.json"
        python3 - "$sandbox/results.json" <<'PY'
import json
import sys
from pathlib import Path

stats = json.loads(Path(sys.argv[1]).read_text())
if not (stats["passedTests"] >= 1 and stats["failedTests"] == 0 and stats["skippedTests"] == 0):
    raise SystemExit("iOS UI validation incomplete")
print("UI tests passed", stats["passedTests"])
PY
        probe_storage
        ;;
    device)
        run_xcode archive -configuration Release -destination 'generic/platform=iOS' \
            -derivedDataPath "$sandbox/Device" -archivePath "$sandbox/Melody.xcarchive" \
            CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO
        app="$sandbox/Melody.xcarchive/Products/Applications/Melody.app"
        test -s "$app/Melody"
        test -s "$app/Assets.car"
        test -s "$app/PrivacyInfo.xcprivacy"
        test ! -e "$app/embedded.mobileprovision"
        test ! -e "$app/_CodeSignature"
        xcrun lipo "$app/Melody" -verify_arch arm64
        xcrun vtool -show-build "$app/Melody" | grep -E 'platform IOS$'
        for key in NSCameraUsageDescription NSLocalNetworkUsageDescription; do
            plutil -extract "$key" raw "$app/Info.plist" >/dev/null
        done
        test "$(plutil -extract CFBundleIdentifier raw "$app/Info.plist")" = app.melody.ios
        echo "Verified unsigned arm64 device archive"
        ;;
    *) echo "Expected simulator or device" >&2; exit 2 ;;
esac
