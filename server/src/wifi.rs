//! 와이파이 — 목록 와이파이에 순서대로 붙고, 없으면 자체 와이파이(쏘기)로 (와이파이 질문지 1·2차).
//!
//! root로 돈다: `lapsepilot wifi <명령>`.
//!   watch   — systemd(lapsepilot-wifi.service)가 띄우는 감시. 켜질 때 · 끊겼을 때 자체 와이파이로 넘긴다
//!   status · scan · save · remove · order · mode · connect · retry · confirm · ap — 웹 서버가 sudo로 부른다
//! 입력은 stdin JSON, 출력은 stdout JSON 한 줄. 비밀번호가 sudo 명령줄에 안 보이게 stdin으로 받는다.
//!
//! 규칙
//!   켜질 때: 목록 와이파이가 하나도 안 보이면 바로 자체 와이파이. 보이면 NetworkManager가 순서(우선순위)대로
//!            붙기를 기다리고, 그래도 못 붙으면 자체 와이파이
//!   끊겼을 때: 5분 안에 목록 중 아무 데나 다시 안 붙으면 자체 와이파이
//!   화면에서 바꿨을 때: 못 붙으면 바로, 붙었는데 5분 안에 폰이 새 와이파이에서 화면을 안 열면 자체 와이파이
//!   자체 와이파이로 넘어간 뒤엔 그대로 둔다 — 옮겨 붙으면 폰이 끊긴다. [목록 다시 찾기]나 다시 켜기로만 돌아간다
//!
//! NetworkManager 우선순위에만 맡기지 않는 까닭: 쏘기 연결은 늘 "보여서" 켜질 때 찾기보다 먼저 이길 수 있고,
//! 한 번 쏘기 시작하면 목록 와이파이가 보여도 안 옮긴다. 그래서 쏘기 연결은 자동으로 안 켜지게 두고 여기서 켠다.
//!
//! 웹 서버 쪽(WifiRemote)도 여기 있다 — 둘이 주고받는 모양을 한곳에서 본다.

use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

mod commands;
mod nmcli;
mod remote;
mod state;

pub use commands::run_cli;
pub use remote::WifiRemote;

pub const AP_NAME: &str = "lapsepilot-ap"; // deploy/install.sh가 만드는 쏘기 연결
pub const AP_ADDR: &str = "http://lapsepilot"; // 쏘는 동안 이 이름이 컨트롤러를 가리킨다 (install.sh의 dnsmasq)
pub const STATE_FILE: &str = "/var/lib/lapsepilot-wifi/state.json"; // root만 쓴다
pub const BOOT_WAIT_S: f64 = 60.0; // 목록 와이파이가 보일 때 NetworkManager가 붙기를 기다리는 시간 (비번 틀림 몇 번 포함)
pub const LOST_S: f64 = 300.0; // 끊긴 뒤 목록 와이파이에 다시 붙기를 기다리는 시간 (사용자 답)
pub const CONFIRM_S: f64 = 300.0; // 바꾼 뒤 폰이 새 와이파이에서 화면을 열기를 기다리는 시간 (사용자 답)
pub const CONNECT_WAIT_S: u64 = 45; // 새 와이파이에 붙어 보는 시간. 비번이 틀리면 이 안에 실패가 온다
pub const BOOT_SCAN_TRIES: usize = 5; // 켜진 직후엔 무선이 덜 깨어 찾기가 빈 목록을 준다 — 몇 번 더 찾는다
pub const BOOT_SCAN_GAP_S: f64 = 3.0;
pub const RETRY_MAX_TRIES: usize = 3; // [목록 다시 찾기]가 차례로 붙어 볼 목록 와이파이 수 (하나에 최대 CONNECT_WAIT_S)
pub const LOOP_S: f64 = 5.0;
pub const NMCLI_TIMEOUT_S: f64 = 30.0;
pub const SSID_MAX_BYTES: usize = 32; // 와이파이 규칙
pub const PSK_MIN: usize = 8;
pub const PSK_MAX: usize = 63;
pub const WATCH_UNIT: &str = "lapsepilot-wifi.service"; // deploy/install.sh가 늘 깔아 둔다. 켜기(enable)는 쏘기가 있을 때만
const POLL: Duration = Duration::from_millis(20);

/// 글은 화면에 그대로 뜬다 (웹이 400 {"error": 글}로 낸다).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct WifiError(pub String);

/// 끝난 명령의 결과. 신호로 죽었으면 code는 -1.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// 명령 부르기: (명령줄, stdin, 제한 시간). 시험에서 바꿔 끼운다.
pub type Run = Box<dyn Fn(&[String], Option<&str>, Duration) -> io::Result<Output> + Send + Sync>;

/// 실제로 부른다. 제한 시간을 넘기면 죽이고 TimedOut.
pub fn run_process(cmd: &[String], input: Option<&str>, timeout: Duration) -> io::Result<Output> {
    let (program, args) = cmd.split_first().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "빈 명령"))?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        // 먼저 끝나 stdin을 닫은 명령이면 쓰기가 실패한다 — 결과는 종료 코드와 출력이 말한다
        let _ = pipe.write_all(text.as_bytes());
    }
    let out = read_all(child.stdout.take());
    let err = read_all(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let text = format!("{} timed out after {} seconds", cmd.join(" "), timeout.as_secs_f64());
            return Err(io::Error::new(io::ErrorKind::TimedOut, text));
        }
        thread::sleep(POLL);
    };
    let joined = |handle: thread::JoinHandle<String>| handle.join().unwrap_or_default();
    Ok(Output { code: status.code().unwrap_or(-1), stdout: joined(out), stderr: joined(err) })
}

// 파이프가 차서 명령이 멈추지 않게 따로 읽는다
fn read_all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// nmcli -t 한 줄을 칸으로. 값 안의 ':'와 '\'는 앞에 '\'가 붙어 온다.
pub fn split_terse(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => cur.push(chars.next().unwrap_or('\\')),
            ':' => fields.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    fields.push(cur);
    fields
}

/// nmcli 부르기. run은 시험에서 바꿔 끼운다.
pub struct Nm {
    run: Run,
}

impl Default for Nm {
    fn default() -> Self {
        Nm::with_run(Box::new(run_process))
    }
}

impl Nm {
    pub fn with_run(run: Run) -> Self {
        Nm { run }
    }

    pub fn call(&self, args: &[&str]) -> Result<String, WifiError> {
        self.call_timeout(args, NMCLI_TIMEOUT_S)
    }

    pub fn call_timeout(&self, args: &[&str], timeout_s: f64) -> Result<String, WifiError> {
        let cmd: Vec<String> = std::iter::once("nmcli").chain(args.iter().copied()).map(str::to_owned).collect();
        let result = self.exec(&cmd, timeout_s).map_err(|exc| WifiError(format!("nmcli 실패: {exc}")))?;
        if result.code != 0 {
            let stderr = result.stderr.trim();
            let text =
                if stderr.is_empty() { format!("nmcli 실패 (코드 {})", result.code) } else { stderr.to_owned() };
            return Err(WifiError(text));
        }
        Ok(result.stdout)
    }

    pub fn rows(&self, args: &[&str]) -> Result<Vec<Vec<String>>, WifiError> {
        Ok(self.call(args)?.lines().filter(|line| !line.is_empty()).map(split_terse).collect())
    }

    /// nmcli 말고 다른 명령(systemctl)도 같은 run으로 — 시험에서 같이 흉내 낸다.
    fn exec(&self, cmd: &[String], timeout_s: f64) -> io::Result<Output> {
        (self.run)(cmd, None, Duration::from_secs_f64(timeout_s))
    }
}

#[cfg(test)]
mod tests;
