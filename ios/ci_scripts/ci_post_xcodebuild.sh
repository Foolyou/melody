#!/bin/bash
set -euo pipefail
if [[ "${CI_XCODEBUILD_ACTION:-}" == test-without-building ]]; then
    xcrun xcresulttool get test-results summary --path "${CI_RESULT_BUNDLE_PATH:?}" |
        python3 -B "$(dirname "$0")/test_results.py"
fi
