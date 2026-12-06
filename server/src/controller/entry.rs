//! 촬영 기록 한 줄의 모양. 파일(JSONL)과 화면이 같은 모양을 쓴다.
//!
//! 사용자 파이에는 옛 판(파이썬판)이 쓴 기록이 남아 있다. 그 줄도 읽혀야 다시 켜졌을 때 이어 찍는다 —
//! 덧붙은 칸 하나가 틀렸다고 줄을 통째로 버리지 않고 그 칸만 버린다.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::config::Config;
use crate::exposure_table::{Param, PerParam};
use crate::ramping::Reason;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Start,
    Stop,
    /// 컷마다 한 줄 — 그래프용
    Cut,
    Change,
    /// 보낸 값이 EXIF로 확인됨 — 화면에서는 바로 앞 change 줄에 붙는다
    Verified,
    NightLock,
    Nudge,
    Info,
    Warning,
    ExposureChangeFailed,
    SetRejected,
    SetFailed,
    ImageUnreadable,
    IntervalMismatch,
    OverheadExceeded,
    CameraError,
    Disconnected,
    MissedCut,
    Blurred,
    /// 이 판이 모르는 종류 (더 새 판이 쓴 기록)
    #[serde(other)]
    Other,
}

impl Kind {
    pub const WARNINGS: [Kind; 11] = [
        Kind::ExposureChangeFailed,
        Kind::SetRejected,
        Kind::SetFailed,
        Kind::ImageUnreadable,
        Kind::IntervalMismatch,
        Kind::OverheadExceeded,
        Kind::Warning,
        Kind::CameraError,
        Kind::Disconnected,
        Kind::MissedCut,
        Kind::Blurred,
    ];

    pub fn is_warning(self) -> bool {
        Kind::WARNINGS.contains(&self)
    }
}

/// 기록 한 줄.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub t: f64,
    #[serde(default)]
    pub cut: i64,
    pub kind: Kind,
    #[serde(default)]
    pub text: String,
    #[serde(flatten)]
    pub detail: Detail,
}

/// 종류마다 덧붙는 칸. 없는 칸은 파일에도 안 쓴다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    /// 같은 줄이 이어져 합친 횟수 (화면), 또는 못 찍은 컷 수 (missed_cut)
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub count: Option<i64>,
    /// change 줄에 붙는 확인 결과 (화면 전용)
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// 셔터를 누른 벽시계 시각 — 다시 켜지면 첫 장 차례를 여기서 잰다
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub pressed_at: Option<f64>,

    // 야간 고정
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub manual: Option<bool>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub released: Option<bool>,
    /// 기준 밝기를 옮긴 양
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub ev: Option<f64>,

    // 값 보내기
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub param: Option<Param>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub accepted: Option<bool>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub tries: Option<i64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<i64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub sent: Option<BTreeMap<Param, f64>>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub overhead_s: Option<f64>,

    // 시작 — 설정은 사람이 나중에 볼 자료다
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub config: Option<Config>,

    // 컷 (reference는 시작 줄에도 쓴다)
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub smoothed: Option<f64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub deviation: Option<f64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub reference: Option<f64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub reference_ramped: Option<f64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub positions: Option<PerParam<usize>>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub cuts_since_change: Option<u32>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub exposure: Option<PerParam<String>>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub night_lock: Option<bool>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub analysis_s: Option<f64>,
}

impl Detail {
    pub fn param(param: Param) -> Detail {
        Detail { param: Some(param), ..Detail::default() }
    }
}

/// 틀린 칸은 없는 칸으로 본다.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<Option<T>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}
