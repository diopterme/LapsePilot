//! 서비스 시험.

mod basic;
mod clock;
mod link;
mod start;
mod time;

use std::collections::{HashSet, VecDeque};
use std::io;
use std::path::PathBuf;
use std::process::{ExitStatus, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value, json};

use super::{Awake, Daemon, Link, Machine, Parts, Service, Tune};
use crate::config::{self, Config};
use crate::controller::Kind;
use crate::controller::tests::config as cfg;
use crate::exposure_table::{Param, tests::a7r4_caps};
use crate::ipc_control::{Camera, Event, IpcError};
use crate::testkit::{Cut, Cuts};

const UNKNOWN_DISPLAY: [(&str, &str); 3] = [("shutter_speed", "--\""), ("f_number", "f/--"), ("iso", "ISO --")];
// 데몬 statusItems()가 내놓는 이름들 (a7R4가 전부 가지고 있다)
const STATUS_PROPS: [&str; 21] = [
    "shutter_speed",
    "f_number",
    "iso",
    "exposure_program_mode",
    "focus_mode",
    "drive_mode",
    "file_type",
    "still_image_store_destination",
    "raw_j_pc_save_image",
    "still_image_trans_size",
    "priority_key_settings",
    "dro",
    "white_balance",
    "battery_remain",
    "media_slot1_status",
    "media_slot1_remaining_number",
    "media_slot2_status",
    "media_slot2_remaining_number",
    "long_exposure_nr",
    "auto_power_off_temperature",
    "power_source",
];

pub(crate) type Intercept = Box<dyn Fn(&str, &Value) -> Option<Result<Value, IpcError>> + Send + Sync>;

/// 데몬 흉내. 카메라 값은 current에 들고 set_property로 바뀐다.
pub(crate) struct FakeClient {
    pub caps: Mutex<Value>,
    pub connection: Mutex<String>,
    pub priority: Mutex<i64>,
    pub mode: String,
    pub connected: AtomicBool,
    pub generation: Mutex<u64>,
    pub fail_connect: AtomicBool,
    pub requests: Mutex<Vec<(String, Value)>>,
    pub events: Mutex<VecDeque<Value>>,
    pub current: Mutex<Vec<(Param, f64)>>,
    /// 시계 읽기를 지원하는 기종만 값이 있다 (a7R4는 없다)
    pub camera_time: Mutex<Option<String>>,
    /// 속성 덤프를 모르는 옛 데몬
    pub dump_fails: AtomicBool,
    /// 이 바디가 아예 안 내놓는 속성 이름
    pub unsupported: Mutex<HashSet<String>>,
    /// 다른 스레드가 카메라를 찾는 중 (reconnect가 통로를 쥠)
    pub searching: AtomicBool,
    /// 시험이 요청 하나하나의 답을 갈아 끼우는 자리
    pub intercept: Mutex<Option<Intercept>>,
}

impl FakeClient {
    pub fn new(caps: Value, connection: &str, priority: i64, mode: &str) -> Arc<Self> {
        Arc::new(FakeClient {
            caps: Mutex::new(caps),
            connection: Mutex::new(connection.into()),
            priority: Mutex::new(priority),
            mode: mode.into(),
            connected: AtomicBool::new(false),
            generation: Mutex::new(1),
            fail_connect: AtomicBool::new(false),
            requests: Mutex::new(Vec::new()),
            events: Mutex::new(VecDeque::new()),
            current: Mutex::new(vec![(Param::ShutterSpeed, 1.0 / 125.0), (Param::FNumber, 4.0), (Param::Iso, 200.0)]),
            camera_time: Mutex::new(None),
            dump_fails: AtomicBool::new(false),
            unsupported: Mutex::new(HashSet::new()),
            searching: AtomicBool::new(false),
            intercept: Mutex::new(None),
        })
    }

    pub fn set_current(&self, param: Param, natural: f64) {
        let mut current = self.current.lock();
        if let Some(slot) = current.iter_mut().find(|(p, _)| *p == param) {
            slot.1 = natural;
        }
    }

    pub fn commands(&self) -> Vec<String> {
        self.requests.lock().iter().map(|(c, _)| c.clone()).collect()
    }

    pub fn sets(&self) -> Vec<Value> {
        self.requests.lock().iter().filter(|(c, _)| c == "set_property").map(|(_, a)| a.clone()).collect()
    }

    pub fn intercept(&self, f: impl Fn(&str, &Value) -> Option<Result<Value, IpcError>> + Send + Sync + 'static) {
        *self.intercept.lock() = Some(Box::new(f));
    }

    fn entry(&self, param: Param, natural: Option<f64>, raw: Option<i64>) -> Value {
        let caps = self.caps.lock();
        let values = caps[param.name()]["values"].as_array().cloned().unwrap_or_default();
        let key = param.natural_key();
        let found = values.iter().find(|v| {
            raw.is_some_and(|r| v["raw"].as_i64() == Some(r)) || natural.is_some_and(|n| v[key].as_f64() == Some(n))
        });
        if let Some(found) = found {
            return found.clone();
        }
        if values.is_empty() {
            // 카메라가 값 목록을 안 주는 항목 (수동 렌즈)
            let display = UNKNOWN_DISPLAY.iter().find(|(p, _)| *p == param.name()).map_or("", |(_, d)| d);
            return json!({"raw": 0, "display": display, key: 0.0});
        }
        panic!("시험 값이 값 목록에 없다: {param:?} {natural:?} {raw:?}");
    }

    fn status(&self) -> Value {
        let connection = self.connection.lock().clone();
        let mut props = serde_json::Map::new();
        if connection == "connected" {
            for (p, v) in self.current.lock().clone() {
                props.insert(p.name().into(), self.entry(p, Some(v), None));
            }
            let priority = *self.priority.lock();
            let prop = |raw: i64, display: &str| json!({"raw": raw, "display": display});
            props.insert("priority_key_settings".into(), prop(priority, if priority == 2 { "PC" } else { "CAMERA" }));
            props.insert("exposure_program_mode".into(), prop(if self.mode == "M" { 1 } else { 2 }, &self.mode));
            props.insert("battery_remain".into(), prop(100, "100"));
            props.insert("media_slot1_remaining_number".into(), prop(3000, "3000"));
        }
        json!({"connection": connection, "model": "ILCE-7RM4", "properties": props})
    }

    fn capabilities(&self) -> Value {
        let mut caps = self.caps.lock().clone();
        for (p, v) in self.current.lock().clone() {
            caps[p.name()]["current"] = self.entry(p, Some(v), None);
        }
        caps
    }

    fn set_property(&self, args: &Value) -> Value {
        let name = args["property"].as_str().unwrap_or_default();
        let raw = args["value"].as_i64().unwrap_or_default();
        if name == "priority_key_settings" {
            *self.priority.lock() = raw;
            return json!({"accepted": true, "verified": true});
        }
        let param = Param::from_name(name).expect("노출 항목");
        let entry = self.entry(param, None, Some(raw));
        self.set_current(param, entry[param.natural_key()].as_f64().unwrap_or_default());
        json!({"accepted": true, "tries": 1, "verified": true})
    }
}

impl Camera for FakeClient {
    fn request(&self, cmd: &str, args: Value, _timeout: Duration) -> Result<Value, IpcError> {
        if let Some(intercept) = self.intercept.lock().as_ref()
            && let Some(result) = intercept(cmd, &args)
        {
            return result;
        }
        if self.searching.load(Ordering::SeqCst) {
            return Err(IpcError::CameraSearching);
        }
        self.requests.lock().push((cmd.to_string(), args.clone()));
        match cmd {
            "get_status" => Ok(self.status()),
            "get_capabilities" => Ok(self.capabilities()),
            "dump_properties" if self.dump_fails.load(Ordering::SeqCst) => {
                Err(IpcError::Command("unknown_cmd: dump_properties".into()))
            }
            "dump_properties" => {
                let unsupported = self.unsupported.lock();
                let names: Vec<&str> = STATUS_PROPS.iter().copied().filter(|n| !unsupported.contains(*n)).collect();
                Ok(json!({"model": "ILCE-7RM4", "supported": names,
                          "properties": [{"code": "0x0102", "value_type": 4, "set_enabled": true, "current": 0, "candidates": []}]}))
            }
            "get_camera_time" => {
                let time = self.camera_time.lock().clone();
                Ok(json!({"supported": time.is_some(), "date_time": time}))
            }
            "set_camera_time" => {
                let epoch = args["epoch"].as_f64().unwrap_or_default();
                let local =
                    chrono::DateTime::from_timestamp(epoch as i64, 0).expect("시각").with_timezone(&chrono::Local);
                *self.camera_time.lock() = Some(local.format("%Y%m%dT%H%M%S.0").to_string());
                Ok(json!({"ok": true}))
            }
            "set_property" => Ok(self.set_property(&args)),
            _ => Ok(json!({})),
        }
    }
}

impl Link for FakeClient {
    fn connect(&self) -> Result<(), IpcError> {
        if self.fail_connect.load(Ordering::SeqCst) {
            return Err(IpcError::Closed("no daemon".into()));
        }
        self.connected.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn close(&self) {
        self.connected.store(false, Ordering::SeqCst);
    }
    fn connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }
    fn generation(&self) -> u64 {
        *self.generation.lock()
    }
    fn next_event(&self, timeout: Duration) -> Option<Event> {
        let event = self.events.lock().pop_front();
        if event.is_none() {
            std::thread::sleep(timeout.min(Duration::from_millis(20)));
        }
        event.map(|e| serde_json::from_value(e).expect("데몬 사건 모양"))
    }
}

/// 이 기계 흉내. 기본은 라즈베리파이 아님 · 명령 성공 · 시계 못 바꿈 (권한 없는 개발 기계와 같다).
#[derive(Default)]
pub(crate) struct FakeMachine {
    pub pi: AtomicBool,
    pub exit_code: Mutex<i32>,
    pub stderr: Mutex<String>,
    pub runs: Mutex<Vec<Vec<String>>>,
    pub clock_settable: AtomicBool,
    pub clock_calls: Mutex<Vec<f64>>,
}

pub(crate) fn exit(code: i32) -> ExitStatus {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(code << 8)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(code as u32)
    }
}

impl Machine for FakeMachine {
    fn is_raspberry_pi(&self) -> bool {
        self.pi.load(Ordering::SeqCst)
    }
    fn run(&self, command: &[&str], _timeout: Duration) -> io::Result<Output> {
        self.runs.lock().push(command.iter().map(|s| s.to_string()).collect());
        let stderr = self.stderr.lock().as_bytes().to_vec();
        Ok(Output { status: exit(*self.exit_code.lock()), stdout: Vec::new(), stderr })
    }
    fn set_clock(&self, epoch_s: f64) -> bool {
        self.clock_calls.lock().push(epoch_s);
        self.clock_settable.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
pub(crate) struct FakeAwake(pub Arc<AtomicBool>);

impl FakeAwake {
    pub fn held(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

struct AwakeHandle(Arc<AtomicBool>);

impl Awake for AwakeHandle {
    fn hold(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
    fn release(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub(crate) struct DaemonState {
    pub alive: bool,
    pub restarts: u32,
    pub camera_connected: Option<Box<dyn Fn() -> bool + Send + Sync>>,
}

#[derive(Clone, Default)]
pub(crate) struct FakeDaemon(pub Arc<Mutex<DaemonState>>);

impl FakeDaemon {
    pub fn alive() -> Self {
        FakeDaemon(Arc::new(Mutex::new(DaemonState { alive: true, ..Default::default() })))
    }

    pub fn camera_connected(&self) -> bool {
        self.0.lock().camera_connected.as_ref().is_some_and(|f| f())
    }
}

impl Daemon for FakeDaemon {
    fn alive(&mut self) -> bool {
        self.0.lock().alive
    }
    fn restart(&mut self) -> Result<bool, String> {
        let mut state = self.0.lock();
        state.restarts += 1;
        state.alive = true;
        Ok(true)
    }
    fn stop(&mut self) -> bool {
        self.0.lock().alive = false;
        true
    }
    fn set_camera_connected(&mut self, connected: Box<dyn Fn() -> bool + Send + Sync>) {
        self.0.lock().camera_connected = Some(connected);
    }
}

/// 서비스 시험 여러 파일이 같이 쓰는 설정.
pub(crate) fn base() -> Config {
    cfg(json!({"shutter_min": 1.0 / 8000.0, "shutter_max": 15.0, "f_min": 2.8, "f_max": 8.0,
               "iso_min": 100, "iso_max": 6400, "trigger": "external"}))
}

pub(crate) fn with(config: &Config, changes: Value) -> Config {
    let mut map = config.to_map();
    map.extend(changes.as_object().cloned().unwrap_or_default());
    Config::from_map(&map).expect("시험 설정")
}

/// 시험용 서비스를 만들 때 바꿀 것들.
pub(crate) struct Make {
    pub config: Option<Config>,
    pub caps: Option<Value>,
    pub daemon: Option<FakeDaemon>,
    pub awake: Option<Arc<AtomicBool>>,
    pub connection: &'static str,
    pub priority: i64,
    pub mode: &'static str,
}

impl Default for Make {
    fn default() -> Self {
        Make { config: None, caps: None, daemon: None, awake: None, connection: "connected", priority: 2, mode: "M" }
    }
}

pub(crate) fn fast_tune() -> Tune {
    Tune { connect_retry: Duration::from_millis(10), plug_settle: Duration::ZERO, status_poll: Duration::ZERO }
}

/// 임시 폴더 하나에 서비스 여러 개 (다시 켜기 시험). 끝나면 전부 멈춘다.
pub(crate) struct Rig {
    pub dir: tempfile::TempDir,
    pub caps: Value,
    /// 이 rig의 서비스가 모두 같이 쓰는 기계
    pub machine: Arc<FakeMachine>,
    tune: Tune,
    cuts: Cuts,
    services: Mutex<Vec<Arc<Service>>>,
}

impl Rig {
    pub fn new() -> Self {
        Rig::with_tune(Tune::default())
    }

    /// 다시 붙기·꽂힘 기다림을 줄인 서비스를 만든다.
    pub fn fast() -> Self {
        Rig::with_tune(fast_tune())
    }

    fn with_tune(tune: Tune) -> Self {
        let dir = tempfile::tempdir().expect("임시 폴더");
        let cuts = Cuts::new(&dir.path().join("images"));
        let machine = Arc::new(FakeMachine::default());
        Rig { dir, caps: a7r4_caps(), machine, tune, cuts, services: Mutex::new(Vec::new()) }
    }

    pub fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    pub fn images(&self) -> PathBuf {
        self.dir.path().join("images")
    }

    /// 연결까지 하지 않은 서비스.
    pub fn bare(&self, client: Arc<FakeClient>, daemon: Option<FakeDaemon>, desktop: bool) -> Arc<Service> {
        let daemon = daemon.map(|d| Box::new(d) as Box<dyn Daemon>);
        let parts = Parts { client, daemon, machine: self.machine.clone(), tune: self.tune, desktop };
        let service = Service::new(&self.data(), &self.images(), parts);
        self.services.lock().push(service.clone());
        service
    }

    pub fn make(&self, make: Make) -> (Arc<Service>, Arc<FakeClient>) {
        if let Some(config) = &make.config {
            config::save(&self.data().join("config.json"), config).expect("설정 저장");
        }
        let caps = make.caps.clone().unwrap_or_else(|| self.caps.clone());
        let client = FakeClient::new(caps, make.connection, make.priority, make.mode);
        let service = self.bare(client.clone(), make.daemon, false);
        if let Some(flag) = make.awake {
            *service.awake.lock() = Some(Box::new(AwakeHandle(flag)));
        }
        service.connect_ipc();
        (service, client)
    }

    pub fn with_config(&self, config: Config) -> (Arc<Service>, Arc<FakeClient>) {
        self.make(Make { config: Some(config), ..Default::default() })
    }

    pub fn cut(&self, ev: f64) -> PathBuf {
        self.cuts.make(Cut { ev, ..Default::default() })
    }

    pub fn cut_exif(&self, ev: f64, iso: f64, shutter: f64, f_number: f64) -> PathBuf {
        self.cuts.make(Cut {
            ev,
            iso: Some(iso),
            shutter: Some(shutter),
            f_number: Some(f_number),
            ..Default::default()
        })
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        for service in self.services.lock().drain(..) {
            service.stop.set();
            service.stop_capture_clock();
        }
    }
}

pub(crate) fn ctrl(service: &Service) -> Arc<crate::controller::Controller> {
    service.controller().expect("컨트롤러")
}

pub(crate) fn log_texts(service: &Service) -> Vec<String> {
    ctrl(service).lock().log.iter().map(|e| e.text.clone()).collect()
}

pub(crate) fn notices(service: &Service) -> Vec<String> {
    service.lock().notices.clone()
}

/// 데몬이 보내는 사건 JSON.
pub(crate) fn wire(event: Value) -> Event {
    serde_json::from_value(event).expect("데몬 사건 모양")
}

/// 화면이 받는 JSON 그대로 — 모양을 보는 시험이 쓴다.
pub(crate) fn json(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).expect("JSON")
}

pub(crate) fn changes(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}
