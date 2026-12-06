#!/bin/bash
# 파이 화면 앱 켜기·끄기 — root로 돈다. 설정 화면(서버, sudoers로 허락)과 install.sh가 부른다.
#
#   screen.sh on    파이에 꽂은 모니터에 LapsePilot만 전체 화면으로 (처음엔 브라우저를 받는다 — 인터넷 필요)
#   screen.sh off   끈다. 받은 브라우저는 그대로 둔다
set -euo pipefail

USER_NAME=lapsepilot
HERE=/opt/lapsepilot/deploy
TYPE_FILE=/var/lib/lapsepilot/install-type     # 1 = 폰으로, 3 = 파이 화면. 새 판을 깔 때 이 값대로 다시 켠다
UNIT=lapsepilot-kiosk.service

case "${1:-}" in
    on)
        # cage(전체 화면 하나짜리 창 관리자) + 크로미움 + 화면 끄기 도구 + 한글 글꼴(Lite판에는 없어 글자가 네모로 나온다)
        PKGS=(cage chromium seatd swayidle wlopm fonts-nanum)
        MISSING=()
        for p in "${PKGS[@]}"; do
            [ "$(dpkg-query -W -f='${Status}' "$p" 2>/dev/null)" = "install ok installed" ] || MISSING+=("$p")
        done
        if [ ${#MISSING[@]} -gt 0 ]; then
            apt-get update -qq || { echo "인터넷이 안 됩니다. 인터넷 되는 와이파이에 붙인 뒤 다시 해 주세요" >&2; exit 1; }
            DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "${MISSING[@]}" > /dev/null
        fi
        # 화면·키보드·마우스를 로그인 없이 쓰려면 seatd가 빌려줘야 한다.
        # 없는 그룹을 같이 주면 통째로 실패하므로 하나씩 (기계마다 이름이 있고 없다)
        for g in video input render seat _seatd; do
            if getent group "$g" >/dev/null; then usermod -aG "$g" "$USER_NAME"; fi
        done
        systemctl enable --now seatd.service
        install -m 644 "$HERE/$UNIT" /etc/systemd/system/
        systemctl daemon-reload
        systemctl enable "$UNIT"
        systemctl restart "$UNIT"
        echo 3 > "$TYPE_FILE"
        ;;
    off)
        systemctl disable --now "$UNIT" 2>/dev/null || true
        rm -f "/etc/systemd/system/$UNIT"
        systemctl daemon-reload
        echo 1 > "$TYPE_FILE"
        ;;
    *)
        echo "쓰는 법: $0 on|off" >&2
        exit 2
        ;;
esac
