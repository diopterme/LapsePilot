//! 데몬이 주고받는 모양 (daemon/src/command_handler.cpp, property_codec.cpp, camera_controller.cpp).
//!
//! 판이 다른 데몬이 칸을 빼거나 더 보내도 촬영은 돌아야 한다 — 없는 칸은 기본값, 모르는 칸은 버린다.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::exposure_table::{Param, PerParam};

/// 카메라 연결 상태. daemon_down·unknown은 서버가 붙인다 (데몬과 통로가 없을 때).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Connected,
    Connecting,
    Disconnected,
    Reconnecting,
    DaemonDown,
    #[default]
    #[serde(other)]
    Unknown,
}

/// 데몬이 풀어 준 속성 값 하나 (decodeValue). 노출 세 요소만 계산값 칸이 더 붙는다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PropValue {
    pub raw: i64,
    pub display: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_bulb: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds_shown: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds_true: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_valid: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub f: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_auto: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_extended: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iso: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ev: Option<f64>,
}

impl PropValue {
    /// 사람이 고르는 값 (한도·EXIF 비교): 셔터 표시값 초, F값, ISO.
    pub fn natural(&self, param: Param) -> Option<f64> {
        match param {
            Param::ShutterSpeed => self.seconds_shown,
            Param::FNumber => self.f,
            Param::Iso => self.iso,
        }
    }
}

/// get_status. 카메라가 안 알려준 속성은 null로 온다.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Status {
    pub connection: Connection,
    pub model: String,
    /// 서버가 붙이는 까닭 (데몬이 멈췄을 때 점검 화면에 띄운다)
    pub detail: Option<String>,
    pub properties: BTreeMap<String, Option<PropValue>>,
}

impl Status {
    pub fn prop(&self, name: &str) -> Option<&PropValue> {
        self.properties.get(name)?.as_ref()
    }

    /// 지금 노출 값 하나. 연결 직후처럼 0이면 모르는 것이다.
    pub fn current(&self, param: Param) -> Option<f64> {
        self.prop(param.name())?.natural(param).filter(|v| *v != 0.0)
    }
}

/// get_capabilities의 한 항목.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capability {
    pub current: Option<PropValue>,
    pub is_set_enabled: bool,
    pub values: Vec<PropValue>,
}

/// 노출 세 요소의 값 목록. 카메라가 안 준 항목은 None.
pub type Capabilities = PerParam<Option<Capability>>;

/// 고를 수 있는 값만 — 지금 값은 밤새 바뀌어 비교에 안 쓴다.
pub fn choosable(caps: &Capabilities) -> PerParam<Option<&[PropValue]>> {
    PerParam::from_fn(|p| caps[p].as_ref().map(|c| c.values.as_slice()))
}

/// set_property 보낼 칸.
#[derive(Debug, Clone, Serialize)]
pub struct SetProperty<'a> {
    pub property: &'a str,
    pub value: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_ms: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub verify: bool,
}

impl SetProperty<'_> {
    pub fn args(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("칸이 정해진 구조체는 언제나 JSON이 된다")
    }
}

/// set_property의 답. verified는 되읽기를 부탁했을 때만 온다.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SetReply {
    pub accepted: bool,
    pub tries: Option<i64>,
    pub elapsed_ms: Option<i64>,
    pub verified: bool,
}

/// dump_properties에서 서버가 쓰는 칸. 나머지는 사람이 볼 자료라 파일로 그대로 남긴다.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PropertyDump {
    /// 이 바디가 가진 점검 항목 이름
    pub supported: Vec<String>,
}

/// get_camera_time. 지원 안 하는 기종은 date_time이 없다.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CameraTime {
    pub date_time: Option<String>,
}

/// 데몬이 먼저 보내는 사건. 모르는 사건은 Other로 받아 버린다.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    NewImage {
        #[serde(default)]
        path: String,
        #[serde(default)]
        first_after_connect: bool,
    },
    Captured,
    Connected,
    Reconnected,
    Disconnected,
    Reconnecting,
    CameraError {
        #[serde(default)]
        code: String,
    },
    StorageFull,
    Warning {
        #[serde(default)]
        reason: String,
        #[serde(default)]
        detail: String,
    },
    /// 데몬이 아니라 수신 스레드가 낸다 — 통로가 끊겼다
    IpcClosed {
        #[serde(default)]
        generation: Option<u64>,
    },
    #[serde(other)]
    Other,
}
