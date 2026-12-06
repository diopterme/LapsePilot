//! 서비스 — 카메라 상태 읽기. 연결되면 값 목록을 받아 컷 루프를 만들고, PC 우선을 다시 건다.

use std::io;
use std::sync::Arc;

use serde::Serialize;
use serde_json::json;

use super::{CAMERA_SETTLE_S, DEFAULT_TIMEOUT, LIMIT_WARNING, PRIORITY_KEY_BODY, SETTLE_POLL, SETTLE_TIMEOUT, Service};
use crate::checks;
use crate::config::{Config, Trigger};
use crate::controller::{Controller, Kind};
use crate::ipc_control::{
    Camera, Capabilities, Connection, IpcError, PropertyDump, SetProperty, SetReply, Status, call,
};
use crate::state::CameraStatus;

impl Service {
    pub fn refresh_status(&self) -> std::result::Result<Status, IpcError> {
        let status: Status = call(&*self.client, "get_status", json!({}), DEFAULT_TIMEOUT)?;
        self.lock().camera_status = CameraStatus::of(&status);
        if status.connection == Connection::Connected {
            self.ensure_controller()?;
            self.ensure_priority_key(&status);
        }
        Ok(status)
    }

    /// 사다리를 못 만든 까닭을 사람 말로. 한도 탓으로만 보이면 원인을 못 찾는다.
    ///
    /// M 모드가 아니면 카메라가 셔터·조리개 값 목록을 아예 안 준다 — 한도를 아무리 넓혀도 안 된다.
    pub(crate) fn limit_message(&self, exc: &crate::Invalid) -> String {
        let mode = self.lock().camera_status.exposure_program_mode.clone();
        match mode {
            Some(mode) if !mode.is_empty() && mode != "M" => format!(
                "카메라가 {mode} 모드입니다 — 카메라를 M 모드로 바꾸거나, 촬영 방식을 노출은 카메라에 맡기는 쪽으로 고르세요"
            ),
            _ => exc.0.clone(),
        }
    }

    /// 파일 이름에 쓸 기종 이름.
    pub(crate) fn model_slug(&self) -> String {
        let model = self.lock().camera_status.model.clone().filter(|m| !m.is_empty());
        let model = model.unwrap_or_else(|| "camera".to_string());
        model.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
    }

    fn ensure_controller(&self) -> std::result::Result<(), IpcError> {
        // 사건 루프와 백그라운드가 같이 들어오면 컨트롤러가 둘 생긴다 — 이미 누가 만드는 중이면 맡긴다
        let Some(_making) = self.controller_lock.try_lock() else {
            return Ok(());
        };
        if self.lock().capabilities.is_some() {
            return Ok(());
        }
        let caps: Capabilities = call(&*self.client, "get_capabilities", json!({}), DEFAULT_TIMEOUT)?;
        // 기종마다 따로 남긴다 — 두 번째 카메라를 붙이면 그 값 목록이 바로 시험 자료가 된다
        let model = self.model_slug();
        self.dump(&format!("capabilities-{model}.json"), &caps);
        self.dump_all_properties(&model);
        let config = self.config();
        let camera: Arc<dyn Camera> = self.client.clone();
        let controller = match Controller::new(config.clone(), &caps, camera, &self.data_dir) {
            Ok(controller) => Arc::new(controller),
            Err(exc) => {
                let text = format!("{LIMIT_WARNING}: {}", self.limit_message(&exc));
                self.note(Kind::Warning, &text);
                return Ok(());
            }
        };
        let me = self.me.clone();
        controller.set_on_photo_time(Arc::new(move |epoch| {
            if let Some(service) = me.upgrade() {
                service.adopt_time(epoch, crate::timesync::Source::Photo, None);
            }
        }));
        {
            let mut state = self.lock();
            state.capabilities = Some(caps);
            state.controller = Some(controller.clone());
            // 연결되는 동안 났던 한도 경고는 값 목록을 받으면 더 이상 사실이 아니다
            state.notices.retain(|n| !n.starts_with(LIMIT_WARNING));
        }
        self.resume_after_restart(&controller, &config);
        Ok(())
    }

    fn resume_after_restart(&self, controller: &Arc<Controller>, config: &Config) {
        if !controller.running() {
            return;
        }
        if config.trigger == Trigger::Usb && config.stop_on_missed {
            // ponytail: 꺼진 동안 차례가 지났는지 안 따진다 — 파이는 켤 때 시계가 틀려 셀 수 없다
            let text = format!(
                "컨트롤러가 꺼졌다 켜져 촬영을 멈춤 ({}컷까지 찍음) — 꺼진 동안 셔터를 못 눌렀습니다",
                controller.cut()
            );
            controller.note(Kind::Warning, &text);
            controller.stop();
            return;
        }
        controller.note(Kind::Info, "서비스 다시 켜짐 — 촬영 기록 이어감");
        // 원래 간격대로 마지막 사진 + 간격에 찍는다. 이미 지났으면 카메라가 준비되는 대로 바로
        let left = controller.seconds_to_resume().unwrap_or(0.0);
        self.start_capture_clock(Some(left.max(CAMERA_SETTLE_S)));
        self.keep_awake(true);
    }

    /// 자료 파일 한 장. 못 써도 촬영은 계속한다 — 이건 나중에 사람이 볼 자료일 뿐이다.
    pub(crate) fn dump(&self, name: &str, payload: &impl Serialize) {
        let written = std::fs::create_dir_all(&self.data_dir).and_then(|_| {
            let text = serde_json::to_string_pretty(payload).map_err(io::Error::other)?;
            std::fs::write(self.data_dir.join(name), text)
        });
        if let Err(exc) = written {
            ::log::warn!("cannot write {name}: {exc}");
        }
    }

    /// 카메라가 내놓는 속성 전부. 카메라를 바꿨을 때 무엇을 가졌는지 알아내는 유일한 자료다.
    ///
    /// 같이 오는 supported는 "이 바디가 가진 항목 이름"이다 — 점검 화면이 없는 항목을 지우는 데 쓴다.
    pub(crate) fn dump_all_properties(&self, model: &str) {
        let data = match self.client.request("dump_properties", json!({}), DEFAULT_TIMEOUT) {
            Ok(data) => data,
            Err(exc) => {
                ::log::info!("property dump: {exc}"); // 덤프를 모르는 데몬이어도 촬영은 돼야 한다
                return;
            }
        };
        self.dump(&format!("properties-{model}.json"), &data);
        let names = match serde_json::from_value::<PropertyDump>(data) {
            Ok(dump) => dump.supported,
            Err(exc) => {
                ::log::warn!("property dump unreadable: {exc}");
                return;
            }
        };
        if !names.is_empty() {
            self.lock().supported_props = Some(names.into_iter().collect());
        }
    }

    fn ensure_priority_key(&self, status: &Status) {
        if status.prop("priority_key_settings").map(|p| p.raw) != Some(PRIORITY_KEY_BODY) {
            return;
        }
        let args = SetProperty {
            property: "priority_key_settings",
            value: checks::PRIORITY_KEY_PC,
            window_ms: None,
            verify: true,
        };
        let ok = match call::<SetReply>(&*self.client, "set_property", args.args(), DEFAULT_TIMEOUT) {
            Ok(reply) => reply.verified,
            Err(exc) => {
                ::log::error!("priority key: {exc}");
                false
            }
        };
        // USB가 잠깐 끊겼다 붙을 때마다 풀린다 — 다시 걸었으면 기록만, 못 걸었을 때만 경고
        if ok {
            self.note(Kind::Info, "PC 우선이 풀려 다시 걸었음");
        } else {
            self.note(Kind::Warning, "경고: PC 우선 풀림 -> 다시 못 걸었음");
        }
    }

    pub(super) fn settled_status(&self) -> std::result::Result<Status, IpcError> {
        let deadline = std::time::Instant::now() + SETTLE_TIMEOUT;
        loop {
            let status = self.refresh_status()?;
            let waiting = status.properties.iter().any(|(name, value)| {
                name != "iso" && value.as_ref().is_some_and(|v| checks::PLACEHOLDER_RAWS.contains(&v.raw))
            });
            let connected = status.connection == Connection::Connected;
            if !waiting || !connected || std::time::Instant::now() > deadline {
                return Ok(status);
            }
            std::thread::sleep(SETTLE_POLL);
        }
    }
}
