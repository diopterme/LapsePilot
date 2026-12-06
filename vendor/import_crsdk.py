"""소니 Camera Remote SDK에서 LapsePilot이 쓰는 파일만 vendor/crsdk/ 에 넣는다.

SDK는 소니 약관상 코드와 같이 나눠 줄 수 없어서 저장소에 없다. 각자 소니 사이트에서 받아 넣는다.

    python3 vendor/import_crsdk.py <소니 SDK zip 또는 푼 폴더> [...]
    python3 vendor/import_crsdk.py --dest <넣을 곳> <zip>     (파이 설정 화면이 올린 zip — server/src/setup.rs)

zip 안의 RemoteCli.zip까지 알아서 푼다. 기계(라즈베리파이·리눅스 PC·맥·윈도우)는 파일을 보고 알아낸다.
여러 기계 SDK를 한꺼번에 줘도 된다. 같은 기계를 다시 넣으면 그 기계 칸만 새로 바꾼다.
"""
from __future__ import annotations

import shutil
import sys
import tempfile
import zipfile
from pathlib import Path

VENDOR = Path(__file__).resolve().parent / "crsdk"
HEADER = Path("app/CRSDK/CameraRemote_SDK.h")
LIBS = Path("external/crsdk")
DRIVER_INF = "srcameradriver.inf"
# ELF 머리의 e_machine 값 — 리눅스 .so가 어느 CPU용인지
ELF_MACHINES = {183: "linux-arm64", 62: "linux-x64"}


def extract(zip_path: Path, dst: Path) -> None:
    with zipfile.ZipFile(zip_path) as zf:
        zf.extractall(dst)


def unpack(src: Path, work: Path) -> list[Path]:
    """찾아볼 폴더들. zip이면 work에 풀고, 안에 든 RemoteCli*.zip도 따로 푼다."""
    roots = [src]
    if src.is_file():
        roots = [work / "sdk"]
        extract(src, roots[0])
    for i, inner in enumerate(p for root in list(roots) for p in root.rglob("RemoteCli*.zip")):
        roots.append(work / f"remotecli{i}")
        extract(inner, roots[-1])
    return roots


def platform_of(libs: Path) -> str | None:
    if (libs / "libCr_Core.dylib").exists():
        return "mac-universal"
    if (libs / "Cr_Core.dll").exists():
        return "win64"
    core = libs / "libCr_Core.so"
    if core.exists():
        head = core.read_bytes()[:20]
        return ELF_MACHINES.get(int.from_bytes(head[18:20], "little"))
    return None


def replace_dir(src: Path, dst: Path) -> None:
    if dst.exists():
        shutil.rmtree(dst)
    shutil.copytree(src, dst)


def import_tree(root: Path) -> list[str]:
    done = []
    for header in root.rglob(str(HEADER)):
        sdk = header.parents[2]
        libs = sdk / LIBS
        plat = platform_of(libs)
        if plat is None:
            print(f"  건너뜀: {sdk} — LapsePilot이 쓰지 않는 기계용 (32비트 ARM 등)")
            continue
        replace_dir(header.parent, VENDOR / "include" / "CRSDK")
        replace_dir(libs, VENDOR / "lib" / plat)
        done.append(plat)
    for inf in root.rglob(DRIVER_INF):
        replace_dir(inf.parent, VENDOR / "driver-win64")
        done.append("driver-win64")
    return done


def main(args: list[str]) -> int:
    global VENDOR
    if args[:1] == ["--dest"] and len(args) >= 2:
        VENDOR = Path(args[1]).resolve()
        args = args[2:]
    if not args:
        print(__doc__)
        return 2
    total = []
    for arg in args:
        src = Path(arg).expanduser()
        if not src.exists():
            print(f"없는 경로: {src}", file=sys.stderr)
            return 1
        try:
            # /tmp가 램 디스크(작은 파이)면 SDK를 다 못 푼다 — 넣을 곳 옆에서 푼다
            VENDOR.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=VENDOR.parent) as work:
                done = sorted({plat for root in unpack(src, Path(work)) for plat in import_tree(root)})
        except zipfile.BadZipFile:
            print(f"zip이 깨졌습니다: {src} — 다시 받아 주세요", file=sys.stderr)
            return 1
        except OSError as exc:
            print(f"풀다가 실패했습니다 (자리가 모자랄 수 있습니다): {exc}", file=sys.stderr)
            return 1
        print(f"{src}: {', '.join(done) or '찾은 것 없음'}")
        total += done
    if not total:
        print("소니 SDK를 못 찾았습니다. 소니 사이트에서 받은 zip(또는 푼 폴더)을 주세요.", file=sys.stderr)
        return 1
    print(f"넣은 곳: {VENDOR}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
