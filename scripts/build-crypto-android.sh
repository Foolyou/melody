set -euo pipefail
ndk=${MELODY_NDK_LINUX:-"${ANDROID_NDK_HOME:-$HOME/Android/Sdk/ndk/27.1.12297006}"}
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
grep -Eq '^Pkg.Revision *= *27\.1\.12297006[[:space:]]*$' "$ndk/source.properties"
case "$MELODY_CRYPTO_TARGET" in
    x86_64-linux-android) target=linux-x86_64 ;;
    aarch64-linux-android) target=linux-aarch64 ;;
    *) exit 1 ;;
esac
export CC="${MELODY_CRYPTO_TARGET}26-clang"
export AR=llvm-ar RANLIB=llvm-ranlib
test -x "$bin/$CC"
export PATH="$bin:$PATH"
src=$(realpath "$MELODY_CRYPTO_SOURCE")
dest=$(realpath -m "$MELODY_CRYPTO_OUTPUT")
tmp=$(mktemp -d /tmp/melody-crypto.XXXXXXXX)
cleanup() {
    if [[ "$tmp" =~ ^/tmp/melody-crypto\.[[:alnum:]]{8}$ && -d "$tmp" && ! -L "$tmp" ]];then
        rm -rf -- "$tmp"
    fi
}
trap cleanup EXIT
cd "$tmp"
cp -r "$src/." .
perl Configure "$target" no-asm no-shared no-tests no-apps no-module no-stdio no-autoload-config no-dso no-engine no-comp no-zlib no-filenames -fPIC --prefix=/build/openssl --openssldir=/build/openssl/ssl --libdir=lib
make -s -j4 build_generated
make -s -j4 libcrypto.a libssl.a
mkdir -p "$dest/lib" "$dest/include"
cp libcrypto.a libssl.a "$dest/lib/"
cp -r include/openssl "$dest/include/"
