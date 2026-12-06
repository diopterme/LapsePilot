"""앱 아이콘 PNG·icns·ico를 만든다. 맥에서 돈다 (크롬으로 SVG를 그리고 sips·iconutil을 쓴다).

    python3 tools/icon/make_icons.py                   # web/icon-192.png, web/icon-512.png
    python3 tools/icon/make_icons.py src-tauri/icons   # 위 + Tauri 아이콘 한 벌

작은 크기는 덜어낸 그림을 따로 쓴다 (Tauri 문서 "Icons" — 작은 크기용 단순한 그림을 직접 넣는 방법).
  full.svg  128 이상     mid.svg  48·64     small.svg  24·32     tiny.svg  16
"""
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
CHROME = Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")

SIZES = [16, 24, 32, 48, 64, 128, 192, 256, 512, 1024]
ICO_SIZES = [32, 16, 24, 48, 64, 256]   # Tauri 문서: 32를 맨 앞에
ICNS = {"16x16": 16, "16x16@2x": 32, "32x32": 32, "32x32@2x": 64, "128x128": 128,
        "128x128@2x": 256, "256x256": 256, "256x256@2x": 512, "512x512": 512, "512x512@2x": 1024}
# 크롬 헤드리스는 창 높이보다 그리는 높이가 작다. 여유를 두고 가운데 그린 뒤 잘라 낸다
MARGIN = 300


def svg_for(size):
    if size >= 128:
        return "full.svg"
    if size >= 48:
        return "mid.svg"
    if size >= 24:
        return "small.svg"
    return "tiny.svg"


def render(size, tmp):
    """SVG를 실제 픽셀 크기로 그린 PNG (투명 바탕)."""
    win = size + MARGIN
    off = MARGIN // 2
    page = tmp / f"r{size}.html"
    page.write_text(f'<html><body style="margin:0;background:transparent">'
                    f'<img src="{(HERE / svg_for(size)).as_uri()}" width="{size}" height="{size}" '
                    f'style="position:absolute;left:{off}px;top:{off}px"></body></html>', encoding="utf-8")
    shot, out = tmp / f"shot{size}.png", tmp / f"icon_{size}.png"
    subprocess.run([str(CHROME), "--headless=new", "--disable-gpu", "--hide-scrollbars",
                    "--force-device-scale-factor=1", "--default-background-color=00000000",
                    f"--window-size={win},{win}", f"--screenshot={shot}", page.as_uri()],
                   check=True, capture_output=True)
    subprocess.run(["sips", "-c", str(size), str(size), str(shot), "--out", str(out)], check=True, capture_output=True)
    return out


def make_ico(pngs, out):
    """PNG를 그대로 담는 ico (윈도우 비스타 이후 표준)."""
    blobs = [(s, pngs[s].read_bytes()) for s in ICO_SIZES]
    offset = 6 + 16 * len(blobs)
    entries, data = b"", b""
    for s, b in blobs:
        entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(b), offset + len(data))
        data += b
    out.write_bytes(struct.pack("<HHH", 0, 1, len(blobs)) + entries + data)


def make_icns(pngs, out, tmp):
    iconset = tmp / "icon.iconset"
    iconset.mkdir()
    for name, s in ICNS.items():
        shutil.copy(pngs[s], iconset / f"icon_{name}.png")
    subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(out)], check=True)


def main():
    if sys.platform != "darwin":
        sys.exit("맥에서 돌리세요 (sips·iconutil을 쓴다)")
    if not CHROME.exists():
        sys.exit(f"크롬이 없습니다: {CHROME}")
    tauri = Path(sys.argv[1]) if len(sys.argv) > 1 else None
    with tempfile.TemporaryDirectory() as t:
        tmp = Path(t)
        pngs = {s: render(s, tmp) for s in SIZES}
        shutil.copy(pngs[192], ROOT / "web/icon-192.png")
        shutil.copy(pngs[512], ROOT / "web/icon-512.png")
        print("web/icon-192.png, web/icon-512.png")
        if tauri:
            tauri.mkdir(parents=True, exist_ok=True)
            for name, s in {"32x32.png": 32, "128x128.png": 128, "128x128@2x.png": 256, "icon.png": 512}.items():
                shutil.copy(pngs[s], tauri / name)
            make_icns(pngs, tauri / "icon.icns", tmp)
            make_ico(pngs, tauri / "icon.ico")
            print(f"{tauri}/: 32x32.png 128x128.png 128x128@2x.png icon.png icon.icns icon.ico")


if __name__ == "__main__":
    main()
