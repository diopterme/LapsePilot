#!/bin/bash
# 코드판(맥·리눅스): 서버와 데몬을 빌드하고, 서버를 뒤에 켠 뒤 화면을 연다. 이 창은 닫아도 된다.
# 이미 켜져 있으면 화면만 연다. 끄는 곳은 화면의 [프로그램 끄기] 하나. 맥은 LapsePilot.command가 이것을 부른다
cd "$(dirname "$0")" || exit 1

URL=http://127.0.0.1:47811/
LOG=data/lapsepilot.log
LOG_LIMIT_BYTES=5000000     # 넘으면 켤 때 새 파일로 (옛 것은 .1 하나만)
# 지난 실행이 남긴 데몬이 카메라 찾기 중이면 끄는 데만 60초까지 걸린다
START_TIMEOUT_S=90

fail() {
    echo "$1" >&2
    [ ! -f "$LOG" ] || tail -n 40 "$LOG" >&2
    read -r -p "엔터를 누르면 닫힙니다"
    exit 1
}

ours() { curl -fs -m 2 "${URL}api/state" 2>/dev/null | grep -q '"desktop"'; }

open_window() {
    # 주소창 없는 창. 크롬·엣지가 없으면 기본 브라우저 새 탭
    local b
    for b in "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge" \
        google-chrome google-chrome-stable chromium chromium-browser microsoft-edge; do
        if command -v "$b" >/dev/null 2>&1; then
            nohup "$b" --app="$URL" >/dev/null 2>&1 &
            return
        fi
    done
    open "$URL" 2>/dev/null || xdg-open "$URL" >/dev/null 2>&1 &
}

if ! ours; then
    if curl -s -m 2 -o /dev/null "$URL"; then
        fail "47811번을 다른 프로그램이 쓰고 있습니다. 그 프로그램을 끄고 다시 누르세요."
    fi
    echo "== 서버 빌드"
    cargo build --release || fail "서버를 못 만들었습니다. Rust가 있는지 보세요 (docs/설치_방법.html)"
    echo "== 데몬 빌드"
    if [ ! -f target/daemon/CMakeCache.txt ]; then
        cmake -S daemon -B target/daemon -DCMAKE_BUILD_TYPE=Release \
            || fail "데몬을 못 만들었습니다. 소니 SDK와 cmake가 있는지 보세요 (docs/설치_방법.html)"
    fi
    cmake --build target/daemon -j || fail "데몬을 못 만들었습니다"

    mkdir -p data
    if [ -f "$LOG" ] && [ "$(wc -c < "$LOG")" -gt "$LOG_LIMIT_BYTES" ]; then mv "$LOG" "$LOG.1"; fi
    nohup target/release/lapsepilot --desktop >>"$LOG" 2>&1 </dev/null &
    SERVER=$!
    echo "== 서버 켜는 중"
    for _ in $(seq "$START_TIMEOUT_S"); do
        ours && break
        kill -0 "$SERVER" 2>/dev/null || fail "서버를 못 켰습니다. 아래 기록을 보세요 ($LOG)"
        sleep 1
    done
    ours || fail "서버가 제때(${START_TIMEOUT_S}초) 안 켜졌습니다. 아래 기록을 보세요 ($LOG)"
fi
open_window
