//! 웹 서버 쪽 (lapsepilot 사용자). root 명령을 sudo로 부른다.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Map, Value};

use super::{BOOT_SCAN_GAP_S, BOOT_SCAN_TRIES, CONNECT_WAIT_S, NMCLI_TIMEOUT_S, RETRY_MAX_TRIES, Run, WifiError};

pub const CALL_TIMEOUT_S: f64 = 40.0; // 찾기가 가장 오래 걸린다 (몇 초)
// 가장 오래 걸리는 retry: 찾기 여러 번 + 쏘기 켜기. 이보다 짧으면 root가 아직 일하는데 웹이 실패라고 한다
pub const SWITCH_TIMEOUT_S: f64 = BOOT_SCAN_TRIES as f64 * (NMCLI_TIMEOUT_S + BOOT_SCAN_GAP_S)
    + (RETRY_MAX_TRIES + 1) as f64 * (CONNECT_WAIT_S + 10) as f64
    + 30.0;
pub const LOOPBACK: [&str; 2] = ["127.0.0.1", "::1"]; // 컨트롤러에 붙은 화면(유형 ③) — 폰이 아니다

pub type Job = Box<dyn FnOnce() + Send>;
/// 일을 뒤에서 돌린다. 시험에서 바꿔 끼운다.
pub type Spawn = Box<dyn Fn(Job) + Send + Sync>;

#[derive(Default)]
struct Flags {
    busy: String,   // 뒤에서 도는 바꾸기 ("connect" | "retry")
    awaiting: bool, // 새 와이파이에 붙었다 — 폰이 거기서 화면을 열기를 기다린다
    last_error: String,
}

struct Inner {
    script: PathBuf,
    run: Run,
    flags: Mutex<Flags>,
}

/// root 명령을 sudo로 부른다. 바꾸기는 오래 걸리고 폰이 끊기므로 뒤에서 돌린다.
pub struct WifiRemote {
    inner: Arc<Inner>,
    spawn: Spawn,
}

impl WifiRemote {
    pub fn new(script: PathBuf) -> Self {
        WifiRemote::with(
            script,
            Box::new(super::run_process),
            Box::new(|job| {
                thread::spawn(job);
            }),
        )
    }

    pub fn with(script: PathBuf, run: Run, spawn: Spawn) -> Self {
        WifiRemote { inner: Arc::new(Inner { script, run, flags: Mutex::default() }), spawn }
    }

    pub fn busy(&self) -> String {
        self.inner.flags.lock().busy.clone()
    }

    pub fn awaiting(&self) -> bool {
        self.inner.flags.lock().awaiting
    }

    pub fn last_error(&self) -> String {
        self.inner.flags.lock().last_error.clone()
    }

    pub fn call(&self, cmd: &str, body: Option<&Map<String, Value>>) -> Result<Map<String, Value>, WifiError> {
        self.inner.call(cmd, body, CALL_TIMEOUT_S)
    }

    pub fn start(&self, cmd: &str, body: Option<Map<String, Value>>) -> Result<(), WifiError> {
        {
            let mut flags = self.inner.flags.lock();
            if !flags.busy.is_empty() {
                return Err(WifiError("와이파이를 바꾸는 중입니다 — 잠시 뒤에 다시 해 주세요".into()));
            }
            *flags = Flags { busy: cmd.to_owned(), awaiting: false, last_error: String::new() };
        }
        let inner = Arc::clone(&self.inner);
        let cmd = cmd.to_owned();
        (self.spawn)(Box::new(move || {
            let result = inner.call(&cmd, body.as_ref(), SWITCH_TIMEOUT_S);
            let mut flags = inner.flags.lock();
            match result {
                Ok(out) => {
                    let ok = !matches!(out.get("ok"), Some(Value::Bool(false) | Value::Null));
                    flags.awaiting = cmd == "connect" && ok;
                    flags.last_error = if ok {
                        String::new()
                    } else {
                        out.get("error").and_then(Value::as_str).unwrap_or("").to_owned()
                    };
                }
                Err(exc) => flags.last_error = exc.0,
            }
            flags.busy.clear();
        }));
        Ok(())
    }

    /// 새 와이파이에 붙은 뒤 밖에서 온 요청 = 폰이 찾아왔다. 쏘기는 꺼졌으니 새 와이파이로 온 것이다.
    pub fn seen(&self, host: Option<&str>) {
        {
            let mut flags = self.inner.flags.lock();
            if !flags.awaiting || host.is_none_or(|h| h.is_empty() || LOOPBACK.contains(&h)) {
                return;
            }
            flags.awaiting = false;
        }
        let inner = Arc::clone(&self.inner);
        (self.spawn)(Box::new(move || {
            if let Err(exc) = inner.call("confirm", None, CALL_TIMEOUT_S) {
                log::error!("와이파이 확정 실패 — 다음 요청에 다시: {exc}");
                inner.flags.lock().awaiting = true;
            }
        }));
    }
}

impl Inner {
    fn call(
        &self,
        cmd: &str,
        body: Option<&Map<String, Value>>,
        timeout_s: f64,
    ) -> Result<Map<String, Value>, WifiError> {
        let line = ["sudo".into(), "-n".into(), self.script.to_string_lossy().into_owned(), cmd.to_owned()];
        let input = body.map_or_else(|| "{}".to_owned(), |b| Value::Object(b.clone()).to_string());
        let result = (self.run)(&line, Some(&input), Duration::from_secs_f64(timeout_s))
            .map_err(|exc| WifiError(format!("와이파이 명령 실패: {exc}")))?;
        let parsed = result.stdout.trim().lines().last().and_then(|last| serde_json::from_str::<Value>(last).ok());
        let Some(Value::Object(out)) = parsed else {
            log::error!("wifi {cmd}: {}", result.stderr.trim());
            return Err(WifiError("이 컨트롤러에서는 와이파이를 못 바꿉니다 (설치를 다시 돌려 주세요)".into()));
        };
        if result.code != 0 {
            let error = out.get("error").and_then(Value::as_str).filter(|e| !e.is_empty());
            return Err(WifiError(error.map_or_else(|| format!("와이파이 명령 실패 ({cmd})"), str::to_owned)));
        }
        Ok(out) // 바꾸기가 실패해 자체 와이파이로 돌아온 것은 {"ok": false, "error": ...}로 온다
    }
}
