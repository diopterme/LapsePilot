//! USB로 누를 때의 촬영 시계 (계획 3.1장 ②).
//!
//! sleep(인터벌)을 반복하면 누르는 데 걸린 시간만큼 밤새 조금씩 밀린다.
//! 그래서 다음 셔터 시각을 미리 정해 두고 그 절대시각까지 기다린다. 늦어서 칸을 놓치면 건너뛰고 알린다.
//!
//! 인터벌은 매 칸 물어보는 함수다 — 고정이면 늘 같은 값을 돌려준다 (간격 랩핑).
//! 변하는 인터벌은 "시작 + n x 인터벌" 곱셈이 성립하지 않으므로 한 칸씩 더해 나간다.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use log::error;
use parking_lot::{Condvar, Mutex};

use crate::watchdog::panic_text;

pub const MIN_INTERVAL_S: f64 = 0.01; // 설정이 0이나 음수로 오더라도 시계가 바쁜 루프로 빠지지 않게
const STOP_WAIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(2);

pub type Interval = Box<dyn FnMut() -> f64 + Send>;
pub type Fire = Box<dyn FnMut() -> Result<(), String> + Send>;
pub type OnSkip = Box<dyn FnMut(u32) + Send>;
pub type OnError = Box<dyn FnMut(String) + Send>;

struct Parts {
    interval_at: Interval,
    fire: Fire,
    on_skip: OnSkip,
    on_error: OnError,
}

#[derive(Default)]
struct Shared {
    stopped: Mutex<bool>,
    wake: Condvar,
    next_at: Mutex<Option<Instant>>, // 다음 셔터 시각
}

impl Shared {
    /// `deadline`까지 기다린다. 그 사이 멈추라고 했으면 true.
    fn wait_until(&self, deadline: Instant) -> bool {
        let mut stopped = self.stopped.lock();
        while !*stopped && Instant::now() < deadline {
            self.wake.wait_until(&mut stopped, deadline);
        }
        *stopped
    }

    fn is_stopped(&self) -> bool {
        *self.stopped.lock()
    }
}

pub struct CaptureClock {
    parts: Mutex<Option<Parts>>,
    // 촬영 중 설정을 바꿔 시계를 새로 만들 때, 원래 찍을 시각을 이어받는다.
    // 안 그러면 저장하는 순간 한 장이 더 찍혀 간격이 어긋난다
    resume_in_s: Option<f64>,
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl CaptureClock {
    /// `on_skip`·`on_error`를 안 주면 빠진 칸은 그냥 넘기고, 실패는 기록에 남긴다.
    pub fn new(
        interval_at: Interval,
        fire: Fire,
        on_skip: Option<OnSkip>,
        on_error: Option<OnError>,
        resume_in_s: Option<f64>,
    ) -> CaptureClock {
        let parts = Parts {
            interval_at,
            fire,
            on_skip: on_skip.unwrap_or_else(|| Box::new(|_| {})),
            on_error: on_error.unwrap_or_else(|| Box::new(|exc| error!("capture failed: {exc}"))),
        };
        CaptureClock { parts: Mutex::new(Some(parts)), resume_in_s, shared: Arc::default(), thread: Mutex::new(None) }
    }

    /// 다음 셔터까지 남은 초. 안 돌고 있으면 None.
    pub fn seconds_to_next(&self) -> Option<f64> {
        let next_at = (*self.shared.next_at.lock())?;
        if !self.running() {
            return None;
        }
        let now = Instant::now();
        Some(if next_at >= now { (next_at - now).as_secs_f64() } else { -(now - next_at).as_secs_f64() })
    }

    pub fn running(&self) -> bool {
        self.thread.lock().as_ref().is_some_and(|t| !t.is_finished())
    }

    /// 시계는 한 번만 켠다. 멈춘 뒤 다시 찍으려면 새로 만든다.
    pub fn start(&self) {
        let Some(parts) = self.parts.lock().take() else { return };
        // 첫 셔터 시각은 여기서 정한다 — 켜자마자 화면이 "다음 컷까지"를 물어도 답이 있게
        let first = Instant::now() + seconds(self.resume_in_s.unwrap_or(0.0));
        *self.shared.next_at.lock() = Some(first);
        let shared = self.shared.clone();
        let spawned = thread::Builder::new().name("capture-clock".into()).spawn(move || run(&shared, parts, first));
        match spawned {
            Ok(handle) => *self.thread.lock() = Some(handle),
            Err(exc) => error!("capture clock failed to start: {exc}"),
        }
    }

    pub fn stop(&self) {
        *self.shared.stopped.lock() = true;
        self.shared.wake.notify_all();
        // 빠지면 멈춤은 시계 스레드 안(on_skip·on_error)에서 부른다 — 제 자신은 기다릴 수 없다
        let own = self.thread.lock().as_ref().is_some_and(|t| t.thread().id() == thread::current().id());
        if own {
            return;
        }
        let deadline = Instant::now() + STOP_WAIT;
        while self.running() && Instant::now() < deadline {
            thread::sleep(POLL);
        }
    }
}

fn seconds(s: f64) -> Duration {
    Duration::from_secs_f64(s.max(0.0))
}

/// 콜백 하나가 패닉해도 시계 스레드는 살아 있어야 한다 — 죽으면 화면은 "촬영 중"인데 셔터가 안 눌린다.
fn guarded<T>(what: &str, f: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => Some(value),
        Err(payload) => {
            error!("capture clock {what} panicked: {}", panic_text(payload.as_ref()));
            None
        }
    }
}

/// 간격을 못 물으면 지난 간격을 쓴다. 처음부터 못 물으면 1초 — 바쁜 루프로 빠지지 않게.
const FALLBACK_INTERVAL_S: f64 = 1.0;

fn run(shared: &Shared, mut parts: Parts, first: Instant) {
    let mut next_at = first;
    let mut last_interval = FALLBACK_INTERVAL_S;
    loop {
        if shared.wait_until(next_at) {
            return;
        }
        // 한 컷 실패로 밤새 촬영이 멈추면 안 된다
        match catch_unwind(AssertUnwindSafe(&mut parts.fire)) {
            Ok(Ok(())) => {}
            Ok(Err(exc)) => {
                guarded("on_error", || (parts.on_error)(exc));
            }
            Err(payload) => {
                let text = panic_text(payload.as_ref());
                guarded("on_error", || (parts.on_error)(text));
            }
        }
        if shared.is_stopped() {
            return;
        }
        // 다음 칸마다 인터벌을 새로 묻는다. 촬영 중에 시계를 맞춰 시각이 점프해도
        // 이미 정해진 칸은 안 흔들리고 다음 한 칸만 새 인터벌을 쓴다
        last_interval = guarded("interval", || (parts.interval_at)()).unwrap_or(last_interval);
        let interval = seconds(last_interval.max(MIN_INTERVAL_S));
        next_at += interval;
        let mut skipped = 0;
        while next_at <= Instant::now() {
            // 누르는 게 늦어 칸을 놓쳤다
            next_at += interval;
            skipped += 1;
        }
        *shared.next_at.lock() = Some(next_at);
        if skipped > 0 {
            guarded("on_skip", || (parts.on_skip)(skipped));
        }
    }
}

#[cfg(test)]
mod tests;
