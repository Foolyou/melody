#!/bin/bash
set -euo pipefail
app="Melody"
source "$(dirname "$0")/verify_common.sh"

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

if [ "$mode" = full ]; then
  run_xcode archive -configuration Release -destination 'generic/platform=iOS' -derivedDataPath "$sandbox/Device" -archivePath "$sandbox/Melody.xcarchive" CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO
  device="$sandbox/Melody.xcarchive/Products/Applications/Melody.app"
  test -s "$device/Melody"
  test ! -e "$device/embedded.mobileprovision"
  verify_architecture "$device"
  echo "Device target archived without a signing identity"
else
  fixture=""
fi

sim_args=(-configuration Debug -destination "platform=iOS Simulator,id=$udid" -derivedDataPath "$sandbox/Simulator" -enableCodeCoverage NO MELODY_SIMULATOR_FIXTURE="$fixture" 'SWIFT_ACTIVE_COMPILATION_CONDITIONS=DEBUG MELODY_TEST')
action=test
boot_started="$SECONDS"
xcrun simctl boot "$udid"
if [ "$mode" = smoke ]; then
  run_xcode build-for-testing "${sim_args[@]}"
  action=test-without-building
fi
xcrun simctl bootstatus "$udid" -b >/dev/null
echo "Simulator and $mode prerequisites ready in $((SECONDS - boot_started))s"

mobile_tests() {
  local appearance="$1" minimum="$2" variant="$3"
  shift 3
  local test_bundle="$sandbox/$appearance.xcresult"
  echo "Testing iOS appearance: $appearance"
  xcrun simctl ui "$udid" appearance "$appearance"
  run_xcode "$action" -parallel-testing-enabled NO -resultBundlePath "$test_bundle" "$@" "${sim_args[@]}"
  xcrun xcresulttool get test-results summary --path "$test_bundle" | python3 -c 'import json,sys; s=json.load(sys.stdin); count=s["passedTests"]; print("XCTest passed:",count); assert s["failedTests"]==0 and count>=int(sys.argv[1]) and s["skippedTests"]==0' "$minimum"
  xcrun xcresulttool export attachments --path "$test_bundle" --output-path "$sandbox/$appearance" >/dev/null
  python3 ios/Scripts/screens.py "$sandbox/$appearance" "$out" "$variant"
}

dark="MelodyUITests/MobileTests/testDarkPairing"
if [ "$mode" = smoke ]; then
  mobile_tests light 2 pairing -only-testing:MelodyTests/ClientTests/testNoteColorsInLightAndDarkMode -only-testing:MelodyUITests/MobileTests/testLightPairing
else
  echo "Testing native iOS app against an isolated service"
  start_service
  mobile_tests light 9 light "-skip-testing:$dark"
fi
mobile_tests dark 1 dark "-only-testing:$dark"
if [ "$mode" = smoke ]; then
  echo "Verified both pairing screens and theme without connecting to a service"
  exit 0
fi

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
