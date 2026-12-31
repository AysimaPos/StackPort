#!/bin/sh
# Builds a fully static nginx (OpenSSL, PCRE2, zlib linked in) with Xcode CLT only.
# Usage: scripts/build-nginx.sh [<workdir>]   — default workdir: ~/Library/Caches/stackport-nginx-build
# This is the reference recipe the Rust installer reproduces (services/nginx.rs); keep them in sync.
set -eu
NGINX_VERSION="1.30.9"
OPENSSL_VERSION="3.5.8"
PCRE2_VERSION="10.48"
ZLIB_VERSION="1.3.2"
# The same digests src-tauri/resources/manifest.json pins for these four build sources; when a
# version above changes, both places change together.
NGINX_SHA256="ac9d2bdee6da1f98e12eedf25775048dab2ca2253a4979f54f0402eaaf414039"
OPENSSL_SHA256="a8f84a39918ec6415ce765d9b429d313ba97b8143169c172e734b9514464f5b2"
PCRE2_SHA256="ebcc25aadf2a51fa1fefa9b8bc9e7a79b3dae86870a0f1152a22e42befd46888"
ZLIB_SHA256="bb329a0a2cd0274d05519d61c667c062e06990d72e125ee2dfa8de64f0119d16"
WORK="${1:-$HOME/Library/Caches/stackport-nginx-build}"
PREFIX="$WORK/prefix"
export PATH="/usr/bin:/bin:/usr/sbin:/sbin"
export MACOSX_DEPLOYMENT_TARGET="14.0"
export LANG=C
mkdir -p "$WORK/src" "$PREFIX"
cd "$WORK/src"
# sha256 of $1, or nothing when the file is missing. Always succeeds, so `set -e` does not
# abort on the first run, when there is no cached tarball yet.
digest_of() {
  if [ -f "$1" ]; then shasum -a 256 "$1" | awk '{print $1}'; fi
}

# fetch <url> <file> <sha256>. A cached tarball is reused only when its digest matches: size
# alone cannot tell a complete download from a truncated or swapped one. A freshly downloaded
# file that still does not match is a hard stop — a corrupt source must never reach ./configure.
fetch() {
  if [ "$(digest_of "$2")" = "$3" ]; then
    return 0
  fi
  rm -f "$2"
  curl -L --fail --retry 3 -o "$2" "$1"
  got="$(digest_of "$2")"
  if [ "$got" != "$3" ]; then
    echo "build-nginx: sha256 mismatch for $2 — expected $3, got ${got:-<none>}" >&2
    exit 1
  fi
}

# extract <dir> <file> <sha256>. `<dir>/.extracted` records which tarball the tree came from, so
# a source directory left behind by an older version — or by an untar that was killed halfway —
# is replaced instead of silently built.
extract() {
  if [ "$(cat "$1/.extracted" 2>/dev/null)" = "$3" ]; then
    return 0
  fi
  rm -rf "$1"
  tar -xzf "$2"
  printf '%s\n' "$3" > "$1/.extracted"
}

fetch "https://nginx.org/download/nginx-$NGINX_VERSION.tar.gz" "nginx-$NGINX_VERSION.tar.gz" "$NGINX_SHA256"
fetch "https://github.com/openssl/openssl/releases/download/openssl-$OPENSSL_VERSION/openssl-$OPENSSL_VERSION.tar.gz" "openssl-$OPENSSL_VERSION.tar.gz" "$OPENSSL_SHA256"
fetch "https://github.com/PCRE2Project/pcre2/releases/download/pcre2-$PCRE2_VERSION/pcre2-$PCRE2_VERSION.tar.gz" "pcre2-$PCRE2_VERSION.tar.gz" "$PCRE2_SHA256"
fetch "https://github.com/madler/zlib/releases/download/v$ZLIB_VERSION/zlib-$ZLIB_VERSION.tar.gz" "zlib-$ZLIB_VERSION.tar.gz" "$ZLIB_SHA256"
extract "nginx-$NGINX_VERSION" "nginx-$NGINX_VERSION.tar.gz" "$NGINX_SHA256"
extract "openssl-$OPENSSL_VERSION" "openssl-$OPENSSL_VERSION.tar.gz" "$OPENSSL_SHA256"
extract "pcre2-$PCRE2_VERSION" "pcre2-$PCRE2_VERSION.tar.gz" "$PCRE2_SHA256"
extract "zlib-$ZLIB_VERSION" "zlib-$ZLIB_VERSION.tar.gz" "$ZLIB_SHA256"
cd "nginx-$NGINX_VERSION"
./configure \
  --prefix="$PREFIX" \
  --sbin-path=bin/nginx \
  --conf-path=conf/nginx.conf \
  --pid-path=run/nginx.pid \
  --error-log-path=logs/error.log \
  --http-log-path=logs/access.log \
  --http-client-body-temp-path=tmp/client_body \
  --http-proxy-temp-path=tmp/proxy \
  --http-fastcgi-temp-path=tmp/fastcgi \
  --http-uwsgi-temp-path=tmp/uwsgi \
  --http-scgi-temp-path=tmp/scgi \
  --with-pcre="../pcre2-$PCRE2_VERSION" --with-pcre-jit \
  --with-zlib="../zlib-$ZLIB_VERSION" \
  --with-openssl="../openssl-$OPENSSL_VERSION" \
  --with-openssl-opt="no-apps no-docs no-tests no-legacy no-module" \
  --with-http_ssl_module --with-http_v2_module --with-http_realip_module \
  --with-http_gzip_static_module --with-http_gunzip_module \
  --with-http_stub_status_module --with-http_sub_module \
  --with-threads --with-cc-opt="-O2"
make -j"$(sysctl -n hw.ncpu)"
make install
echo "=== result ==="
"$PREFIX/bin/nginx" -v
otool -L "$PREFIX/bin/nginx"
ls "$PREFIX/conf"
