#!/bin/sh
# 소니 카메라가 붙은 USB 장치를 껐다 켠다 — 워치독의 마지막 복구 단계 (서버가 인자 없이 부른다).
# 성공하면 0, 카메라를 못 찾거나 실패하면 0이 아닌 값.
#
# 설치는 install.sh가 한다 (sudoers에 이 경로가 들어 있어야 비밀번호 없이 돈다)
set -eu

SONY_VENDOR=054c
SETTLE_S=2       # 껐다 켜기 사이
ENUMERATE_S=3    # 다시 잡히기를 기다리는 시간

# 서버는 sudo 없이 부른다 — 여기서 한 번만 올린다
[ "$(id -u)" -eq 0 ] || exec sudo -n "$0" "$@"

found=0
for device in /sys/bus/usb/devices/*/; do
    [ -f "${device}idVendor" ] || continue
    [ "$(cat "${device}idVendor")" = "$SONY_VENDOR" ] || continue
    [ -w "${device}authorized" ] || continue
    echo "usb-reset: $(basename "$device")" >&2
    echo 0 > "${device}authorized"
    sleep "$SETTLE_S"
    echo 1 > "${device}authorized"
    found=1
done

if [ "$found" -eq 0 ]; then
    echo "usb-reset: 소니 카메라를 USB에서 못 찾았다" >&2
    exit 1
fi

sleep "$ENUMERATE_S"
