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

run_xcode() {
    local log="$sandbox/build.log" started="$SECONDS"
    if ! xcodebuild -project ios/Melody.xcodeproj -scheme Melody -hideShellScriptEnvironment "$@" 2>&1 |
        python3 ios/Scripts/progress.py "$log"; then
        if [[ -d "$sandbox/Test.xcresult" ]]; then
            xcrun xcresulttool get test-results summary --path "$sandbox/Test.xcresult" >"$sandbox/results.json" 2>/dev/null || true
        fi
        python3 ios/Scripts/report.py "$log" "$sandbox/results.json"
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
