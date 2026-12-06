//! 서비스 — 시각: 시계 맞추기(폰·카메라·사진), 시간대, 해·달 시각, 야간 고정 예약 맞추기.

use std::sync::Arc;

use super::*;
use crate::timesync::{Source, local_offset_min};

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("시각").as_secs_f64() * 1000.0
}

/// 시계를 바꾸는 대신 부른 값을 모은다. 바꿨다고 답한다.
fn clock_calls(rig: &Rig) -> Arc<FakeMachine> {
    rig.machine.clock_settable.store(true, Ordering::SeqCst);
    rig.machine.clone()
}

fn local_epoch(text: &str) -> f64 {
    let naive = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("시각");
    naive.and_local_timezone(chrono::Local).single().expect("시간대").timestamp() as f64
}

// --- H3: 시간대 ---

#[test]
fn 시간을_맞출_때_시간대도_본다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let result = json(service.sync_time(now_ms(), Some(local_offset_min() + 60)));
    assert_eq!(result["tz_match"], false);
    assert_eq!(json(service.state(None))["time_sync"]["tz_match"], false);
}

#[test]
fn 같은_시간대면_맞음이다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    assert_eq!(json(service.sync_time(now_ms(), Some(local_offset_min())))["tz_match"], true);
}

// --- 시각 얻기: 폰 > 카메라 > 사진 ---

#[test]
fn 사진에_적힌_시각으로_컨트롤러_시계를_맞춘다() {
    // 컨트롤러에는 시계 배터리가 없다 — 폰이 없으면 사진이 시각을 알려주는 마지막 수단이다
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let calls = clock_calls(&rig);
    let on_photo_time = ctrl(&service).lock().on_photo_time.clone();
    on_photo_time(5000.0);
    assert_eq!(*calls.clock_calls.lock(), vec![5000.0]);
    assert_eq!(json(service.state(None))["time_sync"]["source"], "photo");
}

#[test]
fn 폰으로_맞춘_뒤에는_사진_시각을_안_쓴다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let calls = clock_calls(&rig);
    service.sync_time(9_000_000.0 * 1000.0, None);
    calls.clock_calls.lock().clear();
    service.adopt_time(5000.0, Source::Photo, None);
    assert!(calls.clock_calls.lock().is_empty());
    assert_eq!(json(service.state(None))["time_sync"]["source"], "phone");
}

#[test]
fn 시계가_맞춰져_지난_촬영인_걸_알면_이어_찍기를_끝낸다() {
    let rig = Rig::new();
    let config = cfg(
        json!({"trigger": "usb", "interval_s": 10, "planned_shots": 6, "shutter_max": 15.0, "stop_on_missed": false}),
    );
    let (service, _) = rig.with_config(config.clone());
    service.start_shooting("none", false, 0.0).expect("시작");
    service.stop_capture_clock();
    let awake = FakeAwake::default();
    let (again, _) = rig.make(Make { config: Some(config), awake: Some(awake.0.clone()), ..Default::default() });
    clock_calls(&rig);
    assert_eq!(json(again.state(None))["resumed"], true);
    assert!(again.lock().capture_clock.is_some());
    // 틀렸던 시계가 하루 뒤로 맞춰진다
    let tomorrow = now_ms() / 1000.0 + 86400.0;
    ctrl(&again).lock().clock = Arc::new(move || tomorrow);
    again.adopt_time(tomorrow, Source::Phone, None);
    assert!(!ctrl(&again).running());
    assert_eq!(json(again.state(None))["resumed"], false);
    assert!(again.lock().capture_clock.is_none());
    assert!(!awake.held());
}

#[test]
fn 카메라_시계를_읽어_맞춘다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    let calls = clock_calls(&rig);
    *client.camera_time.lock() = Some("20260920T213015.0".into());
    assert!(service.read_camera_time().is_some());
    assert_eq!(*calls.clock_calls.lock(), vec![local_epoch("2026-09-20 21:30:15")]);
    assert_eq!(json(service.state(None))["time_sync"]["source"], "camera");
}

#[test]
fn 시계_읽기를_지원_안_하는_기종은_그냥_넘어간다() {
    // a7R4는 SDK가 카메라 시각 읽기를 지원하지 않는다 — 조용히 다음 수단으로 간다
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    let calls = clock_calls(&rig);
    *client.camera_time.lock() = None;
    assert!(service.read_camera_time().is_none());
    assert!(calls.clock_calls.lock().is_empty());
}

#[test]
fn 카메라_시계_맞추기_버튼() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    service.push_camera_time().expect("맞추기");
    let sent: Vec<Value> =
        client.requests.lock().iter().filter(|(c, _)| c == "set_camera_time").map(|(_, a)| a.clone()).collect();
    assert!(sent.first().is_some_and(|a| (a["epoch"].as_f64().unwrap_or(0.0) - now_ms() / 1000.0).abs() < 5.0));
}

#[test]
fn 연결되면_카메라_시계를_읽어본다() {
    // 폰이 없어도 되는 기종이면 붙는 순간 시각이 맞는다
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    let calls = clock_calls(&rig);
    *client.camera_time.lock() = Some("20260920T213015.0".into());
    service.refresh_after_connect().expect("다시 읽기");
    assert_eq!(*calls.clock_calls.lock(), vec![local_epoch("2026-09-20 21:30:15")]);
}

#[test]
fn 해질녘_시각에_달도_같이_준다() {
    // 밤 밝기를 실제로 바꾸는 건 달이다 — 해만 보면 달 뜨는 때에 랩핑이 엉뚱해진다
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let s = json(service.sun_times(Some(36.3064), Some(127.5714)).expect("해 시각"));
    assert!(s["sunset"].is_string() && s["dark"].is_string());
    assert!(s["moon"]["phase_name"].as_str().is_some_and(|n| !n.is_empty()));
    assert!(s["moon"]["illumination"].as_f64().is_some_and(|i| (0.0..=1.0).contains(&i)));
}

#[test]
fn 해질녘_시각에_은하수와_높이_곡선도_같이_준다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let s = json(service.sun_times(Some(36.3064), Some(127.5714)).expect("해 시각"));
    assert!(s.get("milky").is_some()); // 겨울엔 null
    assert_eq!(s["track"]["moon"].as_array().map(Vec::len), Some(289));
    assert_eq!(s["track"]["milky"].as_array().map(Vec::len), Some(289));
}

// --- 야간 고정 예약은 켤 때마다 오늘 암흑 전체로 (2026-10-05 사용자) ---

fn lock_at(scheduled: bool, trigger: &str) -> Config {
    cfg(
        json!({"night_lock_scheduled": scheduled, "night_lock_start": "23:00", "night_lock_end": "03:30", "trigger": trigger}),
    )
}

#[test]
fn 야간_고정_예약을_오늘_암흑에_맞춘다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(lock_at(true, "usb"));
    service.fit_night_lock_to_dark();
    let sun = json(service.sun_times(None, None).expect("해 시각"));
    let config = service.config();
    assert_eq!(
        (json!(config.night_lock_start), json!(config.night_lock_end)),
        (sun["dark"].clone(), sun["dark_end"].clone())
    );
}

#[test]
fn 예약을_안_쓰면_시각을_안_건드린다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(lock_at(false, "usb"));
    service.fit_night_lock_to_dark();
    let config = service.config();
    assert_eq!((config.night_lock_start.as_str(), config.night_lock_end.as_str()), ("23:00", "03:30"));
}

#[test]
fn 촬영_중에는_예약_시각을_안_바꾼다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(lock_at(true, "external"));
    ctrl(&service).start(None).expect("시작");
    service.fit_night_lock_to_dark();
    let config = service.config();
    assert_eq!((config.night_lock_start.as_str(), config.night_lock_end.as_str()), ("23:00", "03:30"));
}
