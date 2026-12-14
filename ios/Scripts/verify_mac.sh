#!/bin/bash
set -euo pipefail
app="MelodyMac"
source "$(dirname "$0")/verify_common.sh"

echo "Checking native macOS client"
xcodebuild -version
go version
plutil -lint ios/Melody.xcodeproj/project.pbxproj ios/MelodyMac/Melody.entitlements
python3 ios/Scripts/verify_signing.py
signing=(CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual)
archive_mac() {
run_xcode archive -configuration Release -destination 'generic/platform=macOS' -derivedDataPath "$sandbox/Release" -archivePath "$sandbox/Melody.xcarchive" "ARCHS=arm64 x86_64" ONLY_ACTIVE_ARCH=NO "${signing[@]}"
product="$sandbox/Melody.xcarchive/Products/Applications/Melody.app"
binary="$product/Contents/MacOS/Melody"
test -s "$binary"
xcrun lipo "$binary" -verify_arch arm64 x86_64
xcrun vtool -show-build "$binary" | grep platform
test "$(plutil -extract CFBundleIdentifier raw "$product/Contents/Info.plist")" = app.melody.mac
test -s "$product/Contents/Resources/Assets.car"
test -s "$product/Contents/Resources/AppIcon.icns"
test ! -e "$product/Contents/embedded.provisionprofile"
codesign --verify --strict --all-architectures "$product"
for arch in arm64 x86_64; do
  codesign --display --arch "$arch" --entitlements - --xml "$product" 2>"$sandbox/entitlements.log" |
    plutil -convert xml1 -o "$sandbox/$arch.plist" -
done
python3 - "$sandbox/arm64.plist" "$sandbox/x86_64.plist" <<'PY'
import plistlib
import sys
allowed = {"com.apple.security.app-sandbox": True, "com.apple.security.network.client": True}
for path in sys.argv[1:]:
    with open(path, "rb") as source:
        entitlements = plistlib.load(source)
    enabled = {key: flag for key, flag in entitlements.items() if flag}
    if enabled != allowed:
        print("Unexpected macOS entitlement names:", sorted(enabled.keys() ^ allowed.keys()))
        raise SystemExit("Expected sandbox and outbound networking only")
PY
echo "Verified arm64 and x86_64, app icon, local signature, sandbox and outbound network entitlements"
}
if [ "$mode" = full ]; then archive_mac; fi
start_service
if [ "$mode" = full ]; then python3 ios/Scripts/release.py "$product" "$fixture"; fi
run_xcode test -configuration Debug -destination 'platform=macOS,arch=arm64' -derivedDataPath "$sandbox/MacTests" -parallel-testing-enabled NO -enableCodeCoverage NO -resultBundlePath "$sandbox/Test.xcresult" MELODY_MAC_FIXTURE="$fixture" "${signing[@]}"
xcrun xcresulttool get test-results summary --path "$sandbox/Test.xcresult" | python3 -c 'import json,sys; s=json.load(sys.stdin); count=s["passedTests"]; print("Mac XCTest passed:",count); assert s["failedTests"]==0 and count>=4 and s["skippedTests"]==0'
xcrun xcresulttool export attachments --path "$sandbox/Test.xcresult" --output-path "$sandbox/attachments" >/dev/null
python3 ios/Scripts/screens.py "$sandbox/attachments" "$out" "$app"
if [ "$mode" = full ]; then ditto -c -k --keepParent "$product" "$out/Melody-macOS-universal-local.zip"; fi
icons="$root/ios/Melody/Assets.xcassets/AppIcon.appiconset"
cp "$icons/Mac-512-2x.png" "$out/Melody-macOS-icon.png"
cp "$icons/AppIcon.png" "$out/Melody-iOS-icon.png"
echo "Verified macOS $mode checks and isolated workspace"
