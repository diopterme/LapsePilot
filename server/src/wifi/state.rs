//! 상태 파일과 감시의 판단 (순수).

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::nmcli::Kind;
use super::{BOOT_WAIT_S, LOST_S};

/// 목록 먼저 | 늘 자체 와이파이.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    List,
    Ap,
}

impl Mode {
    pub fn parse(text: &str) -> Option<Mode> {
        match text {
            "list" => Some(Mode::List),
            "ap" => Some(Mode::Ap),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::List => "list",
            Mode::Ap => "ap",
        }
    }
}

/// 상태 파일 한 장. 못 읽으면 기본(목록 먼저)으로 본다.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub mode: Mode,
    pub pending_until: Option<f64>, // 바꾼 뒤 폰의 확인을 기다리는 끝 시각
    pub fallback_at: Option<f64>,   // 이때까지 목록 와이파이에 못 붙으면 자체 와이파이
}

pub fn read(path: &Path) -> State {
    fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// 감시와 웹 명령이 같은 파일을 고친다 — 읽고 쓰는 사이를 잠근다. f가 돌려준 상태를 그대로 저장한다.
pub fn with_state<T>(path: &Path, f: impl FnOnce(State) -> (State, T)) -> io::Result<T> {
    if let Some(dir) = path.parent() {
        make_dir(dir)?;
    }
    let lock = fs::File::create(path.with_extension("lock"))?;
    lock.lock()?;
    let (state, out) = f(read(path));
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string(&state)?)?;
    fs::rename(&tmp, path)?;
    Ok(out)
}

fn make_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// 상태 파일을 고치며 판단한다. SD카드가 차거나 읽기 전용이어도 판단(쏘기)은 한다.
pub fn apply(path: &Path, f: impl Fn(State) -> (State, bool)) -> bool {
    match with_state(path, &f) {
        Ok(turn_ap) => turn_ap,
        Err(exc) => {
            log::error!("와이파이 상태 파일을 못 씀: {exc}");
            f(read(path)).1
        }
    }
}

/// 감시 한 바퀴. 돌려주는 bool: 자체 와이파이를 켤지.
pub fn decide(state: State, kind: Option<Kind>, now: f64) -> (State, bool) {
    match kind {
        Some(Kind::Client) => {
            if state.pending_until.is_some_and(|until| now >= until) {
                return (State { pending_until: None, fallback_at: None, ..state }, true); // 폰이 못 찾았다
            }
            (State { fallback_at: None, ..state }, false)
        }
        Some(Kind::Ap) => (State { pending_until: None, fallback_at: None, ..state }, false), // 그대로 둔다
        None if state.mode == Mode::Ap => (State { fallback_at: None, ..state }, true),
        None => match state.fallback_at {
            None => (State { fallback_at: Some(now + LOST_S), ..state }, false), // 방금 끊겼다
            Some(at) if now >= at => (State { fallback_at: None, ..state }, true),
            Some(_) => (state, false),
        },
    }
}

/// 켜질 때 한 번.
pub fn boot_plan(state: State, kind: Option<Kind>, saved_visible: bool, now: f64) -> (State, bool) {
    let state = State { pending_until: None, fallback_at: None, ..state };
    if state.mode == Mode::Ap {
        return (state, kind != Some(Kind::Ap));
    }
    if kind.is_some() {
        return (state, false);
    }
    if !saved_visible {
        return (state, true); // 목록 와이파이가 하나도 없다 — 바로
    }
    (State { fallback_at: Some(now + BOOT_WAIT_S), ..state }, false)
}
