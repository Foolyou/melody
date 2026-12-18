#!/bin/bash
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
case "$(uname -m)" in
    arm64) host=aarch64-apple-darwin; digest=aeb4105778ca1bd3c6b0e75768f581c656633cd51368fa61289b6a71696ac7e1 ;;
    x86_64) host=x86_64-apple-darwin; digest=33cf85df9142bc6d29cbc62fa5ca1d4c29622cddb55213a4c1a43c457fb9b2d7 ;;
    *) echo "Unsupported build host" >&2; exit 1 ;;
esac
tools="$PWD/ios/build/cloud"
mkdir -p "$tools"
cd "$tools"
curl --fail --silent --show-error --location --retry 3 --proto '=https' --proto-redir '=https' \
    "https://static.rust-lang.org/rustup/archive/1.29.0/$host/rustup-init" -o rustup-init
echo "$digest  rustup-init" | shasum -a 256 -c -
chmod 700 rustup-init
export CARGO_HOME="$tools/cargo" RUSTUP_HOME="$tools/rustup"
./rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.97.0
"$CARGO_HOME/bin/rustup" target add --toolchain 1.97.0 "$@"
