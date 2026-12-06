<p align="center">
  <img src="web/icon-512.png" width="128" height="128" alt="LapsePilot icon">
</p>

<h1 align="center">LapsePilot</h1>

<p align="center">
  A timelapse controller that keeps adjusting shutter, aperture and ISO as the light changes, from sunset into the night.<br>
  Plug the camera into a Raspberry Pi and run the shoot from a phone browser, even where there is no Wi-Fi router.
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
  <img src="docs/readme/hero.jpg" width="800" alt="The LapsePilot monitor in a laptop browser: the last photo, exposure and camera status">
</p>

The interface is in Korean only.

## How to use

| 1. Set up | 2. Check the camera | 3. Shoot |
| :---: | :---: | :---: |
| <img src="docs/readme/p-setup.jpg" width="240" alt="Setup page asking how to control the Pi"> | <img src="docs/readme/p-check.jpg" width="240" alt="Check page with a test photo"> | <img src="docs/readme/p-monitor.jpg" width="240" alt="Monitor page during a shoot"> |
| After the install, open the Pi's address. The setup page asks for a settings password, a screen mode, the Pi's own Wi-Fi and the Sony SDK. | Press the full check. It lists the camera settings to change and takes a test photo. | Start the shoot. The monitor shows the last photo, the next exposure change and when the shoot ends. |

## Highlights

### Night schedule

<img src="docs/readme/f-night.jpg" width="800" alt="Night schedule: one day bar with the sun, twilight, darkness, the moon and the Milky Way, plus the shoot, the ramps and the night lock">

From the latitude and longitude of the shooting spot, LapsePilot works out the night's sun, twilight, full darkness, moon and Milky Way, and draws them on one bar for the day. The Pi does the math itself, so it needs no internet.

- The bar colors are day, sunset glow and darkness. Stars mark darkness with no moon. Purple marks the hours the Milky Way is up.
- The curves above the bar are the height of the moon (white) and the Milky Way (purple). The moon sits where it is now, in today's phase.
- The lines above and below the bar are the shoot and the ramps. The dashed box is the night lock. The red line is now.

One line shows when it gets dark, when the moon rises and when the exposure will change.

| Exposure following | Brightness graph |
| :--- | :--- |
| <img src="docs/readme/f-exposure.jpg" width="400" alt="Exposure card: where the shutter, aperture and ISO sit within their limits, and the next change"> | <img src="docs/readme/f-graph.jpg" width="400" alt="Graph of the measured brightness of each shot against the target"> |
| As it gets darker, LapsePilot changes the shutter, then the aperture, then ISO, and goes back the other way as it gets lighter. You set the order, which ones to use and the limits. The monitor shows where each value sits within its limits and what changes on the next shot. | Each photo's brightness (EV) is measured and drawn with the target. Shots where the exposure changed get a yellow line. You can see in the field whether the exposure keeps up. |
| **Ramping and night lock** | **Interval and shutter limit** |
| <img src="docs/readme/f-ramp.jpg" width="260" alt="Settings for brightness ramping, interval ramping and the night lock"> | <img src="docs/readme/f-interval.jpg" width="400" alt="Interval, shot count, shooting time, video length and the shutter limit"> |
| At sunset the target brightness drops a little at a time so the video darkens slowly (brightness ramping). At night the interval grows so a longer shutter fits (interval ramping). Both can go back at dawn. The [시간 알아서 채우기] (fill in) button sets the times from that night's darkness. Through full darkness the exposure stays put so it does not wander (night lock). | LapsePilot measures how long the camera takes to hand over each photo (overhead) and tells you how long the shutter can be within the interval. Enter a shot count and it works out the shooting time and the video length. |

## More features

- Presses the shutter on an interval. With an external intervalometer, it only sets the exposure.
- Turns on its own Wi-Fi when no known network is in range, so the phone can connect in the field.
- Asks for a password only when someone changes settings. Watching, starting and stopping need no password.
- Runs on a Pi with no screen (server mode), or shows the controls on a monitor plugged into the Pi (monitor mode).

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

LapsePilot does not include the Sony SDK. Download it from [Sony](https://support.d-imaging.sony.co.jp/app/sdk/en/index.html). For a Raspberry Pi, take the **Linux64ARMv8** package. Upload the zip as it is on step 4 of the setup page. The page shows which package fits your Pi.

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
