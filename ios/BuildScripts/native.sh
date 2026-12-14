set -eu
if [ -d "$SRCROOT/build/cloud" ]; then
  export GOROOT="$SRCROOT/build/cloud/go" GOMODCACHE="$SRCROOT/build/cloud/modules"
  export GOTOOLCHAIN=local GOWORK=off GOENV=off GOPROXY=off
  test -x "$GOROOT/bin/go"
  export PATH="$GOROOT/bin:$PATH"
else
  export PATH="$PATH:/opt/homebrew/bin:/usr/local/go/bin:/usr/local/bin"
fi
case "$PLATFORM_NAME" in
  iphonesimulator) GOOS=ios; deployment="-mios-simulator-version-min=$IPHONEOS_DEPLOYMENT_TARGET" ;;
  iphoneos) GOOS=ios; deployment="-miphoneos-version-min=$IPHONEOS_DEPLOYMENT_TARGET" ;;
  macosx) GOOS=darwin; deployment="-mmacosx-version-min=$MACOSX_DEPLOYMENT_TARGET" ;;
  *) exit 1 ;;
esac
cd "$SRCROOT/../native"
export GOOS CGO_ENABLED=1
export CC="$(xcrun --sdk "$PLATFORM_NAME" --find clang)"
export GOCACHE="$(go env GOCACHE)/melody-$PLATFORM_NAME"
set --
for arch in $ARCHS; do
  case "$GOOS/$arch" in
    ios/arm64|darwin/arm64) export GOARCH=arm64 ;;
    darwin/x86_64) export GOARCH=amd64 ;;
    *) echo "Unsupported native transport architecture" >&2; exit 1 ;;
  esac
  export CGO_CFLAGS="-isysroot \"$SDKROOT\" $deployment -arch $arch"
  export CGO_CXXFLAGS="$CGO_CFLAGS" CGO_LDFLAGS="$CGO_CFLAGS"
  archive="$DERIVED_FILE_DIR/libMelody-$arch.a"
  go build -buildmode=c-archive -trimpath -buildvcs=false -mod=readonly -ldflags="-s -w" -o "$archive" ./bridge
  set -- "$@" "$archive"
done
test "$#" -gt 0
if [ "$#" -eq 1 ]; then
  cp "$1" "$DERIVED_FILE_DIR/libMelody.a"
else
  xcrun lipo -create "$@" -output "$DERIVED_FILE_DIR/libMelody.a"
fi
