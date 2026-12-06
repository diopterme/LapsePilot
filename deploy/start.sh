#!/bin/sh
# 서버 켜기 (lapsepilot.service가 부른다). 소니 SDK를 넣었으면 소니판 데몬, 아니면 gphoto2판.
set -eu

ROOT=/opt/lapsepilot
STATE=/var/lib/lapsepilot
# 설정 화면에서 올린 소니 SDK가 풀리는 곳 (server/src/setup.rs crsdk_dir과 같게)
CRSDK=$STATE/data/crsdk

if [ -f "$ROOT/target/daemon/libCr_Core.so" ]; then
    # 코드판: vendor/crsdk를 넣고 파이에서 만든 데몬 (만들 때 소니 파일이 옆에 복사된다)
    DAEMON=$ROOT/target/daemon/lapsepilotd
elif [ -f "$CRSDK/libCr_Core.so" ] && [ -x "$ROOT/target/daemon/lapsepilotd" ]; then
    # libCr_Core가 CrAdapter/를 실행 파일 옆에서 찾는다 — 데몬을 소니 파일 옆에 둔다. 새 판이 오면 바꿔 둔다
    cmp -s "$ROOT/target/daemon/lapsepilotd" "$CRSDK/lapsepilotd" || cp "$ROOT/target/daemon/lapsepilotd" "$CRSDK/"
    DAEMON=$CRSDK/lapsepilotd
    # 새 판 데몬이 옛 소니 SDK와 안 맞으면 서버째 꺼졌다 켜지기를 되풀이해 화면도 못 연다 — 미리 띄워 보고 gphoto2로 (server/src/setup.rs check_daemon과 같은 검사)
    if ! LD_BIND_NOW=1 "$DAEMON" --check 2>&1 | grep -q "usage:"; then
        echo "소니판 데몬이 이 소니 SDK와 맞지 않습니다 — gphoto2로 찍습니다. 설정 화면에서 소니 SDK를 다시 넣어 주세요" >&2
        DAEMON=$ROOT/target/daemon-gphoto2/lapsepilotd-gp
    fi
else
    DAEMON=$ROOT/target/daemon-gphoto2/lapsepilotd-gp
fi

exec "$ROOT/bin/lapsepilot" \
    --daemon-bin "$DAEMON" \
    --save-dir "$STATE/images" \
    --data-dir "$STATE/data" \
    --port 80
