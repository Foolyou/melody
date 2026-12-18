#!/bin/bash
set -euo pipefail
umask 077
cd "${CI_PRIMARY_REPOSITORY_PATH:-$(dirname "$0")/../..}"
if [[ "${CI_XCODE_CLOUD:-}" != TRUE && "${CI_XCODE_CLOUD:-}" != true ]]; then
    exit 0
fi

if [[ "${CI_XCODEBUILD_ACTION:-}" == test-without-building ]]; then exit 0; fi
python3 ios/ci_scripts/configure_signing.py
if [[ "${CI_XCODEBUILD_ACTION:-}" == build-for-testing ]]; then
    bash ios/Scripts/rust.sh aarch64-apple-ios-sim x86_64-apple-ios
else
    bash ios/Scripts/rust.sh aarch64-apple-ios
fi
