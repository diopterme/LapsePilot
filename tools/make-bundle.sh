#!/bin/bash
# 라즈베리파이에서 "완성본"을 만든다. 한 줄 설치(deploy/get.sh)가 이것을 받아 깐다.
#
#   ./tools/make-bundle.sh [모을 폴더] [나온곳]     기본: 설치된 곳(/opt/lapsepilot) → ./release
#
# 나오는 것 — 셋 다 릴리즈에 올린다:
#   lapsepilot-linux-<칩>.tar.gz   완성본 (이름이 늘 같아야 get.sh가 "최신"으로 받는다)
#   get.sh                         한 줄 설치가 받는 스크립트
#   libgphoto2-<판>.tar.xz          완성본에 든 gphoto2의 원래 코드 (LGPL — 같은 곳에서 받을 수 있게 둔다)
#
# 소니 SDK 파일(.so·CrAdapter·머리 파일)은 넣지 않는다 — 소니 약관상 나눠 줄 수 없다.
# 소니판 데몬(우리 코드)만 넣고, 사용자가 설정 화면에서 자기 SDK zip을 올리면 그 옆에 풀린다.
#
# 이 스크립트는 파이(또는 같은 칩의 리눅스)에서 돌려야 한다. 안에 든 데몬이 그 칩 전용이다.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
INSTALLED=/opt/lapsepilot      # deploy/install.sh가 데몬을 만드는 곳
if [ -n "${1:-}" ]; then SRC=$1
elif [ -x "$INSTALLED/target/daemon-gphoto2/lapsepilotd-gp" ]; then SRC=$INSTALLED
else SRC=$HERE/..
fi
SRC=$(cd "$SRC" && pwd)
mkdir -p "${2:-$PWD/release}"
OUT=$(cd "${2:-$PWD/release}" && pwd)
ARCH=$(uname -m)
NAME=lapsepilot-linux-$ARCH

[ "$(uname)" = Linux ] || { echo "파이(리눅스)에서 돌리세요. 맥에서 만든 데몬은 파이에서 안 돕니다" >&2; exit 1; }
[ -x "$SRC/bin/lapsepilot" ] || { echo "서버가 없습니다: $SRC/bin/lapsepilot (맥에서 tools/send.sh로 보낸 뒤 설치하세요)" >&2; exit 1; }
[ -x "$SRC/target/daemon-gphoto2/lapsepilotd-gp" ] && [ -f "$SRC/target/gphoto2/VERSION" ] || {
    echo "gphoto2판 데몬이 없습니다. 먼저 sudo ./deploy/install.sh 로 설치하세요 (또는 tools/build-gphoto2.sh)" >&2
    exit 1
}
GP_VERSION=$(cat "$SRC/target/gphoto2/VERSION")
GP_SOURCE=$SRC/target/libgphoto2-$GP_VERSION.tar.xz
[ -f "$GP_SOURCE" ] || { echo "gphoto2 원래 코드가 없습니다: $GP_SOURCE (tools/build-gphoto2.sh가 받아 둔다)" >&2; exit 1; }

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
DEST=$WORK/lapsepilot

echo "== 모으기 ($ARCH)"
mkdir -p "$DEST"
rsync -a --exclude-from "$HERE/rsync-exclude.txt" --exclude /docs --exclude /vendor/crsdk "$SRC/" "$DEST/"

# 만들어진 것 중 돌릴 때 쓰는 것만 (만들기 찌꺼기·시험용 프로그램은 뺀다)
mkdir -p "$DEST/target/daemon-gphoto2" "$DEST/target/daemon"
cp "$SRC/target/daemon-gphoto2/lapsepilotd-gp" "$DEST/target/daemon-gphoto2/"
cp -a "$SRC/target/gphoto2" "$DEST/target/"
if [ -x "$SRC/target/daemon/lapsepilotd" ]; then
    cp "$SRC/target/daemon/lapsepilotd" "$DEST/target/daemon/"      # 데몬 하나만. 옆의 소니 .so·CrAdapter는 안 가져간다
else
    echo "   소니판 데몬이 없습니다 — 이 완성본은 gphoto2로만 찍습니다" >&2
fi
if find "$DEST" \( -name 'libCr_*' -o -name 'libmonitor_protocol*' -o -name CrAdapter -o -name 'CameraRemote_SDK.h' \) | grep -q .; then
    echo "소니 SDK 파일이 섞였습니다. 나눠 줄 수 없는 파일이라 멈춥니다" >&2
    exit 1
fi

# 다시 만들지 않고 이 데몬을 그대로 쓰라는 표시 (install.sh가 본다)
date -u +%Y-%m-%dT%H:%M:%SZ > "$DEST/target/daemon/PREBUILT"

echo "== 묶기"
tar czf "$OUT/$NAME.tar.gz" -C "$WORK" lapsepilot
cp "$SRC/deploy/get.sh" "$GP_SOURCE" "$OUT/"
ls -l "$OUT/$NAME.tar.gz" "$OUT/get.sh" "$OUT/$(basename "$GP_SOURCE")"
