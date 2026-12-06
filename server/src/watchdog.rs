//! 데몬 헬스체크·복구 (계획 Phase 4-3).
//!
//! 무응답이 이어지면 reconnect -> 그래도 안 되면 데몬 재시작 -> 그래도 안 되면 USB 리셋.
//! 데몬 재시작은 SIGTERM으로만 한다 (kill -9는 카메라 세션을 꼬이게 한다) — restart_daemon 쪽 책임.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::controller::Kind;

/// 복구 단계 하나. 됐으면 true. 실패 글은 기록에 남는다.
pub type Action = Box<dyn FnMut() -> Result<bool, String> + Send>;
/// (종류 Info | Warning, 글)
pub type Log = Box<dyn FnMut(Kind, &str) + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Ok,
    Reconnecting,
    Bad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Ok,
    Waiting,
    Cooling,
    Suspect,
    Reconnected,
    Restarted,
    UsbReset,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub failures_before_action: u32,
    pub reconnecting_grace_ticks: u32,
    pub cooldown_ticks: u32,
    pub max_cooldown_ticks: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { failures_before_action: 2, reconnecting_grace_ticks: 6, cooldown_ticks: 2, max_cooldown_ticks: 20 }
    }
}

struct Step {
    result: Tick,
    label: &'static str,
    action: Action,
}

pub struct Watchdog {
    check: Box<dyn FnMut() -> Health + Send>,
    steps: [Step; 3],
    log: Log,
    settings: Settings,
    failures: u32,
    reconnecting: u32,
    cooldown: u32,
    next_cooldown: u32,
}

/// 패닉에 실린 글. 글이 아니면 "panic".
pub fn panic_text(payload: &(dyn Any + Send)) -> String {
    match (payload.downcast_ref::<&str>(), payload.downcast_ref::<String>()) {
        (Some(text), _) => text.to_string(),
        (_, Some(text)) => text.clone(),
        _ => "panic".into(),
    }
}

impl Watchdog {
    pub fn new(
        check: Box<dyn FnMut() -> Health + Send>,
        reconnect: Action,
        restart_daemon: Action,
        usb_reset: Action,
        log: Log,
        settings: Settings,
    ) -> Watchdog {
        Watchdog {
            check,
            steps: [
                Step { result: Tick::Reconnected, label: "reconnect", action: reconnect },
                Step { result: Tick::Restarted, label: "데몬 재시작", action: restart_daemon },
                Step { result: Tick::UsbReset, label: "USB 리셋", action: usb_reset },
            ],
            log,
            settings,
            failures: 0,
            reconnecting: 0,
            cooldown: 0,
            next_cooldown: settings.cooldown_ticks,
        }
    }

    pub fn tick(&mut self) -> Tick {
        let health = (self.check)();
        if health == Health::Ok {
            self.forget();
            return Tick::Ok;
        }
        if health == Health::Reconnecting && self.reconnecting < self.settings.reconnecting_grace_ticks {
            self.reconnecting += 1; // SDK가 USB 순단을 스스로 복구하는 중
            return Tick::Waiting;
        }
        if self.cooldown > 0 {
            // 카메라가 정말 없으면 세 단계를 아무리 돌려도 안 된다. 쉬면서 기록도 아낀다
            self.cooldown -= 1;
            return Tick::Cooling;
        }
        self.failures += 1;
        if self.failures < self.settings.failures_before_action {
            return Tick::Suspect;
        }
        self.recover()
    }

    fn forget(&mut self) {
        self.failures = 0;
        self.reconnecting = 0;
        self.cooldown = 0;
        self.next_cooldown = self.settings.cooldown_ticks;
    }

    fn recover(&mut self) -> Tick {
        for i in 0..self.steps.len() {
            let Step { result, label, .. } = self.steps[i];
            (self.log)(Kind::Info, &format!("워치독: {label} 시도"));
            // 복구 단계 하나가 죽어도 다음 단계로 간다
            let done = match catch_unwind(AssertUnwindSafe(&mut self.steps[i].action)) {
                Ok(Ok(done)) => done,
                Ok(Err(exc)) => self.failed(label, &exc),
                Err(payload) => self.failed(label, &panic_text(payload.as_ref())),
            };
            if done && (self.check)() == Health::Ok {
                self.forget();
                (self.log)(Kind::Info, &format!("워치독: {label}로 복구됨"));
                return result;
            }
        }
        self.cooldown = self.next_cooldown;
        self.next_cooldown = (self.next_cooldown * 2).min(self.settings.max_cooldown_ticks);
        (self.log)(Kind::Warning, "워치독: 복구 못 함 — 카메라와 USB 연결을 확인하세요");
        Tick::Failed
    }

    fn failed(&mut self, label: &str, exc: &str) -> bool {
        (self.log)(Kind::Warning, &format!("워치독: {label} 실패 — {exc}"));
        false
    }
}

#[cfg(test)]
mod tests;
