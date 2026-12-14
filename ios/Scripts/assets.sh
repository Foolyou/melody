set -eu
icon="$SRCROOT/Melody/Assets.xcassets/AppIcon.appiconset/AppIcon.png"
unset SDKROOT IPHONEOS_DEPLOYMENT_TARGET
xcrun --sdk macosx swift "$SRCROOT/Scripts/Icon.swift" "$icon"
