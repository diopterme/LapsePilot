use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value, json};

use super::*;
use crate::ipc_control::tests::unused_port;

type Calls = Arc<Mutex<Vec<Vec<String>>>>;

fn record(calls: &Calls) -> impl Fn(&[&str]) + Send + 'static {
    let calls = Arc::clone(calls);
    move |cmd| calls.lock().push(cmd.iter().map(|s| s.to_string()).collect())
}

fn pkill(name: &str) -> Vec<String> {
    ["pkill", "-9", "-x", name].map(String::from).to_vec()
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use crate::ptp_session::suppress_ptp_daemons_with;

    #[test]
    fn 맥이_카메라를_잡는_프로세스를_계속_끈다() {
        let calls = Calls::default();
        let stop = suppress_ptp_daemons_with(record(&calls), || false);
        thread::sleep(Duration::from_millis(500));
        drop(stop);
        let calls = calls.lock();
        assert!(calls.contains(&pkill("ptpcamerad")));
        assert!(calls.iter().filter(|c| **c == pkill("ptpcamerad")).count() >= 2); // 한 번이 아니라 계속
    }

    #[test]
    fn 카메라가_붙은_뒤에는_2초마다만_끈다() {
        let calls = Calls::default();
        let stop = suppress_ptp_daemons_with(record(&calls), || true);
        thread::sleep(Duration::from_millis(500));
        drop(stop);
        assert!(calls.lock().is_empty());
    }

    #[test]
    fn 멈추면_더_끄지_않는다() {
        let calls = Calls::default();
        let stop = suppress_ptp_daemons_with(record(&calls), || false);
        thread::sleep(Duration::from_millis(300));
        drop(stop);
        thread::sleep(Duration::from_millis(300));
        let count = calls.lock().len();
        thread::sleep(Duration::from_millis(500));
        assert_eq!(calls.lock().len(), count);
    }
}

/// pgrep/kill 흉내. pids가 빌 때까지 kill을 받는다. stubborn이면 kill해도 안 죽는다.
struct FakeRun {
    pids: Mutex<Vec<u32>>,
    calls: Mutex<Vec<Vec<String>>>,
    stubborn: bool,
}

impl FakeRun {
    fn new(pids: &[u32], stubborn: bool) -> Self {
        Self { pids: Mutex::new(pids.to_vec()), calls: Mutex::default(), stubborn }
    }

    fn run(&self, cmd: &[&str]) -> String {
        self.calls.lock().push(cmd.iter().map(|s| s.to_string()).collect());
        let mut pids = self.pids.lock();
        match cmd[0] {
            "pgrep" => pids.iter().map(|p| format!("{p}\n")).collect(),
            "kill" if !self.stubborn => {
                pids.retain(|p| !cmd.contains(&p.to_string().as_str()));
                String::new()
            }
            _ => String::new(),
        }
    }
}

fn no_wait(_: Duration) {}

#[test]
fn 지난_실행이_남긴_데몬을_끈다() {
    // 남은 데몬이 카메라를 쥐고 있으면 새 데몬이 0x8208로 못 붙는다 (2026-09-20 맥 실기)
    let fake = FakeRun::new(&[13743], false);
    assert_eq!(stop_stale_daemons_with("lapsepilotd", &|c| fake.run(c), &no_wait, STALE_TIMEOUT), [13743]);
    assert!(fake.calls.lock().contains(&vec!["kill".into(), "-TERM".into(), "13743".into()]));
}

#[test]
fn 남은_데몬이_없으면_아무것도_안_한다() {
    let fake = FakeRun::new(&[], false);
    assert!(stop_stale_daemons_with("lapsepilotd", &|c| fake.run(c), &no_wait, STALE_TIMEOUT).is_empty());
    assert!(fake.calls.lock().iter().all(|c| c[0] != "kill"));
}

#[test]
fn 안_죽으면_기다리다_포기한다() {
    let fake = FakeRun::new(&[999], true);
    assert_eq!(stop_stale_daemons_with("lapsepilotd", &|c| fake.run(c), &no_wait, Duration::ZERO), [999]);
}

/// shutdown 한 줄을 받으면 번호를 닫는 가짜 데몬. 윈도우에서 남은 데몬을 끄는 길을 흉내 낸다.
fn listening_daemon() -> (u16, Arc<Mutex<Vec<String>>>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let got = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&got);
    thread::spawn(move || {
        let (mut conn, _) = server.accept().unwrap();
        let mut line = String::new();
        BufReader::new(conn.try_clone().unwrap()).read_line(&mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        seen.lock().push(request["cmd"].as_str().unwrap().to_string());
        conn.write_all(format!("{}\n", json!({"id": request["id"], "ok": true})).as_bytes()).unwrap();
    }); // 스레드가 끝나면 server가 버려져 번호가 닫힌다
    (port, got)
}

#[test]
fn 번호를_쥔_남은_데몬은_shutdown으로_끈다() {
    let (port, got) = listening_daemon();
    assert!(stop_daemon_on_port_with(port, &|_| thread::sleep(Duration::from_millis(50)), STALE_TIMEOUT));
    assert_eq!(*got.lock(), ["shutdown"]);
    assert!(!accepting(port));
}

#[test]
fn 번호가_비어_있으면_아무것도_안_한다() {
    let (port, _held) = unused_port();
    assert!(!stop_daemon_on_port(port));
}
