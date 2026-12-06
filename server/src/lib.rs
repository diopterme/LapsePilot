//! LapsePilot 백엔드 — 카메라 데몬과 웹 화면 사이. 파이에서는 혼자 돌고, 앱 안에서도 이것이 돈다.

use std::path::{Path, PathBuf};

pub mod auth;
pub mod awake;
pub mod brightness;
pub mod capture_clock;
pub mod checks;
pub mod config;
pub mod controller;
pub mod daemon_process;
pub mod exif_verify;
pub mod exposure_table;
pub mod ipc_control;
pub mod numfmt;
pub mod overhead;
pub mod prep;
pub mod ptp_session;
pub mod ramping;
pub mod service;
pub mod setup;
pub mod sharpness;
pub mod state;
pub mod storage;
pub mod sun;
pub mod system;
#[cfg(test)]
pub(crate) mod testkit;
pub mod timesync;
pub mod usb_watch;
pub mod verdict;
pub mod watchdog;
pub mod web;
pub mod wifi;

/// 값이 틀렸다. 글은 화면에 그대로 뜬다.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct Invalid(pub String);

/// 8080은 다른 개발용 서버와 자주 겹친다. 데몬 번호 바로 옆
pub const WEB_PORT: u16 = 47811;
pub const CONTROL_PORT: u16 = 47810;
const APP_NAME: &str = "LapsePilot";
const OLD_APP_NAME: &str = "CamStation";

/// 저장소(또는 설치 폴더)의 맨 위. 실행 파일 위쪽에서 daemon/·deploy/가 같이 있는 폴더를 찾는다 —
/// 개발 중엔 target/debug 위의 저장소, 파이에서는 /opt/lapsepilot.
pub fn project_root() -> PathBuf {
    let exe = std::env::current_exe().ok();
    let found = exe.as_deref().and_then(|exe| {
        exe.ancestors().find(|dir| dir.join("daemon").is_dir() && dir.join("deploy").is_dir()).map(Path::to_path_buf)
    });
    found.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 코드판(저장소)에서 돌고 있나. 완성본은 Cargo.toml이 옆에 없다.
fn in_source_tree(root: &Path) -> bool {
    root.join("Cargo.toml").is_file()
}

/// 설정·촬영 기록. 코드판은 저장소 data/, 완성본은 앱 안에 쓸 수 없어 사용자 폴더에 둔다.
pub fn default_data_dir() -> PathBuf {
    let root = project_root();
    if in_source_tree(&root) {
        return root.join("data");
    }
    let home =
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
    let base = if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home)
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local").join("share"))
    };
    let (path, old) = (base.join(APP_NAME), base.join(OLD_APP_NAME));
    // 이름을 바꾸기 전 완성본이 쓰던 폴더 — 설정·기록을 그대로 이어 쓴다
    if old.is_dir() && !path.exists() && std::fs::rename(&old, &path).is_err() {
        return old;
    }
    path
}

/// 빌드된 데몬 위치. 빌드 결과는 모두 target/ 아래 — 윈도우(Visual Studio)는 target/daemon/Release/lapsepilotd.exe.
pub fn default_daemon_bin() -> PathBuf {
    let build = project_root().join("target").join("daemon");
    if !cfg!(windows) {
        return build.join("lapsepilotd");
    }
    let candidates = [build.join("Release").join("lapsepilotd.exe"), build.join("lapsepilotd.exe")];
    candidates.iter().find(|p| p.exists()).unwrap_or(&candidates[0]).clone()
}

/// 화면 파일 폴더.
pub fn web_dir() -> PathBuf {
    project_root().join("web")
}
