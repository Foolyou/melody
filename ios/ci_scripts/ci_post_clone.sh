#!/bin/sh
set -eu
umask 077
cd "${CI_PRIMARY_REPOSITORY_PATH:-$(dirname "$0")/../..}"
if [ -n "${CI_XCODE_CLOUD:-}" ]; then
  python3 ios/ci_scripts/configure_signing.py
fi
version="$(awk '$1 == "go" {print $2}' native/go.mod)"
case "$version/$(uname -sm)" in
  "1.27.5/Darwin arm64")
    arch=arm64
    digest=fc3e42ad253316ca380b8c79650e5949a2070035240bcba14020400eef19d2b0
    ;;
  "1.27.5/Darwin x86_64")
    arch=amd64
    digest=830cfc7aa9cac957f03908131bee2a0e0e5d5b22f1596e2b5dcdd8740e1ee597
    ;;
  *) echo "No verified Go toolchain for this version and host" >&2; exit 1 ;;
esac

mkdir -p ios/build
tools="$PWD/ios/build/cloud"
mkdir "$tools"
(
  cd "$tools"
  file="go$version.darwin-$arch.tar.gz"
  curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
    --retry 3 --connect-timeout 20 --max-time 240 "https://go.dev/dl/$file" -o "$file"
  printf '%s  %s\n' "$digest" "$file" | shasum -a 256 -c -
  tar -xzf "$file"
  rm "$file"
)

cd native
export GOROOT="$tools/go" GOMODCACHE="$tools/modules" GOTOOLCHAIN=local GOWORK=off GOENV=off
export PATH="$GOROOT/bin:$PATH"
go version
go mod download
go mod verify
git diff --quiet HEAD -- go.mod go.sum || { echo "Unexpected Go dependency changes" >&2; exit 1; }
