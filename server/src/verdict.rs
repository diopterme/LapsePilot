//! 모니터 맨 위 한 줄 판정 — 정상 / 주의 / 문제 (웹화면 계획 4장 "판정 기준").
//!
//! 새벽에 폰을 열고 3초 안에 알아야 한다. 화면은 이 결과를 그대로 띄우기만 한다.
//! 촬영 전에는 카메라를 안 본다 (점검 화면이 본다). 컨트롤러는 언제나 본다.

use serde::{Deserialize, Serialize};

use crate::checks::PLACEHOLDER_RAWS;
use crate::config::Trigger;
use crate::ipc_control::Connection;
use crate::overhead::INTERVAL_TOLERANCE_S;
use crate::state::{CameraStatus, Shooting, State};
use crate::system::{DISK_BAD_BYTES, DISK_WARN_BYTES, Snapshot, TEMP_BAD_C, TEMP_WARN_C};

pub const BATTERY_WARN_PERCENT: i64 = 20;
pub const BATTERY_BAD_PERCENT: i64 = 10;
// 사진이 끊겼다고 볼 때까지 기다리는 배수 (간격 x 배수 + 마지막 셔터).
// 추측한 값이라 실기에서 맞춘다 — 릴리즈 간격은 컨트롤러가 정확히 모른다
pub const STALE_WARN_FACTOR: f64 = 2.0;
pub const STALE_BAD_FACTOR: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    /// 촬영 전
    Idle,
    Warn,
    Bad,
}

/// 화면에서 눌렀을 때 데려갈 곳.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Camera,
    Exposure,
    Check,
    Controller,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub level: Level,
    pub text: String,
    #[serde(rename = "where")]
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub level: Level,
    pub reasons: Vec<Finding>,
}

fn reason(level: Level, text: impl Into<String>, place: Place) -> Finding {
    Finding { level, text: text.into(), place }
}

/// 카메라 표시값(글자) -> 숫자. 연결 직후 자리표시자는 버린다.
fn display_number(value: Option<&str>) -> Option<i64> {
    let number = value?.trim().parse::<i64>().ok()?;
    (!PLACEHOLDER_RAWS.contains(&number)).then_some(number)
}

fn connection_reasons(camera: &CameraStatus) -> Result<Vec<Finding>, Vec<Finding>> {
    match camera.connection {
        Connection::Disconnected => Err(vec![reason(Level::Bad, "카메라 연결 끊김", Place::Camera)]),
        Connection::DaemonDown => Err(vec![reason(Level::Bad, "카메라 프로그램(데몬)이 멈춤", Place::Camera)]),
        Connection::Reconnecting => Ok(vec![reason(Level::Warn, "카메라 다시 연결하는 중", Place::Camera)]),
        Connection::Connected => Ok(Vec::new()),
        Connection::Connecting | Connection::Unknown => {
            Ok(vec![reason(Level::Warn, "카메라 상태를 모름", Place::Camera)])
        }
    }
}

fn camera_reasons(state: &State, shooting: &Shooting) -> Vec<Finding> {
    let camera = &state.camera;
    let mut reasons = match connection_reasons(camera) {
        Ok(reasons) => reasons,
        Err(stop) => return stop,
    };
    if camera.priority_key_settings.as_deref().is_some_and(|p| p != "PC") {
        reasons.push(reason(Level::Bad, "카메라가 PC 조정을 안 받고 있음 (PC 우선 풀림)", Place::Camera));
    }
    match display_number(camera.battery_remain.as_deref()) {
        Some(b) if b <= BATTERY_BAD_PERCENT => {
            reasons.push(reason(Level::Bad, format!("카메라 배터리 {b}%"), Place::Camera))
        }
        Some(b) if b <= BATTERY_WARN_PERCENT => {
            reasons.push(reason(Level::Warn, format!("카메라 배터리 {b}%"), Place::Camera))
        }
        _ => {}
    }
    // 카메라는 몇 도인지 안 준다. 과열이면 곧 스스로 꺼진다
    match camera.overheating_state.as_deref() {
        Some("OVERHEATING") => reasons.push(reason(Level::Bad, "카메라 과열 — 곧 스스로 꺼집니다", Place::Camera)),
        Some("PRE") => {
            reasons.push(reason(Level::Warn, "카메라가 뜨거워지는 중 — 더 뜨거우면 꺼집니다", Place::Camera))
        }
        _ => {}
    }
    reasons.extend(card_reasons(state, shooting));
    reasons
}

fn card_reasons(state: &State, shooting: &Shooting) -> Vec<Finding> {
    // 카드를 2번 슬롯에 넣으면 1번은 0장이다 — 둘 중 많은 쪽을 본다
    let remaining = state.camera.card_slots().into_iter().filter_map(display_number).max();
    let planned = Some(state.config.planned_shots).filter(|p| *p != 0);
    match (remaining, planned) {
        (Some(0), _) => vec![reason(Level::Bad, "카드가 가득 참", Place::Camera)],
        (Some(remaining), Some(planned)) => {
            let left = planned - shooting.cut;
            if remaining < left {
                let text = format!("카드 남은 {remaining}장 — 앞으로 {left}장 찍을 예정");
                return vec![reason(Level::Warn, text, Place::Camera)];
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// 영상에 구멍이 났나. 컨트롤러가 셔터를 누를 때만 따진다.
///
/// 한 컷이라도 빠지면 그 타임랩스는 못 쓴다 — 밤이 끝난 뒤에 알면 늦으므로 바로 크게 알린다.
/// 릴리즈로 찍을 때는 컨트롤러가 끊겨도 릴리즈가 계속 찍으므로 구멍이 안 난다.
fn gap_reasons(state: &State, shooting: &Shooting) -> Vec<Finding> {
    if shooting.trigger != Trigger::Usb {
        return Vec::new();
    }
    let missed = shooting.missed_cuts;
    if missed != 0 {
        return vec![reason(Level::Bad, format!("{missed}컷을 못 찍었습니다 — 영상에 구멍이 났습니다"), Place::Camera)];
    }
    if state.resumed {
        return vec![reason(Level::Warn, "다시 켜져 이어 찍는 중", Place::Camera)];
    }
    Vec::new()
}

/// 사진이 끊겼나. USB가 살아 있어도 릴리즈 배터리·카드·카메라 쪽에서 끊길 수 있다.
///
/// 시작한 시각도 같이 본다 — 안 그러면 몇 시간 전 시험 사진 때문에 시작하자마자 빨개진다.
fn stalled_reasons(shooting: &Shooting) -> Vec<Finding> {
    let image = shooting.last_image.as_ref();
    let latest = [shooting.started_at, image.map(|i| i.t), shooting.last_cut_at].into_iter().flatten().reduce(f64::max);
    let (now, interval) = (shooting.now, shooting.interval_s);
    let Some(latest) = latest else {
        return Vec::new();
    };
    if interval == 0.0 {
        return Vec::new();
    }
    let quiet = now - latest;
    // 마지막 사진에 적힌 셔터. 카메라가 노출을 쥐면 이게 유일한 단서다
    let shutter = image.and_then(|i| i.exposure.shutter_speed).unwrap_or(0.0);
    if quiet > interval * STALE_BAD_FACTOR + shutter {
        let text = format!("사진이 {:.0}분째 안 옵니다 — 촬영이 멈춘 것 같습니다", quiet / 60.0);
        return vec![reason(Level::Bad, text, Place::Camera)];
    }
    if quiet > interval * STALE_WARN_FACTOR + shutter {
        let text = format!("사진이 {quiet:.0}초째 안 옵니다 (간격 {interval}초)");
        return vec![reason(Level::Warn, text, Place::Camera)];
    }
    Vec::new()
}

fn timing_reasons(shooting: &Shooting) -> Vec<Finding> {
    let mut reasons = Vec::new();
    let interval = shooting.interval_s;
    if let Some(cut_s) = shooting.last_cut_s
        && cut_s > interval
    {
        let text = format!("컷 하나에 {cut_s:.1}초 — 인터벌 {interval}초를 넘어 컷이 밀림");
        reasons.push(reason(Level::Bad, text, Place::Camera));
    }
    if let Some(measured) = shooting.measured_interval_s
        && measured > interval + INTERVAL_TOLERANCE_S
    {
        let text = format!("컷 간격 {measured:.0}초 — 설정 {interval}초보다 밀림");
        reasons.push(reason(Level::Warn, text, Place::Camera));
    }
    reasons
}

fn shooting_reasons(state: &State, shooting: &Shooting) -> Vec<Finding> {
    let mut reasons = gap_reasons(state, shooting);
    reasons.extend(stalled_reasons(shooting));
    // 사고는 셋인데 사진만 보고는 못 가린다 — 셋 다 밤샘 촬영을 망치므로 함께 알린다
    if shooting.blurred {
        reasons.push(reason(Level::Warn, "화면이 흐려졌습니다 — 초점·렌즈 이슬·구름을 확인하세요", Place::Camera));
    }
    if shooting.last_verify.as_ref().is_some_and(|v| v.ok == Some(false)) {
        reasons.push(reason(Level::Bad, "노출 변경이 카메라에 안 먹음 (EXIF 불일치)", Place::Camera));
    }
    // 셔터가 끝에 닿으면 다음은 조리개가 받는다 — 순서 전부 막혔을 때만 알린다
    if shooting.limits.all {
        reasons.push(reason(Level::Bad, "셔터·조리개·ISO 전부 한계 — 밝기를 더 못 따라감", Place::Exposure));
    }
    reasons.extend(timing_reasons(shooting));

    let time_sync = &state.time_sync;
    // 무엇이 시:분으로 도는지는 Config.uses_clock()이 정한다 — 여기서 또 세지 않는다
    if state.uses_clock {
        if !time_sync.synced {
            reasons.push(reason(Level::Warn, "시간 안 맞춤 — 예약·랩핑이 엉뚱한 때 걸릴 수 있음", Place::Check));
        } else if time_sync.tz_match == Some(false) {
            reasons.push(reason(Level::Warn, "컨트롤러 시간대가 폰과 다름 — 예약·랩핑 시각이 어긋남", Place::Check));
        }
    }
    reasons
}

/// 지금 문제(bad), 지난 문제(warn) 둘 중 하나.
fn now_or_past(now: Option<bool>, past: Option<bool>, now_text: &str, past_text: &str) -> Option<Finding> {
    if now == Some(true) {
        return Some(reason(Level::Bad, now_text, Place::Controller));
    }
    (past == Some(true)).then(|| reason(Level::Warn, past_text, Place::Controller))
}

fn controller_reasons(system: &Snapshot) -> Vec<Finding> {
    let mut reasons = Vec::new();
    match system.temp_c {
        Some(t) if t >= TEMP_BAD_C => {
            reasons.push(reason(Level::Bad, format!("컨트롤러 온도 {t:.0}°C — 너무 뜨거움"), Place::Controller))
        }
        Some(t) if t >= TEMP_WARN_C => {
            reasons.push(reason(Level::Warn, format!("컨트롤러 온도 {t:.0}°C"), Place::Controller))
        }
        _ => {}
    }
    reasons.extend(now_or_past(
        system.throttled_now,
        system.throttled_past,
        "컨트롤러가 뜨거워서 느려지는 중",
        "컨트롤러가 켜진 뒤 느려진 적 있음",
    ));
    reasons.extend(now_or_past(
        system.under_voltage_now,
        system.under_voltage_past,
        "컨트롤러 전원 모자람",
        "컨트롤러 전원이 모자란 적 있음",
    ));
    let disk = |level, free: u64| {
        reason(level, format!("컨트롤러 저장공간 {:.0}MB 남음", free as f64 / 1e6), Place::Controller)
    };
    match system.disk_free_bytes {
        Some(free) if free < DISK_BAD_BYTES => reasons.push(disk(Level::Bad, free)),
        Some(free) if free < DISK_WARN_BYTES => reasons.push(disk(Level::Warn, free)),
        _ => {}
    }
    reasons
}

pub fn verdict(state: &State) -> Verdict {
    let mut reasons = Vec::new();
    if let Some(shooting) = state.shooting.as_ref().filter(|_| state.running) {
        reasons.extend(camera_reasons(state, shooting));
        reasons.extend(shooting_reasons(state, shooting));
    }
    reasons.extend(controller_reasons(&state.system));
    // 안정 정렬 — 같은 등급은 순서 유지
    reasons.sort_by_key(|r| r.level != Level::Bad);
    let level = match reasons.first() {
        Some(first) => first.level,
        None if state.running => Level::Ok,
        None => Level::Idle,
    };
    Verdict { level, reasons }
}

#[cfg(test)]
mod tests;
