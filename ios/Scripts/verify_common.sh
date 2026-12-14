umask 077
case "${1:-}" in
  "") mode=full ;;
  --smoke) mode=smoke ;;
  *) echo "Usage: $0 [--smoke]" >&2; exit 2 ;;
esac
[ "$#" -le 1 ] || exit 2
cd "$(dirname "$0")/../.."
root="$(pwd)"
sandbox="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/melody-XXXXXX")"
out="$root/ios/build"
if [ "$mode" = smoke ]; then out="$out/smoke"; fi
mkdir -p "$out"
fixture="$sandbox/Synthetic.json"
service=""
udid=""

cleanup() {
  if [ -n "$service" ]; then
    kill "$service" 2>/dev/null || true
    wait "$service" || true
  fi
  if [ -n "$udid" ]; then
    xcrun simctl shutdown "$udid" >/dev/null 2>&1 || true
    xcrun simctl delete "$udid" >/dev/null 2>&1 || true
  fi
  if [[ -d "$sandbox" && "$sandbox" == */melody-?????? ]]; then
    rm -rf -- "$sandbox"
  fi
}
trap cleanup EXIT

run_xcode() {
  local log="$sandbox/build.log" started="$SECONDS"
  if ! xcodebuild -project ios/Melody.xcodeproj -scheme "$app" -hideShellScriptEnvironment "$@" >"$log" 2>&1; then
    local bundle="${test_bundle:-$sandbox/Test.xcresult}"
    if [[ "$1" = test || "$1" = test-without-building ]] && [ -d "$bundle" ]; then
      xcrun xcresulttool get test-results summary --path "$bundle" >"$sandbox/results.json" 2>/dev/null || true
      python3 ios/Scripts/test_report.py "$log" "$sandbox/results.json" "$app"
      grep -E '\.swift:[0-9]+:[0-9]+: (warning|error):' "$log" >"$sandbox/compiler.log" || true
      if [ -s "$sandbox/compiler.log" ]; then python3 ios/Scripts/report.py "$sandbox/compiler.log"; fi
    else
      python3 ios/Scripts/report.py "$log"
    fi
    return 1
  fi
  python3 ios/Scripts/report.py "$log" --warnings
  echo "$app $1 completed in $((SECONDS - started))s"
}

start_service() {
  MELODY_SIMULATOR_FIXTURE="$fixture" node dist/tests/mobile.js >"$sandbox/service.log" 2>&1 &
  service="$!"
  for _ in {1..120}; do
    [ -s "$fixture" ] && break
    kill -0 "$service" 2>/dev/null || break
    sleep 0.5
  done
  if [ ! -s "$fixture" ]; then echo "Isolated service failed to start"; exit 1; fi
}
