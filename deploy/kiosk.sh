#!/bin/bash
# 유형 ③(켜지면 바로 앱). cage(전체 화면 하나짜리 창 관리자) 안에서 이 스크립트가 돈다.
# 화면은 10분 안 만지면 끄고, 만지면 다시 켠다 (설치 3단계 답 5-B).
set -euo pipefail

PORT=${PORT:-80}
BLANK_AFTER=${BLANK_AFTER:-600}

swayidle -w timeout "$BLANK_AFTER" 'wlopm --off "*"' resume 'wlopm --on "*"' &

# 번역 창(Korean/English)이 화면 위를 가린다. chromium 156은 옵션(--disable-features=Translate)으로 안 꺼져 프로필 설정으로 끈다
PREFS=$HOME/.config/chromium/Default/Preferences
mkdir -p "$(dirname "$PREFS")"
python3 - "$PREFS" <<'PY'
import json, sys
path = sys.argv[1]
try:
    with open(path) as f:
        prefs = json.load(f)
except (OSError, ValueError):
    prefs = {}
prefs.setdefault("translate", {})["enabled"] = False
with open(path, "w") as f:
    json.dump(prefs, f)
PY

# 주소창·업데이트 알림 없이 LapsePilot만. 크로미움이 죽으면 cage가 끝나고 systemd가 다시 켠다
exec chromium \
    --ozone-platform=wayland \
    --kiosk --app="http://localhost:$PORT" \
    --noerrdialogs --disable-infobars --no-first-run \
    --hide-scrollbars \
    --password-store=basic \
    --check-for-update-interval=31536000
