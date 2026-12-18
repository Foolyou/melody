#!/bin/bash
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
if [[ "${1:-}" == simulator-test ]]; then
    sandbox="${MELODY_TEST_BUILD:?}"
    [[ "$(dirname "$sandbox")" == "${RUNNER_TEMP:?}" && "$(basename "$sandbox")" =~ ^melody-[[:alnum:]]{6}$ ]] || exit 2
    [[ -d "$sandbox/Simulator/Build/Products" && ! -L "$sandbox" ]] || exit 2
else
    sandbox="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/melody-XXXXXX")"
fi
udid=""
readonly EX_TEMPFAIL=75
discard_phone() {
    if [[ -n "$udid" ]]; then
        xcrun simctl shutdown "$udid" >/dev/null 2>&1 || true
        xcrun simctl delete "$udid" >/dev/null 2>&1 || true
        udid=""
    fi
}
cleanup() {
    discard_phone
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
    local log="$sandbox/build.log" started="$SECONDS" diagnostic=0
    local results="${bundle:-$sandbox/build}.json"
    if ! xcodebuild -project ios/Melody.xcodeproj -scheme Melody -hideShellScriptEnvironment "$@" 2>&1 |
        python3 ios/Scripts/progress.py "$log"; then
        if [[ -n "${bundle:-}" && -d "$bundle" ]]; then
            xcrun xcresulttool get test-results summary --path "$bundle" >"$results" 2>/dev/null || : >"$results"
        fi
        python3 ios/Scripts/report.py "$log" "$results" || diagnostic=$?
        if [[ "$1" == test-without-building && "$diagnostic" == "$EX_TEMPFAIL" ]]; then return "$EX_TEMPFAIL"; fi
        if [[ "$1" == test-without-building ]]; then probe_storage || true; fi
        return 1
    fi
    echo "Melody $1 completed in $((SECONDS - started))s"
}

build_simulator() {
    run_xcode build-for-testing -configuration Debug -destination 'generic/platform=iOS Simulator' \
        -derivedDataPath "$sandbox/Simulator" -enableCodeCoverage NO ONLY_ACTIVE_ARCH=YES ARCHS="$(uname -m)"
}

boot_phone() {
    udid="$(xcrun simctl create MelodyPhone com.apple.CoreSimulator.SimDeviceType.iPhone-17 "$runtime" 2>/dev/null)" || return 1
    [[ -n "$udid" ]] || return 1
    xcrun simctl boot "$udid" >/dev/null 2>&1 || return 1
    xcrun simctl bootstatus "$udid" -b >/dev/null 2>&1 || return 1
}

test_simulator() {
    local runtime bundle attempt
    runtime="$(xcrun simctl list runtimes available -j | python3 -c 'import json,sys;print(max((r for r in json.load(sys.stdin)["runtimes"] if r.get("isAvailable") and ".iOS-" in r["identifier"]),key=lambda r:tuple(map(int,r["version"].split("."))))["identifier"])')"
    echo "Using $runtime"
    for attempt in 1 2; do
        echo "Booting isolated iPhone Simulator, attempt $attempt"
        if boot_phone; then
            if ! xcrun simctl privacy "$udid" deny camera app.melody.ios >/dev/null 2>&1; then
                echo "Camera denial unavailable. Checking the simulator fallback."
            fi
            bundle="$sandbox/Test-$1-$attempt.xcresult"
            if run_xcode test-without-building -configuration Debug -destination "platform=iOS Simulator,id=$udid" \
                -test-timeouts-enabled YES -default-test-execution-time-allowance 240 \
                -derivedDataPath "$sandbox/Simulator" -enableCodeCoverage NO -parallel-testing-enabled NO \
                -resultBundlePath "$bundle" -testLanguage en -testRegion US; then
                xcrun xcresulttool get test-results summary --path "$bundle" | python3 -B ios/ci_scripts/test_results.py
                probe_storage
                discard_phone
                return 0
            elif [[ "$?" != "$EX_TEMPFAIL" ]]; then
                return 1
            fi
            echo "XCTest timed out initializing accessibility before any test ran"
        fi
        discard_phone
        if [[ "$attempt" == 2 ]]; then echo "Simulator setup failed twice" >&2; return 1; fi
        echo "Retrying simulator setup with the same test build"
    done
}

xcodebuild -version
plutil -lint ios/Melody.xcodeproj/project.pbxproj ios/Melody/PrivacyInfo.xcprivacy
case "${1:-}" in
    simulator)
        [[ "${2:-1}" == 1 || "${2:-1}" == 2 ]] || exit 2
        build_simulator
        test_simulator 1
        if [[ "${2:-1}" == 2 ]]; then test_simulator 2; fi
        ;;
    simulator-build)
        build_simulator
        echo "directory=$sandbox" >> "${GITHUB_OUTPUT:?}"
        trap - EXIT
        ;;
    simulator-test)
        test_simulator 1
        ;;
    device)
        run_xcode archive -configuration Release -destination 'generic/platform=iOS' \
            -derivedDataPath "$sandbox/Device" -archivePath "$sandbox/Melody.xcarchive" \
            CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO
        app="$sandbox/Melody.xcarchive/Products/Applications/Melody.app"
        test -s "$app/Melody"
        test -s "$app/Assets.car"
        test -s "$app/Note.png"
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
