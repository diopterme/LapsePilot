//! 서비스 — 카메라 연결 지키기. 데몬 사건 처리, 끊겼을 때 다시 붙이기, 꽂힘 감지, 워치독 단계.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Weak;
use std::time::{Duration, Instant};

use serde_json::json;

use super::{DEFAULT_TIMEOUT, Service, Tune};
use crate::controller::Kind;
use crate::ipc_control::{Capabilities, Connection, Event, IpcError, call, choosable};
use crate::state::CameraStatus;
use crate::watchdog::{Health, Settings, Watchdog, panic_text};

const WATCHDOG_TICK: Duration = Duration::from_secs(30);
const CAMERA_SEARCH: Duration = Duration::from_secs(10); // 카메라가 없을 때 다시 찾는 간격 — 꽂고 이만큼 안에 잡힌다
const CONNECT_RETRY_TIMEOUT: Duration = Duration::from_secs(10);
pub const STORAGE_FULL_TEXT: &str = "저장공간이 가득 차 사진 저장 실패";
const HOST_STORAGE_FULL_CODE: &str = "0x8109"; // CrError_File_StorageFull — "Host storage is full"
// 데몬 최악: 끊기 10초 + 붙기 30초 + PC 우선 걸기·되읽기 6초 = 46초 남짓. 그보다 길어야 늦은 답을 안 놓친다
const RECONNECT_TIMEOUT: Duration = Duration::from_secs(55);
const DAEMON_READY_TIMEOUT: Duration = Duration::from_secs(40); // 데몬을 다시 켠 뒤 카메라에 붙기를 기다리는 시간 (실측 ~12초)
const USB_RESET_TIMEOUT: Duration = Duration::from_secs(60);
pub const LIMIT_WARNING: &str = "설정 한도가 카메라 값과 안 맞음";
const DISCONNECT_NOTICE: &str = "카메라 연결 끊김";
// 꽂힘 신호는 udev가 USB 권한을 주기 전에 오고, 카메라도 막 켜진 참이다 -> 조금 기다렸다 붙인다
pub const PLUG_RETRIES: usize = 3;
const IPC_CLOSED_PAUSE: Duration = Duration::from_secs(1);

pub(crate) const DEFAULT_TUNE: Tune = Tune {
    connect_retry: Duration::from_secs(1),
    plug_settle: Duration::from_secs(2),
    status_poll: Duration::from_secs(30),
};

fn usb_reset_script() -> PathBuf {
    crate::project_root().join("deploy").join("usb-reset.sh")
}

/// 복구 단계는 서비스를 약하게 붙잡는다 — 서비스가 사라지면 단계는 "못 함"이다.
pub(super) fn make_watchdog(me: Weak<Service>) -> Watchdog {
    let step = |f: fn(&Service) -> Result<bool, String>| {
        let me = me.clone();
        Box::new(move || me.upgrade().map_or(Ok(false), |s| f(&s))) as crate::watchdog::Action
    };
    let check_me = me.clone();
    let log_me = me.clone();
    Watchdog::new(
        Box::new(move || check_me.upgrade().map_or(Health::Bad, |s| s.health())),
        step(|s| s.reconnect_camera().map(|()| true).map_err(|e| e.to_string())),
        step(|s| s.restart_daemon()),
        step(|s| s.usb_reset()),
        Box::new(move |kind, text| {
            if let Some(service) = log_me.upgrade() {
                service.note(kind, text);
            }
        }),
        Settings::default(),
    )
}

impl Service {
    // --- 사건 처리 ---

    pub(crate) fn pump(&self) {
        while !self.stop.is_set() {
            let Some(event) = self.client.next_event(Duration::from_secs(1)) else {
                continue;
            };
            // 사건 하나 처리 실패로 밤새 도는 루프가 죽으면 안 된다
            match catch_unwind(AssertUnwindSafe(|| self.handle_event(&event))) {
                Ok(Ok(())) => {}
                Ok(Err(exc)) => ::log::error!("event handling failed: {event:?}: {exc}"),
                Err(payload) => ::log::error!("event handling panicked: {event:?}: {}", panic_text(&*payload)),
            }
        }
    }

    pub(crate) fn handle_event(&self, event: &Event) -> Result<(), IpcError> {
        let ctrl = self.controller();
        match event {
            Event::NewImage { path, first_after_connect } => {
                if let Some(ctrl) = ctrl {
                    ctrl.on_image(Path::new(path), *first_after_connect);
                    self.stop_at_limit(&ctrl);
                }
            }
            Event::Captured => {
                if let Some(ctrl) = ctrl {
                    ctrl.on_captured();
                }
            }
            Event::Connected | Event::Reconnected => {
                // 다시 붙었으면 "연결 끊김"은 더 이상 사실이 아니다
                self.lock().notices.retain(|n| !n.contains(DISCONNECT_NOTICE));
                let text =
                    if *event == Event::Connected { "카메라 연결됨" } else { "카메라 다시 연결됨" };
                self.note(Kind::Info, text);
                if let Some(ctrl) = ctrl {
                    ctrl.on_reconnected();
                }
                self.refresh_after_connect()?;
            }
            Event::Disconnected => {
                self.lock().camera_status.connection = Connection::Disconnected;
                self.note(Kind::Disconnected, DISCONNECT_NOTICE);
            }
            Event::Reconnecting => {
                self.lock().camera_status.connection = Connection::Reconnecting;
                self.note(Kind::Info, "USB 순단 — SDK가 다시 연결하는 중");
            }
            Event::CameraError { code } if code == HOST_STORAGE_FULL_CODE => {
                self.note(Kind::CameraError, STORAGE_FULL_TEXT);
            }
            Event::CameraError { code } => {
                // 값을 보내는 중에 오는 거부는 set_property 응답으로 이미 기록된다 — 두 번 남기지 않는다
                if !ctrl.is_some_and(|c| c.has_pending()) {
                    self.note(Kind::CameraError, format!("카메라 오류 {code}").trim());
                }
            }
            // SDK 문서: CrWarning_File_StorageFull은 카메라 카드가 아니라 사진을 받는 컴퓨터 쪽이 찼다는 뜻
            Event::StorageFull => self.note(Kind::CameraError, STORAGE_FULL_TEXT),
            Event::Warning { reason, detail } => {
                self.note(Kind::Warning, format!("데몬 경고: {reason} {detail}").trim());
            }
            Event::IpcClosed { generation } if !self.stop.is_set() => {
                // 데몬을 다시 켜면 옛 연결의 통보가 뒤늦게 온다. 그걸 받아 멀쩡한 상태를 덮으면 안 된다
                if generation.is_some_and(|g| g != self.client.generation()) {
                    return Ok(());
                }
                self.lock().camera_status = CameraStatus::only(Connection::DaemonDown, None);
                std::thread::sleep(IPC_CLOSED_PAUSE);
                self.connect_ipc();
            }
            _ => {}
        }
        Ok(())
    }

    /// 정해 둔 장수를 다 찍으면 촬영을 멈춘다 (촬영 한도).
    fn stop_at_limit(&self, ctrl: &crate::controller::Controller) {
        let planned = self.config().planned_shots;
        if !ctrl.running() || ctrl.cut() < planned {
            return;
        }
        ctrl.note(Kind::Info, &format!("촬영 한도 {planned}컷을 다 찍어 멈춤"));
        if let Err(exc) = self.stop_shooting() {
            ::log::error!("stop at limit: {exc}");
        }
    }

    /// 연결 사건 직후엔 카메라가 아직 준비 안 돼 get_status가 0x8402로 실패한다 (2026-09-19 실기).
    /// 30초 폴링까지 기다리지 않고 1초마다 다시 읽는다.
    pub(crate) fn refresh_after_connect(&self) -> Result<(), IpcError> {
        let deadline = Instant::now() + CONNECT_RETRY_TIMEOUT;
        let retry = self.tune.connect_retry;
        loop {
            let attempt = self.refresh_status().and_then(|_| self.recheck_capabilities());
            match attempt {
                Ok(()) => {
                    self.read_camera_time();
                    return Ok(());
                }
                Err(IpcError::Command(text)) => {
                    if Instant::now() > deadline || self.stop.wait(retry) {
                        return Err(IpcError::Command(text));
                    }
                }
                Err(other) => return Err(other),
            }
        }
    }

    /// 렌즈나 기종을 바꾸면 쓸 수 있는 값이 달라진다. 옛 목록으로 보내면 계속 거부당한다.
    pub(crate) fn recheck_capabilities(&self) -> Result<(), IpcError> {
        let (Some(ctrl), Some(before)) = ({
            let state = self.lock();
            (state.controller.clone(), state.capabilities.clone())
        }) else {
            return Ok(());
        };
        let caps: Capabilities = call(&*self.client, "get_capabilities", json!({}), DEFAULT_TIMEOUT)?;
        // 값 목록에는 지금 값도 들어 있다 — 밤새 노출이 바뀌면 통째로는 늘 다르다. 고를 수 있는 값만 비교한다
        if choosable(&caps) == choosable(&before) {
            self.lock().capabilities = Some(caps);
            return Ok(());
        }
        if let Err(exc) = ctrl.update_config(self.config(), &caps) {
            let text = format!("{LIMIT_WARNING}: {}", self.limit_message(&exc));
            self.note(Kind::Warning, &text);
            return Ok(());
        }
        self.lock().capabilities = Some(caps);
        // 바디가 바뀌었으면 가진 항목도 달라진다 — 점검 화면이 옛 바디 기준으로 남으면 안 된다
        self.dump_all_properties(&self.model_slug());
        self.note(Kind::Info, "카메라가 쓸 수 있는 값이 바뀌었습니다 (렌즈·기종 교체) — 사다리를 다시 만들었습니다");
        Ok(())
    }

    // --- 백그라운드 ---

    pub(crate) fn background(&self) {
        while !self.stop.wait(self.background_interval()) {
            // 데몬 다시 켜기가 실패해도 이 스레드가 죽으면 아무도 안 지켜본다
            match catch_unwind(AssertUnwindSafe(|| self.background_once())) {
                Ok(Ok(())) => {}
                Ok(Err(exc)) => ::log::warn!("background: {exc}"),
                Err(payload) => ::log::error!("background panicked: {}", panic_text(&*payload)),
            }
        }
    }

    fn background_interval(&self) -> Duration {
        if self.running() {
            return WATCHDOG_TICK;
        }
        if self.connection() == Connection::Connected { self.tune.status_poll } else { CAMERA_SEARCH }
    }

    pub(crate) fn background_once(&self) -> Result<(), IpcError> {
        let _recover = self.recover_lock.lock();
        self.background_step()
    }

    fn background_step(&self) -> Result<(), IpcError> {
        // 촬영 전에 데몬이 죽으면 워치독이 안 돈다 — 다시 연결 버튼까지 막혀 서비스를 통째로 껐어야 했다
        if let Some(daemon) = &self.daemon
            && !daemon.lock().alive()
        {
            self.note(Kind::Warning, "카메라 프로그램이 꺼져 있어 다시 켠다");
            if let Err(exc) = self.restart_daemon() {
                ::log::warn!("background: {exc}");
            }
            return Ok(());
        }
        if self.running() {
            if let Some(watchdog) = self.watchdog.lock().as_mut() {
                watchdog.tick();
            }
            return Ok(());
        }
        if !self.client.connected() {
            self.connect_ipc();
            return Ok(());
        }
        // 데몬은 켤 때 한 번만 카메라를 찾는다 — 나중에 꽂은 카메라는 여기서 잡는다
        let status = self.refresh_status()?;
        if status.connection != Connection::Disconnected {
            return Ok(());
        }
        match self.reconnect_camera() {
            Err(IpcError::Command(_)) => Ok(()), // 아직 안 꽂혔다 — 10초마다 경고를 쌓지 않는다
            Err(other) => Err(other),
            Ok(_) => self.refresh_status().map(|_| ()),
        }
    }

    // --- 워치독 단계 ---

    pub(crate) fn health(&self) -> Health {
        if !self.client.connected() && !self.connect_ipc() {
            return Health::Bad;
        }
        match self.refresh_status() {
            Err(IpcError::CameraSearching) => Health::Reconnecting,
            Err(_) => Health::Bad,
            // connecting = 막 켠 데몬이 카메라를 찾는 중 (실측 ~12초). 실패로 보면 곧장 USB 리셋까지 간다
            Ok(status) => match status.connection {
                Connection::Connected => Health::Ok,
                Connection::Reconnecting | Connection::Connecting => Health::Reconnecting,
                _ => Health::Bad,
            },
        }
    }

    /// SDK가 포기한 뒤에는 꽂아도 혼자 안 붙는다. 워치독은 쉬는 중이면 꽂힌 걸 모른다 -> 꽂히는 순간 붙인다.
    pub(crate) fn on_camera_plugged(&self) {
        let settle = self.tune.plug_settle;
        for _ in 0..PLUG_RETRIES {
            if self.stop.wait(settle) {
                return;
            }
            // 워치독의 USB 리셋도 꽂힘 신호를 낸다 — 워치독이 끝날 때까지 기다렸다가 그래도 끊겨 있을 때만 붙인다
            let _recover = self.recover_lock.lock();
            // 다시 붙는 중이면 SDK가, 데몬이 죽었으면 워치독이 맡는다. 붙어 있는데 reconnect하면 멀쩡한 연결을 끊는다
            if self.connection() != Connection::Disconnected {
                return;
            }
            match self.reconnect_camera() {
                Ok(_) => return,
                Err(exc) => ::log::info!("꽂힌 카메라에 아직 못 붙음: {exc}"),
            }
        }
    }

    pub(crate) fn reconnect_camera(&self) -> Result<(), IpcError> {
        self.client.request("reconnect", json!({}), RECONNECT_TIMEOUT).map(|_| ())
    }

    /// 데몬을 끄고 다시 켠다. 켜기 실패(실행 파일 없음 등)는 Err — 워치독이 기록하고 다음 단계로 간다.
    pub(crate) fn restart_daemon(&self) -> Result<bool, String> {
        let Some(daemon) = &self.daemon else {
            return Ok(false);
        };
        self.client.close();
        if !daemon.lock().restart()? {
            return Ok(false);
        }
        Ok(self.connect_ipc() && self.wait_connected())
    }

    /// 막 켠 데몬은 카메라를 찾는 중이다. 붙을 때까지 기다렸다 판정해야 다음 단계로 안 넘어간다.
    fn wait_connected(&self) -> bool {
        let deadline = Instant::now() + DAEMON_READY_TIMEOUT;
        let retry = self.tune.connect_retry;
        loop {
            if self.health() == Health::Ok {
                return true;
            }
            if Instant::now() > deadline || self.stop.wait(retry) {
                return false;
            }
        }
    }

    fn usb_reset(&self) -> Result<bool, String> {
        let script = usb_reset_script();
        if !cfg!(target_os = "linux") || !script.exists() {
            self.note(Kind::Warning, "USB 리셋 도구가 없음");
            return Ok(false);
        }
        let reset = self.machine.run(&[&script.to_string_lossy()], USB_RESET_TIMEOUT).map_err(|exc| exc.to_string())?;
        if !reset.status.success() {
            return Ok(false);
        }
        self.restart_daemon()
    }
}
