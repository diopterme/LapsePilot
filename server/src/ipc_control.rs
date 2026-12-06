//! 데몬 제어 통로 클라이언트 (계획 5장).
//!
//! 수신 스레드 하나가 줄을 읽어 "event" 키가 있으면 사건 큐로, 없으면 응답으로 가른다.
//! 요청은 한 번에 하나씩 보낸다 (데몬도 순서대로 처리한다). 시간 초과된 요청의 늦은 응답은 id로 걸러 버린다.

use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

mod messages;

pub use self::messages::*;

pub const CONTROL_HOST: &str = "127.0.0.1"; // 데몬은 같은 기계에서만 받는다 — 윈도우·맥·리눅스가 같은 방식
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10); // set_property 재시도 3초 + 되읽기 3초보다 길게
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
// 카메라 찾기 — 카메라가 없으면 43초 걸린다 (2026-09-28 맥 실측). 그동안 다른 요청은 줄 서지 않고 바로 돌려보낸다
pub const SEARCH_COMMANDS: [&str; 1] = ["reconnect"];
pub const LOCK_POLL: Duration = Duration::from_millis(50);

/// 부르는 쪽이 끊김·시간 초과·카메라 찾는 중·명령 거부를 match로 가른다.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum IpcError {
    /// 연결 못 함 / 끊김.
    #[error("{0}")]
    Closed(String),
    #[error("{0}")]
    Timeout(String),
    /// 카메라 찾기가 도는 중이라 받지 않음.
    #[error("카메라를 찾는 중입니다 — 잠시 뒤 다시 누르세요")]
    CameraSearching,
    /// 데몬이 ok=false로 답함. 글은 데몬 error 그대로.
    #[error("{0}")]
    Command(String),
    /// 답의 모양이 틀림 — 데몬과 서버의 판이 안 맞는다.
    #[error("데몬 답을 못 읽음: {0}")]
    BadReply(String),
}

/// 컨트롤러·서비스가 부르는 카메라 (ControlClient 또는 테스트용 가짜).
pub trait Camera: Send + Sync {
    /// args는 JSON 객체 칸들 (cmd·id는 넣지 않는다). 답은 데몬 응답의 data (없으면 빈 객체).
    fn request(&self, cmd: &str, args: Value, timeout: Duration) -> Result<Value, IpcError>;
}

/// 답을 정해진 모양으로 받는다.
pub fn call<T: DeserializeOwned>(
    camera: &(impl Camera + ?Sized),
    cmd: &str,
    args: Value,
    timeout: Duration,
) -> Result<T, IpcError> {
    let data = camera.request(cmd, args, timeout)?;
    serde_json::from_value(data).map_err(|exc| IpcError::BadReply(format!("{cmd}: {exc}")))
}

#[derive(Default)]
struct Link {
    connected: bool,
    generation: u64, // 다시 연결했을 때 이전 수신 스레드가 새 연결을 건드리지 않게
}

/// 요청 하나가 쥐는 몫. 연결마다 응답 큐를 새로 받는다.
struct Pending {
    responses: Option<Receiver<Map<String, Value>>>,
    next_id: u64,
}

struct Shared {
    link: Mutex<Link>,
    events: Sender<Event>,
}

pub struct ControlClient {
    port: Mutex<u16>,
    sock: Mutex<Option<TcpStream>>,
    send_lock: Mutex<Pending>,
    searching: AtomicBool,
    shared: Arc<Shared>,
    events: Mutex<Receiver<Event>>,
}

impl ControlClient {
    pub fn new(port: u16) -> Self {
        let (events_tx, events_rx) = mpsc::channel();
        Self {
            port: Mutex::new(port),
            sock: Mutex::new(None),
            send_lock: Mutex::new(Pending { responses: None, next_id: 1 }),
            searching: Default::default(),
            shared: Arc::new(Shared { link: Mutex::new(Link::default()), events: events_tx }),
            events: Mutex::new(events_rx),
        }
    }

    /// 다음 connect부터 쓴다.
    pub fn set_port(&self, port: u16) {
        *self.port.lock() = port;
    }

    pub fn connected(&self) -> bool {
        self.shared.link.lock().connected
    }

    /// 몇 번째 연결인가. 늦게 도착한 옛 연결의 통보를 걸러낼 때 쓴다.
    pub fn generation(&self) -> u64 {
        self.shared.link.lock().generation
    }

    pub fn connect(&self, timeout: Duration) -> Result<(), IpcError> {
        let port = *self.port.lock();
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let closed = |exc: std::io::Error| IpcError::Closed(format!("connect {CONTROL_HOST}:{port}: {exc}"));
        let sock = TcpStream::connect_timeout(&addr, timeout).map_err(closed)?;
        let reader = sock.try_clone().map_err(closed)?;
        let (responses_tx, responses_rx) = mpsc::channel();
        let mut pending = self.send_lock.lock();
        let mut link = self.shared.link.lock();
        link.generation += 1;
        let generation = link.generation;
        let shared = Arc::clone(&self.shared);
        thread::Builder::new()
            .name("ipc-reader".into())
            .spawn(move || read_loop(reader, generation, responses_tx, &shared))
            .map_err(closed)?;
        link.connected = true;
        *self.sock.lock() = Some(sock);
        pending.responses = Some(responses_rx);
        Ok(())
    }

    pub fn close(&self) {
        if let Some(sock) = self.sock.lock().take() {
            let _ = sock.shutdown(Shutdown::Both); // 이미 끊겼으면 그만
        }
    }

    pub fn next_event(&self, timeout: Duration) -> Option<Event> {
        self.events.lock().recv_timeout(timeout).ok()
    }

    fn send_and_wait(
        &self,
        pending: &mut Pending,
        cmd: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<Value, IpcError> {
        let request_id = pending.next_id;
        {
            // 쓰는 동안 sock 잠금을 쥐지 않는다 — 데몬이 안 읽어 쓰기가 막혀도 close()가 끊어 풀 수 있게
            let cloned = self.sock.lock().as_ref().filter(|_| self.connected()).map(TcpStream::try_clone);
            let mut stream = match cloned {
                Some(Ok(stream)) => stream,
                Some(Err(exc)) => return Err(IpcError::Closed(format!("send: {exc}"))),
                None => return Err(IpcError::Closed("not connected".into())),
            };
            let _ = stream.set_write_timeout(Some(timeout.max(Duration::from_millis(1))));
            pending.next_id += 1;
            let mut body = Map::new();
            body.insert("id".into(), json!(request_id));
            body.insert("cmd".into(), json!(cmd));
            if let Value::Object(args) = args {
                body.extend(args);
            }
            let line = format!("{}\n", Value::Object(body));
            if let Err(exc) = stream.write_all(line.as_bytes()) {
                self.shared.link.lock().connected = false;
                return Err(IpcError::Closed(format!("send: {exc}")));
            }
        }
        let responses = pending.responses.as_ref().ok_or_else(|| IpcError::Closed("not connected".into()))?;
        wait_for(responses, request_id, timeout)
    }
}

impl Camera for ControlClient {
    fn request(&self, cmd: &str, args: Value, timeout: Duration) -> Result<Value, IpcError> {
        let mut pending = loop {
            if let Some(guard) = self.send_lock.try_lock_for(LOCK_POLL) {
                break guard;
            }
            if self.searching.load(Ordering::SeqCst) {
                return Err(IpcError::CameraSearching);
            }
        };
        self.searching.store(SEARCH_COMMANDS.contains(&cmd), Ordering::SeqCst);
        let result = self.send_and_wait(&mut pending, cmd, args, timeout);
        self.searching.store(false, Ordering::SeqCst);
        result
    }
}

fn wait_for(responses: &Receiver<Map<String, Value>>, request_id: u64, timeout: Duration) -> Result<Value, IpcError> {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let mut message = match responses.recv_timeout(remaining) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => {
                return Err(IpcError::Timeout(format!("no response in {timeout:?}")));
            }
            // 수신 스레드가 끝나면 큐가 닫힌다 — 같은 연결의 다음 요청도 바로 실패한다
            Err(RecvTimeoutError::Disconnected) => {
                return Err(IpcError::Closed("daemon closed the connection".into()));
            }
        };
        if message.get("id").and_then(Value::as_u64) != Some(request_id) {
            continue;
        }
        if message.get("ok").and_then(Value::as_bool) != Some(true) {
            let error = message.get("error").and_then(Value::as_str).unwrap_or("unknown_error").to_string();
            return Err(IpcError::Command(error));
        }
        return Ok(message.remove("data").unwrap_or_else(|| json!({})));
    }
}

fn read_loop(sock: TcpStream, generation: u64, responses: Sender<Map<String, Value>>, shared: &Shared) {
    let mut stream = BufReader::new(sock);
    let mut line = Vec::new();
    loop {
        line.clear();
        match stream.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let Ok(Value::Object(message)) = serde_json::from_str(&String::from_utf8_lossy(&line)) else {
            continue;
        };
        if message.contains_key("event") {
            match serde_json::from_value(Value::Object(message)) {
                Ok(event) => {
                    let _ = shared.events.send(event); // 받는 쪽은 클라이언트와 같이 산다
                }
                Err(exc) => ::log::warn!("daemon event unreadable: {exc}"),
            }
        } else {
            let _ = responses.send(message); // 다시 연결했으면 옛 큐는 아무도 안 본다
        }
    }
    drop(responses);
    let mut link = shared.link.lock();
    if generation == link.generation {
        link.connected = false;
        let _ = shared.events.send(Event::IpcClosed { generation: Some(generation) });
    }
}

#[cfg(test)]
pub(crate) mod tests;
