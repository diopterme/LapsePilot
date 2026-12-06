//! 화면에 주는 상태의 모양 (`/api/state`). web/js가 이 이름 그대로 읽는다.

use serde::{Deserialize, Serialize};

use crate::config::{Config, ExposureBy, Trigger};
use crate::controller::{Entry, LastImage, Verify};
use crate::exposure_table::{Param, PerParam};
use crate::ipc_control::{Connection, Status};
use crate::system::Snapshot;
use crate::timesync::TimeSync;
use crate::verdict::Verdict;

/// 카메라 칸 — 연결과 판정에 쓰는 속성 몇 개의 표시값.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraStatus {
    pub connection: Connection,
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub priority_key_settings: Option<String>,
    pub battery_remain: Option<String>,
    pub exposure_program_mode: Option<String>,
    pub media_slot1_remaining_number: Option<String>,
    pub media_slot2_remaining_number: Option<String>,
    pub overheating_state: Option<String>,
}

impl CameraStatus {
    pub fn of(status: &Status) -> CameraStatus {
        let display = |name: &str| status.prop(name).map(|p| p.display.clone());
        CameraStatus {
            connection: status.connection,
            model: Some(status.model.clone()),
            detail: None,
            priority_key_settings: display("priority_key_settings"),
            battery_remain: display("battery_remain"),
            exposure_program_mode: display("exposure_program_mode"),
            media_slot1_remaining_number: display("media_slot1_remaining_number"),
            media_slot2_remaining_number: display("media_slot2_remaining_number"),
            overheating_state: display("overheating_state"),
        }
    }

    pub fn only(connection: Connection, detail: Option<String>) -> CameraStatus {
        CameraStatus { connection, detail, ..CameraStatus::default() }
    }

    /// 카드 남은 장수 표시값들 (슬롯 순서).
    pub fn card_slots(&self) -> [Option<&str>; 2] {
        [self.media_slot1_remaining_number.as_deref(), self.media_slot2_remaining_number.as_deref()]
    }
}

/// 노출 칸 하나. 카메라가 노출을 쥐면 사다리 위치가 없다 (index·count가 null, min·max 없음).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExposureCell {
    pub index: Option<usize>,
    pub count: Option<usize>,
    pub display: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<String>,
}

/// 밝기를 따라가야 하는 쪽 끝에 닿은 항목.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub blocked: Vec<Param>,
    pub all: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntervalRamp {
    pub on: bool,
    pub start: String,
    pub end: String,
    pub dawn: bool,
    pub dawn_start: String,
    pub dawn_end: String,
    pub from_s: i64,
    pub to_s: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReferenceRamp {
    pub on: bool,
    pub start: String,
    pub end: String,
    pub ev: f64,
    pub dawn: bool,
    pub dawn_start: String,
    pub dawn_end: String,
    pub offset_ev: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NightLock {
    pub manual: bool,
    pub scheduled: bool,
    pub start: String,
    pub end: String,
    pub active: bool,
    pub released: bool,
}

/// 그래프 점 하나. reference는 랩핑이 옮긴 목표 (없으면 첫 컷 기준).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphPoint {
    pub cut: i64,
    pub t: f64,
    pub brightness: Option<f64>,
    pub smoothed: Option<f64>,
    pub reference: Option<f64>,
}

/// 컨트롤러가 있을 때만 있는 칸.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shooting {
    pub exposure_by: ExposureBy,
    pub missed_cuts: i64,
    /// 초점·렌즈 이슬·구름 — 화면이 흐려졌다
    pub blurred: bool,
    pub started_at: Option<f64>,
    /// 다시 켜지면 last_image가 비어 있다 — 기록에서 되살린 값
    pub last_cut_at: Option<f64>,
    pub now: f64,
    pub cut: i64,
    pub trigger: Trigger,
    pub interval_s: f64,
    pub interval_ramp: IntervalRamp,
    pub measured_interval_s: Option<f64>,
    pub last_cut_s: Option<f64>,
    pub next_cut_in_s: Option<f64>,
    pub planned_shots: i64,
    pub exposure: PerParam<ExposureCell>,
    pub order: Vec<Param>,
    pub reference: Option<f64>,
    pub deviation: Option<f64>,
    pub threshold: f64,
    pub night_lock: NightLock,
    pub reference_ramp: ReferenceRamp,
    pub reference_nudge_ev: f64,
    pub last_image: Option<LastImage>,
    pub last_verify: Option<Verify>,
    pub limits: Limits,
    /// 그래프·기록 판 번호 — 화면이 같은 판이면 서버가 그래프·기록을 뺀다
    pub history: String,
}

/// 판 번호가 같으면 통째로 빼고 보내는 칸.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub graph: Vec<GraphPoint>,
    pub log: Vec<Entry>,
    pub warnings: Vec<Entry>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub running: bool,
    /// 지난 촬영을 이어받았다 — 화면 맨 위에 알린다
    pub resumed: bool,
    pub next_action: String,
    pub camera: CameraStatus,
    #[serde(flatten)]
    pub shooting: Option<Shooting>,
    #[serde(flatten)]
    pub history: Option<History>,
    pub notices: Vec<String>,
    pub time_sync: TimeSync,
    pub config: Config,
    pub usb_warning: String,
    pub system: Snapshot,
    pub uses_clock: bool,
    pub desktop: bool,
    pub lan_ip: Option<String>,
}

/// 화면이 받는 상태 — 맨 위 판정까지.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Screen {
    #[serde(flatten)]
    pub state: State,
    pub verdict: Verdict,
}
