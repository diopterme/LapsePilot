<p align="center">
  <img src="web/icon-512.png" width="128" height="128" alt="LapsePilot 아이콘">
</p>

<h1 align="center">LapsePilot</h1>

<p align="center">
  해 질 녘에서 밤까지, 빛이 바뀌어도 셔터·조리개·ISO를 알아서 맞추는 타임랩스 컨트롤러.<br>
  라즈베리파이에 카메라를 꽂아 두면 공유기 없는 현장에서도 폰 브라우저로 다룹니다.
</p>

<p align="center">
  <a href="https://github.com/diopterme/LapsePilot/releases/latest"><img src="https://img.shields.io/github/v/release/diopterme/LapsePilot" alt="최신 버전"></a>
  <a href="https://github.com/diopterme/LapsePilot/releases"><img src="https://img.shields.io/github/downloads/diopterme/LapsePilot/total?color=blue" alt="내려받기 수"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/diopterme/LapsePilot" alt="라이선스: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Raspberry%20Pi%204%20%7C%205-lightgrey" alt="플랫폼: 라즈베리파이 4 | 5">
</p>

<p align="center">
  한국어 | <a href="README.en.md">English</a>
</p>

<p align="center">
  <img src="docs/readme/hero.jpg" width="800" alt="노트북 브라우저로 연 LapsePilot 모니터. 마지막 사진, 노출, 카메라 상태">
</p>

## 쓰는 법

| 1. 처음 설정 | 2. 카메라 점검 | 3. 촬영 |
| :---: | :---: | :---: |
| <img src="docs/readme/p-setup.jpg" width="240" alt="파이를 무엇으로 조작할지 묻는 처음 설정 화면"> | <img src="docs/readme/p-check.jpg" width="240" alt="시험 사진이 보이는 점검 화면"> | <img src="docs/readme/p-monitor.jpg" width="240" alt="촬영 중인 모니터 화면"> |
| 설치가 끝나면 파이 주소를 엽니다. 설정 비밀번호, 화면 방식, 자체 와이파이, 소니 SDK를 차례로 정합니다. | [전체 점검]을 누릅니다. 바꿔야 할 카메라 설정을 알려 주고 시험 사진을 찍습니다. | 촬영을 시작합니다. 모니터에 마지막 사진, 다음 노출 변화, 끝나는 시각이 뜹니다. |

## 주요 기능

### 밤 시간표

<img src="docs/readme/f-night.jpg" width="800" alt="밤 시간표. 하루 막대 위에 해, 박명, 암흑, 달, 은하수와 촬영 구간, 랩핑, 야간 고정이 겹쳐 그려져 있다">

촬영지의 위도와 경도로 그날 밤 해, 박명, 암흑, 달, 은하수의 시각을 계산해 하루를 가로로 펼친 막대 하나에 그립니다. 계산은 파이가 하므로 인터넷이 없어도 됩니다.

- 막대 색은 낮, 노을, 암흑입니다. 별 무늬는 달 없는 암흑, 보랏빛은 은하수가 뜬 시간입니다.
- 막대 위 곡선은 달(흰색)과 은하수(보라)의 높이입니다. 달 그림은 지금 달이 있는 자리에 그날 모양으로 놓입니다.
- 막대 위아래의 색 선은 촬영 구간과 랩핑 구간이고, 점선 상자는 야간 고정입니다. 빨간 세로선은 지금 시각입니다.

<table>
<tr><th width="50%" align="left">노출 따라가기</th><th width="50%" align="left">밝기 그래프</th></tr>
<tr><td><img src="docs/readme/f-exposure.jpg" width="380" alt="모니터의 노출 칸. 셔터, 조리개, ISO가 한계 안 어디쯤인지와 다음 컷에 바꿀 값"></td><td><img src="docs/readme/f-graph.jpg" width="380" alt="컷마다 잰 밝기와 기준 밝기를 그린 그래프"></td></tr>
<tr><td valign="top">어두워지면 셔터, 조리개, ISO 차례로 바꾸고, 밝아지면 반대 차례로 되돌립니다. 차례와 한계값은 설정에서 정합니다. 모니터의 막대는 지금 값이 한계 안 어디쯤인지 보여 주고, 아래 줄은 다음 컷에 바꿀 값을 알려 줍니다.</td><td valign="top">컷마다 사진 밝기(EV)를 재서 기준 밝기와 함께 그립니다. 노출을 바꾼 컷에는 노란 세로선을 긋습니다. 노출이 빛을 따라가는지 현장에서 확인합니다.</td></tr>
</table>

<table>
<tr><th width="50%" align="left">기준밝기 랩핑</th><th width="50%" align="left">셔터 한계 계산</th></tr>
<tr><td><img src="docs/readme/f-ramp.jpg" width="380" alt="기준밝기 랩핑 설정. 시작과 끝 시각, 끝까지 갈 밝기, 새벽에 되돌리기"></td><td><img src="docs/readme/f-interval.jpg" width="380" alt="인터벌, 컷 수, 찍는 시간, 영상 fps와 셔터 한계 안내"></td></tr>
<tr><td valign="top">해 질 녘에 목표 밝기를 조금씩 내려 영상이 천천히 어두워지게 합니다. 새벽에는 원래 밝기로 되돌립니다. [시간 알아서 채우기]를 누르면 일몰부터 암흑 시작까지, 새벽은 암흑 끝부터 일출까지로 그날 시각을 넣습니다.</td><td valign="top">컷마다 카메라가 사진을 넘기는 데 걸린 시간(오버헤드)을 잽니다. 그 값으로 인터벌 안에 들어가는 가장 긴 셔터를 알려 줍니다. 컷 수를 넣으면 찍는 시간과 영상 길이를 계산합니다.</td></tr>
</table>

## 그 밖의 기능

- 정한 간격으로 셔터를 누릅니다. 릴리즈(외부 인터벌로미터)를 쓰면 노출만 맞춥니다.
- 밤에는 간격을 늘려 더 긴 셔터를 씁니다(간격 랩핑). 새벽에는 원래 간격으로 되돌립니다.
- 완전히 캄캄한 동안 노출을 고정합니다(야간 고정). 따라갈 밝기가 없을 때 노출이 흔들리지 않습니다. 고정 시간은 프로그램을 켤 때마다 그날 암흑 시각으로 다시 맞춥니다.
- 아는 와이파이가 없으면 자체 와이파이를 켭니다. 현장에서도 폰으로 붙을 수 있습니다.
- 설정을 바꿀 때만 비밀번호를 묻습니다. 보기, 촬영 시작, 정지는 묻지 않습니다.
- 화면 없는 파이로 쓰거나(서버 모드), 파이에 꽂은 모니터에 조작 화면을 띄웁니다(모니터 모드).

## 설치

라즈베리파이 4 또는 5, 16GB 이상 microSD 카드, 카메라와 USB 선이 필요합니다.

1. [Raspberry Pi Imager](https://www.raspberrypi.com/software/)로 카드에 <b>Raspberry Pi OS (64-bit)</b>를 굽습니다. Imager 설정에서 기기 이름을 `lapsepilot`으로 하고, SSH를 켜고, 와이파이와 시간대를 넣습니다. 모니터 모드로 쓸 거면 Lite판을 고릅니다.
2. `ssh 아이디@lapsepilot.local`로 파이에 들어가 아래 한 줄을 붙여 넣습니다.

   ```sh
   curl -fsSL https://github.com/diopterme/LapsePilot/releases/latest/download/get.sh | sudo bash
   ```

   설치는 아무것도 묻지 않습니다. 끝나면 주소와 QR 코드가 나옵니다.
3. 폰이나 컴퓨터에서 `http://lapsepilot.local`을 열고 처음 설정 화면을 따라갑니다.

새 판도 같은 한 줄로 받습니다. 설정과 촬영 기록은 그대로 남습니다.

### 소니 Camera Remote SDK

LapsePilot에는 소니 SDK가 들어 있지 않습니다. [소니 사이트](https://support.d-imaging.sony.co.jp/app/sdk/en/index.html)에서 받습니다. 라즈베리파이용은 **Linux64ARMv8**입니다. 받은 zip을 풀지 말고 처음 설정 4단계에서 올립니다. 그 화면에 내 파이에 맞는 판이 나옵니다.

SDK를 안 넣으면 libgphoto2로 카메라를 다룹니다.

### 현장에서

아는 와이파이가 없으면 파이가 자체 와이파이(처음 설정에서 정한 이름)를 켭니다. 폰을 거기에 붙이고 `http://lapsepilot`이나 `http://10.42.0.1`을 엽니다.

## 개인정보

LapsePilot은 인터넷으로 아무것도 보내지 않습니다. 파이가 인터넷을 쓰는 때는 프로그램을 받을 때뿐입니다. 설치할 때와 모니터 모드를 켤 때입니다.

## 카메라

- 소니 α7R IV, α7R V에서 확인했습니다.
- 소니 Camera Remote SDK를 넣으면 소니 SDK로, 안 넣으면 libgphoto2로 카메라를 다룹니다.
- libgphoto2는 캐논, 니콘 등 다른 회사 카메라도 다룹니다. 그 카메라로도 찍힐 수 있지만 아직 시험하지 않았습니다. 점검 화면의 일부 항목이 맞지 않게 나올 수 있습니다. 써 보셨다면 [이슈](https://github.com/diopterme/LapsePilot/issues)로 알려 주세요.

## 후원

LapsePilot은 무료입니다. 시간을 아껴 줬다면 [GitHub에서 후원](https://github.com/sponsors/diopterme)할 수 있습니다.

## 라이선스

LapsePilot은 [MIT 라이선스](LICENSE)를 따르는 자유 소프트웨어입니다.

완성본에는 [libgphoto2](https://github.com/gphoto/libgphoto2)(LGPL-2.1 이상)가 들어 있습니다. 그 원래 코드는 [Releases](https://github.com/diopterme/LapsePilot/releases) 페이지에 판마다 함께 있습니다.
소니 Camera Remote SDK는 소니 자체 라이선스를 따르며 이 프로젝트에 들어 있지 않습니다.

<details>
<summary><b>코드로 빌드하기</b></summary>

### 필요한 것

- [Rust](https://rustup.rs) (edition 2024)
- cmake와 C++ 컴파일러
- 소니 SDK. 처음 한 번 넣습니다: `python3 vendor/import_crsdk.py <SDK zip>`

### 맥·리눅스 PC에서 켜기

`./LapsePilot.sh`를 돌립니다(맥은 `LapsePilot.command` 더블클릭). 서버와 카메라 데몬을 빌드하고, 서버를 켜고, 화면을 엽니다. 설정과 기록은 `data/`에 남습니다.

### 시험

```sh
cargo test
cargo clippy --all-targets
```

### 파이로 보내기

`tools/send.sh`는 맥에서 [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)로 파이용 서버를 빌드하고, 코드를 파이에 복사한 뒤, 거기서 `deploy/install.sh`를 돌립니다.

### 완성본 만들기

`tools/make-bundle.sh`는 64비트 ARM 리눅스에서 돌립니다. 릴리즈에 올릴 파일 셋(완성본, `get.sh`, libgphoto2 원래 코드)을 `release/`에 만듭니다. 완성본에 소니 파일이 하나라도 있으면 멈춥니다.

</details>

---

<p align="center">
  퇴근 후에 만들었습니다. <a href="https://www.diopter.me">diopter.me</a><br>
  <a href="https://www.diopter.me">웹사이트</a> · <a href="https://www.youtube.com/@diopterme">유튜브</a> · <a href="https://www.instagram.com/diopter.me">인스타그램</a>
</p>
