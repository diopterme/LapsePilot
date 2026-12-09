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

The Raspberry Pi presses the shutter at the interval you set and adjusts the exposure. You watch the photos and control the camera in a phone or computer browser, with no app to install. Outdoors with no router, you connect to the Pi's own Wi-Fi.

I have tested it with a Sony α7R IV and α7R V. Canon and Nikon cameras may work, but I haven't tried them. If you do, please [open an issue](https://github.com/diopterme/LapsePilot/issues) and tell me how it went. The interface is in Korean only.

## Main features

### The exposure changes smoothly

<img src="docs/readme/a-smooth.en.svg" width="800" alt="Animation: with the camera's auto exposure and a remote release the photo brightness jumps up and down, and with LapsePilot it stays nearly even">

With a remote release and the camera's auto exposure, the exposure differs from shot to shot and the video flickers. LapsePilot measures the brightness of each photo. Only when it drifts from the target does LapsePilot move the shutter, aperture or ISO, 1/3 stop (one click of the dial) at a time.

Because it looks at the last few photos together, headlights in a single shot won't move the exposure. You can also set which of the three changes first and how far each may go.

### Check the shoot from your phone

<img src="docs/readme/hero.jpg" width="800" alt="The LapsePilot monitor in a laptop browser: the last photo, exposure and camera status">

- The last photo, its exposure and what changes on the next shot
- Shots left, end time, battery and how many more photos fit on the card
- A warning when photos turn blurry because the focus slipped or dew formed on the lens

If you don't like the exposure, change it on this screen without stopping the shoot.

### Longer intervals at night (interval ramping)

<img src="docs/readme/a-interval.en.svg" width="800" alt="Animation: with a fixed 10 s interval the shutter reaches 6 s at night and needs ISO 6400. With the interval stretched to 30 s the shutter reaches 25 s and ISO 1600 is enough">

At one shot every 10 seconds, the shutter can stay open for only about 6, because the camera needs the rest to save and send the photo. ISO has to make up for the missing light, and that adds noise.

Interval ramping stretches the interval from 10 to 30 seconds while the sun sets, which leaves room for a longer shutter. Around sunrise it shortens the interval again. You can set your own intervals.

### A fixed exposure in full darkness (night lock)

<img src="docs/readme/a-lock.en.svg" width="800" alt="Animation: without the lock the exposure moves up and down in full darkness. With night lock it stays the same and starts changing again at dawn">

If the exposure keeps following brightness in the dark, passing lights and clouds throw it off. Schedule the night lock and LapsePilot shoots at one exposure while the sky is fully dark, then follows the light again as day breaks. It calculates the dark hours for that night.

### Nights that look like night (brightness ramping)

<img src="docs/readme/a-target.en.svg" width="800" alt="Animation: with the same brightness all night, a photo at 8 pm looks as bright as early evening. With brightness ramping it darkens slowly">

The target brightness drops gradually while the sun sets, so night falls in the video too. With this off, even the night sky comes out as bright as early evening. You enter how dark to go as an EV value.

### See the night in advance (night schedule)

<img src="docs/readme/f-night.jpg" width="800" alt="Night schedule: one day bar with the sun, twilight, darkness, the moon and the Milky Way, plus the shoot, the ramps and the night lock">

Enter the latitude and longitude of your spot to see sunset and sunrise, the start and end of full darkness, and the hours the moon and the Milky Way are up, all in one chart. The shoot, the ramps and the night lock are drawn on top. You can tell beforehand whether the exposure is locked while the Milky Way is up, or whether the shoot ends before sunrise.

The [시간 알아서 채우기] (fill in the times) button sets the ramping times from that day's sunset and sunrise. None of this needs internet.

## How to use

<table>
<tr><th width="33%">1. Set up</th><th width="33%">2. Check the camera</th><th width="33%">3. Shoot</th></tr>
<tr><td align="center"><img src="docs/readme/p-setup.jpg" width="240" alt="Setup page asking how to control the Pi"></td><td align="center"><img src="docs/readme/p-check.jpg" width="240" alt="Check page with a test photo"></td><td align="center"><img src="docs/readme/p-monitor.jpg" width="240" alt="Monitor page during a shoot"></td></tr>
<tr><td valign="top">After the install, open <code>http://lapsepilot.local</code> in the phone browser. Follow the pages to set a password, the Pi's Wi-Fi name and so on.</td><td valign="top">Press [전체 점검] (full check) to see which camera settings to change. The test photo is on this page too.</td><td valign="top">Once the shoot is running, check the photos and exposure on the monitor page.</td></tr>
</table>

## More features

- You can press the shutter with your own remote release and leave only the exposure to LapsePilot. Interval ramping is not available this way.
- LapsePilot times how long the camera takes to save and send each photo, and tells you the longest shutter you can use at the current interval.
- Enter a shot count to see how many hours the shoot takes and how many seconds of video you get.
- Only changing settings needs the password. Anyone on the network can watch, start and stop a shoot.
- You can also plug a monitor into the Pi and control it there (monitor mode).

## Installation

You need a Raspberry Pi 4 or 5, a microSD card of 16 GB or more, the camera and a USB cable.

1. Write **Raspberry Pi OS (64-bit)** to the card with [Raspberry Pi Imager](https://www.raspberrypi.com/software/). In the Imager settings, set the hostname to `lapsepilot`, turn on SSH, and enter your Wi-Fi and time zone. For monitor mode, pick the Lite version.
2. Connect to the Pi with `ssh <user>@lapsepilot.local` and paste:

   ```sh
   curl -fsSL https://github.com/diopterme/LapsePilot/releases/latest/download/get.sh | sudo bash
   ```

   There is nothing to type during the install. When it finishes, it prints the address and a QR code.
3. Open `http://lapsepilot.local` on your phone or computer and follow the setup page.

To update, run the same command again. Your settings and shoot logs are kept.

### Sony Camera Remote SDK

This is Sony's own camera control software. I recommend it for Sony cameras, but LapsePilot can also shoot without it, through libgphoto2. Canon and Nikon cameras connect through libgphoto2, and some items on the check page may be wrong for them.

LapsePilot does not include the SDK. Download the **Linux64ARMv8** package from [Sony](https://support.d-imaging.sony.co.jp/app/sdk/en/index.html) and upload the zip, without unpacking it, in step 4 of the setup page.

### In the field

When none of its saved Wi-Fi networks is in range, the Pi turns on its own, using the name you chose during setup. Connect your phone to it and open `http://lapsepilot` or `http://10.42.0.1`.

## Privacy

LapsePilot never sends your photos or settings over the internet. It goes online only to download software, when you install it or turn on monitor mode.

## Support

LapsePilot is free. If it helps you, please consider [sponsoring it on GitHub](https://github.com/sponsors/diopterme).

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
