#!/bin/bash
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
root="$(pwd)"
sandbox="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/melody-XXXXXX")"
out="$root/ios/build"
mkdir -p "$out"
app="Melody"
fixture="$sandbox/Synthetic.json"
service=""
udid=""

cleanup() {
  if [ -n "$service" ]; then
    kill "$service" 2>/dev/null || true
    wait "$service" || true
  fi
  if [ -n "$udid" ]; then
    xcrun simctl shutdown "$udid" >/dev/null 2>&1 || true
    xcrun simctl delete "$udid" >/dev/null 2>&1 || true
  fi
  if [[ -d "$sandbox" && "$sandbox" == */melody-?????? ]]; then
    rm -rf -- "$sandbox"
  fi
}
trap cleanup EXIT

run_xcode() {
  local log="$sandbox/build.log"
  if ! xcodebuild -project ios/Melody.xcodeproj -scheme "$app" -hideShellScriptEnvironment "$@" >"$log" 2>&1; then
    if [ "$1" = test ] && [ -d "$sandbox/Test.xcresult" ]; then
      xcrun xcresulttool get test-results summary --path "$sandbox/Test.xcresult" >"$sandbox/results.json" 2>/dev/null || true
      python3 ios/Scripts/test_report.py "$log" "$sandbox/results.json"
      grep -E '\.swift:[0-9]+:[0-9]+: (warning|error):' "$log" >"$sandbox/compiler.log" || true
      if [ -s "$sandbox/compiler.log" ]; then python3 ios/Scripts/report.py "$sandbox/compiler.log"; fi
    else
      python3 ios/Scripts/report.py "$log"
    fi
    return 1
  fi
  python3 ios/Scripts/report.py "$log" --warnings
}

echo "Checking native iOS target"
xcodebuild -version
go version
plutil -lint ios/Melody.xcodeproj/project.pbxproj
python3 ios/Scripts/verify_signing.py
runtime="$(xcrun simctl list runtimes available -j | python3 -c 'import json, sys; print(max([r for r in json.load(sys.stdin)["runtimes"] if r.get("isAvailable") and ".iOS-" in r["identifier"]], key=lambda r: tuple(map(int,r["version"].split("."))))["identifier"])')"
echo "Using $runtime"
udid="$(xcrun simctl create MelodyPhone com.apple.CoreSimulator.SimDeviceType.iPhone-17 "$runtime")"

verify_architecture() {
  xcrun lipo "$1/Melody" -verify_arch arm64
  xcrun vtool -show-build "$1/Melody" | grep platform
}

run_xcode archive -configuration Release -destination 'generic/platform=iOS' -derivedDataPath "$sandbox/Device" -archivePath "$sandbox/Melody.xcarchive" CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO
device="$sandbox/Melody.xcarchive/Products/Applications/Melody.app"
test -s "$device/Melody"
test ! -e "$device/embedded.mobileprovision"
verify_architecture "$device"
echo "Device target archived without a signing identity"
xcrun simctl boot "$udid"
xcrun simctl bootstatus "$udid" -b >/dev/null

echo "Testing native iOS app against an isolated service"
MELODY_SIMULATOR_FIXTURE="$fixture" node dist/tests/mobile.js >"$sandbox/service.log" 2>&1 &
service="$!"
for _ in {1..120}; do
  [ -s "$fixture" ] && break
  kill -0 "$service" 2>/dev/null || break
  sleep 0.5
done
if [ ! -s "$fixture" ]; then echo "Isolated service failed to start"; exit 1; fi
run_xcode test -configuration Debug -destination "platform=iOS Simulator,id=$udid" -derivedDataPath "$sandbox/Simulator" -parallel-testing-enabled NO -enableCodeCoverage NO -resultBundlePath "$sandbox/Test.xcresult" MELODY_SIMULATOR_FIXTURE="$fixture" 'SWIFT_ACTIVE_COMPILATION_CONDITIONS=DEBUG MELODY_TEST'
xcrun xcresulttool get test-results summary --path "$sandbox/Test.xcresult" | python3 -c 'import json,sys; s=json.load(sys.stdin); count=s["passedTests"]; print("XCTest passed:",count); assert s["failedTests"]==0 and count>=5 and s["skippedTests"]==0'
xcrun xcresulttool export attachments --path "$sandbox/Test.xcresult" --output-path "$sandbox/attachments" >/dev/null
python3 ios/Scripts/screens.py "$sandbox/attachments" "$out"

echo "Preparing release simulator app"
run_xcode build -configuration Release -destination "platform=iOS Simulator,id=$udid" -derivedDataPath "$sandbox/Simulator"
sim="$sandbox/Simulator/Build/Products/Release-iphonesimulator/Melody.app"
verify_architecture "$sim"
for product in "$device" "$sim"; do
  test -s "$product/Melody"
  test ! -e "$product/embedded.mobileprovision"
  test ! -e "$product/Synthetic.json"
  test -s "$product/Assets.car"
  test "$(plutil -extract CFBundleIdentifier raw "$product/Info.plist")" = app.melody.ios
  python3 ios/Scripts/release.py "$product" "$fixture"
done
xcrun simctl install "$udid" "$sim"
launch="$(xcrun simctl launch --terminate-running-process "$udid" app.melody.ios)"
pid="${launch##*: }"
[[ "$pid" =~ ^[1-9][0-9]*$ ]]
sleep 4
kill -0 "$pid"
echo "Release simulator application is running"
ditto -c -k --keepParent "$device" "$out/Melody-device-unsigned.zip"
ditto -c -k --keepParent "$sim" "$out/Melody-simulator-arm64.zip"
echo "Checked device and simulator artifacts"
