//! 노트북으로 찍는 동안 잠들지 않게 한다 (최종 검토 N1). 화면은 꺼져도 된다.
//!
//! 운영체제가 주는 "잠들지 마"를 쓴다: 맥 caffeinate, 리눅스 systemd-inhibit, 윈도우 SetThreadExecutionState.
//! 못 걸어도 촬영은 막지 않는다 — 기록만 남긴다.

use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use log::warn;

pub const ES_CONTINUOUS: u32 = 0x8000_0000;
pub const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
const RELEASE_WAIT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(10);

/// 띄워 둔 잠자기 막기 프로그램.
pub trait Held: Send {
    /// 끝내라고 하고, 2초 안에 안 끝나면 죽인다.
    fn release(&mut self);
}

pub type Popen = Box<dyn Fn(&[String]) -> io::Result<Box<dyn Held>> + Send + Sync>;
pub type Which = Box<dyn Fn(&str) -> bool + Send + Sync>;

fn command(platform: &str, which: &Which) -> Option<Vec<String>> {
    let pid = std::process::id().to_string();
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    if platform == "macos" {
        // -w: 서버가 죽어도 같이 끝난다
        return which("caffeinate").then(|| words(&["caffeinate", "-i", "-w", &pid]));
    }
    if platform == "linux" && which("systemd-inhibit") && which("tail") {
        let tail_pid = format!("--pid={pid}");
        return Some(words(&[
            "systemd-inhibit",
            "--what=idle:sleep",
            "--who=LapsePilot",
            "--why=타임랩스 촬영 중",
            "tail",
            &tail_pid,
            "-f",
            "/dev/null",
        ]));
    }
    None
}

pub struct KeepAwake {
    platform: String,
    popen: Popen,
    which: Which,
    proc: Option<Box<dyn Held>>,
    release: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Default for KeepAwake {
    fn default() -> Self {
        KeepAwake::with(std::env::consts::OS, Box::new(spawn), Box::new(which))
    }
}

impl KeepAwake {
    /// `platform`은 `std::env::consts::OS` 이름("macos", "linux", "windows").
    pub fn with(platform: &str, popen: Popen, which: Which) -> KeepAwake {
        KeepAwake { platform: platform.to_string(), popen, which, proc: None, release: None, thread: None }
    }

    pub fn hold(&mut self) {
        if self.proc.is_some() || self.thread.is_some() {
            return;
        }
        if self.platform == "windows" {
            self.hold_windows();
            return;
        }
        let Some(cmd) = command(&self.platform, &self.which) else {
            warn!("잠자기 막기를 못 찾음 — 노트북 잠자기 설정을 직접 끄세요");
            return;
        };
        match (self.popen)(&cmd) {
            Ok(proc) => self.proc = Some(proc),
            Err(exc) => warn!("잠자기 막기 실패: {exc}"),
        }
    }

    pub fn release(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.release = None; // 보내는 쪽이 없어지면 잡고 있던 스레드가 깨어난다
            let _ = thread.join();
        }
        if let Some(mut proc) = self.proc.take() {
            proc.release();
        }
    }

    /// 윈도우는 부른 스레드에 걸린다 — 전용 스레드가 잡고 있다가 놓는다.
    fn hold_windows(&mut self) {
        let (tx, rx) = mpsc::channel();
        match thread::Builder::new().name("keep-awake".into()).spawn(move || keep_windows(&rx)) {
            Ok(handle) => {
                self.release = Some(tx);
                self.thread = Some(handle);
            }
            Err(exc) => warn!("잠자기 막기 실패: {exc}"),
        }
    }
}

#[cfg(windows)]
fn keep_windows(release: &Receiver<()>) {
    use windows_sys::Win32::System::Power::SetThreadExecutionState;
    // SAFETY: 플래그 하나만 넘기는 호출이다. 포인터·수명이 없다
    if unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) } == 0 {
        warn!("잠자기 막기 실패 (SetThreadExecutionState)");
        return;
    }
    let _ = release.recv();
    // SAFETY: 위와 같다
    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
}

#[cfg(not(windows))]
fn keep_windows(_release: &Receiver<()>) {
    warn!("잠자기 막기 실패 (SetThreadExecutionState)");
}

fn spawn(cmd: &[String]) -> io::Result<Box<dyn Held>> {
    let (program, args) = cmd.split_first().ok_or_else(|| io::Error::other("빈 명령"))?;
    let child =
        Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(Box::new(child))
}

impl Held for Child {
    fn release(&mut self) {
        terminate(self);
        let deadline = Instant::now() + RELEASE_WAIT;
        while matches!(self.try_wait(), Ok(None)) {
            if Instant::now() >= deadline {
                let _ = self.kill();
                let _ = self.wait();
                return;
            }
            thread::sleep(POLL);
        }
    }
}

#[cfg(unix)]
fn terminate(child: &mut Child) {
    let Ok(pid) = libc::pid_t::try_from(child.id()) else { return };
    // SAFETY: 우리가 띄우고 아직 거두지 않은 자식 pid라 다른 프로세스일 수 없다
    unsafe { libc::kill(pid, libc::SIGTERM) };
}

#[cfg(not(unix))]
fn terminate(child: &mut Child) {
    let _ = child.kill();
}

/// PATH에서 실행할 수 있는 파일을 찾는다.
fn which(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&paths).any(|dir| is_executable(&dir.join(name)))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use parking_lot::Mutex;

    use super::*;

    struct FakeProc(Arc<AtomicBool>);

    impl Held for FakeProc {
        fn release(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    type Procs = Arc<Mutex<Vec<(Vec<String>, Arc<AtomicBool>)>>>;

    fn recorder() -> (Procs, Popen) {
        let procs: Procs = Arc::default();
        let seen = procs.clone();
        let popen: Popen = Box::new(move |cmd| {
            let terminated = Arc::new(AtomicBool::new(false));
            seen.lock().push((cmd.to_vec(), terminated.clone()));
            Ok(Box::new(FakeProc(terminated)))
        });
        (procs, popen)
    }

    #[test]
    fn 잡으면_잠자기_막는_프로그램을_하나만_띄우고_놓으면_끈다() {
        for (platform, tool) in [("macos", "caffeinate"), ("linux", "systemd-inhibit")] {
            let (procs, popen) = recorder();
            let mut awake = KeepAwake::with(platform, popen, Box::new(|_| true));
            awake.hold();
            awake.hold();
            assert_eq!(procs.lock().len(), 1);
            assert_eq!(procs.lock()[0].0[0], tool);
            awake.release();
            assert!(procs.lock()[0].1.load(Ordering::SeqCst));
            awake.release(); // 두 번 놓아도 괜찮다
        }
    }

    #[test]
    fn 막는_프로그램이_없어도_촬영은_막지_않는다() {
        let (procs, popen) = recorder();
        let mut awake = KeepAwake::with("linux", popen, Box::new(|_| false));
        awake.hold();
        awake.release();
        assert!(procs.lock().is_empty());
    }

    #[test]
    fn 띄우다_실패해도_촬영은_막지_않는다() {
        let popen: Popen = Box::new(|_| Err(io::Error::other("boom")));
        let mut awake = KeepAwake::with("macos", popen, Box::new(|_| true));
        awake.hold();
        awake.release();
    }

    #[cfg(unix)]
    #[test]
    fn 실제_프로그램을_띄우고_끈다() {
        let mut held = spawn(&["sleep".to_string(), "30".to_string()]).expect("sleep");
        let started = Instant::now();
        held.release();
        assert!(started.elapsed() < RELEASE_WAIT);
    }
}
