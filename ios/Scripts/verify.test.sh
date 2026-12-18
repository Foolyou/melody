#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export RUNNER_TEMP
scratch="${TMPDIR:-/tmp}"
RUNNER_TEMP="$(mktemp -d "${scratch%/}/verification-XXXXXX")"
phase=setup
cleanup() {
    local code=$?
    if [[ "$code" != 0 ]]; then echo "Verification fixture failed during $phase at line $1" >&2; fi
    if [[ "$RUNNER_TEMP" == */verification-?????? && ! -L "$RUNNER_TEMP" ]]; then rm -rf -- "$RUNNER_TEMP"; fi
}
trap 'cleanup "$LINENO"' EXIT
export GITHUB_OUTPUT="$RUNNER_TEMP/output" TRACE="$RUNNER_TEMP/trace" CASE=retry
store="$RUNNER_TEMP/phone/Library/Application Support/MelodyRust/client/default"
mkdir -p "$store"
echo "synthetic" > "$store/vault.header"
dd if=/dev/zero of="$store/vault.sqlite" bs=4096 count=1 2>/dev/null

plutil() { return 0; }
xcodebuild() {
    local action="" previous="" bundle=""
    for item in "$@"; do
        if [[ "$previous" == -derivedDataPath ]]; then mkdir -p "$item/Build/Products"; fi
        if [[ "$previous" == -resultBundlePath ]]; then bundle="$item"; fi
        case "$item" in
            build-for-testing|test-without-building) action="$item" ;;
        esac
        previous="$item"
    done
    if [[ "$action" != "" ]]; then echo "$action" >> "$TRACE"; fi
    if [[ "$CASE" == assertion && "$action" == test-without-building ]]; then return 1; fi
    if [[ "$CASE" == ax-* && "$action" == test-without-building ]]; then
        if [[ "$CASE" == ax-*-once && "$bundle" == */Test-1-2.xcresult ]]; then return 0; fi
        mkdir "$bundle"
        case "$CASE" in
            ax-future-*) echo 'Failed to initialize for UI testing: Error Domain=com.apple.dt.XCTest.XCTFuture Code=1000 "Timed out while loading Accessibility."' ;;
            ax-other) echo 'Failed to initialize for UI testing: Error Domain=com.apple.dt.XCTest.XCTFuture Code=1000 "Timed out starting application."' ;;
            *) echo 'Failed to initialize for UI testing: Error Domain=XCTDaemonErrorDomain Code=18 "Timed out waiting for AX loaded notification"' ;;
        esac
        if [[ "$CASE" == ax-started ]]; then echo "Test Case started"; fi
        if [[ "$CASE" == ax-future-started ]]; then echo "Test Suite started"; fi
        return 1
    fi
    return 0
}
xcrun() {
    case "$1 $2" in
        'simctl list') echo '{"runtimes":[{"identifier":"runtime.iOS-fixture","version":"26.0","isAvailable":true}]}' ;;
        'simctl create') echo create >> "$TRACE"; echo "phone-$(grep -c create "$TRACE")" ;;
        'simctl boot')
            if [[ "$CASE" == offline || ( ( "$CASE" == retry || "$CASE" == ax-boot ) && "$3" == phone-1 ) ]]; then return 1; fi ;;
        'simctl delete') echo delete >> "$TRACE" ;;
        'simctl shutdown'|'simctl privacy'|'simctl bootstatus') return 0 ;;
        'simctl get_app_container') echo "$RUNNER_TEMP/phone" ;;
        'xcresulttool get')
            if [[ "$CASE" == ax-assertion || "$CASE" == ax-future-assertion ]]; then
                echo '{"passedTests":0,"failedTests":1,"skippedTests":0,"totalTestCount":1,"testFailures":[{}]}'
            elif [[ "$CASE" == ax-missing ]]; then return 1
            elif [[ "$CASE" == ax-* && ( "$CASE" != ax-*-once || "$*" == *Test-1-1.xcresult ) ]]; then
                echo '{"passedTests":0,"failedTests":0,"skippedTests":0,"totalTestCount":0}'
            elif [[ "$CASE" == empty ]]; then echo '{}'
            elif [[ "$CASE" == partial ]]; then echo '{"passedTests":2,"failedTests":0,"skippedTests":0}'
            else echo '{"passedTests":3,"failedTests":0,"skippedTests":0}'; fi ;;
        *) return 1 ;;
    esac
}
mkdir "$RUNNER_TEMP/bin"
for name in plutil xcodebuild xcrun; do
    {
        echo '#!/bin/bash'
        declare -f "$name"
        printf '%s "$@"\n' "$name"
    } > "$RUNNER_TEMP/bin/$name"
    chmod 700 "$RUNNER_TEMP/bin/$name"
done
export PATH="$RUNNER_TEMP/bin:$PATH"
verify=ios/Scripts/verify.sh
check_trace() { [[ "$(cat "$TRACE")" == "$1" ]] || exit 1; }
phase=invalid-build
for other in "$RUNNER_TEMP/not-a-test-build" "$RUNNER_TEMP/outside/melody-abcdef"; do
    mkdir -p "$other/Simulator/Build/Products"
    if MELODY_TEST_BUILD="$other" bash "$verify" simulator-test >/dev/null 2>&1; then exit 1; fi
    [[ -d "$other" && ! -e "$TRACE" ]] || exit 1
done
phase=simulator-build
bash "$verify" simulator-build >/dev/null
export MELODY_TEST_BUILD
MELODY_TEST_BUILD="$(sed 's/^directory=//' "$GITHUB_OUTPUT")"
phase=simulator-test
bash "$verify" simulator-test >/dev/null
[[ ! -e "$MELODY_TEST_BUILD" ]] || exit 1
check_trace $'build-for-testing\ncreate\ndelete\ncreate\ntest-without-building\ndelete'
: > "$TRACE"
phase=repeat
CASE=pass bash "$verify" simulator 2 >/dev/null
check_trace $'build-for-testing\ncreate\ntest-without-building\ndelete\ncreate\ntest-without-building\ndelete'
for setup in ax-daemon-once ax-future-once; do
    phase="$setup"
    : > "$TRACE"
    CASE="$setup" bash "$verify" simulator >"$RUNNER_TEMP/diagnostic"
    grep -q 'Retrying simulator setup with the same test build' "$RUNNER_TEMP/diagnostic"
    check_trace $'build-for-testing\ncreate\ntest-without-building\ndelete\ncreate\ntest-without-building\ndelete'
done
for failure in offline ax-always ax-boot ax-started ax-future-started ax-assertion ax-future-assertion ax-other ax-missing assertion empty partial plaintext; do
    phase="$failure"
    : > "$TRACE"
    if [[ "$failure" == plaintext ]]; then
        python3 - "$store/vault.sqlite" <<'PY'
import sys
with open(sys.argv[1], "r+b") as fixture:
    fixture.write(b"SQLite format 3\x00")
PY
    fi
    if CASE="$failure" bash "$verify" simulator >"$RUNNER_TEMP/diagnostic" 2>&1; then exit 1; fi
    if [[ "$failure" == offline ]]; then
        check_trace $'build-for-testing\ncreate\ndelete\ncreate\ndelete'
    elif [[ "$failure" == ax-always ]]; then
        check_trace $'build-for-testing\ncreate\ntest-without-building\ndelete\ncreate\ntest-without-building\ndelete'
    elif [[ "$failure" == ax-boot ]]; then
        check_trace $'build-for-testing\ncreate\ndelete\ncreate\ntest-without-building\ndelete'
    else
        check_trace $'build-for-testing\ncreate\ntest-without-building\ndelete'
    fi
done
phase=post-clone
export CI_XCODEBUILD_ACTION=test-without-building CI_RESULT_BUNDLE_PATH="$RUNNER_TEMP/fixture"
CI_XCODE_CLOUD=TRUE CI_PRIMARY_REPOSITORY_PATH="$RUNNER_TEMP" bash ios/ci_scripts/ci_post_clone.sh
for phase in build-for-testing archive; do
    CASE=empty CI_XCODEBUILD_ACTION="$phase" bash ios/ci_scripts/ci_post_xcodebuild.sh
done
phase=post-build
bash ios/ci_scripts/ci_post_xcodebuild.sh >/dev/null
for incomplete in empty partial; do
    phase="post-build-$incomplete"
    if CASE="$incomplete" bash ios/ci_scripts/ci_post_xcodebuild.sh >/dev/null 2>&1; then exit 1; fi
done
echo "Checked simulator reuse, bounded setup retry, diagnostics, test failure and storage rejection"
