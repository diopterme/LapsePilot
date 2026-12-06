use std::collections::VecDeque;
use std::sync::Arc;

use parking_lot::Mutex;

use super::*;
use Health::{Bad, Ok as Fine, Reconnecting};

#[derive(Default)]
struct Record {
    health: VecDeque<Health>,
    calls: Vec<String>,
}

/// 건강 답을 차례로 내주고, 부른 순서를 적는다. 답이 다 떨어지면 건강하다.
#[derive(Clone, Default)]
struct Steps(Arc<Mutex<Record>>);

impl Steps {
    fn new(health: &[Health]) -> Steps {
        Steps(Arc::new(Mutex::new(Record { health: health.iter().copied().collect(), calls: vec![] })))
    }

    fn calls(&self) -> Vec<String> {
        self.0.lock().calls.clone()
    }

    fn count(&self, name: &str) -> usize {
        self.0.lock().calls.iter().filter(|c| *c == name).count()
    }

    fn action(&self, name: &'static str, answer: Result<bool, String>) -> Action {
        let steps = self.clone();
        Box::new(move || {
            steps.0.lock().calls.push(name.into());
            answer.clone()
        })
    }
}

fn make_with(steps: &Steps, results: [Result<bool, String>; 3], settings: Settings) -> Watchdog {
    let [reconnect, restart, usb] = results;
    let (check, log) = (steps.clone(), steps.clone());
    Watchdog::new(
        Box::new(move || {
            let mut record = check.0.lock();
            record.calls.push("check".into());
            record.health.pop_front().unwrap_or(Fine)
        }),
        steps.action("reconnect", reconnect),
        steps.action("restart", restart),
        steps.action("usb", usb),
        Box::new(move |kind, _text| log.0.lock().calls.push(format!("log:{kind:?}"))),
        settings,
    )
}

fn make(steps: &Steps, settings: Settings) -> Watchdog {
    make_with(steps, [Ok(false), Ok(false), Ok(false)], settings)
}

fn settings(failures_before_action: u32) -> Settings {
    Settings { failures_before_action, ..Settings::default() }
}

fn cooldown(cooldown_ticks: u32) -> Settings {
    Settings { cooldown_ticks, ..Settings::default() }
}

#[test]
fn 건강하면_아무것도_안_한다() {
    let steps = Steps::new(&[Fine]);
    assert_eq!(make(&steps, Settings::default()).tick(), Tick::Ok);
    assert_eq!(steps.calls(), ["check"]);
}

#[test]
fn 한_번_실패는_봐준다() {
    let steps = Steps::new(&[Bad]);
    assert_eq!(make(&steps, settings(2)).tick(), Tick::Suspect);
}

#[test]
fn 무응답이_이어지면_reconnect부터_한다() {
    let steps = Steps::new(&[Bad, Bad, Fine]);
    let mut dog = make_with(&steps, [Ok(true), Ok(false), Ok(false)], settings(2));
    dog.tick();
    assert_eq!(dog.tick(), Tick::Reconnected);
    assert_eq!(steps.count("restart"), 0);
}

#[test]
fn reconnect로_안_되면_데몬을_재시작한다() {
    let steps = Steps::new(&[Bad, Bad, Bad, Fine]);
    let mut dog = make_with(&steps, [Ok(true), Ok(true), Ok(false)], settings(2));
    dog.tick();
    assert_eq!(dog.tick(), Tick::Restarted);
    let calls = steps.calls();
    let at = |name: &str| calls.iter().position(|c| c == name).unwrap();
    assert!(at("reconnect") < at("restart"));
}

#[test]
fn 그래도_안_되면_usb_리셋() {
    let steps = Steps::new(&[Bad, Bad, Bad, Fine]); // 재시작 뒤 확인도 bad
    let mut dog = make_with(&steps, [Ok(false), Ok(true), Ok(true)], settings(2));
    dog.tick();
    assert_eq!(dog.tick(), Tick::UsbReset);
}

#[test]
fn 다_실패하면_실패를_알린다() {
    let steps = Steps::new(&[Bad; 10]);
    let mut dog = make(&steps, settings(1));
    assert_eq!(dog.tick(), Tick::Failed);
    assert_eq!(steps.count("log:Warning"), 1);
}

#[test]
fn 복구_단계가_오류나_패닉이어도_다음_단계로_간다() {
    let steps = Steps::new(&[Bad, Fine]);
    let mut dog = make_with(&steps, [Err("끊김".into()), Ok(false), Ok(true)], settings(1));
    dog.steps[1].action = Box::new(|| panic!("데몬 없음"));
    let logged = Arc::new(Mutex::new(vec![]));
    let seen = logged.clone();
    dog.log = Box::new(move |kind, text| seen.lock().push(format!("{kind:?}:{text}")));
    assert_eq!(dog.tick(), Tick::UsbReset);
    let logged = logged.lock();
    assert!(logged.contains(&"Warning:워치독: reconnect 실패 — 끊김".to_string()), "{logged:?}");
    assert!(logged.contains(&"Warning:워치독: 데몬 재시작 실패 — 데몬 없음".to_string()), "{logged:?}");
}

#[test]
fn sdk가_자동_재연결_중이면_잠깐_기다린다() {
    let steps = Steps::new(&[Reconnecting, Reconnecting, Reconnecting, Fine]);
    let settings = Settings { failures_before_action: 1, reconnecting_grace_ticks: 2, ..Settings::default() };
    let mut dog = make_with(&steps, [Ok(true), Ok(false), Ok(false)], settings);
    let ticks: Vec<Tick> = (0..3).map(|_| dog.tick()).collect();
    assert_eq!(ticks, [Tick::Waiting, Tick::Waiting, Tick::Reconnected]);
}

#[test]
fn 회복되면_실패_횟수를_잊는다() {
    let steps = Steps::new(&[Bad, Fine, Bad]);
    let mut dog = make(&steps, settings(2));
    let ticks: Vec<Tick> = (0..3).map(|_| dog.tick()).collect();
    assert_eq!(ticks, [Tick::Suspect, Tick::Ok, Tick::Suspect]);
}

/// 카메라가 정말 없으면 30초마다 영원히 재시작·USB 리셋을 되풀이한다 (검토 M2).
#[test]
fn 복구에_실패하면_다음_시도까지_쉰다() {
    let steps = Steps::new(&[Bad; 12]);
    let mut dog = make(&steps, Settings::default());
    dog.tick();
    assert_eq!(dog.tick(), Tick::Failed);
    let restarts = steps.count("restart");
    assert_eq!(dog.tick(), Tick::Cooling);
    assert_eq!(steps.count("restart"), restarts);
}

#[test]
fn 쉬는_동안은_복구를_안_한다() {
    let steps = Steps::new(&[Bad; 30]);
    let mut dog = make(&steps, cooldown(3));
    dog.tick();
    dog.tick(); // failed — 여기서 쉬기 시작
    let restarts = steps.count("restart");
    for _ in 0..3 {
        assert_eq!(dog.tick(), Tick::Cooling);
    }
    assert_eq!(steps.count("restart"), restarts);
    dog.tick(); // 쉬는 시간이 끝나면 다시 시도
    assert_eq!(steps.count("restart"), restarts + 1);
}

#[test]
fn 쉬는_시간은_점점_길어진다() {
    let steps = Steps::new(&[Bad; 60]);
    let mut dog = make(&steps, cooldown(2));
    dog.tick();
    dog.tick();
    let mut until_failed = || (0..).take_while(|_| dog.tick() != Tick::Failed).count();
    let first = until_failed();
    let second = until_failed();
    assert!(second > first, "{first} {second}");
}

#[test]
fn 다시_건강해지면_쉬는_시간도_풀린다() {
    let steps = Steps::new(&[Bad, Bad, Fine]);
    let mut dog = make(&steps, cooldown(5));
    dog.tick();
    dog.tick();
    assert_eq!(dog.tick(), Tick::Ok);
    assert_eq!(dog.tick(), Tick::Ok);
}
