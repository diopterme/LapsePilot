//! C++ 데몬을 자식 프로세스로 띄우고 끈다 (계획 Phase 4-6).
//!
//! 끌 때는 정리할 틈을 주는 신호만 보낸다 — 맥·리눅스는 SIGTERM, 윈도우는 Ctrl+Break.
//! kill -9(윈도우의 강제 종료)는 카메라 세션을 꼬이게 하므로 쓰지 않는다 (계획 13장).

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use log::{error, info, warn};
use parking_lot::Mutex;

use crate::ipc_control::CONTROL_HOST;
use crate::ptp_session::{PtpStop, close_stale_session, suppress_ptp_daemons};

pub const START_TIMEOUT: Duration = Duration::from_secs(10);
// 카메라 없이 찾기(EnumCameraObjects)가 SDK 안에서 43초까지 걸린 적 있다 (2026-09-18 맥). 그동안은 못 끈다
pub const STOP_TIMEOUT: Duration = Duration::from_secs(60);
pub const PTP_SETTLE: Duration = Duration::from_millis(500); // 첫 끄기가 돌고 나서 세션을 닫아야 맥이 다시 못 연다
pub const STALE_TIMEOUT: Duration = Duration::from_secs(60); // 남은 데몬도 카메라 찾기 중이면 바로 안 꺼진다 (STOP_TIMEOUT과 같은 이유)
pub const STALE_POLL: Duration = Duration::from_millis(200);
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(1); // 데몬이 정말 연결을 받는지 찔러 보는 시간
const START_POLL: Duration = Duration::from_millis(50);
const STOP_POLL: Duration = Duration::from_millis(50);
const SHUTDOWN_REPLY_BYTES: usize = 1024;

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("daemon binary not found: {0}")]
    NotFound(String),
    #[error("daemon exited ({0})")]
    Exited(ExitStatus),
    #[error("daemon did not listen on {CONTROL_HOST}:{0}")]
    NotListening(u16),
    #[error("{0}")]
    Io(#[from] io::Error),
}

pub type ConnectedFn = Arc<dyn Fn() -> bool + Send + Sync>;

fn local(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

fn run_stdout(cmd: &[&str]) -> String {
    match Command::new(cmd[0]).args(&cmd[1..]).output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout).into_owned(),
        Err(exc) => {
            warn!("{} 실행 실패: {exc}", cmd[0]);
            String::new()
        }
    }
}

/// 지난 실행이 남긴 같은 이름의 데몬을 끈다 (2026-09-20 맥 실기).
///
/// 남은 데몬이 카메라를 쥐고 있으면 새 데몬이 0x8208로 못 붙는다. 화면에는 "카메라 없음"으로만 보여
/// 원인을 알 수 없었다. kill -9는 안 쓴다 — 세션이 꼬인다 (계획 13장).
pub fn stop_stale_daemons(name: &str) -> Vec<u32> {
    stop_stale_daemons_with(name, &run_stdout, &thread::sleep, STALE_TIMEOUT)
}

/// `run`은 명령을 돌려 표준 출력을 돌려준다.
pub fn stop_stale_daemons_with(
    name: &str,
    run: &dyn Fn(&[&str]) -> String,
    wait: &dyn Fn(Duration),
    timeout: Duration,
) -> Vec<u32> {
    let found = pids(name, run);
    if found.is_empty() {
        return found;
    }
    warn!("지난 실행이 남긴 데몬을 끈다: {found:?}");
    for pid in &found {
        run(&["kill", "-TERM", &pid.to_string()]);
    }
    wait_gone(&|| !pids(name, run).is_empty(), timeout, wait, &format!("{found:?}"));
    found
}

/// 데몬이 정말 연결을 받는지 본다.
pub fn accepting(port: u16) -> bool {
    TcpStream::connect_timeout(&local(port), PROBE_TIMEOUT).is_ok()
}

/// 번호를 쥔 채 남은 데몬에 shutdown을 보낸다. 윈도우에는 pgrep·kill이 없어 이 길로 끈다.
///
/// 남은 데몬이 번호를 쥐고 있으면 새 데몬이 못 뜬다. 강제 종료는 안 쓴다 — 세션이 꼬인다 (계획 13장).
pub fn stop_daemon_on_port(port: u16) -> bool {
    stop_daemon_on_port_with(port, &thread::sleep, STALE_TIMEOUT)
}

pub fn stop_daemon_on_port_with(port: u16, wait: &dyn Fn(Duration), timeout: Duration) -> bool {
    let Ok(mut sock) = TcpStream::connect_timeout(&local(port), PROBE_TIMEOUT) else {
        return false; // 아무도 안 듣는다
    };
    // 답 없이 끊겨도 된다 — 아래에서 번호가 비었는지로 판단한다
    let _ = (|| -> io::Result<usize> {
        sock.set_read_timeout(Some(PROBE_TIMEOUT))?;
        sock.set_write_timeout(Some(PROBE_TIMEOUT))?;
        sock.write_all(b"{\"id\": 1, \"cmd\": \"shutdown\"}\n")?;
        sock.read(&mut [0u8; SHUTDOWN_REPLY_BYTES])
    })();
    drop(sock);
    warn!("지난 실행이 남긴 데몬({CONTROL_HOST}:{port})을 끈다");
    wait_gone(&|| accepting(port), timeout, wait, &format!("{CONTROL_HOST}:{port}"));
    true
}

fn wait_gone(still_there: &dyn Fn() -> bool, timeout: Duration, wait: &dyn Fn(Duration), what: &str) {
    let deadline = Instant::now() + timeout;
    while still_there() {
        if Instant::now() > deadline {
            error!("남은 데몬이 {timeout:?} 안에 안 꺼졌다: {what}");
            break;
        }
        wait(STALE_POLL);
    }
}

fn pids(name: &str, run: &dyn Fn(&[&str]) -> String) -> Vec<u32> {
    run(&["pgrep", "-x", name]).split_whitespace().filter_map(|line| line.parse().ok()).collect()
}

pub struct DaemonProcess {
    pub binary: PathBuf,
    pub port: u16,
    pub save_dir: PathBuf,
    proc: Option<Child>,
    ptp_stop: Option<PtpStop>,
    camera_connected: Arc<Mutex<ConnectedFn>>, // 서비스가 채운다
}

impl DaemonProcess {
    pub fn new(binary: impl Into<PathBuf>, port: u16, save_dir: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            port,
            save_dir: save_dir.into(),
            proc: None,
            ptp_stop: None,
            camera_connected: Arc::new(Mutex::new(Arc::new(|| false))),
        }
    }

    /// 켜기 전이든 뒤든 바꿀 수 있다 — PTP 데몬 끄기 스레드가 부를 때마다 새로 읽는다.
    pub fn set_camera_connected(&self, connected: impl Fn() -> bool + Send + Sync + 'static) {
        *self.camera_connected.lock() = Arc::new(connected);
    }

    pub fn alive(&mut self) -> bool {
        self.proc.as_mut().is_some_and(|proc| matches!(proc.try_wait(), Ok(None)))
    }

    pub fn start(&mut self) -> Result<(), DaemonError> {
        if self.alive() {
            return Ok(());
        }
        if !self.binary.exists() {
            return Err(DaemonError::NotFound(self.binary.display().to_string()));
        }
        std::fs::create_dir_all(&self.save_dir)?;
        if cfg!(windows) {
            stop_daemon_on_port(self.port);
        } else {
            stop_stale_daemons(&file_name(&self.binary));
        }
        if self.ptp_stop.is_none() {
            let shared = Arc::clone(&self.camera_connected);
            let stop = suppress_ptp_daemons(move || {
                let connected = shared.lock().clone();
                connected()
            });
            if stop.is_some() {
                thread::sleep(PTP_SETTLE);
            }
            self.ptp_stop = stop;
        }
        info!("stale PTP session: {}", close_stale_session());
        let proc = self.spawn()?;
        let pid = proc.id();
        let proc = self.proc.insert(proc);
        let deadline = Instant::now() + START_TIMEOUT;
        while !accepting(self.port) {
            if let Some(status) = proc.try_wait()? {
                return Err(DaemonError::Exited(status));
            }
            if Instant::now() > deadline {
                return Err(DaemonError::NotListening(self.port));
            }
            thread::sleep(START_POLL);
        }
        info!("daemon started pid={pid}");
        Ok(())
    }

    fn spawn(&self) -> io::Result<Child> {
        let mut command = Command::new(&self.binary);
        command.arg("--port").arg(self.port.to_string()).arg("--save-dir").arg(&self.save_dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // 윈도우: 따로 묶어 띄워야 Ctrl+Break를 이 데몬에게만 보낼 수 있다
            // windows-sys에서는 Win32_System_Threading 기능에 있다 — 값 하나 때문에 기능을 켜지 않는다
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            command.creation_flags(CREATE_NEW_PROCESS_GROUP);
        }
        command.spawn()
    }

    pub fn stop(&mut self) -> bool {
        if !self.alive() {
            return true;
        }
        let Some(proc) = self.proc.as_mut() else { return true };
        if let Err(exc) = send_stop_signal(proc.id()) {
            warn!("daemon stop signal failed: {exc}");
        }
        let deadline = Instant::now() + STOP_TIMEOUT;
        let status = loop {
            match proc.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() <= deadline => thread::sleep(STOP_POLL),
                Ok(None) => {
                    error!("daemon did not exit in {STOP_TIMEOUT:?} after stop signal — left running");
                    return false;
                }
                Err(exc) => {
                    error!("daemon wait failed: {exc}");
                    return false;
                }
            }
        };
        info!("daemon exited ({status})");
        self.ptp_stop = None;
        true
    }

    pub fn restart(&mut self) -> Result<bool, DaemonError> {
        if !self.stop() {
            return Ok(false);
        }
        self.start()?;
        Ok(true)
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(unix)]
fn send_stop_signal(pid: u32) -> io::Result<()> {
    let pid = libc::pid_t::try_from(pid).map_err(io::Error::other)?;
    // SAFETY: kill은 메모리를 건드리지 않는다. pid는 아직 거두지 않은 우리 자식이다
    if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn send_stop_signal(pid: u32) -> io::Result<()> {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
    // SAFETY: 값만 넘긴다. pid는 CREATE_NEW_PROCESS_GROUP으로 띄운 자식 — 그 묶음 번호와 같다
    if unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod socket_tests;
#[cfg(test)]
mod tests;
