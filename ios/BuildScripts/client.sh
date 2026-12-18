#!/bin/bash
set -euo pipefail
case "$CONFIGURATION" in
    Debug) profile=debug; mode=dev ;;
    Release) profile=release; mode=release ;;
    *) exit 1 ;;
esac

cd "$SRCROOT/.."
catalog="$SRCROOT/Melody/Assets.xcassets/AppIcon.appiconset"
env -u SDKROOT -u SWIFT_EXEC -u TOOLCHAINS -u SWIFT_MODULE_CACHE_PATH \
    xcrun --sdk macosx swift "$SRCROOT/BuildScripts/Icon.swift" "apps/melody/assets/Note.svg" "$catalog/AppIcon.png"

tools="$SRCROOT/build/cloud"
out="$SRCROOT/build/rust"
if [[ "${CI_XCODE_CLOUD:-}" == TRUE || "${CI_XCODE_CLOUD:-}" == true ]]; then
    export CARGO_HOME="$tools/cargo" RUSTUP_HOME="$tools/rustup"
    if [[ "$PLATFORM_NAME" == iphonesimulator && "$CONFIGURATION" == Debug ]]; then
        out="${CI_DERIVED_DATA_PATH:-${PROJECT_TEMP_DIR:?}}/MelodyRust/${XCODE_VERSION_ACTUAL:?}"
    fi
fi
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
libraries=()
for arch in $ARCHS; do
    case "$PLATFORM_NAME:$arch" in
        iphoneos:arm64) target=aarch64-apple-ios ;;
        iphonesimulator:arm64) target=aarch64-apple-ios-sim ;;
        iphonesimulator:x86_64) target=x86_64-apple-ios ;;
        *) echo "Unsupported Apple platform" >&2; exit 1 ;;
    esac
    env -i HOME="$HOME" TMPDIR="$TMPDIR" PATH="$cargo_home/bin:$PATH" \
        CARGO_HOME="$cargo_home" RUSTUP_HOME="$rustup_home" RUSTUP_TOOLCHAIN=1.97.0 \
        DEVELOPER_DIR="$DEVELOPER_DIR" IPHONEOS_DEPLOYMENT_TARGET="$IPHONEOS_DEPLOYMENT_TARGET" \
        CARGO_TARGET_DIR="$out" CARGO_BUILD_JOBS="${MELODY_IOS_JOBS:-3}" CARGO_TERM_COLOR=never \
        cargo rustc --locked -p melody-app --lib --crate-type staticlib --target "$target" --profile "$mode"
    libraries+=("$out/$target/$profile/libmelody_app.a")
done
mkdir -p "$DERIVED_FILE_DIR"
if [[ "${#libraries[@]}" == 1 ]]; then
    cp "${libraries[0]}" "$DERIVED_FILE_DIR/libmelody_app.a"
else
    xcrun lipo -create "${libraries[@]}" -output "$DERIVED_FILE_DIR/libmelody_app.a"
fi
