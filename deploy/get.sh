#!/bin/bash
# 한 줄 설치. 파이 터미널에 붙여 넣는다:
#
#   curl -fsSL https://github.com/diopterme/LapsePilot/releases/latest/download/get.sh | sudo bash
#
# 이 파이에 맞는 완성본을 받아 풀고 deploy/install.sh를 돌린다. 아무것도 묻지 않는다.
# 새 판도 같은 한 줄 — 설정·촬영 기록은 그대로 두고 앱만 바뀐다.
#
# 받을 곳을 바꾸려면(시험용): LAPSEPILOT_URL=<완성본 주소> 를 sudo 뒤에 준다
set -euo pipefail

# 받다 끊긴 스크립트가 반쯤 돌지 않게 전부 함수 안에 두고 맨 끝에서 부른다
main() {
    local repo=diopterme/LapsePilot
    local arch url
    [ "$(id -u)" -eq 0 ] || { echo "sudo로 실행하세요: curl … | sudo bash" >&2; exit 1; }
    arch=$(uname -m)
    # 32비트 OS도 Pi 4·5에서는 커널이 aarch64로 나온다 — 깔린 프로그램 쪽으로 본다
    if [ "$arch" != aarch64 ] || [ "$(dpkg --print-architecture)" != arm64 ]; then
        echo "64비트 라즈베리파이 OS에서만 됩니다 (이 기계: $(dpkg --print-architecture 2>/dev/null || echo "$arch"))" >&2
        exit 1
    fi
    url=${LAPSEPILOT_URL:-https://github.com/$repo/releases/latest/download/lapsepilot-linux-$arch.tar.gz}
    # 끝날 때 지우는 trap은 함수 밖에서 돈다 — local이면 그때 이름이 없다
    WORK=$(mktemp -d)
    trap 'rm -rf "$WORK"' EXIT

    echo "== LapsePilot 받기"
    curl -fL --progress-bar -o "$WORK/bundle.tar.gz" "$url" \
        || { echo "못 받았습니다: $url — 인터넷 연결을 확인하세요" >&2; exit 1; }
    tar xzf "$WORK/bundle.tar.gz" -C "$WORK"
    "$WORK/lapsepilot/deploy/install.sh" < /dev/null
}

main "$@"
