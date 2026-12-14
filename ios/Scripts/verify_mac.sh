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
codesign --verify --strict "$product"
codesign --display --entitlements - "$product" >"$sandbox/entitlements.plist" 2>"$sandbox/entitlements.log"
python3 - "$sandbox/entitlements.plist" <<'PY'
import plistlib
import sys
with open(sys.argv[1], "rb") as source:
    entitlements = plistlib.load(source)
allowed = {"com.apple.security.app-sandbox", "com.apple.security.network.client"}
assert {key for key, flag in entitlements.items() if flag} == allowed
PY
echo "Verified arm64 and x86_64, app icon, local signature, sandbox and outbound network entitlements"
start_service
python3 ios/Scripts/release.py "$product" "$fixture"
run_xcode test -configuration Debug -destination 'platform=macOS,arch=arm64' -derivedDataPath "$sandbox/MacTests" -parallel-testing-enabled NO -enableCodeCoverage NO -resultBundlePath "$sandbox/Test.xcresult" MELODY_MAC_FIXTURE="$fixture" "${signing[@]}"
xcrun xcresulttool get test-results summary --path "$sandbox/Test.xcresult" | python3 -c 'import json,sys; s=json.load(sys.stdin); count=s["passedTests"]; print("Mac XCTest passed:",count); assert s["failedTests"]==0 and count>=3 and s["skippedTests"]==0'
xcrun xcresulttool export attachments --path "$sandbox/Test.xcresult" --output-path "$sandbox/attachments" >/dev/null
python3 ios/Scripts/screens.py "$sandbox/attachments" "$out" "$app"
ditto -c -k --keepParent "$product" "$out/Melody-macOS-universal-local.zip"
icons="$root/ios/Melody/Assets.xcassets/AppIcon.appiconset"
cp "$icons/Mac-512-2x.png" "$out/Melody-macOS-icon.png"
cp "$icons/AppIcon.png" "$out/Melody-iOS-icon.png"
echo "Verified macOS application bundle and isolated workspace"
