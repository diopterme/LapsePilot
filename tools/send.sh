#!/bin/bash
# 맥(또는 리눅스 노트북)에 있는 코드를 컨트롤러의 ~/lapsepilot 으로 복사하고, 컨트롤러에서 설치(deploy/install.sh)까지 돌린다.
#
#   ./tools/send.sh                  기억해 둔 주소로 먼저 붙어 보고, 못 찾으면 주소를 묻는다. 아이디는 처음 한 번 묻는다
#   ./tools/send.sh pi@lapsepilot.local
#   맥에서는 프로젝트 폴더의 컨트롤러로_보내기.command 를 더블클릭해도 된다
#
# 비밀번호는 저장하지 않는다. SSH 키가 있으면 안 묻고, 없으면 ssh가 한 번 묻는다.
set -euo pipefail

# 처음 보낼 때 먼저 찾아보는 주소 (IP나 이름.local)
PI_HOST="LapsePilot.local"
# 한 번 붙은 주소·아이디를 적어 둔다. 맥에만 둔다 — 코드와 같이 컨트롤러·git으로 안 간다
SAVED=$HOME/.lapsepilot-send
[ -e "$SAVED" ] || [ ! -f "$HOME/.camstation-send" ] || mv "$HOME/.camstation-send" "$SAVED"     # 이름 바꾸기 전에 적어 둔 주소

ROOT=$(cd "$(dirname "$0")/.." && pwd)
DEST=lapsepilot
CONNECT_TIMEOUT_S=5
READY_WAIT_S=60          # 설치 끝나고 서버가 다시 켜지기를 기다리는 시간

reachable() {
    # 파이썬은 맥의 로컬 네트워크 권한에 막힐 수 있어 nc를 쓴다. 맥 nc는 -G가 연결 제한 시간이다
    if [ "$(uname)" = Darwin ]; then
        nc -z -G "$CONNECT_TIMEOUT_S" "$1" 22 >/dev/null 2>&1
    else
        nc -z -w "$CONNECT_TIMEOUT_S" "$1" 22 >/dev/null 2>&1
    fi
}

yes_no() {
    local answer
    # 한글은 입력기를 바꿔야 해서 y/n으로 묻는다
    read -rp "$1 (y/n) [n]: " answer
    case "$answer" in y|Y|yes|예) return 0 ;; *) return 1 ;; esac
}

if [ $# -ge 1 ] && [[ $1 == *@* ]]; then
    USER_NAME=${1%@*}
    HOST=${1#*@}
else
    SAVED_HOST= SAVED_USER=
    if [ -f "$SAVED" ]; then
        { read -r SAVED_HOST; read -r SAVED_USER; } < "$SAVED" || true
    fi
    HOST=${SAVED_HOST:-$PI_HOST}
    USER_NAME=$SAVED_USER
    if reachable "$HOST"; then
        echo "컨트롤러 주소: $HOST"
    else
        echo "$HOST 에서 컨트롤러를 못 찾았습니다"
        read -rp "컨트롤러 주소: " HOST
        USER_NAME=          # 다른 기계일 수 있다 — 아이디도 다시 묻는다
    fi
    if [ -z "$USER_NAME" ]; then
        read -rp "아이디${SAVED_USER:+ [$SAVED_USER]}: " USER_NAME
        USER_NAME=${USER_NAME:-$SAVED_USER}
    fi
fi
[ -n "$HOST" ] && [ -n "$USER_NAME" ] || { echo "주소와 아이디를 넣어 주세요" >&2; exit 1; }
reachable "$HOST" || { echo "$HOST 에서 컨트롤러를 못 찾았습니다. 켜져 있고 같은 와이파이인지 확인하세요" >&2; exit 1; }

# 비밀번호를 한 번만 묻도록 연결 하나를 같이 쓴다
SOCKET_DIR=$(mktemp -d)
trap 'ssh -o ControlPath="$SOCKET_DIR/c" -O exit x 2>/dev/null; rm -rf "$SOCKET_DIR"' EXIT
SSH="ssh -o ControlMaster=auto -o ControlPath=$SOCKET_DIR/c -o ControlPersist=60"
TARGET=$USER_NAME@$HOST

$SSH "$TARGET" true \
    || { echo "$TARGET 에 못 들어갔습니다. 아이디가 틀렸으면 $SAVED 를 지우고 다시 보내세요" >&2; exit 1; }
printf '%s\n%s\n' "$HOST" "$USER_NAME" > "$SAVED"

$SSH "$TARGET" 'command -v rsync >/dev/null' \
    || { echo "컨트롤러에 rsync가 없습니다. 컨트롤러에서: sudo apt install rsync" >&2; exit 1; }

# 보내면 서버가 다시 켜진다. 켜지면 촬영을 이어받지만 그 사이 컷이 빠질 수 있다
CUT=$($SSH "$TARGET" python3 - 2>/dev/null <<'PY' || true
import json, urllib.request
try:
    state = json.load(urllib.request.urlopen("http://127.0.0.1/api/state", timeout=3))
except Exception:
    state = {}          # 서버가 꺼져 있거나 아직 설치 전
if state.get("running"):
    print(state.get("cut", "?"))
PY
)
if [ -n "$CUT" ]; then
    yes_no "촬영 중입니다 (${CUT}컷째). 보내면 서버가 다시 켜지는 동안 컷이 빠질 수 있습니다. 그래도 보낼까요?" \
        || { echo "안 보냈습니다. 컨트롤러는 그대로입니다"; exit 0; }
fi


# 서버는 여기서 컨트롤러용으로 빌드한다 — 파이에서 빌드하면 수십 분 걸린다
ARCH=$($SSH "$TARGET" uname -m)
case "$ARCH" in
    aarch64) RUST_TARGET=aarch64-unknown-linux-gnu ;;
    x86_64)  RUST_TARGET=x86_64-unknown-linux-gnu ;;
    *) echo "모르는 칩: $ARCH" >&2; exit 1 ;;
esac
command -v cargo-zigbuild >/dev/null || {
    echo "다른 기계용 빌드 도구가 없습니다. 처음 한 번: brew install zig && cargo install --locked cargo-zigbuild" >&2
    exit 1
}
echo "== 서버 빌드 ($ARCH)"
rustup target add "$RUST_TARGET" >/dev/null 2>&1 || true
# .2.31: 이 glibc 이상이면 돈다 (라즈베리파이 OS bookworm은 2.36)
(cd "$ROOT" && cargo zigbuild --release --target "$RUST_TARGET.2.31")

echo "== 복사: $ROOT → $TARGET:~/$DEST"
# 맥·윈도우용 소니 부품은 컨트롤러에 필요 없다. bin/은 아래에서 따로 보낸다
rsync -az --delete -e "$SSH" --exclude-from "$ROOT/tools/rsync-exclude.txt" \
    --exclude /vendor/crsdk/lib/mac-universal --exclude /vendor/crsdk/lib/win64 --exclude /bin \
    "$ROOT/" "$TARGET:$DEST/"
rsync -az -e "$SSH" "$ROOT/target/$RUST_TARGET/release/lapsepilot" "$TARGET:$DEST/bin/"

echo "== 컨트롤러에서 설치"
# -t: 설치 중 sudo가 비밀번호를 물으면 여기서 답할 수 있게
$SSH -t "$TARGET" "sudo ~/$DEST/deploy/install.sh"

URL="http://$HOST/"
echo "== 화면 열기: $URL"
for _ in $(seq "$READY_WAIT_S"); do
    curl -fs -m 2 -o /dev/null "${URL}api/state" && break
    sleep 1
done
if command -v open >/dev/null; then
    open "$URL"
elif command -v xdg-open >/dev/null; then
    xdg-open "$URL" >/dev/null 2>&1 &
fi
