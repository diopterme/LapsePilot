//! 컷 루프 시험.

mod basic;
pub(crate) mod manual;
mod ramp;
mod resume;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{NaiveDate, NaiveDateTime};
use parking_lot::Mutex;
use serde_json::{Value, json};

use super::{Clock, Controller, Entry, Kind};
use crate::config::{Config, from_dict};
use crate::exposure_table::{Param, tests::a7r4_caps, tests::caps_of};
use crate::ipc_control::{Camera, IpcError};
use crate::ramping::Decision;
use crate::testkit;

/// 컨트롤러가 값을 보내는 상대. 보낸 것을 모은다.
#[derive(Default)]
pub(crate) struct FakeCamera {
    pub requests: Mutex<Vec<(String, Value)>>,
    pub rejects: bool,
    pub error: Option<String>,
}

impl FakeCamera {
    pub fn rejecting() -> Arc<Self> {
        Arc::new(FakeCamera { rejects: true, ..Default::default() })
    }

    pub fn failing(error: &str) -> Arc<Self> {
        Arc::new(FakeCamera { error: Some(error.into()), ..Default::default() })
    }

    pub fn sets(&self) -> Vec<Value> {
        self.requests.lock().iter().filter(|(cmd, _)| cmd == "set_property").map(|(_, a)| a.clone()).collect()
    }

    pub fn properties(&self) -> Vec<String> {
        self.sets().iter().map(|a| a["property"].as_str().unwrap_or_default().to_string()).collect()
    }
}

impl Camera for FakeCamera {
    fn request(&self, cmd: &str, args: Value, _timeout: std::time::Duration) -> Result<Value, IpcError> {
        self.requests.lock().push((cmd.to_string(), args));
        if let Some(error) = &self.error {
            return Err(IpcError::Command(error.clone()));
        }
        Ok(json!({"accepted": !self.rejects, "tries": 1, "elapsed_ms": 5}))
    }
}

/// 사진에 적을 EXIF. 기본은 iso 200, 셔터 1초, f/8.
#[derive(Clone, Copy, Default)]
pub(crate) struct Exif {
    pub iso: Option<f64>,
    pub shutter: Option<f64>,
    pub f_number: Option<f64>,
}

pub(crate) const EXIF: Exif = Exif { iso: Some(200.0), shutter: Some(1.0), f_number: Some(8.0) };

pub(crate) fn exif(iso: f64, shutter: f64, f_number: f64) -> Exif {
    Exif { iso: Some(iso), shutter: Some(shutter), f_number: Some(f_number) }
}

pub(crate) fn config(changes: Value) -> Config {
    from_dict(&changes).expect("시험 설정")
}

/// 기본 컷 루프 설정 (도착 간격 경고는 오버헤드 시험에서 본다 — USB로 둬서 안 걸리게).
pub(crate) fn usb() -> Config {
    config(json!({"shutter_max": 15.0, "trigger": "usb"}))
}

pub(crate) fn fixed(t: f64) -> Clock {
    Arc::new(move || t)
}

/// 시험이 손으로 돌리는 시계.
#[derive(Clone)]
pub(crate) struct Hands(Arc<Mutex<f64>>);

impl Hands {
    pub fn at(t: f64) -> Self {
        Hands(Arc::new(Mutex::new(t)))
    }

    pub fn set(&self, t: f64) {
        *self.0.lock() = t;
    }

    pub fn add(&self, dt: f64) {
        *self.0.lock() += dt;
    }

    pub fn clock(&self) -> Clock {
        let t = self.0.clone();
        Arc::new(move || *t.lock())
    }
}

/// 부를 때마다 다음 값을 주는 시계 (오버헤드 재기 시험).
pub(crate) fn sequence(values: &[f64]) -> Clock {
    let queue = Mutex::new(values.iter().copied().collect::<VecDeque<f64>>());
    Arc::new(move || queue.lock().pop_front().expect("시계 값이 모자람"))
}

pub(crate) fn local(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 9, day).and_then(|d| d.and_hms_opt(hour, minute, 0)).expect("날짜")
}

/// 컨트롤러 시계를 이 시각으로 둔다.
pub(crate) fn at(ctrl: &Controller, day: u32, hour: u32, minute: u32) {
    ctrl.lock().localtime = Arc::new(move || local(day, hour, minute));
}

/// 카메라 값 목록 (a7R4, 지금 값 = 1초 · f/8 · ISO 200) + 임시 폴더 + 가짜 컷.
pub(crate) struct Rig {
    pub dir: tempfile::TempDir,
    pub caps: Value,
    cuts: testkit::Cuts,
}

impl Rig {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("임시 폴더");
        let mut caps = a7r4_caps();
        for (param, natural) in [(Param::ShutterSpeed, 1.0), (Param::FNumber, 8.0), (Param::Iso, 200.0)] {
            let values = caps[param.name()]["values"].as_array().expect("값 목록").clone();
            let current =
                values.into_iter().find(|v| v[param.natural_key()].as_f64() == Some(natural)).expect("지금 값");
            caps[param.name()]["current"] = current;
        }
        let cuts = testkit::Cuts::new(&dir.path().join("images"));
        Rig { dir, caps, cuts }
    }

    pub fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    /// 시작하지 않은 컨트롤러.
    /// caps는 데몬이 보내는 그대로의 JSON — 시험이 값 목록을 고쳐 넣는다.
    pub fn bare(&self, config: Config, caps: &Value, camera: Arc<FakeCamera>, clock: Clock) -> Controller {
        Controller::with_clock(config, &caps_of(caps), camera, &self.data(), clock).expect("컨트롤러")
    }

    /// 만들고 바로 시작한다.
    pub fn ctrl(&self, camera: Arc<FakeCamera>, config: Config, clock: Clock) -> Controller {
        let ctrl = self.bare(config, &self.caps, camera, clock);
        ctrl.start(None).expect("시작");
        ctrl
    }

    pub fn usb(&self) -> (Controller, Arc<FakeCamera>) {
        let camera = Arc::new(FakeCamera::default());
        (self.ctrl(camera.clone(), usb(), fixed(1000.0)), camera)
    }

    pub fn cut(&self, ev: f64, exif: Exif) -> PathBuf {
        self.cuts.make(testkit::Cut {
            ev,
            iso: exif.iso,
            shutter: exif.shutter,
            f_number: exif.f_number,
            ..Default::default()
        })
    }

    pub fn cut_at(&self, ev: f64, exif: Exif, taken_at: &str) -> PathBuf {
        self.cuts.make(testkit::Cut {
            ev,
            iso: exif.iso,
            shutter: exif.shutter,
            f_number: exif.f_number,
            taken_at: Some(taken_at.into()),
            ..Default::default()
        })
    }

    /// 별 하늘 컷. blur는 흐린 정도 (0 = 또렷), None이면 단색.
    pub fn sky(&self, blur: Option<f64>) -> PathBuf {
        self.cuts.make(testkit::Cut { blur, ..Default::default() })
    }

    pub fn images(&self) -> PathBuf {
        self.dir.path().join("images")
    }
}

pub(crate) fn on(ctrl: &Controller, path: &Path) -> Option<Decision> {
    ctrl.on_image(path, false)
}

/// 기준을 잡고 어두워져 한 칸 옮길 때까지.
pub(crate) fn darken_until_move(ctrl: &Controller, rig: &Rig) -> Decision {
    let mut last = None;
    for ev in [0.0, -1.0, -1.0] {
        last = on(ctrl, &rig.cut(ev, EXIF));
    }
    last.expect("판단")
}

pub(crate) fn kinds(entries: &[Entry]) -> Vec<Kind> {
    entries.iter().map(|e| e.kind).collect()
}

pub(crate) fn last_warning_kind(ctrl: &Controller) -> Option<Kind> {
    kinds(&ctrl.warnings()).pop()
}

pub(crate) fn approx(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}
