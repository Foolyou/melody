set -euo pipefail

revision=27.1.12297006
ndk="${ANDROID_HOME:?}/ndk/$revision"
archive="${RUNNER_TEMP:?}/android-ndk-r27b-linux.zip"
url=https://dl.google.com/android/repository/android-ndk-r27b-linux.zip
sha=33e16af1a6bbabe12cad54b2117085c07eab7e4fa67cdd831805f0e94fd826c1

installed() {
    local bin="$1/toolchains/llvm/prebuilt/linux-x86_64/bin"
    test -f "$1/source.properties" &&
        grep -Fxq "Pkg.Revision = $revision" "$1/source.properties" &&
        test -x "$bin/clang" && test -x "$bin/llvm-ar" && test -x "$bin/llvm-ranlib"
}

verified() {
    test -f "$archive" && printf '%s  %s\n' "$sha" "$archive" | sha256sum --check --status
}

if installed "$ndk"; then
    exit 0
fi
if test -e "$ndk"; then
    echo "Incomplete NDK installation. Use a clean SDK directory." >&2
    exit 1
fi
for attempt in 1 2 3; do
    if verified; then break; fi
    echo "Downloading Android NDK r27b, attempt $attempt"
    if curl --silent --show-error --fail --proto '=https' --proto-redir '=https' \
        --location --connect-timeout 20 --max-time 240 --output "$archive" "$url" && verified; then
        break
    fi
    sleep "$((attempt * 2))"
done
if ! verified; then
    echo "Android NDK archive missing or checksum incorrect." >&2
    exit 1
fi
mkdir -p "$ANDROID_HOME/ndk"
staging=$(mktemp -d "$ANDROID_HOME/ndk/.melody.XXXXXXXX")
unzip -q "$archive" -d "$staging"
installed "$staging/android-ndk-r27b"
mv -T -n "$staging/android-ndk-r27b" "$ndk"
rmdir "$staging"
installed "$ndk"
