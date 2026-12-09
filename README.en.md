<p align="center">
  <img src="web/icon-512.png" width="128" height="128" alt="LapsePilot icon">
</p>

<h1 align="center">LapsePilot</h1>

<p align="center">
  Plug your camera into a Raspberry Pi and shoot timelapses from a phone or computer.<br>
  From day into night, LapsePilot changes the exposure in small steps so the video brightness does not jump.
</p>

<p align="center">
  <a href="https://github.com/diopterme/LapsePilot/releases/latest"><img src="https://img.shields.io/github/v/release/diopterme/LapsePilot" alt="Latest release"></a>
  <a href="https://github.com/diopterme/LapsePilot/releases"><img src="https://img.shields.io/github/downloads/diopterme/LapsePilot/total?color=blue" alt="Downloads"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/diopterme/LapsePilot" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Raspberry%20Pi%204%20%7C%205-lightgrey" alt="Platform: Raspberry Pi 4 | 5">
</p>

<p align="center">
  <a href="README.md">한국어</a> | English
</p>

<p align="center">
  <img src="docs/readme/a-how.en.svg" width="800" alt="Animation: you press start on a phone, the Raspberry Pi takes a photo with the camera, the photo shows up on the phone and computer, and as it gets darker the Pi changes the shutter from 2 s to 2.5 s">
</p>

You do not need a laptop next to the camera. The Raspberry Pi, a small computer, presses the shutter and sets the exposure. You see the photos and adjust the camera in a browser on your phone or computer. There is no app to install on the phone.

Where there is no Wi-Fi router, the Pi turns on its own Wi-Fi. Connect your phone to it.

Tested with a Sony α7R IV and α7R V. For other cameras, see [Cameras](#cameras). The interface is in Korean only.

## Main features

### The exposure changes smoothly

<img src="docs/readme/a-smooth.en.svg" width="800" alt="Animation: with the camera's auto exposure and a remote release the photo brightness jumps up and down, and with LapsePilot it stays nearly even">

With only a remote release and the camera's auto exposure, the camera picks a new exposure for every shot. Put those photos together and the video flickers brighter and darker.

LapsePilot measures the brightness of each photo and compares it with a target. You set the target when you start the shoot. When the photos drift from the target, LapsePilot changes the shutter, aperture or ISO by 1/3 stop. That is one click of the camera dial.

- It looks at the last few photos together. If car headlights hit a single shot, the exposure does not change.
- You set the limits, and the order in which the shutter, aperture and ISO change.

### Check the shoot from your phone

<img src="docs/readme/hero.jpg" width="800" alt="The LapsePilot monitor in a laptop browser: the last photo, exposure and camera status">

You do not touch the camera during the shoot. On a phone or computer:

- You see the last photo, the current exposure and what changes on the next shot.
- You see the shots left, the end time, the battery and how many photos still fit on the card.
- You get a warning when the photos turn blurry, for example when the focus slips or dew forms on the lens.
- You can change the exposure and the target brightness yourself while it shoots.

### Longer intervals at night (interval ramping)

<img src="docs/readme/a-interval.en.svg" width="800" alt="Animation: with a fixed 10 s interval the shutter reaches 6 s at night and needs ISO 6400. With the interval stretched to 30 s the shutter reaches 25 s and ISO 1600 is enough">

If you shoot every 10 seconds, the shutter cannot stay open longer than 10 seconds. The camera also needs time to save the photo and send it to the Pi, which leaves about 6 seconds. At night you then have to raise ISO, and the photos get noisier.

Ramping means changing a value little by little over time. With interval ramping on, the interval grows from 10 to 30 seconds while the sun sets. The shutter stays open longer and ISO stays lower. At dawn the interval goes back. The 10 and 30 seconds are examples, and you enter your own values.

### A fixed exposure in full darkness (night lock)

<img src="docs/readme/a-lock.en.svg" width="800" alt="Animation: without the lock the exposure moves up and down in full darkness. With night lock it stays the same and starts changing again at dawn">

Once it is fully dark, there is no more changing light to follow. If the controller keeps matching the brightness, passing lights and clouds change the exposure.

Night lock keeps the exposure fixed while it is dark and keeps shooting. At dawn, LapsePilot follows the light again. It works out the lock times from the position of the sun that night.

### Nights that look like night (brightness ramping)

<img src="docs/readme/a-target.en.svg" width="800" alt="Animation: with the same brightness all night, a photo at 8 pm looks as bright as early evening. With brightness ramping it darkens slowly">

If every photo has the same brightness, night looks as bright as early evening. Brightness ramping lowers the target little by little while the sun sets. You choose how dark it gets. At dawn the target goes back to the original brightness.

### See the night in advance (night schedule)

<img src="docs/readme/f-night.jpg" width="800" alt="Night schedule: one day bar with the sun, twilight, darkness, the moon and the Milky Way, plus the shoot, the ramps and the night lock">

Enter the latitude and longitude of the shooting spot. LapsePilot works out when the sun sets, when it gets fully dark, and when the moon and the Milky Way are up. It needs no internet for this.

The bar in the middle runs from noon to noon the next day. Blue is day, orange is sunset glow and black is full darkness. The red vertical line is the current time.

- The purple line is the shoot.
- The yellow line is brightness ramping, and the green line is interval ramping.
- The dashed box is the night lock.
- The curves above the bar show the height of the moon and the Milky Way.

The [시간 알아서 채우기] (fill in the times) button sets the ramping times to match the sun that day.

## How to use

<table>
<tr><th width="33%">1. Set up</th><th width="33%">2. Check the camera</th><th width="33%">3. Shoot</th></tr>
<tr><td align="center"><img src="docs/readme/p-setup.jpg" width="240" alt="Setup page asking how to control the Pi"></td><td align="center"><img src="docs/readme/p-check.jpg" width="240" alt="Check page with a test photo"></td><td align="center"><img src="docs/readme/p-monitor.jpg" width="240" alt="Monitor page during a shoot"></td></tr>
<tr><td valign="top">After the install, open <code>http://lapsepilot.local</code> in the phone browser. The setup page asks for a password, a name for the Pi's own Wi-Fi and a few other things.</td><td valign="top">Press [전체 점검] (full check). It lists the camera settings to change and takes a test photo.</td><td valign="top">Start the shoot. The monitor shows the last photo, the next exposure change and when the shoot ends.</td></tr>
</table>

## More features

- You can keep using your own remote release (intervalometer) to press the shutter and let LapsePilot set only the exposure. Interval ramping works only when LapsePilot presses the shutter.
- It works out the longest shutter that fits in the interval. For this it measures how long the camera takes to save and send each photo.
- Enter a shot count and it works out the shooting time and the video length.
- It asks for a password only when someone changes settings. Watching, starting and stopping need no password.
- It runs on a Pi with no screen (server mode), or shows the controls on a monitor plugged into the Pi (monitor mode).

## Installation

You need a Raspberry Pi 4 or 5, a microSD card of 16 GB or more, the camera and a USB cable.

1. Write **Raspberry Pi OS (64-bit)** to the card with [Raspberry Pi Imager](https://www.raspberrypi.com/software/). In the Imager settings, set the hostname to `lapsepilot`, turn on SSH, and enter your Wi-Fi and time zone. For monitor mode, pick the Lite version.
2. Connect to the Pi with `ssh <user>@lapsepilot.local` and paste:

   ```sh
   curl -fsSL https://github.com/diopterme/LapsePilot/releases/latest/download/get.sh | sudo bash
   ```

   The install asks nothing. When it ends, it prints the address and a QR code.
3. Open `http://lapsepilot.local` on your phone or computer and follow the setup page.

Run the same line again to update. Settings and shoot logs stay.

### Sony Camera Remote SDK

This is Sony's software package for controlling its cameras. Add it if you use a Sony camera. LapsePilot does not include it. Download it from [Sony](https://support.d-imaging.sony.co.jp/app/sdk/en/index.html). For a Raspberry Pi, take the **Linux64ARMv8** package. Upload the zip as it is on step 4 of the setup page. The page shows which package fits your Pi.

Without the SDK, LapsePilot controls the camera with libgphoto2.

### In the field

With no known Wi-Fi, the Pi turns on its own network (the name you set on the setup page). Join it on the phone and open `http://lapsepilot` or `http://10.42.0.1`.

## Privacy

LapsePilot sends nothing to the internet. The Pi uses the internet only to install packages: during the install and when you turn on monitor mode.

## Cameras

- Tested with a Sony α7R IV and α7R V.
- With Sony's Camera Remote SDK added, LapsePilot uses it. Without it, LapsePilot uses libgphoto2.
- libgphoto2 also handles Canon, Nikon and other brands. Those cameras may work, but nobody has tested them yet, and some items on the check page may read wrong. If you try one, please tell us in an [issue](https://github.com/diopterme/LapsePilot/issues).

## Support

LapsePilot is free. If it saves you time, you can [sponsor it on GitHub](https://github.com/sponsors/diopterme).

## License

LapsePilot is free software under the [MIT License](LICENSE).

The release includes [libgphoto2](https://github.com/gphoto/libgphoto2) (LGPL-2.1 or later). Its source code is on the [Releases](https://github.com/diopterme/LapsePilot/releases) page next to each version.
Sony's Camera Remote SDK is under Sony's own license and is not part of this project.

<details>
<summary><b>Building from source</b></summary>

### Requirements

- [Rust](https://rustup.rs) (edition 2024)
- cmake and a C++ compiler
- The Sony SDK, imported once: `python3 vendor/import_crsdk.py <sdk zip>`

### Run on a Mac or Linux PC

Run `./LapsePilot.sh` (on a Mac, double-click `LapsePilot.command`). It builds the server and the camera daemon, starts the server and opens the page. Settings and logs go to `data/`.

### Test

```sh
cargo test
cargo clippy --all-targets
```

### Send to a Pi

`tools/send.sh` builds the Pi server on the Mac with [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), copies the code to the Pi and runs `deploy/install.sh` there.

### Package

`tools/make-bundle.sh` runs on a 64-bit ARM Linux machine and writes the three release files to `release/`: the bundle, `get.sh` and the libgphoto2 source. It stops if any Sony file is in the bundle.

</details>

---

<p align="center">
  Made after work by <a href="https://www.diopter.me">diopter.me</a><br>
  <a href="https://www.diopter.me">Website</a> · <a href="https://www.youtube.com/@diopterme">YouTube</a> · <a href="https://www.instagram.com/diopter.me">Instagram</a>
</p>
