set -eu
unset SDKROOT IPHONEOS_DEPLOYMENT_TARGET MACOSX_DEPLOYMENT_TARGET
xcrun --sdk macosx swift "$SRCROOT/BuildScripts/Icon.swift" "$SRCROOT/Melody/Assets.xcassets"
