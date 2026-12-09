<p align="center">
  <img src="web/icon-512.png" width="128" height="128" alt="LapsePilot 아이콘">
</p>

<h1 align="center">LapsePilot</h1>

<p align="center">
  카메라를 라즈베리파이에 꽂고, 폰이나 컴퓨터로 접속해 타임랩스를 찍습니다.<br>
  낮에서 밤으로 넘어가도 영상 밝기가 튀지 않게 노출을 조금씩 바꿉니다.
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
  <img src="docs/readme/a-how.svg" width="800" alt="움직이는 그림. 폰에서 시작을 누르면 라즈베리파이가 카메라로 사진을 찍고, 찍은 사진이 폰과 컴퓨터에 뜨고, 어두워지면 파이가 셔터를 2초에서 2.5초로 바꾼다">
</p>

카메라 옆에 노트북을 둘 필요가 없습니다. 작은 컴퓨터인 라즈베리파이가 셔터를 누르고 노출을 맞춥니다. 사람은 폰이나 컴퓨터의 브라우저로 사진을 보고 카메라를 조정합니다. 폰에 앱을 설치하지 않습니다.

공유기가 없는 곳에서는 파이가 직접 와이파이를 켭니다. 폰을 그 와이파이에 연결하면 됩니다.

소니 α7R IV와 α7R V로 확인했습니다. 다른 카메라는 [카메라](#카메라)를 보세요.

## 주요 기능

### 노출이 부드럽게 바뀝니다

<img src="docs/readme/a-smooth.svg" width="800" alt="움직이는 그림. 카메라 자동 노출과 릴리즈로 찍으면 사진 밝기가 오르내리고, LapsePilot으로 찍으면 거의 일정하다">

카메라 자동 노출에 릴리즈만 물려 찍으면 카메라가 컷마다 노출을 새로 정합니다. 그 사진을 이으면 영상이 밝아졌다 어두워졌다 합니다.

LapsePilot은 찍은 사진의 밝기를 재서 기준 밝기와 비교합니다. 기준 밝기는 촬영을 시작할 때 정합니다. 사진이 기준에서 벗어나면 셔터, 조리개, ISO 중 하나를 1/3스톱 바꿉니다. 1/3스톱은 카메라 다이얼 한 칸입니다.

- 최근 사진 몇 장을 함께 보고 정합니다. 자동차 불빛이 한 장에만 스치면 노출을 바꾸지 않습니다.
- 셔터, 조리개, ISO를 바꾸는 순서와 한계값은 직접 정합니다.

### 잘 찍히는지 폰으로 확인합니다

<img src="docs/readme/hero.jpg" width="800" alt="노트북 브라우저로 연 LapsePilot 모니터. 마지막 사진, 노출, 카메라 상태">

촬영 중에 카메라를 건드리지 않습니다. 폰이나 컴퓨터로 아래 내용을 봅니다.

- 방금 찍은 사진, 지금 노출, 다음 컷에 바꿀 값이 보입니다.
- 남은 컷 수, 끝나는 시각, 배터리, 메모리카드에 남은 장수가 보입니다.
- 사진이 흐려지면 알려 줍니다. 초점이 나갔거나 렌즈에 이슬이 맺혔을 때입니다.
- 촬영 중에도 노출과 기준 밝기를 직접 바꿀 수 있습니다.

### 밤에는 촬영 간격을 늘립니다 (간격 랩핑)

<img src="docs/readme/a-interval.svg" width="800" alt="움직이는 그림. 간격이 10초 그대로면 밤에 셔터를 6초까지 열고 ISO 6400을 쓴다. 간격을 30초로 늘리면 셔터를 25초까지 열고 ISO 1600을 쓴다">

10초마다 찍으면 셔터를 10초보다 오래 열 수 없습니다. 카메라가 사진을 저장하고 파이로 보내는 시간을 빼면 6초쯤입니다. 그래서 밤에는 ISO를 올려야 하고, 사진에 노이즈가 늘어납니다.

랩핑은 값을 시간에 따라 조금씩 바꾸는 것입니다. 간격 랩핑을 켜면 해가 지는 동안 간격이 10초에서 30초로 조금씩 늘어납니다. 그만큼 셔터를 오래 열고 ISO를 낮게 씁니다. 새벽에는 원래 간격으로 돌아옵니다. 10초와 30초는 예이고, 원하는 값을 넣습니다.

### 캄캄할 때는 노출을 고정합니다 (야간 고정)

<img src="docs/readme/a-lock.svg" width="800" alt="움직이는 그림. 고정하지 않으면 캄캄한 동안 노출이 오르내리고, 야간 고정을 켜면 그대로다가 새벽에 다시 바뀐다">

완전히 어두워지면 더 따라갈 빛이 없습니다. 이때도 밝기를 계속 맞추면 지나가는 불빛이나 구름 때문에 노출이 바뀝니다.

야간 고정은 캄캄한 동안 노출을 그대로 두고 찍습니다. 새벽이 오면 다시 밝기를 따라갑니다. 고정할 시간은 그날 해의 위치로 계산해 넣습니다.

### 밤을 밤처럼 어둡게 찍습니다 (기준밝기 랩핑)

<img src="docs/readme/a-target.svg" width="800" alt="움직이는 그림. 밝기를 그대로 맞추면 밤 8시 사진도 초저녁처럼 밝고, 기준밝기 랩핑을 켜면 천천히 어두워진다">

모든 사진을 같은 밝기로 맞추면 밤도 초저녁처럼 밝게 나옵니다. 기준밝기 랩핑은 해가 지는 동안 맞출 밝기를 조금씩 내립니다. 얼마나 어둡게 할지는 직접 정합니다. 새벽에는 원래 밝기로 되돌립니다.

### 그날 밤을 미리 봅니다 (밤 시간표)

<img src="docs/readme/f-night.jpg" width="800" alt="밤 시간표. 하루 막대 위에 해, 박명, 암흑, 달, 은하수와 촬영 구간, 랩핑, 야간 고정이 겹쳐 그려져 있다">

촬영지의 위도와 경도를 넣으면 해가 지는 때, 완전히 어두워지는 때, 달과 은하수가 떠 있는 때를 계산합니다. 인터넷이 없어도 됩니다.

가운데 막대가 낮 12시부터 다음 날 낮 12시까지입니다. 파란색은 낮, 주황색은 노을, 검은색은 완전히 어두운 시간입니다. 빨간 세로선이 지금입니다.

- 보라색 선은 촬영하는 시간입니다.
- 노란색 선은 기준밝기 랩핑, 초록색 선은 간격 랩핑이 움직이는 시간입니다.
- 점선 상자는 야간 고정 시간입니다.
- 막대 위 곡선은 달과 은하수의 높이입니다.

[시간 알아서 채우기]를 누르면 그날 해에 맞춰 랩핑 시각이 들어갑니다.

## 쓰는 법

<table>
<tr><th width="33%">1. 처음 설정</th><th width="33%">2. 카메라 점검</th><th width="33%">3. 촬영</th></tr>
<tr><td align="center"><img src="docs/readme/p-setup.jpg" width="240" alt="파이를 무엇으로 조작할지 묻는 처음 설정 화면"></td><td align="center"><img src="docs/readme/p-check.jpg" width="240" alt="시험 사진이 보이는 점검 화면"></td><td align="center"><img src="docs/readme/p-monitor.jpg" width="240" alt="촬영 중인 모니터 화면"></td></tr>
<tr><td valign="top">설치가 끝나면 폰 브라우저에서 <code>http://lapsepilot.local</code>을 엽니다. 비밀번호와 파이가 켤 와이파이 이름 등을 차례로 정합니다.</td><td valign="top">[전체 점검]을 누릅니다. 바꿔야 할 카메라 설정을 알려 주고 시험 사진을 찍습니다.</td><td valign="top">촬영을 시작합니다. 모니터에 마지막 사진, 다음 노출 변화, 끝나는 시각이 뜹니다.</td></tr>
</table>

## 그 밖의 기능

- 이미 쓰던 릴리즈(외부 인터벌로미터)로 셔터를 누르고, LapsePilot은 노출만 맞추게 할 수 있습니다. 간격 랩핑은 LapsePilot이 셔터를 누를 때만 됩니다.
- 촬영 간격 안에 들어가는 가장 긴 셔터를 계산합니다. 카메라가 사진을 저장하고 보내는 데 걸린 시간을 컷마다 재서 씁니다.
- 컷 수를 넣으면 찍는 시간과 영상 길이를 계산합니다.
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

소니가 만든 카메라 조종용 프로그램 묶음입니다. 소니 카메라를 쓸 때 넣습니다. LapsePilot에는 들어 있지 않습니다. [소니 사이트](https://support.d-imaging.sony.co.jp/app/sdk/en/index.html)에서 받습니다. 라즈베리파이용은 **Linux64ARMv8**입니다. 받은 zip을 풀지 말고 처음 설정 4단계에서 올립니다. 그 화면에 내 파이에 맞는 판이 나옵니다.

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
