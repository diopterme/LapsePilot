//! 서비스 — 화면 버튼 가운데 데몬 통로를 오래 잡거나 기계를 건드리는 것: 테스트 촬영, 다시 연결, 전원, 프로그램 끄기, 사진.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;

use super::{CAPTURE_TIMEOUT, POWER_TIMEOUT, Result, Service, ServiceError, camera_message};
use crate::storage;

impl Service {
    pub fn test_capture(&self) -> Result<()> {
        self.refuse_while_shooting("테스트 촬영")?;
        if let Some(ctrl) = self.controller() {
            ctrl.on_capture_sent();
        }
        self.client
            .request("capture", json!({}), CAPTURE_TIMEOUT)
            .map_err(|exc| ServiceError(format!("셔터 누르기 실패: {exc}")))?;
        Ok(())
    }

    /// 데몬 통로를 오래 잡는 조작은 셔터 차례를 민다. 촬영 중 끊기면 워치독이 알아서 다시 붙인다.
    fn refuse_while_shooting(&self, what: &str) -> Result<()> {
        if self.running() {
            return Err(ServiceError(format!("촬영 중에는 {what}을 할 수 없습니다")));
        }
        Ok(())
    }

    pub fn reconnect(&self) -> Result<()> {
        self.refuse_while_shooting("다시 연결")?;
        let _recover = self.recover_lock.lock();
        self.reconnect_camera()
            .and_then(|()| self.refresh_status().map(|_| ()))
            .map_err(|exc| ServiceError(camera_message(&exc.to_string(), "다시 연결 실패")))
    }

    /// 컨트롤러 끄기 / 다시 켜기. 전원을 그냥 뽑으면 SD카드가 망가질 수 있다 (웹화면 계획 7장).
    pub fn power(&self, action: &str) -> Result<()> {
        // -n: 비밀번호를 묻지 말고 실패. 허락 설정은 deploy/lapsepilot.sudoers
        let command: &[&str] = match action {
            "shutdown" => &["sudo", "-n", "shutdown", "-h", "now"],
            "reboot" => &["sudo", "-n", "shutdown", "-r", "now"],
            _ => return Err(ServiceError(format!("모르는 전원 명령: {action}"))),
        };
        if !self.machine.is_raspberry_pi() {
            return Err(ServiceError("라즈베리파이에서만 됩니다".into()));
        }
        if self.running() {
            return Err(ServiceError("먼저 촬영을 멈추세요".into()));
        }
        let result =
            self.machine.run(command, POWER_TIMEOUT).map_err(|exc| ServiceError(format!("전원 명령 실패: {exc}")))?;
        if !result.status.success() {
            let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
            ::log::error!("power {action} failed: {stderr}");
            return Err(ServiceError(format!("컨트롤러에 끄기 허락 설정이 없습니다: {stderr}")));
        }
        ::log::warn!("power {action} requested from web");
        Ok(())
    }

    /// 내 컴퓨터에서 프로그램 끄기. 웹 서버가 멈추면 기동 쪽이 카메라 연결을 정리한다.
    pub fn quit(&self) -> Result<()> {
        if !self.lock().desktop {
            return Err(ServiceError("내 컴퓨터에서만 됩니다".into()));
        }
        self.exit_server()
    }

    /// 서버를 끝낸다. 파이에서는 systemd가 곧 다시 켠다 — 소니 SDK를 넣은 뒤 데몬을 바꿀 때.
    pub fn exit_server(&self) -> Result<()> {
        let Some(on_quit) = self.on_quit.get() else {
            return Err(ServiceError("끌 수 없는 상태입니다".into()));
        };
        let _start = self.start_lock.lock(); // 촬영 시작과 겹치지 않게
        if self.running() {
            return Err(ServiceError("먼저 촬영을 멈추세요".into()));
        }
        ::log::warn!("quit requested from web");
        on_quit();
        Ok(())
    }

    pub fn latest_images(&self) -> Vec<String> {
        let keep = self.config().jpg_keep.max(0) as usize;
        let paths = storage::latest_images(&self.save_dir, keep).unwrap_or_default();
        paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect()
    }

    pub fn image_path(&self, name: &str) -> Result<PathBuf> {
        // 목록에 있는 이름만 — 경로 조작 방지
        if !self.latest_images().iter().any(|n| n == name) {
            return Err(ServiceError("없는 사진입니다".into()));
        }
        Ok(self.save_dir.join(name))
    }

    /// 화면 칸용으로 줄인 사진. 못 줄이면(쓰는 중인 파일 등) None — 원본을 보낸다.
    pub fn small_image(&self, name: &str) -> Result<Option<Arc<[u8]>>> {
        let path = self.image_path(name)?;
        match storage::small_jpeg(&path) {
            Ok(data) => Ok(Some(data)),
            Err(exc) => {
                ::log::warn!("small image {name}: {exc}");
                Ok(None)
            }
        }
    }
}
