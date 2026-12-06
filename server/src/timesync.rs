//! 브라우저 시각으로 컨트롤러 시계 맞추기 (계획 Phase 4-4).
//!
//! 컨트롤러는 인터넷이 없어 시계가 틀릴 수 있다. 예약 야간고정은 시계가 맞아야 한다.
//! 시계를 바꾸려면 sudoers에 date 명령 한 줄을 허용해 둔다 (deploy/lapsepilot.sudoers). 맥에서는 바꾸지 않는다.

use std::time::Duration;

use chrono::{Local, NaiveDateTime, TimeZone};
use log::{error, info};
use serde::{Deserialize, Serialize};

use crate::system::run_timeout;

pub const MAX_SKEW_S: f64 = 2.0;
pub const CAMERA_TIME_FORMAT: &str = "%Y%m%dT%H%M%S"; // CrTimeZoneSetting.dateTime (SDK 문서 "YYYYMMDDThhmmss.s")
const SET_CLOCK_TIMEOUT: Duration = Duration::from_secs(10);

/// 시각을 어디서 얻었나. 뒤에 적힌 것일수록 믿을 만하다 — 약한 출처가 강한 출처를 덮지 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Photo,
    Camera,
    Phone,
}

/// 시계 맞추기 결과. 서비스가 들고 있다가 화면에 그대로 준다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeSync {
    pub skew_s: Option<f64>,
    /// 폰과 컨트롤러의 시간대가 같나. 폰이 안 알려줬으면 None
    pub tz_match: Option<bool>,
    pub system_tz_offset_min: Option<i64>,
    pub synced: bool,
    pub changed: bool,
    /// 지금 시계를 맞춘 출처
    pub source: Option<Source>,
    /// 더 믿을 만한 출처가 이미 맞춰 둬서 건너뛴 출처
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<Source>,
}

/// 새 출처로 시계를 맞춰도 되나.
///
/// 카메라·사진은 한 번만 쓴다. 사진에 적힌 시각은 셔터가 열린 때라 사진이 도착한 때보다 몇 초 이르다 —
/// 컷마다 맞추면 그 차이만큼 시계가 자꾸 뒤로 끌린다. 폰은 사람이 직접 누른 것이라 언제나 다시 맞춘다.
pub fn prefer(new_source: Source, current_source: Option<Source>) -> bool {
    match current_source {
        None => true,
        Some(_) if new_source == Source::Phone => true,
        Some(current) => new_source > current,
    }
}

/// 카메라가 주는 "YYYYMMDDThhmmss.s" -> epoch 초. 카메라 시계는 그 자리의 시각이다.
pub fn parse_camera_time(date_time: Option<&str>) -> Option<f64> {
    let head: String = date_time?.chars().take(15).collect();
    let naive = NaiveDateTime::parse_from_str(&head, CAMERA_TIME_FORMAT).ok()?;
    Some(Local.from_local_datetime(&naive).earliest()?.timestamp() as f64)
}

/// 이 기기의 UTC 시차(분). 브라우저의 -getTimezoneOffset()과 같은 부호다.
pub fn local_offset_min() -> i64 {
    i64::from(Local::now().offset().local_minus_utc()).div_euclid(60)
}

/// 시각을 맞추고, 시간대까지 같은지 본다.
///
/// 시각만 맞아도 컨트롤러 시간대가 다르면 예약 야간고정·랩핑이 통째로 몇 시간 어긋난다.
/// 시간대는 여기서 바꾸지 않는다 — 설치할 때 한 번 정하는 값이다.
pub fn sync(
    browser_epoch_s: f64,
    now: f64,
    set_clock: impl FnOnce(f64) -> bool,
    browser_tz_offset_min: Option<i64>,
    system_tz_offset_min: Option<i64>,
) -> TimeSync {
    let skew = browser_epoch_s - now;
    let tz_match = browser_tz_offset_min.zip(system_tz_offset_min).map(|(browser, system)| browser == system);
    let (synced, changed) = if skew.abs() <= MAX_SKEW_S {
        (true, false)
    } else {
        let changed = set_clock(browser_epoch_s);
        (changed, changed)
    };
    TimeSync { skew_s: Some(skew), tz_match, system_tz_offset_min, synced, changed, ..TimeSync::default() }
}

pub fn set_system_clock(epoch_s: f64) -> bool {
    if !cfg!(target_os = "linux") {
        info!("not linux — system clock left alone");
        return false;
    }
    let stamp = format!("@{}", epoch_s.trunc() as i64);
    match run_timeout("sudo", &["-n", "date", "-s", &stamp], SET_CLOCK_TIMEOUT) {
        Err(exc) => {
            error!("set clock failed: {exc}");
            false
        }
        Ok(result) if !result.status.success() => {
            error!("set clock failed: {}", String::from_utf8_lossy(&result.stderr).trim());
            false
        }
        Ok(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::Source::{Camera, Phone, Photo};
    use super::*;

    fn record(calls: &mut Vec<f64>, answer: bool) -> impl FnOnce(f64) -> bool + '_ {
        move |t| {
            calls.push(t);
            answer
        }
    }

    #[test]
    fn 차이가_작으면_안_바꾼다() {
        let mut calls = vec![];
        let result = sync(1000.5, 1000.0, record(&mut calls, true), None, None);
        assert_eq!((result.synced, result.changed), (true, false));
        assert!(calls.is_empty());
    }

    #[test]
    fn 차이가_크면_브라우저_시각으로_맞춘다() {
        let mut calls = vec![];
        let result = sync(2000.0, 1000.0, record(&mut calls, true), None, None);
        assert_eq!(result.skew_s, Some(1000.0));
        assert_eq!((result.synced, result.changed), (true, true));
        assert_eq!(calls, [2000.0]);
    }

    #[test]
    fn 못_바꾸면_미동기화로_남는다() {
        assert!(!sync(2000.0, 1000.0, |_| false, None, None).synced);
    }

    #[test]
    fn 시간대가_같으면_맞음이다() {
        assert_eq!(sync(1000.0, 1000.0, |_| true, Some(540), Some(540)).tz_match, Some(true));
    }

    /// 시각만 맞춰도 컨트롤러 시간대가 다르면 예약·랩핑이 몇 시간씩 어긋난다 (검토 H3).
    #[test]
    fn 시간대가_다르면_알린다() {
        let result = sync(1000.0, 1000.0, |_| true, Some(540), Some(0));
        assert_eq!(result.tz_match, Some(false));
        assert_eq!(result.system_tz_offset_min, Some(0));
    }

    #[test]
    fn 시간대를_안_보내면_모름이다() {
        assert_eq!(sync(1000.0, 1000.0, |_| true, None, None).tz_match, None);
    }

    #[test]
    fn 결과_키와_순서가_정해져_있다() {
        let result = serde_json::to_value(sync(2000.0, 1000.0, |_| true, None, None)).expect("JSON");
        let keys: Vec<&String> = result.as_object().expect("객체").keys().collect();
        assert_eq!(keys, ["skew_s", "tz_match", "system_tz_offset_min", "synced", "changed", "source"]);
    }

    /// 폰 > 카메라 > 사진. 약한 출처가 이미 맞춰 둔 시각을 덮으면 안 된다.
    #[test]
    fn 시각_출처는_폰이_제일_세다() {
        assert!(prefer(Photo, None) && prefer(Camera, Some(Photo)) && prefer(Phone, Some(Camera)));
        assert!(!prefer(Photo, Some(Camera)));
        assert!(!prefer(Camera, Some(Phone)));
    }

    #[test]
    fn 같은_출처면_다시_맞춘다() {
        assert!(prefer(Phone, Some(Phone)));
    }

    /// 사진 시각은 셔터가 열린 때다 — 전송 지연만큼 늦다. 컷마다 맞추면 시계가 계속 뒤로 끌린다.
    #[test]
    fn 약한_출처는_한_번만_쓴다() {
        assert!(!prefer(Photo, Some(Photo)));
        assert!(!prefer(Camera, Some(Camera)));
    }

    #[test]
    fn 카메라_시각은_그_자리_시각으로_읽는다() {
        let expected = Local.with_ymd_and_hms(2026, 11, 12, 21, 30, 5).unwrap().timestamp() as f64;
        assert_eq!(parse_camera_time(Some("20261112T213005.3")), Some(expected));
        assert_eq!(parse_camera_time(Some("20261112T2130")), None);
        assert_eq!(parse_camera_time(Some("")), None);
        assert_eq!(parse_camera_time(None), None);
    }
}
