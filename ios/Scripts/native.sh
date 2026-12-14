set -eu
export PATH="$PATH:/opt/homebrew/bin:/usr/local/go/bin:/usr/local/bin"
export MELODY_TARGET="arm64-apple-ios$IPHONEOS_DEPLOYMENT_TARGET"
case "$PLATFORM_NAME" in
  iphonesimulator) export MELODY_TARGET="$MELODY_TARGET-simulator" ;;
  iphoneos) ;;
  *) exit 1 ;;
esac
cd "$SRCROOT/../native"
export GOOS=ios GOARCH=arm64 CGO_ENABLED=1 CC="$SRCROOT/Scripts/cc.sh"
go build -buildmode=c-archive -trimpath -buildvcs=false -mod=readonly -ldflags="-s -w" -o "$DERIVED_FILE_DIR/libMelody.a" ./bridge
