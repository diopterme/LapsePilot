use serde_json::{Value, json};

use super::*;

fn good_camera() -> Value {
    json!({"connection": "connected", "model": "ILCE-7RM4", "priority_key_settings": "PC",
           "battery_remain": "82", "media_slot1_remaining_number": "3000"})
}

fn good_system() -> Value {
    json!({"temp_c": 52.0, "throttled_now": false, "throttled_past": false, "under_voltage_now": false,
           "under_voltage_past": false, "disk_free_bytes": 20_000_000_000_u64,
           "disk_total_bytes": 60_000_000_000_u64, "cpu_percent": 12.0, "mem_percent": 31.0, "uptime_s": 18000.0})
}

fn good_state() -> Value {
    json!({
        "running": true, "cut": 412, "interval_s": 19, "measured_interval_s": 19.1,
        "overhead_s": 2.74, "last_overhead_s": 2.8, "last_cut_s": 3.8,
        "last_verify": {"cut": 411, "ok": true, "text": "확정"},
        "limits": {"blocked": [], "all": false},
        "camera": good_camera(), "system": good_system(),
        "time_sync": {"synced": true},
        "config": {"planned_shots": 1516, "interval_s": 19, "night_lock_scheduled": false},
    })
}

/// base 위에 changes를 덮어쓴다.
fn merge(base: Value, changes: Value) -> Value {
    let mut merged = base;
    merged.as_object_mut().expect("객체").extend(changes.as_object().expect("객체").clone());
    merged
}

fn state(changes: Value) -> Value {
    merge(good_state(), changes)
}

fn with_camera(changes: Value) -> Value {
    state(json!({"camera": merge(good_camera(), changes)}))
}

fn with_system(changes: Value) -> Value {
    state(json!({"system": merge(good_system(), changes)}))
}

fn with_temp(temp: f64, priority_pc: bool) -> Value {
    let state = with_system(json!({"temp_c": temp}));
    if priority_pc {
        return state;
    }
    merge(state, json!({"camera": merge(good_camera(), json!({"priority_key_settings": "CAMERA"}))}))
}

/// 시험은 화면이 받는 JSON 모양으로 상태를 적는다 — 없는 칸은 기본값.
fn judge(state: &Value) -> Verdict {
    verdict(&serde_json::from_value(state.clone()).expect("상태 모양"))
}

fn level(state: &Value) -> Level {
    judge(state).level
}

fn levels(state: &Value) -> Vec<Level> {
    reasons(state).iter().map(|r| r.level).collect()
}

fn reasons(state: &Value) -> Vec<Finding> {
    judge(state).reasons
}

fn first_text(state: &Value) -> String {
    reasons(state)[0].text.clone()
}

#[test]
fn 카메라가_뜨거워지면_주의_과열이면_문제() {
    assert_eq!(level(&with_camera(json!({"overheating_state": "NORMAL"}))), Level::Ok);
    let warm = with_camera(json!({"overheating_state": "PRE"}));
    assert_eq!(level(&warm), Level::Warn);
    assert!(first_text(&warm).contains("뜨거워지는 중"));
    let hot = with_camera(json!({"overheating_state": "OVERHEATING"}));
    assert_eq!(level(&hot), Level::Bad);
    assert!(first_text(&hot).contains("과열"));
}

#[test]
fn 아무_문제_없으면_정상() {
    assert_eq!(judge(&good_state()), Verdict { level: Level::Ok, reasons: vec![] });
}

#[test]
fn pc우선이_풀리면_문제() {
    let state = with_camera(json!({"priority_key_settings": "CAMERA"}));
    assert_eq!(level(&state), Level::Bad);
    assert!(first_text(&state).contains("PC 조정"));
    assert_eq!(reasons(&state)[0].place, Place::Camera);
}

#[test]
fn 컨트롤러_72도면_주의() {
    let state = with_temp(72.0, true);
    assert_eq!(level(&state), Level::Warn);
    assert_eq!(reasons(&state)[0].place, Place::Controller);
}

#[test]
fn 컨트롤러_80도면_문제() {
    assert_eq!(level(&with_temp(80.0, true)), Level::Bad);
}

#[test]
fn 심한_것이_앞에_온다() {
    assert_eq!(levels(&with_temp(72.0, false)), vec![Level::Bad, Level::Warn]);
}

#[test]
fn 온도를_못_읽으면_문제_삼지_않는다() {
    // 맥
    let state = with_system(json!({"temp_c": null, "throttled_now": null, "throttled_past": null,
                                   "under_voltage_now": null, "under_voltage_past": null}));
    assert_eq!(level(&state), Level::Ok);
}

#[test]
fn 촬영_전이면_idle() {
    assert_eq!(level(&state(json!({"running": false}))), Level::Idle);
}

#[test]
fn 촬영_전에는_카메라는_안_보고_컨트롤러는_본다() {
    // 촬영 전 카메라는 점검 화면이 본다. 컨트롤러가 이미 뜨거우면 그건 알아야 한다
    let state = merge(with_temp(82.0, true), json!({"running": false, "camera": {"connection": "unknown"}}));
    assert_eq!(level(&state), Level::Bad);
    let places: Vec<Place> = reasons(&state).iter().map(|r| r.place).collect();
    assert_eq!(places, vec![Place::Controller]);
}

#[test]
fn 카메라_연결() {
    assert_eq!(level(&with_camera(json!({"connection": "reconnecting"}))), Level::Warn);
    assert_eq!(level(&with_camera(json!({"connection": "disconnected"}))), Level::Bad);
    assert_eq!(level(&state(json!({"camera": {"connection": "daemon_down"}}))), Level::Bad);
}

#[test]
fn exif_불일치면_문제() {
    let state = state(
        json!({"last_verify": {"cut": 411, "ok": false, "text": "[!] EXIF 불일치 — ISO 800 보냈는데 실제 ISO 640"}}),
    );
    assert_eq!(level(&state), Level::Bad);
    assert!(first_text(&state).contains("안 먹"));
}

#[test]
fn exif_판정_못함은_문제_삼지_않는다() {
    assert_eq!(level(&state(json!({"last_verify": {"cut": 1, "ok": null, "text": "판정 못함"}}))), Level::Ok);
}

#[test]
fn 한계() {
    // 셔터가 끝에 닿아도 조리개가 받는다 — 하나 막힌 건 알림거리가 아니다
    assert_eq!(level(&state(json!({"limits": {"blocked": ["shutter_speed"], "all": false}}))), Level::Ok);
    let all = state(json!({"limits": {"blocked": ["shutter_speed", "iso"], "all": true}}));
    assert_eq!(level(&all), Level::Bad);
    assert_eq!(reasons(&all)[0].place, Place::Exposure);
}

#[test]
fn 설정보다_긴_오버헤드도_인터벌_안이면_넘어간다() {
    assert_eq!(level(&state(json!({"last_overhead_s": 3.1, "last_cut_s": 4.1}))), Level::Ok);
}

#[test]
fn 컷_하나가_인터벌보다_길면_문제() {
    let state = state(json!({"last_cut_s": 19.4}));
    assert_eq!(level(&state), Level::Bad);
    assert!(first_text(&state).contains("19.4"));
}

#[test]
fn 컷이_1초_넘게_밀리면_주의() {
    assert_eq!(level(&state(json!({"measured_interval_s": 20.0}))), Level::Ok);
    assert_eq!(level(&state(json!({"measured_interval_s": 20.5}))), Level::Warn);
}

#[test]
fn 배터리() {
    assert_eq!(level(&with_camera(json!({"battery_remain": "20"}))), Level::Warn);
    assert_eq!(level(&with_camera(json!({"battery_remain": "10"}))), Level::Bad);
}

#[test]
fn 배터리_자리표시자는_무시한다() {
    // 연결 직후 캐시가 안 찬 값 (checks::PLACEHOLDER_RAWS) — 숫자로 오지만 진짜 값이 아니다
    assert_eq!(level(&with_camera(json!({"battery_remain": 0xFFFFFFFF_u32.to_string()}))), Level::Ok);
}

#[test]
fn 카드() {
    // 한도 1516장, 412장 찍음 -> 1104장 남음
    assert_eq!(level(&with_camera(json!({"media_slot1_remaining_number": "1200"}))), Level::Ok);
    assert_eq!(level(&with_camera(json!({"media_slot1_remaining_number": "1000"}))), Level::Warn);
    assert_eq!(level(&with_camera(json!({"media_slot1_remaining_number": "0"}))), Level::Bad);
}

#[test]
fn 컨트롤러_느려짐과_전원() {
    assert_eq!(level(&with_system(json!({"throttled_past": true}))), Level::Warn);
    assert_eq!(level(&with_system(json!({"throttled_now": true, "throttled_past": true}))), Level::Bad);
    assert_eq!(level(&with_system(json!({"under_voltage_past": true}))), Level::Warn);
    assert_eq!(level(&with_system(json!({"under_voltage_now": true}))), Level::Bad);
}

#[test]
fn 컨트롤러_저장공간() {
    assert_eq!(level(&with_system(json!({"disk_free_bytes": 900_000_000}))), Level::Warn);
    assert_eq!(level(&with_system(json!({"disk_free_bytes": 150_000_000}))), Level::Bad);
}

#[test]
fn 시간_안_맞췄는데_예약_야간고정이면_주의() {
    let unsynced = state(json!({"time_sync": {"synced": false}, "uses_clock": true}));
    assert_eq!(level(&unsynced), Level::Warn);
    assert_eq!(level(&merge(unsynced, json!({"uses_clock": false}))), Level::Ok);
}

#[test]
fn 값이_빠져_있어도_죽지_않는다() {
    assert!([Level::Ok, Level::Warn, Level::Bad].contains(&level(&json!({"running": true}))));
    assert_eq!(level(&json!({"running": false})), Level::Idle);
}

/// 무엇이 시:분으로 도는지는 Config.uses_clock()이 정한다 — 여기서 또 세지 않는다.
#[test]
fn 시계를_쓰는_기능이_켜지면_시간_안_맞춤을_알린다() {
    let state = state(json!({"time_sync": {"synced": false}, "uses_clock": true}));
    assert_eq!(levels(&state), vec![Level::Warn]);
}

#[test]
fn 시계를_안_쓰면_안_알린다() {
    assert!(reasons(&state(json!({"time_sync": {"synced": false}}))).is_empty());
}

#[test]
fn 컨트롤러_시간대가_폰과_다르면_알린다() {
    let state = state(json!({"time_sync": {"synced": true, "tz_match": false}, "uses_clock": true}));
    assert!(reasons(&state).iter().any(|r| r.text.contains("시간대")));
}

#[test]
fn 슬롯2에_카드가_있으면_가득_찼다고_안_한다() {
    let state = with_camera(json!({"media_slot1_remaining_number": "0", "media_slot2_remaining_number": "3000"}));
    assert!(reasons(&state).is_empty());
}

#[test]
fn 두_슬롯_다_비면_가득_참이다() {
    let state = with_camera(json!({"media_slot1_remaining_number": "0", "media_slot2_remaining_number": "0"}));
    assert!(reasons(&state).iter().any(|r| r.text.contains("카드가 가득")));
}

/// 한 컷이라도 빠지면 타임랩스는 못 쓴다 — 끝난 뒤에 알면 늦는다.
#[test]
fn 컨트롤러가_누르는데_컷을_놓치면_문제() {
    let state = state(json!({"trigger": "usb", "missed_cuts": 3}));
    assert_eq!(level(&state), Level::Bad);
    assert!(first_text(&state).contains("3컷"));
}

/// 초점이 나갔거나 렌즈에 이슬이 맺혔거나 구름이 낀 것 — 셋 다 밤샘 촬영을 망친다.
#[test]
fn 화면이_흐려지면_문제() {
    let state = state(json!({"blurred": true}));
    assert_eq!(level(&state), Level::Warn);
    assert!(first_text(&state).contains("흐려"));
}

#[test]
fn 또렷하면_아무_말도_안_한다() {
    assert_eq!(level(&state(json!({"blurred": false}))), Level::Ok);
}

/// 빠진 사진이 없는데 아침까지 빨간색이면 헷갈린다 (검토 N8).
#[test]
fn 다시_켜져_이어_찍어도_빠진_컷이_없으면_노랑() {
    let state = state(json!({"trigger": "usb", "resumed": true}));
    assert_eq!(level(&state), Level::Warn);
    assert!(first_text(&state).contains("다시 켜져 이어 찍는 중"));
}

#[test]
fn 다시_켜져_이어_찍는데_빠진_컷이_있으면_빨강() {
    assert_eq!(level(&state(json!({"trigger": "usb", "resumed": true, "missed_cuts": 2}))), Level::Bad);
}

/// 릴리즈가 계속 찍고 있었다 — 컨트롤러는 보고 조절만 못 했을 뿐이다.
#[test]
fn 릴리즈는_끊겼다_이어져도_괜찮다() {
    assert_eq!(level(&state(json!({"trigger": "external", "resumed": true}))), Level::Ok);
}

// --- 사진 끊김 (촬영방식 검토 4장) ---
// 컨트롤러는 "USB가 살아 있나"만 보고 "사진이 계속 오고 있나"는 안 봤다. 릴리즈 배터리가 다 되거나
// 카드가 꽉 차도 화면은 밤새 초록이었다.

const NOW: f64 = 1_700_000_000.0;

/// 마지막 사진이 quiet_s초 전에 온 촬영 상태.
fn shooting(quiet_s: f64, shutter: Option<f64>) -> Value {
    let image = json!({"path": "/x/CAM1.JPG", "t": NOW - quiet_s, "brightness": 0.0,
                       "exposure": {"shutter_speed": shutter, "f_number": 2.8, "iso": 1600}});
    state(json!({"interval_s": 19, "now": NOW, "started_at": NOW - quiet_s - 600.0, "last_image": image}))
}

#[test]
fn 사진이_제때_오면_조용하다() {
    assert_eq!(level(&shooting(20.0, None)), Level::Ok);
}

/// 실기: 다시 켜지면 마지막 사진 정보가 없어 촬영 시작 시각부터 재 "80초째 안 옵니다"가 떴다.
#[test]
fn 다시_켜진_직후엔_마지막_컷_시각으로_잰다() {
    let state = merge(shooting(20.0, None), json!({"last_image": null, "last_cut_at": NOW - 20.0}));
    assert_eq!(level(&state), Level::Ok);
}

#[test]
fn 사진이_간격의_두_배_넘게_안_오면_주의() {
    let state = shooting(60.0, None);
    assert_eq!(level(&state), Level::Warn);
    assert!(first_text(&state).contains("사진"));
    assert_eq!(reasons(&state)[0].place, Place::Camera);
}

#[test]
fn 사진이_간격의_다섯_배_넘게_안_오면_문제() {
    assert_eq!(level(&shooting(120.0, None)), Level::Bad);
}

/// 30초 노출이면 사진은 원래 늦게 온다 — 셔터 길이를 더해 준다.
#[test]
fn 긴_셔터는_기다려_준다() {
    assert_eq!(level(&shooting(60.0, Some(30.0))), Level::Ok);
}

#[test]
fn 막_시작했으면_옛_시험_사진으로_알리지_않는다() {
    assert_eq!(level(&merge(shooting(600.0, None), json!({"started_at": NOW - 5.0}))), Level::Ok);
}

#[test]
fn 촬영_전이면_안_본다() {
    assert_eq!(level(&merge(shooting(600.0, None), json!({"running": false}))), Level::Idle);
}
