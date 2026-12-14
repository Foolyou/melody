#!/bin/sh
exec xcrun --sdk "$PLATFORM_NAME" clang -target "$MELODY_TARGET" -isysroot "$SDKROOT" "$@"
