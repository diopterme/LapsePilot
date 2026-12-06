//! 데몬 제어 통로를 카메라 없이 확인한다 (계획 Phase 2-2). 데몬이 빌드돼 있어야 돈다 — 없으면 그냥 지나간다.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::{Mutex, MutexGuard};
use serde_json::{Value, json};

use super::{accepting, send_stop_signal};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);

fn daemon_binary() -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/daemon/lapsepilotd");
    if path.exists() {
        return Some(path);
    }
    eprintln!("daemon not built — 지나감");
    None
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

// 데몬은 대기열이 하나(listen 1)다. 맥은 넘치면 바로 끊어 버려서, 여럿이 한꺼번에 띄우면 엉뚱하게 실패한다
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Daemon {
    proc: Child,
    port: u16,
    _save_dir: tempfile::TempDir,
    _turn: MutexGuard<'static, ()>,
}

impl Daemon {
    fn start() -> Option<Self> {
        let binary = daemon_binary()?;
        let turn = ONE_AT_A_TIME.lock();
        let port = free_port();
        let save_dir = tempfile::tempdir().unwrap();
        let mut proc = Command::new(binary)
            .args(["--no-connect", "--port", &port.to_string(), "--save-dir"])
            .arg(save_dir.path().join("img"))
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        while !accepting(port) {
            if Instant::now() > deadline || proc.try_wait().unwrap().is_some() {
                let _ = proc.kill();
                panic!("daemon did not start: {}", stderr(&mut proc));
            }
            thread::sleep(Duration::from_millis(50));
        }
        settle(port);
        Some(Self { proc, port, _save_dir: save_dir, _turn: turn })
    }

    fn wait(&mut self) -> i32 {
        let deadline = Instant::now() + EXIT_TIMEOUT;
        loop {
            if let Some(status) = self.proc.try_wait().unwrap() {
                return status.code().unwrap_or(-1);
            }
            assert!(Instant::now() < deadline, "daemon did not exit");
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if matches!(self.proc.try_wait(), Ok(None)) {
            let _ = send_stop_signal(self.proc.id());
            let _ = self.proc.wait();
        }
    }
}

/// 찔러 본 연결(accepting)을 데몬이 다 치울 때까지 — 한 번 주고받으면 그 앞 연결은 끝난 것이다.
fn settle(port: u16) {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    let handshake = || -> std::io::Result<()> {
        let mut sock = TcpStream::connect(("127.0.0.1", port))?;
        sock.set_read_timeout(Some(Duration::from_secs(1)))?;
        sock.write_all(b"{\"id\": 0, \"cmd\": \"get_status\"}\n")?;
        let mut line = String::new();
        BufReader::new(&sock).read_line(&mut line)?;
        if line.is_empty() { Err(ErrorKind::UnexpectedEof.into()) } else { Ok(()) }
    };
    while let Err(exc) = handshake() {
        assert!(Instant::now() < deadline, "daemon not ready: {exc}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn stderr(proc: &mut Child) -> String {
    let mut text = String::new();
    if let Some(mut err) = proc.stderr.take() {
        let _ = err.read_to_string(&mut text);
    }
    text
}

struct Client {
    sock: TcpStream,
    reader: BufReader<TcpStream>,
}

impl Client {
    fn connect(port: u16) -> Self {
        let sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        Self { reader: BufReader::new(sock.try_clone().unwrap()), sock }
    }

    fn send(&mut self, payload: &str) {
        self.sock.write_all(format!("{payload}\n").as_bytes()).unwrap();
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn ask(&mut self, payload: Value) -> Value {
        self.ask_raw(&payload.to_string())
    }

    fn ask_raw(&mut self, payload: &str) -> Value {
        self.send(payload);
        self.read()
    }

    fn close(self) {
        let _ = self.sock.shutdown(Shutdown::Both);
    }
}

#[test]
fn 연결_안_된_상태를_알려준다() {
    let Some(daemon) = Daemon::start() else { return };
    let mut client = Client::connect(daemon.port);
    let res = client.ask(json!({"id": 1, "cmd": "get_status"}));
    assert_eq!(
        res,
        json!({"id": 1, "ok": true, "data": {"connection": "disconnected", "model": "", "properties": {}}})
    );
    client.close();
}

#[test]
fn 요청_순서대로_답한다() {
    let Some(daemon) = Daemon::start() else { return };
    let mut client = Client::connect(daemon.port);
    let batch: String = (1..4).map(|i| format!("{}\n", json!({"id": i, "cmd": "get_status"}))).collect();
    client.sock.write_all(batch.as_bytes()).unwrap();
    let ids: Vec<Value> = (0..3).map(|_| client.read()["id"].clone()).collect();
    assert_eq!(ids, [json!(1), json!(2), json!(3)]);
    client.close();
}

#[test]
fn 모르는_명령과_깨진_json은_실패로_답한다() {
    let Some(daemon) = Daemon::start() else { return };
    let mut client = Client::connect(daemon.port);
    assert_eq!(
        client.ask(json!({"id": 7, "cmd": "nope"})),
        json!({"id": 7, "ok": false, "error": "unknown_cmd: nope"})
    );
    let broken = client.ask_raw("{not json");
    assert_eq!(broken["ok"], false);
    assert!(broken["error"].as_str().unwrap().starts_with("invalid_json"));
    client.close();
}

#[test]
fn 카메라_없으면_명령이_not_connected로_실패한다() {
    let Some(daemon) = Daemon::start() else { return };
    let mut client = Client::connect(daemon.port);
    assert_eq!(client.ask(json!({"id": 1, "cmd": "capture"}))["error"], "not_connected");
    let res = client.ask(json!({"id": 2, "cmd": "set_property", "property": "iso", "value": 200}));
    assert_eq!(res["error"], "not_connected");
    let res = client.ask(json!({"id": 3, "cmd": "set_property", "property": "focus", "value": 1}));
    assert_eq!(res["error"], "unknown_property: focus");
    client.close();
}

#[test]
fn 클라이언트는_한_번에_하나() {
    let Some(daemon) = Daemon::start() else { return };
    let mut first = Client::connect(daemon.port);
    let mut second = Client::connect(daemon.port); // 대기열에 들어갈 뿐 답을 못 받는다
    second.send(&json!({"id": 2, "cmd": "get_status"}).to_string());
    thread::sleep(Duration::from_millis(500));
    second.sock.set_nonblocking(true).unwrap();
    assert_eq!(second.sock.peek(&mut [0u8; 1]).unwrap_err().kind(), ErrorKind::WouldBlock);
    second.sock.set_nonblocking(false).unwrap();
    assert_eq!(first.ask(json!({"id": 1, "cmd": "get_status"}))["id"], 1);
    first.close(); // 첫 클라이언트가 나가면 다음이 받는다
    assert_eq!(second.read()["id"], 2);
    second.close();
}

#[test]
fn 클라이언트가_끊겨도_데몬은_산다() {
    let Some(mut daemon) = Daemon::start() else { return };
    Client::connect(daemon.port).close();
    let mut client = Client::connect(daemon.port);
    assert_eq!(client.ask(json!({"id": 1, "cmd": "get_status"}))["ok"], true);
    assert!(daemon.proc.try_wait().unwrap().is_none());
    client.close();
}

#[test]
fn shutdown_명령으로_정리하고_끝난다() {
    let Some(mut daemon) = Daemon::start() else { return };
    let mut client = Client::connect(daemon.port);
    assert_eq!(client.ask(json!({"id": 1, "cmd": "shutdown"}))["ok"], true);
    assert_eq!(daemon.wait(), 0);
    assert!(!accepting(daemon.port));
}

#[cfg(unix)]
#[test]
fn sigterm으로_정리하고_끝난다() {
    let Some(mut daemon) = Daemon::start() else { return };
    send_stop_signal(daemon.proc.id()).unwrap();
    assert_eq!(daemon.wait(), 0);
    assert!(stderr(&mut daemon.proc).contains("bye"));
    assert!(!accepting(daemon.port));
}
