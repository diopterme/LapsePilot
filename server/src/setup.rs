//! 처음 설정 화면의 파이 쪽 일 — 파이 화면 앱 켜기·끄기, 소니 SDK 넣기. 와이파이는 wifi 모듈이 한다.
//!
//! 파이(리눅스 설치본)에서만 쓴다. 내 컴퓨터(--desktop)에는 처음 설정 화면이 없다.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use parking_lot::Mutex;
use serde::Serialize;

use crate::Invalid;
use crate::system::run_timeout;

const KIOSK_UNIT: &str = "/etc/systemd/system/lapsepilot-kiosk.service";
const IMPORT_TIMEOUT: Duration = Duration::from_secs(180);
const DAEMON_CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// 데몬이 모르는 인자를 받으면 이 글을 찍고 끝난다 — 여기까지 왔으면 소니 파일이 다 붙은 것
const DAEMON_USAGE: &str = "usage:";

/// 파이 화면 앱 켜기·끄기가 뒤에서 도는 중인가, 마지막에 실패했나.
#[derive(Clone, Default, Serialize)]
pub struct ScreenJob {
    pub busy: bool,
    pub error: String,
}

pub struct Setup {
    root: PathBuf,
    data_dir: PathBuf,
    screen: Arc<Mutex<ScreenJob>>,
}

impl Setup {
    pub fn new(root: &Path, data_dir: &Path) -> Self {
        Setup { root: root.to_path_buf(), data_dir: data_dir.to_path_buf(), screen: Arc::default() }
    }

    pub fn screen_on(&self) -> bool {
        Path::new(KIOSK_UNIT).exists()
    }

    pub fn screen_job(&self) -> ScreenJob {
        self.screen.lock().clone()
    }

    /// 뒤에서 돈다 — 처음 켤 때는 브라우저를 인터넷에서 받느라 몇 분 걸린다. 화면은 screen_job을 물어 본다.
    pub fn set_screen(&self, on: bool) -> Result<(), Invalid> {
        {
            let mut job = self.screen.lock();
            if job.busy {
                return Err(Invalid("모니터 모드를 바꾸는 중입니다. 끝난 뒤 다시 해 주세요".into()));
            }
            *job = ScreenJob { busy: true, error: String::new() };
        }
        let script = self.root.join("deploy").join("screen.sh");
        let job = self.screen.clone();
        thread::spawn(move || {
            let error = run_screen(&script, on).err().unwrap_or_default();
            if !error.is_empty() {
                log::warn!("screen.sh failed: {error}");
            }
            *job.lock() = ScreenJob { busy: false, error };
        });
        Ok(())
    }

    /// 사용자가 올린 소니 SDK가 풀리는 곳. deploy/start.sh가 여기를 본다.
    pub fn crsdk_dir(&self) -> PathBuf {
        self.data_dir.join("crsdk")
    }

    pub fn crsdk_installed(&self) -> bool {
        self.crsdk_dir().join("libCr_Core.so").is_file()
    }

    /// 완성본에 든 소니판 데몬 (우리 코드. 소니 파일은 없다)
    pub fn sony_daemon(&self) -> PathBuf {
        self.root.join("target").join("daemon").join("lapsepilotd")
    }

    /// 올리는 zip을 잠깐 두는 곳
    pub fn upload_path(&self) -> PathBuf {
        self.data_dir.join("crsdk-upload.zip")
    }

    /// zip을 풀어 이 파이용 파일만 crsdk_dir에 넣는다. 서버를 다시 켜야 소니판 데몬으로 바뀐다.
    pub fn install_crsdk(&self, zip: &Path) -> Result<(), Invalid> {
        if !self.sony_daemon().is_file() {
            return Err(Invalid("이 판에는 소니판 데몬이 없습니다 — gphoto2로만 찍습니다".into()));
        }
        let platform = linux_platform().ok_or_else(|| Invalid("이 기계에서는 소니 SDK를 못 씁니다".into()))?;
        let work = self.data_dir.join("crsdk-new");
        let _ = std::fs::remove_dir_all(&work);
        let result = self.unpack_and_check(zip, &work, platform);
        let _ = std::fs::remove_dir_all(&work);
        result
    }

    fn unpack_and_check(&self, zip: &Path, work: &Path, platform: &str) -> Result<(), Invalid> {
        let script = self.root.join("vendor").join("import_crsdk.py");
        let args = [path_str(&script)?, "--dest", path_str(work)?, path_str(zip)?];
        let out = run_timeout("python3", &args, IMPORT_TIMEOUT)
            .map_err(|exc| Invalid(format!("소니 SDK zip을 못 풀었습니다: {exc}")))?;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(Invalid(if why.is_empty() { "소니 SDK zip을 못 풀었습니다".into() } else { why }));
        }
        let libs = work.join("lib").join(platform);
        if !libs.join("libCr_Core.so").is_file() {
            return Err(Invalid(
                "이 파이용 소니 SDK가 아닙니다 — 소니 사이트에서 Linux 64bit ARM용(Linux64ARMv8)을 받아 주세요".into(),
            ));
        }
        // libCr_Core가 CrAdapter/를 실행 파일 옆에서 찾는다 — 데몬을 옆에 두고 한 번 띄워 본다
        let daemon = libs.join("lapsepilotd");
        std::fs::copy(self.sony_daemon(), &daemon).map_err(|exc| Invalid(format!("데몬을 못 옮겼습니다: {exc}")))?;
        check_daemon(&daemon)?;
        let dest = self.crsdk_dir();
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::rename(&libs, &dest).map_err(|exc| Invalid(format!("소니 SDK를 못 넣었습니다: {exc}")))
    }
}

fn run_screen(script: &Path, on: bool) -> Result<(), String> {
    // 받기(apt) 출력이 길다 — output()은 두 줄기를 같이 읽어 막히지 않는다.
    // ponytail: 시간 제한 없음. apt가 스스로 끊는다. 멈춰 있으면 서버를 다시 켜면 풀린다
    let out = Command::new("sudo")
        .arg("-n")
        .arg(script)
        .arg(if on { "on" } else { "off" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|exc| format!("모니터 모드를 못 바꿨습니다: {exc}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("모니터 모드를 못 바꿨습니다");
    Err(last.trim().to_string())
}

/// 소니 파일이 다 있고 이 데몬과 맞는지 — 모든 이름을 띄울 때 바로 찾게(LD_BIND_NOW) 하고 한 번 띄운다.
fn check_daemon(daemon: &Path) -> Result<(), Invalid> {
    let out = run_timeout("env", &["LD_BIND_NOW=1", path_str(daemon)?, "--check"], DAEMON_CHECK_TIMEOUT)
        .map_err(|exc| Invalid(format!("소니판 데몬을 못 띄웠습니다: {exc}")))?;
    let text = String::from_utf8_lossy(&out.stderr);
    if text.contains(DAEMON_USAGE) {
        return Ok(());
    }
    let why = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    Err(Invalid(format!("올린 소니 SDK가 이 판과 맞지 않습니다 — 소니 사이트의 다른 판을 받아 주세요 ({why})")))
}

/// 이 기기의 운영체제 이름 ("Debian GNU/Linux 13 (trixie)" 등). 설정 화면이 그대로 보여 준다.
pub fn os_name() -> String {
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    os_name_from(&text).unwrap_or_else(|| std::env::consts::OS.to_owned())
}

fn os_name_from(os_release: &str) -> Option<String> {
    let value = os_release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
    Some(value.trim().trim_matches('"').to_owned())
}

/// 소니 사이트에서 이 기기에 맞는 Camera Remote SDK 이름. 다른 칩용은 받아도 안 돈다
pub fn sdk_package() -> Option<&'static str> {
    // 소니 이름을 확인한 것은 64비트 ARM 하나 — 다른 칩은 설정 화면에서 이름 없이 안내한다
    (cfg!(target_os = "linux") && std::env::consts::ARCH == "aarch64").then_some("Linux64ARMv8")
}

fn linux_platform() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "aarch64" => Some("linux-arm64"),
        "x86_64" => Some("linux-x64"),
        _ => None,
    }
}

fn path_str(path: &Path) -> Result<&str, Invalid> {
    path.to_str().ok_or_else(|| Invalid(format!("경로에 못 쓰는 글자가 있습니다: {}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_name_is_read_from_os_release() {
        let text = "NAME=\"Debian GNU/Linux\"\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nID=debian\n";
        assert_eq!(os_name_from(text).as_deref(), Some("Debian GNU/Linux 13 (trixie)"));
        assert_eq!(os_name_from("ID=debian"), None);
    }

    #[test]
    fn crsdk_without_the_sony_daemon_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let setup = Setup::new(dir.path(), dir.path());
        let err = setup.install_crsdk(&dir.path().join("x.zip")).unwrap_err();
        assert!(err.0.contains("소니판 데몬이 없습니다"), "{err}");
        assert!(!setup.crsdk_installed());
    }

    #[test]
    fn a_zip_that_is_not_a_sony_sdk_is_refused_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let data = dir.path().join("data");
        std::fs::create_dir_all(root.join("target/daemon")).unwrap();
        std::fs::create_dir_all(root.join("vendor")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(root.join("target/daemon/lapsepilotd"), b"").unwrap();
        let importer = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/import_crsdk.py");
        std::fs::copy(importer, root.join("vendor/import_crsdk.py")).unwrap();
        let zip = data.join("bad.zip");
        std::fs::write(&zip, b"not a zip").unwrap();
        let setup = Setup::new(&root, &data);
        let err = setup.install_crsdk(&zip).unwrap_err();
        assert!(err.0.contains("zip이 깨졌습니다"), "{err}");
        assert!(!data.join("crsdk-new").exists());
        assert!(!setup.crsdk_installed());
    }
}
