#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export RUNNER_TEMP
RUNNER_TEMP="$(mktemp -d "${TMPDIR:-/tmp}/verification-XXXXXX")"
trap 'if [[ "$RUNNER_TEMP" == */verification-?????? && ! -L "$RUNNER_TEMP" ]]; then rm -rf -- "$RUNNER_TEMP"; fi' EXIT
export GITHUB_OUTPUT="$RUNNER_TEMP/output" TRACE="$RUNNER_TEMP/trace" CASE=retry
store="$RUNNER_TEMP/phone/Library/Application Support/MelodyRust/client/default"
mkdir -p "$store"
echo "synthetic" > "$store/vault.header"
dd if=/dev/zero of="$store/vault.sqlite" bs=4096 count=1 2>/dev/null

plutil() { return 0; }
xcodebuild() {
    local action="" previous=""
    for item in "$@"; do
        if [[ "$previous" == -derivedDataPath ]]; then mkdir -p "$item/Build/Products"; fi
        case "$item" in
            build-for-testing|test-without-building) action="$item" ;;
        esac
        previous="$item"
    done
    if [[ "$action" != "" ]]; then echo "$action" >> "$TRACE"; fi
    if [[ "$CASE" == assertion && "$action" == test-without-building ]]; then return 1; fi
    return 0
}
xcrun() {
    case "$1 $2" in
        'simctl list') echo '{"runtimes":[{"identifier":"runtime.iOS-fixture","version":"26.0","isAvailable":true}]}' ;;
        'simctl create') echo create >> "$TRACE"; echo "phone-$(grep -c create "$TRACE")" ;;
        'simctl boot')
            if [[ "$CASE" == offline || ( "$CASE" == retry && "$3" == phone-1 ) ]]; then return 1; fi ;;
        'simctl delete') echo delete >> "$TRACE" ;;
        'simctl shutdown'|'simctl privacy'|'simctl bootstatus') return 0 ;;
        'simctl get_app_container') echo "$RUNNER_TEMP/phone" ;;
        'xcresulttool get')
            if [[ "$CASE" == empty ]]; then echo '{}'
            else echo '{"passedTests":1,"failedTests":0,"skippedTests":0}'; fi ;;
        *) return 1 ;;
    esac
}
export -f plutil xcodebuild xcrun
verify=ios/Scripts/verify.sh
other="$RUNNER_TEMP/not-a-test-build"
mkdir -p "$other/Simulator/Build/Products"
if MELODY_TEST_BUILD="$other" bash "$verify" simulator-test >/dev/null 2>&1; then exit 1; fi
[[ -d "$other" && ! -e "$TRACE" ]]
bash "$verify" simulator-build >/dev/null
export MELODY_TEST_BUILD
MELODY_TEST_BUILD="$(sed 's/^directory=//' "$GITHUB_OUTPUT")"
bash "$verify" simulator-test >/dev/null
[[ ! -e "$MELODY_TEST_BUILD" ]]
[[ "$(cat "$TRACE")" == $'build-for-testing\ncreate\ndelete\ncreate\ntest-without-building\ndelete' ]]
: > "$TRACE"
CASE=pass bash "$verify" simulator 2 >/dev/null
[[ "$(cat "$TRACE")" == $'build-for-testing\ncreate\ntest-without-building\ndelete\ncreate\ntest-without-building\ndelete' ]]
for failure in offline assertion empty plaintext; do
    : > "$TRACE"
    if [[ "$failure" == plaintext ]]; then printf 'SQLite format 3\0' | dd of="$store/vault.sqlite" conv=notrunc 2>/dev/null; fi
    if CASE="$failure" bash "$verify" simulator >"$RUNNER_TEMP/diagnostic" 2>&1; then exit 1; fi
    if [[ "$failure" == offline ]]; then
        [[ "$(cat "$TRACE")" == $'build-for-testing\ncreate\ndelete\ncreate\ndelete' ]]
    else
        [[ "$(cat "$TRACE")" == $'build-for-testing\ncreate\ntest-without-building\ndelete' ]]
    fi
done
export CI_XCODEBUILD_ACTION=test-without-building CI_RESULT_BUNDLE_PATH="$RUNNER_TEMP/fixture"
CI_XCODE_CLOUD=TRUE CI_PRIMARY_REPOSITORY_PATH="$RUNNER_TEMP" bash ios/ci_scripts/ci_post_clone.sh
for phase in build-for-testing archive; do
    CASE=empty CI_XCODEBUILD_ACTION="$phase" bash ios/ci_scripts/ci_post_xcodebuild.sh
done
bash ios/ci_scripts/ci_post_xcodebuild.sh >/dev/null
if CASE=empty bash ios/ci_scripts/ci_post_xcodebuild.sh >/dev/null 2>&1; then exit 1; fi
echo "Checked simulator reuse, bounded setup retry, diagnostics, test failure and storage rejection"
