//! 서비스 — 화면에 주는 상태와 촬영 전 점검.

use super::{DAEMON_STUCK_TEXT, Service};
use crate::checks;
use crate::config::Trigger;
use crate::ipc_control::{Connection, IpcError, Status};
use crate::state::{Screen, State, build_state};
use crate::system::lan_ip;
use crate::verdict::verdict;

impl Service {
    pub fn state(&self, have_history: Option<&str>) -> Screen {
        let system = self.system.snapshot();
        let (base, controller) = {
            let state = self.lock();
            let base = State {
                camera: state.camera_status.clone(),
                notices: state.notices.clone(),
                time_sync: state.time_sync.clone(),
                config: state.config.clone(),
                usb_warning: checks::USB_WARNING.into(),
                system,
                uses_clock: state.config.uses_clock(),
                desktop: state.desktop,
                lan_ip: if state.desktop { lan_ip() } else { None },
                ..State::default()
            };
            (base, state.controller.clone())
        };
        let mut state = match controller {
            Some(ctrl) => {
                let own = build_state(&ctrl);
                State {
                    running: own.running,
                    resumed: own.resumed,
                    next_action: own.next_action,
                    shooting: own.shooting,
                    history: own.history,
                    ..base
                }
            }
            None => State {
                next_action: "카메라 연결 기다리는 중".into(), history: Some(Default::default()), ..base
            },
        };
        let judged = verdict(&state);
        let tag = state.shooting.as_ref().map(|s| s.history.as_str());
        if have_history.is_some() && tag == have_history {
            state.history = None;
        }
        Screen { state, verdict: judged }
    }

    pub fn run_checks(&self) -> checks::Report {
        let status = match self.settled_status() {
            Ok(status) => status,
            Err(exc @ IpcError::CameraSearching) => {
                Status { connection: Connection::Connecting, detail: Some(exc.to_string()), ..Status::default() }
            }
            Err(exc) => {
                ::log::warn!("check status: {exc}");
                Status {
                    connection: Connection::DaemonDown,
                    detail: Some(DAEMON_STUCK_TEXT.into()),
                    ..Status::default()
                }
            }
        };
        let (config, caps, synced, tz_match, supported) = {
            let state = self.lock();
            (
                state.config.clone(),
                state.capabilities.clone(),
                state.time_sync.synced,
                state.time_sync.tz_match,
                state.supported_props.clone(),
            )
        };
        let system = self.system.snapshot();
        let items =
            checks::evaluate(&status, &config, caps.as_ref(), synced, Some(&system), tz_match, supported.as_ref());
        let usb = if config.trigger == Trigger::Usb { checks::USB_WARNING } else { "" };
        checks::Report { items, note: checks::NOTE, usb_warning: usb }
    }
}
