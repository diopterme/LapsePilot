//! 서비스 — 촬영 시계 (USB로 셔터를 누를 때). 못 누른 컷은 촬영 실패로 남긴다.

use std::sync::Arc;

use serde_json::json;

use super::{CAPTURE_TIMEOUT, Service};
use crate::capture_clock::CaptureClock;
use crate::config::Trigger;
use crate::controller::{Controller, Kind};

impl Service {
    pub(crate) fn start_capture_clock(&self, resume_in_s: Option<f64>) {
        let Some(ctrl) = self.controller() else { return };
        if self.config().trigger != Trigger::Usb {
            return;
        }
        let (interval_ctrl, fire_ctrl, client) = (ctrl.clone(), ctrl.clone(), self.client.clone());
        let (fire_me, skip_me, error_me) = (self.me.clone(), self.me.clone(), self.me.clone());
        let (skip_ctrl, error_ctrl) = (ctrl.clone(), ctrl.clone());
        // 컨트롤러가 누르는 방식에서는 못 누른 컷이 곧 영상의 구멍이다 — 경고가 아니라 촬영 실패로 남긴다
        let clock = Arc::new(CaptureClock::new(
            Box::new(move || interval_ctrl.current_interval()),
            Box::new(move || {
                if fire_ctrl.on_capture_sent()
                    && let Some(service) = fire_me.upgrade()
                {
                    service.on_missed(&fire_ctrl, 1, "카메라가 셔터 누름을 무시함 (사진이 안 옴)");
                    if !fire_ctrl.running() {
                        return Ok(()); // 빠져서 멈췄다 — 더 누르지 않는다
                    }
                }
                client.request("capture", json!({}), CAPTURE_TIMEOUT).map(|_| ()).map_err(|exc| {
                    fire_ctrl.on_capture_failed();
                    exc.to_string()
                })
            }),
            Some(Box::new(move |n| {
                if let Some(service) = skip_me.upgrade() {
                    service.on_missed(&skip_ctrl, n as i64, "촬영이 밀려 칸을 건너뜀");
                }
            })),
            Some(Box::new(move |exc| {
                if let Some(service) = error_me.upgrade() {
                    service.on_missed(&error_ctrl, 1, &format!("셔터 누르기 실패: {exc}"));
                }
            })),
            resume_in_s,
        ));
        // "촬영 중인가"를 보고 시계를 넣는 일은 상태 잠금 하나 안에서 — 멈추기도 같은 잠금 안에서 시계를 뺀다.
        // 그래야 [멈춤]과 설정 저장·시작이 겹쳐도 멈춘 뒤에 시계가 살아나거나 둘이 되지 않는다.
        // 켜기 전에 넣는다 — 첫 컷이 바로 실패하면 시계 스레드가 멈추기를 부르는데, 그때 꺼낼 시계가 있어야 한다
        let old = {
            let mut state = self.lock();
            if !ctrl.running() {
                return;
            }
            state.capture_clock.replace(clock.clone())
        };
        if let Some(old) = old {
            old.stop();
        }
        let seconds = Arc::downgrade(&clock);
        ctrl.set_next_capture_in(Arc::new(move || seconds.upgrade().and_then(|c| c.seconds_to_next())));
        clock.start();
    }

    pub(crate) fn on_missed(&self, ctrl: &Controller, count: i64, reason: &str) {
        ctrl.note_missed(count, reason);
        if self.config().stop_on_missed {
            let text =
                format!("사진이 빠져 촬영을 멈춤 ({}컷까지 찍음) — 영상에 구멍이 나 이어 찍어도 못 씁니다", ctrl.cut());
            ctrl.note(Kind::Warning, &text);
            if let Err(exc) = self.stop_shooting() {
                ::log::error!("stop after missed cut: {exc}");
            }
        }
    }

    pub(crate) fn stop_capture_clock(&self) {
        let (ctrl, clock) = {
            let mut state = self.lock();
            (state.controller.clone(), state.capture_clock.take())
        };
        if let Some(ctrl) = ctrl {
            ctrl.set_next_capture_in(Arc::new(|| None));
        }
        if let Some(clock) = clock {
            clock.stop();
        }
    }
}
