//! 설정 저장/불러오기 (계획 Phase 4-5). JSON 한 파일.
//!
//! 시스템 경계라 읽을 때 검증한다. 파일이 깨졌어도 밤새 도는 프로그램은 떠야 하므로
//! 기본값으로 뜨고 경고를 돌려준다.

use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Invalid;
use crate::exposure_table::{Param, PerParam};
use crate::ramping::{RampConfig, Sensitivity};

const MAX_RAMP_EV: f64 = 10.0; // 일몰~완전한 밤이 10~14스톱. 그보다 큰 값은 잘못 넣은 것이다
const MIN_JPG_KEEP: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    /// 인터벌로미터
    External,
    /// 데몬 capture (계획 3.1장)
    #[default]
    Usb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExposureBy {
    /// 컨트롤러가 랩핑
    #[default]
    Controller,
    /// 카메라에 맡기고 컨트롤러는 손 안 댐 (촬영방식 검토 6-1장)
    Camera,
}

/// 칸 순서가 곧 화면·파일의 순서다. 읽을 때 없는 칸은 기본값 (검사는 from_map이 먼저 한다).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub trigger: Trigger,
    // trigger와 둘이 짝을 지어 촬영 방식 넷이 된다 — 화면에서는 넷 중 하나로 고른다
    pub exposure_by: ExposureBy,
    // 컨트롤러가 셔터를 누를 때 한 장이라도 못 찍으면 멈춘다. 빠진 장은 되살릴 수 없어 영상이 이미 망가졌다.
    // 끄면 다시 붙은 뒤 이어 찍는다 (연습 촬영용). 릴리즈가 누르면 카메라가 계속 찍으니 상관없다
    pub stop_on_missed: bool,
    pub interval_s: i64,    // 1초 단위. external이면 릴리즈에 적어둔 값
    pub planned_shots: i64, // 촬영 한도. 이 장수를 찍으면 멈춘다 (8시간 x 20초)
    pub fps: i64,           // 영상 초당 장수 — 촬영 길이를 영상 길이로 바꿀 때 쓴다
    pub sensitivity: Sensitivity,
    pub order: Vec<Param>,
    pub shutter_min: f64, // 표시값 초
    pub shutter_max: f64,
    pub f_min: f64,
    pub f_max: f64,
    pub iso_min: f64,
    pub iso_max: f64,
    pub overhead_s: f64, // 실측: 소니 SDK a7R4 2.74 (2026-09-17), gphoto2 a7R5 2~3초 (8" 셔터에 10초 간격은 빠지고 11초는 됨, 2026-12-06)
    // ponytail: 시작 전 밝기 점검의 목표. 계획서에 값이 없어 18% 회색(0 EV)으로 둠
    pub target_ev: f64,
    // 막대에 촬영 구간을 긋고 끝나는 시각을 셀 때만 쓴다. 이 시각에 저절로 시작하지는 않는다
    pub planned_start: String,
    pub night_lock_scheduled: bool,
    pub night_lock_start: String,
    pub night_lock_end: String,
    // 기준밝기 랩핑 (계획 7장 확장). 해질녘에 목표 밝기를 내려 영상이 천천히 어두워지게 한다.
    // 자정을 넘는 창은 "창 밖이 낮인지 밤인지"를 알 수 없어 막는다 — 해질녘 창은 넘을 일이 없다
    pub reference_ramp: bool,
    pub reference_ramp_start: String,
    pub reference_ramp_end: String,
    // 새벽 창: 밤새 지키던 값이 이 창에서 낮 값으로 돌아온다 (해뜨기 전까지 찍는 경우).
    // 기본 켜짐 — 끄면 자정에 값이 낮 쪽으로 툭 되돌아간다 (하루가 바뀌는 것을 시:분만으로는 모른다)
    pub reference_ramp_dawn: bool,
    pub reference_ramp_dawn_start: String,
    pub reference_ramp_dawn_end: String,
    pub reference_ramp_ev: f64, // 창 끝까지 갔을 때 기준이 움직이는 양. 음수 = 어두워짐
    // 간격 랩핑. 컨트롤러가 셔터를 누를 때(trigger=usb)만 먹는다 — 외부 릴리즈는 컨트롤러 말을 안 듣는다
    pub interval_ramp: bool,
    pub interval_ramp_start: String,
    pub interval_ramp_end: String,
    pub interval_ramp_dawn: bool,
    pub interval_ramp_dawn_start: String,
    pub interval_ramp_dawn_end: String,
    pub interval_ramp_to_s: i64, // 창 끝에서의 인터벌. 사이는 0.1초 단위로 채운다
    // 해질녘 추천 시간을 계산할 촬영지. 기본은 옥천군청 (남한 가운데). GPS 없이 손으로 고친다
    pub latitude: f64,
    pub longitude: f64,
    pub jpg_keep: i64,
}

impl Default for Config {
    fn default() -> Self {
        let hm = |text: &str| text.to_string();
        Config {
            trigger: Trigger::Usb,
            exposure_by: ExposureBy::Controller,
            stop_on_missed: true,
            interval_s: 20,
            planned_shots: 1440,
            fps: 30,
            sensitivity: Sensitivity::Normal,
            order: Param::ALL.to_vec(),
            shutter_min: 1.0 / 250.0,
            shutter_max: 15.0,
            f_min: 2.8,
            f_max: 8.0,
            iso_min: 100.0,
            iso_max: 6400.0,
            overhead_s: 3.0,
            target_ev: 0.0,
            planned_start: hm("19:00"),
            night_lock_scheduled: false,
            night_lock_start: hm("23:00"),
            night_lock_end: hm("03:30"),
            reference_ramp: false,
            reference_ramp_start: hm("18:30"),
            reference_ramp_end: hm("20:00"),
            reference_ramp_dawn: true,
            reference_ramp_dawn_start: hm("04:30"),
            reference_ramp_dawn_end: hm("06:00"),
            reference_ramp_ev: -2.0,
            interval_ramp: false,
            interval_ramp_start: hm("18:30"),
            interval_ramp_end: hm("20:00"),
            interval_ramp_dawn: true,
            interval_ramp_dawn_start: hm("04:30"),
            interval_ramp_dawn_end: hm("06:00"),
            interval_ramp_to_s: 30,
            latitude: 36.3064,
            longitude: 127.5714,
            jpg_keep: 20,
        }
    }
}

impl Config {
    /// 기본값 위에 주어진 칸을 얹고 검사한다. 모르는 칸은 버린다.
    pub fn from_map(changes: &Map<String, Value>) -> Result<Config, Invalid> {
        let mut merged = Config::default().to_map();
        for (key, value) in changes {
            if merged.contains_key(key) {
                merged.insert(key.clone(), value.clone());
            }
        }
        validate(&merged)?;
        serde_json::from_value(Value::Object(merged)).map_err(|exc| Invalid(format!("설정 값이 틀렸다: {exc}")))
    }

    pub fn to_map(&self) -> Map<String, Value> {
        match serde_json::to_value(self) {
            Ok(Value::Object(map)) => map,
            _ => unreachable!("Config는 언제나 JSON 객체가 된다"),
        }
    }

    /// 카메라가 노출을 쥔다 — 컨트롤러는 밝기를 재기만 하고 값을 안 보낸다.
    pub fn camera_exposure(&self) -> bool {
        self.exposure_by == ExposureBy::Camera
    }

    /// 시:분으로 도는 기능이 하나라도 켜졌나. 안 쓰면 컨트롤러 시계가 틀려도 상관없다.
    ///
    /// 카메라에 노출을 맡기면 야간 고정·기준밝기 랩핑은 돌지 않는다 (셔터만 컨트롤러가 누른다).
    pub fn uses_clock(&self) -> bool {
        if self.camera_exposure() {
            return self.interval_ramp;
        }
        self.night_lock_scheduled || self.reference_ramp || self.interval_ramp
    }

    /// 기준밝기 랩핑의 새벽 창. 안 쓰면 None.
    pub fn reference_dawn(&self) -> Option<(&str, &str)> {
        self.reference_ramp_dawn.then_some((&self.reference_ramp_dawn_start, &self.reference_ramp_dawn_end))
    }

    /// 간격 랩핑의 새벽 창. 안 쓰면 None.
    pub fn interval_dawn(&self) -> Option<(&str, &str)> {
        self.interval_ramp_dawn.then_some((&self.interval_ramp_dawn_start, &self.interval_ramp_dawn_end))
    }

    pub fn ramp_config(&self) -> RampConfig {
        RampConfig::new(self.order.clone(), self.sensitivity).expect("Config가 순서를 이미 검사했다")
    }

    pub fn limits(&self) -> PerParam<(f64, f64)> {
        PerParam {
            shutter_speed: (self.shutter_min, self.shutter_max),
            f_number: (self.f_min, self.f_max),
            iso: (self.iso_min, self.iso_max),
        }
    }
}

const INT_FIELDS: [&str; 4] = ["interval_s", "planned_shots", "fps", "interval_ramp_to_s"];
const POSITIVE_FIELDS: [&str; 7] = ["shutter_min", "shutter_max", "f_min", "f_max", "iso_min", "iso_max", "overhead_s"];
const BOOL_FIELDS: [&str; 6] = [
    "stop_on_missed",
    "night_lock_scheduled",
    "reference_ramp",
    "reference_ramp_dawn",
    "interval_ramp",
    "interval_ramp_dawn",
];
const TIME_FIELDS: [&str; 11] = [
    "planned_start",
    "night_lock_start",
    "night_lock_end",
    "reference_ramp_start",
    "reference_ramp_end",
    "interval_ramp_start",
    "interval_ramp_end",
    "reference_ramp_dawn_start",
    "reference_ramp_dawn_end",
    "interval_ramp_dawn_start",
    "interval_ramp_dawn_end",
];

fn fail<T>(text: String) -> Result<T, Invalid> {
    Err(Invalid(text))
}

/// 정수 (참/거짓은 아님). serde처럼 20.0은 정수로 안 친다.
fn as_int(value: &Value) -> Option<i64> {
    value.as_i64()
}

/// 숫자 (참/거짓은 아님).
fn as_number(value: &Value) -> Option<f64> {
    value.as_f64()
}

fn is_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' || !bytes.iter().enumerate().all(|(i, b)| i == 2 || b.is_ascii_digit()) {
        return false;
    }
    let hour = (bytes[0] - b'0') * 10 + (bytes[1] - b'0');
    hour <= 23 && bytes[3] <= b'5'
}

/// 처음 걸린 칸 하나만 알린다. 글은 화면에 그대로 뜬다.
fn validate(m: &Map<String, Value>) -> Result<(), Invalid> {
    let get = |name: &str| m.get(name).unwrap_or(&Value::Null);
    let text = |name: &str| get(name).as_str().unwrap_or_default();

    if !matches!(text("trigger"), "external" | "usb") {
        return fail(format!("trigger는 external 또는 usb: {}", get("trigger")));
    }
    if !matches!(text("exposure_by"), "controller" | "camera") {
        return fail(format!("exposure_by는 controller 또는 camera: {}", get("exposure_by")));
    }
    for name in INT_FIELDS {
        if as_int(get(name)).is_none_or(|v| v < 1) {
            return fail(format!("{name}는 1 이상 정수: {}", get(name)));
        }
    }
    for name in POSITIVE_FIELDS {
        if as_number(get(name)).is_none_or(|v| v <= 0.0) {
            return fail(format!("{name}는 0보다 큰 숫자: {}", get(name)));
        }
    }
    for (low, high) in [("shutter_min", "shutter_max"), ("f_min", "f_max"), ("iso_min", "iso_max")] {
        if as_number(get(low)) > as_number(get(high)) {
            return fail(format!("{low}가 {high}보다 크다"));
        }
    }
    for name in BOOL_FIELDS {
        if !get(name).is_boolean() {
            return fail(format!("{name}는 true 또는 false: {}", get(name)));
        }
    }
    for name in TIME_FIELDS {
        if !get(name).as_str().is_some_and(is_time) {
            return fail(format!("{name}는 HH:MM: {}", get(name)));
        }
    }
    for (label, name) in [("기준밝기", "reference_ramp"), ("간격", "interval_ramp")] {
        check_windows(m, label, name)?;
    }
    if get("interval_ramp") == &Value::Bool(true) && text("trigger") != "usb" {
        return fail("간격 랩핑은 컨트롤러가 셔터를 누를 때만 됩니다 — 셔터 누르는 방법을 USB로 바꾸세요".into());
    }
    for name in ["reference_ramp_ev", "target_ev"] {
        if as_number(get(name)).is_none_or(|v| v.abs() > MAX_RAMP_EV) {
            return fail(format!("{name}는 -{MAX_RAMP_EV}~+{MAX_RAMP_EV} 사이: {}", get(name)));
        }
    }
    for (name, limit) in [("latitude", 90.0), ("longitude", 180.0)] {
        if as_number(get(name)).is_none_or(|v| f64::abs(v) > limit) {
            return fail(format!("{name}는 -{limit}~+{limit} 사이: {}", get(name)));
        }
    }
    if as_int(get("jpg_keep")).is_none_or(|v| v < MIN_JPG_KEEP) {
        return fail(format!("jpg_keep는 {MIN_JPG_KEEP} 이상 (분석에 최대 5장을 쓴다)"));
    }
    check_ramp(get("order"), get("sensitivity"))
}

/// 저녁 창과 새벽 창. 같은 하루 안에서 새벽이 먼저 끝나고 저녁이 나중에 시작해야
/// "창 밖"이 낮인지 밤인지 헷갈리지 않는다.
fn check_windows(m: &Map<String, Value>, label: &str, name: &str) -> Result<(), Invalid> {
    let text = |suffix: &str| m.get(&format!("{name}{suffix}")).and_then(Value::as_str).unwrap_or_default();
    let (dusk_start, dusk_end) = (text("_start"), text("_end"));
    let (dawn_start, dawn_end) = (text("_dawn_start"), text("_dawn_end"));
    if dusk_start >= dusk_end {
        return fail(format!("{label} 랩핑 저녁 창은 시작이 끝보다 빨라야 한다 (자정을 넘을 수 없다)"));
    }
    if dawn_start >= dawn_end {
        return fail(format!("{label} 랩핑 새벽 창은 시작이 끝보다 빨라야 한다 (자정을 넘을 수 없다)"));
    }
    let dawn_on = m.get(&format!("{name}_dawn")) == Some(&Value::Bool(true));
    if dawn_on && dawn_end > dusk_start {
        return fail(format!(
            "{label} 랩핑 새벽 창은 저녁 창보다 먼저 끝나야 한다 (새벽 {dawn_start}~{dawn_end}, 저녁 {dusk_start}~{dusk_end})"
        ));
    }
    Ok(())
}

/// 순서·민감도 검증. 순서 칸은 이름 목록이어야 한다.
fn check_ramp(order: &Value, sensitivity: &Value) -> Result<(), Invalid> {
    let Value::Array(names) = order else {
        return fail(format!("조정 순서는 이름 목록이어야 한다: {order}"));
    };
    if names.is_empty() {
        return fail("조정 순서가 비었다".into());
    }
    let unknown: Vec<Value> =
        names.iter().filter(|n| n.as_str().and_then(Param::from_name).is_none()).cloned().collect();
    if !unknown.is_empty() {
        return fail(format!("모르는 항목: {}", Value::Array(unknown)));
    }
    let params: Vec<Param> = names.iter().filter_map(|n| n.as_str().and_then(Param::from_name)).collect();
    let valid = sensitivity.as_str().is_some_and(|s| Sensitivity::NAMES.contains(&s));
    if !valid {
        // RampConfig가 순서를 먼저 본다 — 둘 다 틀리면 순서 글이 뜬다
        RampConfig::new(params, Sensitivity::Normal)?;
        return fail(format!("민감도는 {} 중 하나: {sensitivity}", Sensitivity::NAMES.join("·")));
    }
    RampConfig::new(params, Sensitivity::Normal).map(|_| ())
}

pub fn from_dict(data: &Value) -> Result<Config, Invalid> {
    match data {
        Value::Object(map) => Config::from_map(map),
        _ => fail("설정은 JSON 객체여야 한다".into()),
    }
}

/// 틀린 칸만 버리고 나머지는 살린다. 버린 칸 이름도 돌려준다.
///
/// 한 칸 때문에 전부 기본값이 되면 촬영 방법(trigger)까지 external로 돌아가, 다시 켠 뒤
/// 화면은 "촬영 중"인데 아무도 셔터를 안 누른다.
/// 칸끼리 얽힌 규칙(간격 랩핑은 trigger=usb일 때만)이 있어 한 칸씩 넣어 보며 되는 것만 남긴다.
pub fn recover(data: &Map<String, Value>) -> (Config, Vec<String>) {
    let known = Config::default().to_map();
    let mut good = Map::new();
    let mut pending: Vec<(String, Value)> =
        data.iter().filter(|(k, _)| known.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    loop {
        let before = pending.len();
        pending.retain(|(name, value)| {
            let mut trial = good.clone();
            trial.insert(name.clone(), value.clone());
            if Config::from_map(&trial).is_err() {
                return true;
            }
            good = trial;
            false
        });
        if pending.is_empty() || pending.len() == before {
            break;
        }
    }
    let config = Config::from_map(&good).expect("하나씩 넣어 본 칸만 남았다");
    let mut dropped: Vec<String> = pending.into_iter().map(|(name, _)| name).collect();
    dropped.sort();
    (config, dropped)
}

/// 사람이 나중에 볼 수 있게 남긴다. 곧 설정을 저장하면 원본은 덮어써진다.
fn keep_broken(path: &Path) {
    let mut bad = path.as_os_str().to_owned();
    bad.push(".bad");
    if let Err(exc) = fs::copy(path, &bad) {
        log::warn!("cannot keep {}: {exc}", path.display());
    }
}

pub fn load_with_warning(path: &Path) -> (Config, Option<String>) {
    if !path.exists() {
        return (Config::default(), None);
    }
    let parsed = fs::read_to_string(path)
        .map_err(|exc| exc.to_string())
        .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|exc| exc.to_string()));
    let data = match parsed {
        Ok(data) => data,
        Err(exc) => {
            keep_broken(path);
            return (
                Config::default(),
                Some(format!("설정 파일을 못 읽어 기본값으로 시작함 ({}): {exc}", path.display())),
            );
        }
    };
    let Value::Object(data) = data else {
        keep_broken(path);
        return (
            Config::default(),
            Some(format!("설정 파일이 JSON 객체가 아니라 기본값으로 시작함 ({})", path.display())),
        );
    };
    let (config, dropped) = recover(&data);
    if dropped.is_empty() {
        return (config, None);
    }
    keep_broken(path);
    let bad: Vec<String> = dropped.iter().map(|name| format!("{name}={}", data[name])).collect();
    (config, Some(format!("설정에서 값이 틀린 칸은 기본값으로 바꿨음: {}", bad.join(", "))))
}

pub fn save(path: &Path, config: &Config) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let mut file = fs::File::create(&tmp)?;
    serde_json::to_writer_pretty(&mut file, config)?;
    file.flush()?;
    file.sync_all()?; // 정전 대비 — 바꿔치기 전에 내용이 디스크에 닿아야 한다
    fs::rename(&tmp, path) // 쓰다가 꺼져도 파일이 반쪽이 되지 않게
}

#[cfg(test)]
mod tests;
