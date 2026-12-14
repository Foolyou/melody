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
  iphonesimulator) deployment="-mios-simulator-version-min=$IPHONEOS_DEPLOYMENT_TARGET" ;;
  iphoneos) deployment="-miphoneos-version-min=$IPHONEOS_DEPLOYMENT_TARGET" ;;
  *) exit 1 ;;
esac
cd "$SRCROOT/../native"
export GOOS=ios GOARCH=arm64 CGO_ENABLED=1
export CC="$(xcrun --sdk "$PLATFORM_NAME" --find clang)"
export CGO_CFLAGS="-isysroot \"$SDKROOT\" $deployment -arch arm64"
export CGO_CXXFLAGS="$CGO_CFLAGS" CGO_LDFLAGS="$CGO_CFLAGS"
export GOCACHE="$(go env GOCACHE)/melody-$PLATFORM_NAME"
go build -buildmode=c-archive -trimpath -buildvcs=false -mod=readonly -ldflags="-s -w" -o "$DERIVED_FILE_DIR/libMelody.a" ./bridge
