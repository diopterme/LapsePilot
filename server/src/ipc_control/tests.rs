use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{Map, Value, json};

use super::*;

/// 줄단위 JSON 소켓 서버. handler(request) -> 응답 목록(사건 포함). 비면 무응답.
struct FakeDaemon {
    port: u16,
    conn: Arc<Mutex<Option<TcpStream>>>,
}

impl FakeDaemon {
    fn new(handler: impl Fn(&Value) -> Vec<Value> + Send + 'static) -> Self {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let conn = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&conn);
        thread::spawn(move || {
            let (stream, _) = server.accept().unwrap();
            let mut writer = stream.try_clone().unwrap();
            *shared.lock() = Some(stream.try_clone().unwrap());
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { return };
                for reply in handler(&serde_json::from_str(&line).unwrap()) {
                    if writer.write_all(format!("{reply}\n").as_bytes()).is_err() {
                        return;
                    }
                }
            }
        });
        Self { port, conn }
    }

    fn push(&self, message: Value) {
        self.conn.lock().as_mut().unwrap().write_all(format!("{message}\n").as_bytes()).unwrap();
    }

    fn close(&self) {
        if let Some(conn) = self.conn.lock().take() {
            let _ = conn.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.close();
    }
}

/// 아무도 안 듣는 번호. 묶어만 두고(listen 안 함) 쥐고 있어, 함께 도는 다른 시험이 그 번호를 못 가져간다.
#[cfg(unix)]
pub(crate) fn unused_port() -> (u16, std::os::fd::OwnedFd) {
    use std::os::fd::FromRawFd;
    // SAFETY: 인자는 상수뿐이다
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
    assert!(fd >= 0, "{}", std::io::Error::last_os_error());
    // SAFETY: 방금 연 fd이고 다른 누구도 갖지 않는다
    let held = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
    // SAFETY: sockaddr_in은 0으로 채워도 올바른 값이다
    let mut addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    addr.sin_family = libc::AF_INET as libc::sa_family_t;
    addr.sin_addr.s_addr = u32::from(std::net::Ipv4Addr::LOCALHOST).to_be();
    let mut len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: addr는 살아 있는 sockaddr_in이고 len이 그 크기다
    unsafe {
        assert_eq!(libc::bind(fd, (&raw const addr).cast(), len), 0, "{}", std::io::Error::last_os_error());
        assert_eq!(libc::getsockname(fd, (&raw mut addr).cast(), &mut len), 0);
    }
    (u16::from_be(addr.sin_port), held)
}

/// 방금 비운 번호 — 아무도 안 듣는다. 윈도우는 비우기만 한다 (함께 도는 시험이 가져갈 수 있다).
#[cfg(not(unix))]
pub(crate) fn unused_port() -> (u16, ()) {
    (TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(), ())
}

fn echo(request: &Value) -> Vec<Value> {
    let mut data = Map::new();
    data.insert("cmd".into(), request["cmd"].clone());
    data.extend(request.as_object().unwrap().clone());
    vec![json!({"id": request["id"], "ok": true, "data": data})]
}

fn connected_client(daemon: &FakeDaemon) -> ControlClient {
    let client = ControlClient::new(daemon.port);
    client.connect(CONNECT_TIMEOUT).unwrap();
    client
}

fn ask(client: &ControlClient, cmd: &str, args: Value) -> Result<Value, IpcError> {
    client.request(cmd, args, DEFAULT_TIMEOUT)
}

#[test]
fn 응답의_data를_돌려준다() {
    let daemon = FakeDaemon::new(echo);
    let client = connected_client(&daemon);
    let data = ask(&client, "set_property", json!({"property": "iso", "value": 200})).unwrap();
    assert_eq!(data["value"], 200);
    client.close();
}

#[test]
fn 실패_응답은_command_error() {
    let daemon = FakeDaemon::new(|r| vec![json!({"id": r["id"], "ok": false, "error": "not_connected"})]);
    let client = connected_client(&daemon);
    let error = ask(&client, "capture", json!({})).unwrap_err();
    assert_eq!(error, IpcError::Command("not_connected".into()));
    assert_eq!(error.to_string(), "not_connected");
    client.close();
}

#[test]
fn 사건은_응답과_따로_받는다() {
    let daemon = FakeDaemon::new(|r| {
        vec![json!({"event": "new_image", "path": "/x/1.JPG"}), json!({"id": r["id"], "ok": true, "data": {}})]
    });
    let client = connected_client(&daemon);
    assert_eq!(ask(&client, "get_status", json!({})).unwrap(), json!({}));
    assert_eq!(
        client.next_event(Duration::from_secs(1)),
        Some(Event::NewImage { path: "/x/1.JPG".into(), first_after_connect: false })
    );
    client.close();
}

#[test]
fn 아무_때나_오는_사건도_받는다() {
    let daemon = FakeDaemon::new(echo);
    let client = connected_client(&daemon);
    thread::sleep(Duration::from_millis(100));
    daemon.push(json!({"event": "captured"}));
    assert_eq!(client.next_event(Duration::from_secs(1)), Some(Event::Captured));
    assert_eq!(client.next_event(Duration::from_millis(50)), None);
    client.close();
}

#[test]
fn 답이_없으면_시간초과() {
    let daemon = FakeDaemon::new(|_| vec![]);
    let client = connected_client(&daemon);
    let error = client.request("get_status", json!({}), Duration::from_millis(200)).unwrap_err();
    assert_eq!(error, IpcError::Timeout("no response in 200ms".into()));
    client.close();
}

#[test]
fn 늦게_온_옛_응답은_버린다() {
    let daemon = FakeDaemon::new(|r| {
        if r["id"] == 1 {
            return vec![];
        }
        vec![
            json!({"id": 1, "ok": true, "data": {"late": true}}),
            json!({"id": r["id"], "ok": true, "data": {"fresh": true}}),
        ]
    });
    let client = connected_client(&daemon);
    let error = client.request("a", json!({}), Duration::from_millis(200)).unwrap_err();
    assert!(matches!(error, IpcError::Timeout(_)));
    assert_eq!(ask(&client, "b", json!({})).unwrap(), json!({"fresh": true}));
    client.close();
}

#[test]
fn 데몬이_끊으면_대기중_요청이_바로_실패하고_사건도_알린다() {
    let daemon = Arc::new(FakeDaemon::new(|_| vec![]));
    let client = connected_client(&daemon);
    let closer = Arc::clone(&daemon);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        closer.close();
    });
    let started = Instant::now();
    let error = client.request("get_status", json!({}), Duration::from_secs(5)).unwrap_err();
    assert!(matches!(error, IpcError::Closed(_)));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(matches!(client.next_event(Duration::from_secs(1)), Some(Event::IpcClosed { .. })));
    assert!(!client.connected());
}

#[test]
fn 연결_실패는_ipc_closed() {
    let (nobody, _held) = unused_port();
    let client = ControlClient::new(nobody);
    assert!(matches!(client.connect(CONNECT_TIMEOUT), Err(IpcError::Closed(_))));
}

#[test]
fn 동시에_여러_스레드가_요청해도_짝이_맞는다() {
    let daemon = FakeDaemon::new(echo);
    let client = Arc::new(connected_client(&daemon));
    let workers: Vec<_> = (0..10)
        .map(|n| {
            let client = Arc::clone(&client);
            thread::spawn(move || (n, ask(&client, "x", json!({"n": n})).unwrap()["n"].clone()))
        })
        .collect();
    for worker in workers {
        let (n, got) = worker.join().unwrap();
        assert_eq!(got, json!(n));
    }
    client.close();
}

#[test]
fn 다시_연결해도_이전_수신_스레드가_새_연결을_끊지_않는다() {
    let first = FakeDaemon::new(echo);
    let client = connected_client(&first);
    client.close();
    let second = FakeDaemon::new(echo);
    client.set_port(second.port);
    client.connect(CONNECT_TIMEOUT).unwrap();
    thread::sleep(Duration::from_millis(200)); // 이전 수신 스레드가 끝날 시간
    assert!(client.connected());
    assert_eq!(ask(&client, "x", json!({"n": 1})).unwrap()["n"], 1);
    let mut closed = 0;
    while let Some(event) = client.next_event(Duration::from_millis(50)) {
        closed += usize::from(matches!(event, Event::IpcClosed { .. }));
    }
    assert!(closed <= 1);
    client.close();
}

/// 카메라가 없으면 찾기가 43초 걸린다 — 그동안 버튼이 멈춘 것처럼 보였다 (검토 N3).
#[test]
fn 카메라를_찾는_동안_다른_요청은_기다리지_않고_바로_알린다() {
    let (found_tx, found_rx) = mpsc::channel::<()>();
    let found_rx = Mutex::new(found_rx);
    let daemon = FakeDaemon::new(move |r| {
        if r["cmd"] == "reconnect" {
            let _ = found_rx.lock().recv_timeout(Duration::from_secs(5));
        }
        echo(r)
    });
    let client = Arc::new(connected_client(&daemon));
    let searcher = Arc::clone(&client);
    let searching = thread::spawn(move || ask(&searcher, "reconnect", json!({})));
    thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    let error = ask(&client, "get_status", json!({})).unwrap_err();
    assert_eq!(error, IpcError::CameraSearching);
    assert_eq!(error.to_string(), "카메라를 찾는 중입니다 — 잠시 뒤 다시 누르세요");
    assert!(started.elapsed() < Duration::from_millis(500));
    found_tx.send(()).unwrap();
    searching.join().unwrap().unwrap();
    assert_eq!(ask(&client, "get_status", json!({})).unwrap()["cmd"], "get_status"); // 찾기가 끝나면 다시 된다
    client.close();
}
