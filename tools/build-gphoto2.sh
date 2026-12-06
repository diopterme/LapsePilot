#!/bin/bash
# libgphoto2 새 판 + gphoto2판 데몬을 만든다. 리눅스(파이 또는 같은 칩)에서 돈다.
#
#   tools/build-gphoto2.sh [프로젝트 폴더]
#     → target/gphoto2/lib                       돌릴 때 쓰는 라이브러리 (완성본에 들어간다)
#     → target/daemon-gphoto2/lapsepilotd-gp     데몬
#     → target/libgphoto2-<판>.tar.xz             원래 코드. LGPL이라 완성본과 같이 올린다 (make-bundle.sh)
#
# 파이에 원래 든 2.5.31로는 a7R5가 연결되지 않았다 (2026-12-06 시험). 그래서 새 판을 우리가 넣는다.
# 필요한 것: build-essential cmake pkg-config libltdl-dev libusb-1.0-0-dev curl xz-utils
set -euo pipefail

VERSION=2.5.34
SHA256=51993f5d9bfb6b4e5925cbbe5883085791bff6f81bcacb8ffe1b783ce76d586a
URL=https://github.com/gphoto/libgphoto2/releases/download/v$VERSION/libgphoto2-$VERSION.tar.xz
# 설치된 자리. 라이브러리가 카메라 부품(camlibs·iolibs)을 이 경로에서 찾는다 — 다른 곳에 두면 카메라를 못 연다
PREFIX=/opt/lapsepilot/target/gphoto2

ROOT=$(cd "${1:-$(dirname "$0")/..}" && pwd)
OUT=$ROOT/target
STAGE=$OUT/gphoto2-stage          # 머리 파일까지 다 든 설치본. 데몬을 만들 때만 쓴다
TARBALL=$OUT/libgphoto2-$VERSION.tar.xz
mkdir -p "$OUT"

if [ ! -f "$OUT/gphoto2/VERSION" ] || [ "$(cat "$OUT/gphoto2/VERSION")" != "$VERSION" ]; then
    echo "== libgphoto2 $VERSION 만들기 (몇 분 걸린다)"
    if [ ! -f "$TARBALL" ]; then
        curl -fsSL -o "$TARBALL.part" "$URL"
        mv "$TARBALL.part" "$TARBALL"
    fi
    echo "$SHA256  $TARBALL" | sha256sum -c --quiet
    WORK=$(mktemp -d)
    trap 'rm -rf "$WORK"' EXIT
    tar xf "$TARBALL" -C "$WORK"
    cd "$WORK/libgphoto2-$VERSION"
    # ptp2 하나로 소니·캐논·니콘·후지 등 USB 카메라를 다 다룬다. 사진 파일 해석 등은 안 쓰므로 뺀다
    ./configure --prefix="$PREFIX" --with-camlibs=ptp2 --disable-nls \
        --without-libexif --without-libxml-2.0 --without-libcurl --without-gdlib --without-jpeg \
        > "$WORK/configure.log" 2>&1 || { tail -30 "$WORK/configure.log" >&2; exit 1; }
    make -j"$(nproc)" > "$WORK/make.log" 2>&1 || { tail -30 "$WORK/make.log" >&2; exit 1; }
    rm -rf "$STAGE"
    make install DESTDIR="$STAGE" > "$WORK/install.log" 2>&1 || { tail -30 "$WORK/install.log" >&2; exit 1; }
    cd "$ROOT"
    # 돌릴 때 쓰는 것만 (.so와 camlibs·iolibs). 머리 파일·.la·.a·pkgconfig는 뺀다
    rm -rf "$OUT/gphoto2"
    mkdir -p "$OUT/gphoto2"
    cp -a "$STAGE$PREFIX/lib" "$OUT/gphoto2/"
    find "$OUT/gphoto2" \( -name '*.la' -o -name '*.a' \) -delete
    rm -rf "$OUT/gphoto2/lib/pkgconfig"
    echo "$VERSION" > "$OUT/gphoto2/VERSION"
fi

echo "== gphoto2판 데몬"
# pkg-config가 주는 경로 앞에 STAGE를 붙여 여기서 만든 판을 쓴다. 돌 때는 PREFIX에서 찾게 박아 둔다
export PKG_CONFIG_PATH=$STAGE$PREFIX/lib/pkgconfig PKG_CONFIG_SYSROOT_DIR=$STAGE
cmake -S "$ROOT/daemon-gphoto2" -B "$OUT/daemon-gphoto2" -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_SKIP_BUILD_RPATH=ON \
    -DCMAKE_EXE_LINKER_FLAGS="-Wl,-rpath,$PREFIX/lib -Wl,-rpath-link,$STAGE$PREFIX/lib" > /dev/null
cmake --build "$OUT/daemon-gphoto2" -j"$(nproc)" --target lapsepilotd-gp
echo "   $OUT/daemon-gphoto2/lapsepilotd-gp"
