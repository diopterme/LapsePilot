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

라즈베리파이가 정한 간격마다 셔터를 누르고 노출을 맞춥니다. 앱 설치 없이 폰이나 컴퓨터 브라우저로 사진을 보면서 카메라를 조정합니다. 공유기가 없는 야외에서는 파이가 켠 와이파이로 접속합니다.

소니 α7R IV와 α7R V로 찍어 봤습니다. 캐논이나 니콘도 될 수 있지만 아직 시험하지 못했습니다. 써 보셨다면 [이슈](https://github.com/diopterme/LapsePilot/issues)로 알려 주세요.

## 주요 기능

### 노출이 부드럽게 바뀝니다

<img src="docs/readme/a-smooth.svg" width="800" alt="움직이는 그림. 카메라 자동 노출과 릴리즈로 찍으면 사진 밝기가 오르내리고, LapsePilot으로 찍으면 거의 일정하다">

카메라 자동 노출에 릴리즈만 물려 찍으면 컷마다 노출이 달라져 영상이 깜빡입니다. LapsePilot은 찍은 사진의 밝기를 재고, 기준 밝기에서 벗어났을 때만 셔터나 조리개, ISO를 1/3스톱(카메라 다이얼 한 칸)씩 옮깁니다.

최근 몇 장을 같이 보기 때문에 자동차 불빛이 한 장에 스친 정도로는 노출이 움직이지 않습니다. 셔터, 조리개, ISO를 어떤 순서로 어디까지 바꿀지도 설정할 수 있습니다.

### 잘 찍히는지 폰으로 확인합니다

<img src="docs/readme/hero.jpg" width="800" alt="노트북 브라우저로 연 LapsePilot 모니터. 마지막 사진, 노출, 카메라 상태">

- 방금 찍은 사진과 노출, 다음 컷에 바뀔 값
- 남은 컷 수와 끝나는 시각, 배터리, 메모리카드에 더 들어갈 장수
- 초점이 나가거나 렌즈에 이슬이 맺혀 사진이 흐려졌을 때 뜨는 경고

노출이 마음에 안 들면 촬영을 멈추지 않고 이 화면에서 바꿉니다.

### 밤에는 촬영 간격을 늘립니다 (간격 랩핑)

<img src="docs/readme/a-interval.svg" width="800" alt="움직이는 그림. 간격이 10초 그대로면 밤에 셔터를 6초까지 열고 ISO 6400을 쓴다. 간격을 30초로 늘리면 셔터를 25초까지 열고 ISO 1600을 쓴다">

10초마다 찍으면 밤에도 셔터를 6초쯤밖에 못 엽니다. 카메라가 사진을 저장하고 보내는 시간이 필요해서입니다. 모자란 빛은 ISO로 채워야 하니 노이즈가 늘어납니다.

간격 랩핑은 해가 지는 동안 간격을 10초에서 30초로 서서히 늘려 셔터를 더 오래 열게 해 줍니다. 해가 뜰 때는 거꾸로 줄입니다. 간격은 원하는 대로 바꿀 수 있습니다.

### 캄캄할 때는 노출을 고정합니다 (야간 고정)

<img src="docs/readme/a-lock.svg" width="800" alt="움직이는 그림. 고정하지 않으면 캄캄한 동안 노출이 오르내리고, 야간 고정을 켜면 그대로다가 새벽에 다시 바뀐다">

캄캄할 때도 밝기를 계속 맞추면 지나가는 불빛이나 구름에 노출이 흔들립니다. 야간 고정을 예약하면 하늘이 완전히 어두운 동안 같은 노출로 찍다가, 날이 밝기 시작하면 다시 밝기를 따라갑니다. 그날의 어두운 시간은 LapsePilot이 계산합니다.

### 밤을 밤처럼 어둡게 찍습니다 (기준밝기 랩핑)

<img src="docs/readme/a-target.svg" width="800" alt="움직이는 그림. 밝기를 그대로 맞추면 밤 8시 사진도 초저녁처럼 밝고, 기준밝기 랩핑을 켜면 천천히 어두워진다">

해가 지는 동안 기준 밝기를 서서히 내려 영상에서도 밤이 오게 합니다. 끄면 밤하늘까지 초저녁 밝기로 나옵니다. 얼마나 어둡게 할지는 EV 값으로 넣습니다.

### 그날 밤을 미리 봅니다 (밤 시간표)

<img src="docs/readme/f-night.jpg" width="800" alt="밤 시간표. 하루 막대 위에 해, 박명, 암흑, 달, 은하수와 촬영 구간, 랩핑, 야간 고정이 겹쳐 그려져 있다">

촬영지의 위도와 경도를 넣으면 일몰과 일출, 하늘이 완전히 어두워지는 시각, 달과 은하수가 떠 있는 시간이 한 그림에 나옵니다. 그 위에 촬영 시간과 랩핑, 야간 고정이 겹쳐 보여서 은하수가 뜬 동안 노출이 고정되는지, 촬영이 일출 전에 끝나는지 미리 알 수 있습니다.

랩핑 시각은 [시간 알아서 채우기]를 누르면 그날 일몰과 일출에 맞춰 들어갑니다. 계산에 인터넷은 필요 없습니다.

## 쓰는 법

<table>
<tr><th width="33%">1. 처음 설정</th><th width="33%">2. 카메라 점검</th><th width="33%">3. 촬영</th></tr>
<tr><td align="center"><img src="docs/readme/p-setup.jpg" width="240" alt="파이를 무엇으로 조작할지 묻는 처음 설정 화면"></td><td align="center"><img src="docs/readme/p-check.jpg" width="240" alt="시험 사진이 보이는 점검 화면"></td><td align="center"><img src="docs/readme/p-monitor.jpg" width="240" alt="촬영 중인 모니터 화면"></td></tr>
<tr><td valign="top">설치가 끝나면 폰 브라우저에서 <code>http://lapsepilot.local</code>을 엽니다. 비밀번호, 파이 와이파이 이름 등을 화면 순서대로 넣습니다.</td><td valign="top">[전체 점검]을 누르면 바꿔야 할 카메라 설정이 나옵니다. 시험 사진도 여기서 봅니다.</td><td valign="top">촬영을 시작하고 나면 모니터 화면에서 사진과 노출을 확인합니다.</td></tr>
</table>

## 그 밖의 기능

- 쓰던 릴리즈로 셔터를 누르고 노출만 LapsePilot에 맡겨도 됩니다. 이때는 간격 랩핑을 쓸 수 없습니다.
- 카메라가 사진을 저장하고 보내는 시간을 컷마다 재서, 지금 간격에서 쓸 수 있는 가장 긴 셔터를 알려 줍니다.
- 컷 수를 넣으면 촬영이 몇 시간 걸리고 영상이 몇 초 나오는지 계산합니다.
- 비밀번호는 설정을 바꿀 때만 묻습니다. 화면을 보거나 촬영을 시작하고 멈출 때는 필요 없습니다.
- 파이에 모니터를 꽂아 바로 조작할 수도 있습니다(모니터 모드).

## 설치

라즈베리파이 4 또는 5, 16GB 이상 microSD 카드, 카메라와 USB 선이 필요합니다.

1. [Raspberry Pi Imager](https://www.raspberrypi.com/software/)로 카드에 <b>Raspberry Pi OS (64-bit)</b>를 굽습니다. Imager 설정에서 기기 이름을 `lapsepilot`으로 하고, SSH를 켜고, 와이파이와 시간대를 넣습니다. 모니터 모드로 쓸 거면 Lite 버전을 고릅니다.
2. `ssh 아이디@lapsepilot.local`로 파이에 들어가 아래 한 줄을 붙여 넣습니다.

   ```sh
   curl -fsSL https://github.com/diopterme/LapsePilot/releases/latest/download/get.sh | sudo bash
   ```

   설치 중에 따로 입력할 것은 없습니다. 끝나면 주소와 QR 코드가 나옵니다.
3. 폰이나 컴퓨터에서 `http://lapsepilot.local`을 열고 처음 설정 화면을 따라갑니다.

업데이트할 때도 같은 명령을 실행하면 됩니다. 설정과 촬영 기록은 그대로 남습니다.

### 소니 Camera Remote SDK

소니가 제공하는 카메라 제어 프로그램입니다. 소니 카메라라면 넣는 편이 좋지만, 없어도 libgphoto2로 찍을 수 있습니다. 캐논이나 니콘은 libgphoto2로 연결하며, 점검 화면의 일부 항목이 틀리게 나올 수 있습니다.

LapsePilot에는 들어 있지 않으니 [소니 사이트](https://support.d-imaging.sony.co.jp/app/sdk/en/index.html)에서 **Linux64ARMv8**용을 받습니다. 처음 설정 4단계에서 zip 파일을 풀지 말고 그대로 올리면 됩니다.

### 현장에서

저장해 둔 와이파이가 안 잡히면 파이가 자체 와이파이를 켭니다. 이름은 처음 설정에서 정한 그대로입니다. 폰을 여기에 연결하고 `http://lapsepilot`이나 `http://10.42.0.1`을 엽니다.

## 개인정보

LapsePilot은 사진도 설정도 인터넷으로 보내지 않습니다. 인터넷은 설치하거나 모니터 모드를 켤 때 프로그램을 받는 데만 씁니다.

## 후원

LapsePilot은 무료입니다. 도움이 됐다면 [GitHub에서 후원](https://github.com/sponsors/diopterme)해 주세요.

## 라이선스

LapsePilot은 [MIT 라이선스](LICENSE)를 따르는 자유 소프트웨어입니다.

완성본에는 [libgphoto2](https://github.com/gphoto/libgphoto2)(LGPL-2.1 이상)가 들어 있습니다. 소스 코드는 [Releases](https://github.com/diopterme/LapsePilot/releases) 페이지에 버전마다 함께 올립니다.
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

`tools/make-bundle.sh`는 64비트 ARM 리눅스에서 돌립니다. 릴리즈에 올릴 파일 셋(완성본, `get.sh`, libgphoto2 소스 코드)을 `release/`에 만듭니다. 완성본에 소니 파일이 하나라도 있으면 멈춥니다.

</details>

---

<p align="center">
  퇴근 후에 만들었습니다. <a href="https://www.diopter.me">diopter.me</a><br>
  <a href="https://www.diopter.me">웹사이트</a> · <a href="https://www.youtube.com/@diopterme">유튜브</a> · <a href="https://www.instagram.com/diopter.me">인스타그램</a>
</p>
