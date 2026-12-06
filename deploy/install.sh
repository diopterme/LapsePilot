#!/bin/bash
# 리눅스 컨트롤러에 LapsePilot을 올린다. 아무것도 묻지 않는다 — 화면 모드·와이파이·소니 SDK는 브라우저 설정 화면에서.
# 여러 번 돌려도 된다. 새 판을 깔 때도 이걸 다시 돌린다 (설정·기록은 그대로).
#
#   curl -fsSL <get.sh 주소> | sudo bash      완성본을 받아 이 스크립트를 돌린다 (deploy/get.sh)
#   sudo ./deploy/install.sh                  받아 둔 완성본·코드에서 (맥에서 tools/send.sh로 보냈다면 sudo ~/lapsepilot/deploy/install.sh)
#
# 이 스크립트가 하는 일
#   1. 시간대 확인        — 틀리면 예약 야간고정·랩핑이 통째로 어긋난다. 기계 설정을 따른다
#   2. 필요한 프로그램 설치 (없는 게 있을 때만 인터넷 필요)
#   3. 코드를 /opt/lapsepilot 으로 복사 (다른 곳에서 돌렸을 때)
#   4. lapsepilot 사용자·폴더 만들기
#   5. 카메라 USB 권한(udev) + 데스크톱의 카메라 자동 잡기 끄기
#   6. 시계·전원·화면·와이파이 명령 허락(sudoers)
#   7. USB 리셋 스크립트
#   8. 데몬 — 완성본엔 만들어져 있다. 코드판이면 gphoto2판을 만들고, 소니 SDK가 있으면 소니판도
#   9. 서버 확인 (맥에서 이 기계용으로 만들어 보낸 bin/lapsepilot)
#  10. systemd 유닛 등록 + (다시) 켜기
#  11. 파이 화면 앱 — 전에 켜 두었으면 다시 켠다 (켜고 끄기는 설정 화면)
#  12. 와이파이 감시 유닛 — 파이 와이파이는 설정 화면에서 만든다
#  끝. 주소와 QR을 띄운다
set -euo pipefail

TIMEZONE=${TIMEZONE:-}
USER_NAME=lapsepilot
PREFIX=/opt/lapsepilot
STATE=/var/lib/lapsepilot
SRC=$(cd "$(dirname "$0")/.." && pwd)
HERE=$PREFIX/deploy
AP_NAME=lapsepilot-ap
AP_ADDR=10.42.0.1        # NetworkManager가 나눠 주는 주소

[ "$(id -u)" -eq 0 ] || { echo "sudo로 실행하세요" >&2; exit 1; }

[ $# -eq 0 ] || { echo "묻는 것도 받는 것도 없습니다 (받은 것: $*). 설정은 브라우저 설정 화면에서 합니다" >&2; exit 1; }

# 이름을 바꾸기 전(CamStation)에 설치한 컨트롤러 — 서버를 끄고, 기록·설정·와이파이를 새 이름으로 옮긴다.
# 옛 코드 자리(/opt/camstation)는 새 자리에 설치가 끝난 뒤 지운다 (맨 끝)
OLD=camstation
if [ -d "/var/lib/$OLD" ] || [ -d "/opt/$OLD" ]; then
    echo "== 예전 이름 설치 옮기기"
    for unit in "$OLD-kiosk" "$OLD-wifi" "$OLD"; do
        systemctl disable --now "$unit.service" 2>/dev/null || true
        rm -f "/etc/systemd/system/$unit.service"
    done
    systemctl daemon-reload
    rm -f "/etc/sudoers.d/$OLD" "/etc/udev/rules.d/99-$OLD-sony.rules" \
        "/etc/NetworkManager/dnsmasq-shared.d/$OLD.conf"
    if [ -d "/var/lib/$OLD" ] && [ ! -e "$STATE" ]; then mv "/var/lib/$OLD" "$STATE"; fi
    if [ -d "/var/lib/$OLD-wifi" ] && [ ! -e "/var/lib/lapsepilot-wifi" ]; then mv "/var/lib/$OLD-wifi" /var/lib/lapsepilot-wifi; fi
    # 홈 폴더는 위에서 옮겼다. 파일 주인은 4단계에서 새 사용자로 바꾼다
    if id -u "$OLD" >/dev/null 2>&1; then userdel "$OLD"; fi
    if command -v nmcli >/dev/null && nmcli -t -f NAME connection show 2>/dev/null | grep -qx "$OLD-ap"; then
        nmcli connection modify "$OLD-ap" connection.id "$AP_NAME"     # 와이파이 이름·비밀번호는 그대로
    fi
fi

TYPE_FILE=$STATE/install-type     # 화면 모드 (deploy/screen.sh가 적는다). 새 판을 깔 때 이대로 다시 켠다
TYPE=$(cat "$TYPE_FILE" 2>/dev/null || echo 1)

echo "== 1. 시간대"
# 라즈베리파이는 OS를 구울 때 공식 도구에서 시간대를 고른다. 바꾸려면 TIMEZONE=Asia/Seoul 처럼 준다
[ -z "$TIMEZONE" ] || timedatectl set-timezone "$TIMEZONE"
# 컨트롤러에는 시계 배터리가 없다. 인터넷이 없으면 부팅할 때마다 시계가 뒤로 간다 —
# 화면에서 한 번 열면 폰 시각으로 맞춰지지만, RTC 모듈을 달면 그마저 필요 없다
timedatectl | sed 's/^/   /'

echo "== 2. 필요한 프로그램"
# rsync: 3단계 복사 · qrencode: 끝에 QR · python3: 소니 SDK zip 풀기 · libltdl7·libusb: gphoto2판 데몬
# libxml2: 소니 SDK(libCr_Core)가 쓴다 — 설정 화면에서 올릴 때 없으면 거절된다
PKGS=(rsync qrencode python3 libltdl7 libusb-1.0-0 libxml2)
# 완성본은 만들기 도구가 필요 없다
[ -f "$SRC/target/daemon/PREBUILT" ] || PKGS+=(build-essential cmake pkg-config libltdl-dev libusb-1.0-0-dev curl xz-utils)
MISSING=()
for p in "${PKGS[@]}"; do
    [ "$(dpkg-query -W -f='${Status}' "$p" 2>/dev/null)" = "install ok installed" ] || MISSING+=("$p")
done
# 다 있으면 인터넷을 안 쓴다 — 현장에서 와이파이를 쏘는 중에도 다시 보낼 수 있게
if [ ${#MISSING[@]} -eq 0 ]; then
    echo "   다 있음"
else
    apt-get update -qq || { echo "인터넷이 안 됩니다. 와이파이를 쏘는 중이면 랜선을 꽂고 다시 돌리세요" >&2; exit 1; }
    echo "   받는 중: ${MISSING[*]}"
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "${MISSING[@]}" > /dev/null
fi

echo "== 3. 코드 자리 $PREFIX"
if [ "$SRC" != "$PREFIX" ]; then
    # 빌드 결과(target/)는 남겨 둬야 다시 돌릴 때 빠르다.
    # 완성본에는 만들어진 데몬이 들어 있으니 그때는 빌드 자리도 같이 가져온다
    KEEP_BUILD=(--exclude /target)
    if [ -f "$SRC/target/daemon/PREBUILT" ]; then KEEP_BUILD=(); fi
    rsync -a --delete "${KEEP_BUILD[@]+"${KEEP_BUILD[@]}"}" \
        --exclude /data "$SRC/" "$PREFIX/"
    # 코드를 보내 설치하면(보낸 코드에는 표시가 없다) 완성본 때 남은 표시를 지운다 —
    # 안 그러면 고친 데몬 코드가 와도 옛 데몬을 그대로 쓴다 (검토 P3)
    if [ ! -f "$SRC/target/daemon/PREBUILT" ]; then rm -f "$PREFIX/target/daemon/PREBUILT"; fi
fi
# rsync -a는 보낸 사람(uid 1000 등)을 주인으로 남긴다. sudoers가 허락하는 스크립트와 root로 도는
# 서버(bin/lapsepilot wifi)가 들어 있으니 코드 자리는 통째로 root 것, 남은 쓰기 못 하게
chown -R root:root "$PREFIX"
chmod -R go-w "$PREFIX"

echo "== 4. 사용자와 폴더"
id -u "$USER_NAME" >/dev/null 2>&1 || useradd --system --create-home --home-dir "$STATE" "$USER_NAME"
# 카메라를 열려면 plugdev, 전원 상태(vcgencmd)를 읽으려면 video, 소켓·로그를 쓰려면 자기 폴더
usermod -aG plugdev "$USER_NAME" 2>/dev/null || true
usermod -aG video "$USER_NAME" 2>/dev/null || true
install -d -o "$USER_NAME" -g "$USER_NAME" "$STATE" "$STATE/data" "$STATE/images"
# 예전 이름 사용자 것이던 기록·설정 (그 사용자는 지웠다)
find "$STATE" -nouser -exec chown "$USER_NAME:$USER_NAME" {} +
install -d "$PREFIX"

echo "== 5. 카메라 USB 권한"
install -m 644 "$HERE/99-lapsepilot-sony.rules" /etc/udev/rules.d/
udevadm control --reload-rules
udevadm trigger
# 데스크톱 이미지라면 gvfs가 카메라를 먼저 잡는다. udev 규칙으로 막지만 이미 뜬 것은 꺼 둔다
systemctl --global mask gvfs-gphoto2-volume-monitor.service 2>/dev/null || true

echo "== 6. 시계·전원 허락"
install -m 440 -o root -g root "$HERE/lapsepilot.sudoers" /etc/sudoers.d/lapsepilot
visudo -c -f /etc/sudoers.d/lapsepilot

echo "== 7. USB 리셋·와이파이·화면 스크립트"
# sudoers가 허락하는 스크립트 — 주인은 3단계에서 root로 바꿨다
chmod 755 "$HERE/usb-reset.sh" "$HERE/wifi.sh" "$HERE/screen.sh" "$HERE/start.sh" "$HERE/kiosk.sh"

echo "== 8. 데몬"
cd "$PREFIX"
if [ -f target/daemon/PREBUILT ]; then
    # 완성본에는 데몬이 만들어져 들어 있다 (tools/make-bundle.sh). 파이에서 수십 분 아낀다
    echo "   만들어진 데몬을 씁니다 ($(cat target/daemon/PREBUILT))"
else
    if [ -f vendor/crsdk/lib/linux-arm64/libCr_Core.so ] || [ -f vendor/crsdk/lib/linux-x64/libCr_Core.so ]; then
        cmake -S daemon -B target/daemon -DCMAKE_BUILD_TYPE=Release
        cmake --build target/daemon -j"$(nproc)"
    else
        echo "   소니 SDK 없음 — gphoto2로 찍습니다 (소니 SDK는 설정 화면에서 넣을 수 있습니다)"
    fi
    tools/build-gphoto2.sh "$PREFIX"
fi

echo "== 9. 서버 확인"
# 서버는 맥에서 이 기계용으로 빌드해 보낸다 (tools/send.sh). 완성본에는 들어 있다. 파이에서 빌드하면 수십 분 걸린다
bin/lapsepilot --help >/dev/null 2>&1 || {
    echo "서버(bin/lapsepilot)가 없거나 이 기계에서 안 돕니다. 맥에서 컨트롤러로_보내기로 다시 보내세요" >&2
    exit 1
}
# 파이썬판이 쓰던 가상환경 — 이제 안 쓴다
rm -rf service/.venv

echo "== 10. systemd 유닛 + 켜기"
install -m 644 "$HERE/lapsepilot.service" /etc/systemd/system/
systemctl daemon-reload
systemctl enable lapsepilot.service
systemctl restart lapsepilot.service

echo "== 11. 화면 모드"
if [ "$TYPE" = 3 ]; then
    "$HERE/screen.sh" on
    echo "   모니터 모드 (파이에 꽂은 모니터로 조작)"
else
    "$HERE/screen.sh" off
    echo "   서버 모드 (폰·노트북으로 조작. 설정 화면에서 바꿀 수 있습니다)"
fi

echo "== 12. 와이파이 감시"
# 감시 유닛과 주소 이름은 늘 깔아 둔다. 파이 와이파이를 설정 화면에서 만들면 감시가 켜진다 (server/src/wifi cmd_ap)
install -m 644 "$HERE/lapsepilot-wifi.service" /etc/systemd/system/
systemctl daemon-reload
# :번호 없는 주소. 쏘는 동안에는 이 이름이 파이를 가리킨다
install -d /etc/NetworkManager/dnsmasq-shared.d
printf 'address=/lapsepilot/%s\n' "$AP_ADDR" > /etc/NetworkManager/dnsmasq-shared.d/lapsepilot.conf

# 새 자리에 설치가 끝났으니 예전 코드 자리를 지운다
if [ -d "/opt/$OLD" ] && [ "$SRC" != "/opt/$OLD" ]; then rm -rf "/opt/$OLD"; fi

ADDR=$(hostname -I | awk '{print $1}')
echo
echo "== 끝. 폰이나 컴퓨터 브라우저에서 여세요 — 처음 열면 설정 화면이 나옵니다"
if [ -n "$ADDR" ]; then
    echo "   http://$ADDR"
    echo "   http://$(hostname).local"
    qrencode -t ANSIUTF8 -m 1 "http://$ADDR"
else
    echo "   지금 네트워크에 안 붙어 있습니다. 붙인 뒤 http://$(hostname).local 을 여세요"
fi
echo "   기록 보기: journalctl -u lapsepilot -f"
