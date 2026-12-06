//! 서비스 본체 — 데몬 통로·컷 루프·촬영 시계·워치독을 묶는다. 웹은 이것만 부른다.
//!
//! 카메라 상태(service/camera.rs) · 연결 지키기(link.rs) · 촬영 시계(clock.rs) · 화면 상태(screen.rs) ·
//! 촬영 시작 계산(start.rs) · 시각(time.rs) · 버튼(commands.rs)은 따로 둔 파일에 있다.
//! 잠금 순서: 서비스 상태 → 컨트롤러. 서비스 상태를 쥔 채 데몬에 묻거나 촬영 시계를 멈추지 않는다
//! (시계 스레드가 멈추기를 부르며 서비스 상태를 기다린다).

mod camera;
mod clock;
mod commands;
mod link;
mod ports;
mod screen;
mod start;
mod time;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use parking_lot::{Condvar, Mutex, MutexGuard};
use serde_json::{Map, Value};

use crate::awake::KeepAwake;
use crate::capture_clock::CaptureClock;
use crate::config::{self, Config};
use crate::controller::{Choice, Controller, Kind};
use crate::exposure_table::{PerParam, build_ladders};
use crate::ipc_control::{Capabilities, Connection, IpcError};
use crate::state::CameraStatus;
use crate::system::SystemMonitor;
use crate::timesync::TimeSync;
use crate::watchdog::Watchdog;

pub use self::link::LIMIT_WARNING;
pub use self::ports::{Awake, Daemon, Host, Link, Machine};
pub use self::start::{Proposal, StartOption, StartWay, Started};
pub use self::time::{MoonToday, SunTimes};

const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);
const SETTLE_POLL: Duration = Duration::from_millis(500);
/// 연결 직후 카메라는 1초쯤 노출 변경을 안 받는다. 5초 뒤엔 매번 됐다 (2026-09-28 A7R4 실기)
pub const CAMERA_SETTLE_S: f64 = 5.0;
const DAEMON_STUCK_TEXT: &str = "카메라 프로그램 멈춤, [다시 연결]을 누르세요";
const PRIORITY_KEY_BODY: i64 = 1;
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_TIMEOUT: Duration = crate::ipc_control::DEFAULT_TIMEOUT;
// SDK 오류 코드를 사람 말로 (2026-09-19·20 맥 실기). 코드만 보여주면 뭘 해야 할지 모른다
const CAMERA_HINTS: [(&str, &str); 2] = [
    (
        "0x8208",
        "카메라에 못 붙었습니다. 다른 프로그램이 잡고 있거나 카메라가 잠들었습니다 — 카메라를 껐다 켜고 다시 눌러 주세요",
    ),
    ("0x8210", "카메라에 지난 연결이 남아 있습니다 — 카메라를 껐다 켜 주세요"),
];
const POWER_TIMEOUT: Duration = Duration::from_secs(10);
const NOTICE_KEEP: usize = 20;
const THREAD_JOIN_WAIT: Duration = Duration::from_secs(5);
const THREAD_JOIN_POLL: Duration = Duration::from_millis(50);

/// 화면에 그대로 보여 줄 실패. 서비스 전체가 쓴다.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct ServiceError(pub String);

impl From<IpcError> for ServiceError {
    fn from(exc: IpcError) -> Self {
        ServiceError(exc.to_string())
    }
}

impl From<crate::Invalid> for ServiceError {
    fn from(exc: crate::Invalid) -> Self {
        ServiceError(exc.0)
    }
}

pub type Result<T> = std::result::Result<T, ServiceError>;

fn camera_message(detail: &str, prefix: &str) -> String {
    match CAMERA_HINTS.iter().find(|(code, _)| detail.contains(code)) {
        Some((_, hint)) => hint.to_string(),
        None => format!("{prefix}: {detail}"),
    }
}

/// 기다리는 시간들. 시험이 줄인다.
#[derive(Debug, Clone, Copy)]
pub struct Tune {
    pub connect_retry: Duration,
    pub plug_settle: Duration,
    pub status_poll: Duration,
}

impl Default for Tune {
    fn default() -> Self {
        link::DEFAULT_TUNE
    }
}

/// 서비스가 바깥과 잇는 것들. 진짜는 기동(main)이, 가짜는 시험이 채운다.
pub struct Parts {
    pub client: Arc<dyn Link>,
    pub daemon: Option<Box<dyn Daemon>>,
    pub machine: Arc<dyn Machine>,
    pub tune: Tune,
    /// 내 컴퓨터(더블클릭으로 켬). 전용 기계는 켜면 저절로 돈다
    pub desktop: bool,
}

/// 화면의 [프로그램 끄기] — 웹 서버를 멈추는 손잡이.
pub type OnQuit = Box<dyn Fn() + Send + Sync>;

/// 서비스가 들고 있는 바뀌는 값들.
pub struct ServiceState {
    /// 내 컴퓨터(더블클릭으로 켬). 전용 기계는 켜면 저절로 돈다
    pub desktop: bool,
    pub config: Config,
    pub capabilities: Option<Capabilities>,
    pub controller: Option<Arc<Controller>>,
    pub camera_status: CameraStatus,
    pub time_sync: TimeSync,
    /// 이 바디가 가진 점검 항목 이름. None이면 아직 모름 -> 아무것도 안 숨긴다
    pub supported_props: Option<HashSet<String>>,
    pub notices: Vec<String>,
    pub capture_clock: Option<Arc<CaptureClock>>,
}

/// 멈춤 신호. 기다리다 신호가 오면 바로 깬다.
#[derive(Default)]
pub(crate) struct Stop {
    stopped: Mutex<bool>,
    wake: Condvar,
}

impl Stop {
    pub(crate) fn set(&self) {
        *self.stopped.lock() = true;
        self.wake.notify_all();
    }

    pub(crate) fn is_set(&self) -> bool {
        *self.stopped.lock()
    }

    /// 멈춤 신호가 왔으면 true.
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        let mut stopped = self.stopped.lock();
        if !*stopped {
            self.wake.wait_for(&mut stopped, timeout);
        }
        *stopped
    }
}

pub struct Service {
    pub(crate) data_dir: PathBuf,
    pub(crate) save_dir: PathBuf,
    config_path: PathBuf,
    pub(crate) client: Arc<dyn Link>,
    pub(crate) daemon: Option<Mutex<Box<dyn Daemon>>>,
    pub(crate) state: Mutex<ServiceState>,
    /// 노트북은 찍는 동안 잠들면 안 된다. 풀 때 자식 프로세스를 기다리니 상태 잠금과 따로 둔다
    pub(crate) awake: Mutex<Option<Box<dyn Awake>>>,
    /// 사건 루프와 워치독이 동시에 다시 붙지 않게
    pub(crate) ipc_lock: Mutex<()>,
    /// 다시 붙이기는 "끊고 새로 붙기"다 — 둘이 겹치면 뒤에 온 쪽이 먼저 붙은 연결을 끊는다
    pub(crate) recover_lock: Mutex<()>,
    /// 폰 두 대에서 동시에 눌러도 한 번만 시작한다. 프로그램 끄기도 시작과 안 겹치게
    start_lock: Mutex<()>,
    controller_lock: Mutex<()>,
    // 사진 폴더가 다른 디스크(컨트롤러는 /tmp가 메모리)일 수 있다 — 더 빠듯한 쪽을 본다
    pub(crate) system: SystemMonitor,
    pub(crate) stop: Stop,
    threads: Mutex<Vec<JoinHandle<()>>>,
    pub(crate) watchdog: Mutex<Option<Watchdog>>,
    pub(crate) machine: Arc<dyn Machine>,
    pub(crate) tune: Tune,
    /// 기동할 때 한 번 채운다
    on_quit: OnceLock<OnQuit>,
    me: Weak<Service>,
}

impl Service {
    pub fn new(data_dir: &Path, save_dir: &Path, parts: Parts) -> Arc<Service> {
        let Parts { client, daemon, machine, tune, desktop } = parts;
        let config_path = data_dir.join("config.json");
        let (config, warning) = config::load_with_warning(&config_path);
        let awake: Option<Box<dyn Awake>> = desktop.then(|| Box::new(KeepAwake::default()) as Box<dyn Awake>);
        let state = ServiceState {
            desktop,
            config,
            capabilities: None,
            controller: None,
            camera_status: CameraStatus::default(),
            time_sync: TimeSync::default(),
            supported_props: None,
            notices: warning.into_iter().collect(),
            capture_clock: None,
        };
        let service = Arc::new_cyclic(|me: &Weak<Service>| Service {
            data_dir: data_dir.to_path_buf(),
            save_dir: save_dir.to_path_buf(),
            config_path,
            client,
            daemon: daemon.map(Mutex::new),
            state: Mutex::new(state),
            awake: Mutex::new(awake),
            ipc_lock: Mutex::new(()),
            recover_lock: Mutex::new(()),
            start_lock: Mutex::new(()),
            controller_lock: Mutex::new(()),
            system: SystemMonitor::new(vec![data_dir.to_path_buf(), save_dir.to_path_buf()]),
            stop: Stop::default(),
            threads: Mutex::new(Vec::new()),
            watchdog: Mutex::new(None),
            machine,
            tune,
            on_quit: OnceLock::new(),
            me: me.clone(),
        });
        service.wire();
        service
    }

    /// 워치독과 데몬이 서비스를 부르는 줄을 잇는다. 서로 붙잡지 않게 약한 참조로.
    fn wire(&self) {
        *self.watchdog.lock() = Some(link::make_watchdog(self.me.clone()));
        if let Some(daemon) = &self.daemon {
            let me = self.me.clone();
            daemon.lock().set_camera_connected(Box::new(move || {
                me.upgrade().is_some_and(|s| s.connection() == Connection::Connected)
            }));
        }
    }

    pub(crate) fn arc(&self) -> Arc<Service> {
        self.me.upgrade().expect("서비스가 살아 있다")
    }

    pub fn lock(&self) -> MutexGuard<'_, ServiceState> {
        self.state.lock()
    }

    pub fn config(&self) -> Config {
        self.lock().config.clone()
    }

    pub fn controller(&self) -> Option<Arc<Controller>> {
        self.lock().controller.clone()
    }

    pub(crate) fn connection(&self) -> Connection {
        self.lock().camera_status.connection
    }

    /// 기동할 때 한 번. 두 번째부터는 무시한다.
    pub fn set_on_quit(&self, on_quit: OnQuit) {
        if self.on_quit.set(on_quit).is_err() {
            ::log::warn!("on_quit already set");
        }
    }

    pub fn running(&self) -> bool {
        self.controller().is_some_and(|c| c.running())
    }

    // --- 켜고 끄기 ---

    pub fn start(&self) {
        self.fit_night_lock_to_dark();
        self.connect_ipc();
        let me = self.arc();
        let pump = std::thread::Builder::new().name("event-pump".into()).spawn(move || me.pump());
        let me = self.arc();
        let background = std::thread::Builder::new().name("status-watchdog".into()).spawn(move || me.background());
        for spawned in [pump, background] {
            match spawned {
                Ok(handle) => self.threads.lock().push(handle),
                Err(exc) => ::log::error!("thread start failed: {exc}"),
            }
        }
        // 신호를 기다리며 막혀 있다 — 끌 때 기다리지 않는다 (threads에 안 넣음)
        let me = self.me.clone();
        let plug = std::thread::Builder::new().name("usb-plug".into()).spawn(move || {
            crate::usb_watch::watch_camera_plug(move || {
                if let Some(service) = me.upgrade() {
                    service.on_camera_plugged();
                }
            })
        });
        if let Err(exc) = plug {
            ::log::error!("usb watch start failed: {exc}");
        }
    }

    pub fn close(&self) {
        self.stop.set();
        self.keep_awake(false);
        self.stop_capture_clock();
        // 워치독이 데몬을 다시 켜는 중이면 몇 분 걸린다 — 끝까지 기다리면 systemd가 데몬까지 강제로 죽인다
        for handle in self.threads.lock().drain(..) {
            let deadline = std::time::Instant::now() + THREAD_JOIN_WAIT;
            while !handle.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(THREAD_JOIN_POLL);
            }
            if !handle.is_finished() {
                ::log::warn!("background thread still busy — not waiting for it");
            } else if handle.join().is_err() {
                ::log::error!("background thread panicked");
            }
        }
        self.client.close();
        if let Some(daemon) = &self.daemon {
            daemon.lock().stop();
        }
    }

    pub(crate) fn connect_ipc(&self) -> bool {
        {
            let _ipc = self.ipc_lock.lock();
            if self.client.connected() {
                return true;
            }
            if let Err(exc) = self.client.connect() {
                self.lock().camera_status = CameraStatus::only(Connection::DaemonDown, Some(exc.to_string()));
                return false;
            }
        }
        if let Err(exc) = self.refresh_status() {
            ::log::warn!("status after connect: {exc}");
        }
        true
    }

    // --- 기록 ---

    pub(crate) fn note(&self, kind: Kind, text: &str) {
        ::log::info!("{kind:?}: {text}");
        if let Some(ctrl) = self.controller().filter(|c| c.running()) {
            ctrl.note(kind, text);
            return;
        }
        if kind == Kind::Info {
            return;
        }
        let mut state = self.lock();
        if !state.notices.iter().any(|n| n == text) {
            state.notices.push(text.to_string());
            let extra = state.notices.len().saturating_sub(NOTICE_KEEP);
            state.notices.drain(..extra);
        }
    }

    // --- 화면에서 부르는 것 ---

    pub(crate) fn require_controller(&self) -> Result<Arc<Controller>> {
        self.controller().ok_or_else(|| ServiceError("카메라가 아직 연결되지 않았습니다".into()))
    }

    /// have_history: 화면이 이미 가진 그래프·기록 판 번호. 같으면 둘을 빼고 보낸다 — 매초 수십 KB라
    /// 폰 데이터를 거의 다 쓰는데, 실제로는 컷이 오거나 기록이 생길 때만 바뀐다.
    pub fn stop_shooting(&self) -> Result<()> {
        let ctrl = self.require_controller()?;
        // 컨트롤러 멈춤과 시계 빼기를 한 잠금 안에서 — start_capture_clock이 그 사이에 끼어 새 시계를 못 넣게
        let clock = {
            let mut state = self.lock();
            ctrl.stop();
            state.capture_clock.take()
        };
        ctrl.set_next_capture_in(Arc::new(|| None));
        if let Some(clock) = clock {
            clock.stop();
        }
        self.keep_awake(false);
        Ok(())
    }

    pub(crate) fn keep_awake(&self, on: bool) {
        let mut awake = self.awake.lock();
        let Some(awake) = awake.as_mut() else { return };
        if on { awake.hold() } else { awake.release() }
    }

    pub fn set_night_lock(&self, on: bool) -> Result<()> {
        self.require_controller()?.set_night_lock(on);
        Ok(())
    }

    /// 촬영 중에 기준 밝기를 옮긴다 (시작 때 기준에서 ev만큼).
    pub fn set_reference_nudge(&self, ev: f64) -> Result<()> {
        let ev = start::checked_ev(ev, "기준 밝기")?;
        self.require_controller()?.set_reference_nudge(ev);
        Ok(())
    }

    pub fn exposure_choices(&self) -> Result<PerParam<Choice>> {
        Ok(self.require_controller()?.exposure_choices())
    }

    /// 다음 컷 노출을 사람이 고른다 (2026-10-05 사용자). 다음 사진이 온 직후 한꺼번에 보낸다.
    pub fn request_exposure(&self, targets: &[(crate::exposure_table::Param, i64)]) -> Result<()> {
        Ok(self.require_controller()?.request_exposure(targets)?)
    }

    pub fn update_config(&self, changes: &Map<String, Value>) -> Result<Config> {
        let mut merged = self.config().to_map();
        merged.extend(changes.clone());
        let new = Config::from_map(&merged).map_err(|exc| ServiceError(format!("설정 값이 틀렸습니다: {exc}")))?;
        let (controller, caps) = {
            let state = self.lock();
            (state.controller.clone(), state.capabilities.clone())
        };
        if let (Some(_), Some(caps)) = (&controller, &caps) {
            build_ladders(caps, &new).map_err(|exc| ServiceError(self.limit_message(&exc)))?;
        }
        config::save(&self.config_path, &new)
            .map_err(|exc| ServiceError(format!("설정을 저장하지 못했습니다: {exc}")))?;
        let old = std::mem::replace(&mut self.lock().config, new.clone());
        if let (Some(ctrl), Some(caps)) = (controller, caps) {
            ctrl.update_config(new.clone(), &caps)?;
            if ctrl.running() && (old.trigger, old.interval_s) != (new.trigger, new.interval_s) {
                let left = self.lock().capture_clock.as_ref().and_then(|c| c.seconds_to_next());
                self.stop_capture_clock();
                self.start_capture_clock(left);
            }
        }
        Ok(new)
    }

    pub(crate) fn start_guard(&self) -> MutexGuard<'_, ()> {
        self.start_lock.lock()
    }
}

#[cfg(test)]
pub(crate) mod tests;
