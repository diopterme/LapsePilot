use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::*;
use crate::config::from_dict;
use crate::exposure_table::tests::{a7r4_caps, caps_of};

const M: i64 = 1;
const MF: i64 = 1;
const RAW_JPEG: i64 = 3;
const SMALL: i64 = 1;
const PC_CARD: i64 = 3;
const PC: i64 = 2;
const SINGLE: i64 = 1;
const DRO_OFF_RAW: i64 = 0;
const DAYLIGHT: i64 = 0x11;

fn prop(raw: i64, display: &str) -> Value {
    json!({"raw": raw, "display": display})
}

fn prop_with(raw: i64, display: &str, extra: Value) -> Value {
    let mut value = prop(raw, display);
    value.as_object_mut().expect("객체").extend(extra.as_object().expect("객체").clone());
    value
}

fn good_status() -> Value {
    json!({
        "connection": "connected",
        "model": "ILCE-7RM4",
        "properties": {
            "shutter_speed": prop_with(65551, "1/15", json!({"seconds_shown": 1.0 / 15.0})),
            "f_number": prop_with(800, "f/8", json!({"f": 8.0})),
            "iso": prop_with(100, "ISO 100", json!({"iso": 100})),
            "exposure_program_mode": prop(M, "M"),
            "focus_mode": prop(MF, "MF"),
            "drive_mode": prop(SINGLE, "SINGLE"),
            "file_type": prop(RAW_JPEG, "RAW+JPEG"),
            "still_image_store_destination": prop(PC_CARD, "PC+CARD"),
            "raw_j_pc_save_image": prop(1, "JPEG"),
            "still_image_trans_size": prop(SMALL, "SMALL"),
            "priority_key_settings": prop(PC, "PC"),
            "dro": prop(DRO_OFF_RAW, "OFF"),
            "white_balance": prop(DAYLIGHT, "DAYLIGHT"),
            "battery_remain": prop(100, "100"),
            "media_slot1_status": prop(0, "OK"),
            "media_slot1_remaining_number": prop(3000, "3000"),
            "media_slot2_status": prop(1, "NO_CARD"),
            "media_slot2_remaining_number": prop(0, "0"),
            "long_exposure_nr": prop(1, "OFF"),
            "auto_power_off_temperature": prop(2, "HIGH"),
            "power_source": prop(1, "DC"),
        },
    })
}

fn with_props(changes: &[(&str, Value)]) -> Value {
    let mut status = good_status();
    for (name, value) in changes {
        status["properties"][*name] = value.clone();
    }
    status
}

fn cfg(changes: Value) -> Config {
    from_dict(&changes).expect("설정")
}

fn base() -> Value {
    json!({"shutter_min": 1.0 / 250.0, "shutter_max": 15.0, "f_min": 2.8, "f_max": 8.0, "iso_min": 100,
           "iso_max": 6400, "interval_s": 19, "planned_shots": 1516, "overhead_s": 2.74})
}

fn config_with(changes: Value) -> Config {
    let mut merged = base();
    merged.as_object_mut().expect("객체").extend(changes.as_object().expect("객체").clone());
    cfg(merged)
}

/// 데몬이 보내는 모양(JSON) 그대로 받아 점검한다. 값 목록이 빈 객체면 아직 모르는 것.
fn judge(
    status: &Value,
    config: &Config,
    caps: &Value,
    synced: bool,
    system: Option<&Value>,
    tz_match: Option<bool>,
    supported: Option<&HashSet<String>>,
) -> Vec<Item> {
    let status: Status = serde_json::from_value(status.clone()).expect("상태 모양");
    let caps = caps.as_object().is_some_and(|c| !c.is_empty()).then(|| caps_of(caps));
    let system: Option<Snapshot> = system.map(|s| serde_json::from_value(s.clone()).expect("기계 모양"));
    evaluate(&status, config, caps.as_ref(), synced, system.as_ref(), tz_match, supported)
}

fn by_key(items: Vec<Item>) -> BTreeMap<String, Item> {
    items.into_iter().map(|i| (i.key.to_string(), i)).collect()
}

fn run(status: &Value, config: &Config, synced: bool) -> BTreeMap<String, Item> {
    by_key(judge(status, config, &a7r4_caps(), synced, None, None, None))
}

fn run_system(system: Value) -> BTreeMap<String, Item> {
    by_key(judge(&good_status(), &config_with(json!({})), &a7r4_caps(), true, Some(&system), None, None))
}

fn run_supported(supported: Option<&HashSet<String>>) -> BTreeMap<String, Item> {
    by_key(judge(&good_status(), &config_with(json!({})), &a7r4_caps(), true, None, None, supported))
}

fn ok(items: &BTreeMap<String, Item>, key: &str) -> Option<bool> {
    items[key].ok
}

fn detail(items: &BTreeMap<String, Item>, key: &str) -> String {
    items[key].detail.clone()
}

#[test]
fn 모두_맞으면_전부_초록() {
    let items = judge(&good_status(), &config_with(json!({})), &a7r4_caps(), true, None, None, None);
    let bad: Vec<&Item> = items.iter().filter(|i| i.ok != Some(true)).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn 하나라도_틀리면_빨강() {
    let cases = [
        ("exposure_program_mode", 3, "m_mode"),
        ("focus_mode", 3, "mf"),
        ("still_image_trans_size", 0, "file_type"),
        ("still_image_store_destination", 2, "pc_transfer"),
        ("priority_key_settings", 1, "priority_key"),
        ("drive_mode", 0x10001, "drive_single"),
        ("dro", 1, "dro_off"),
        ("white_balance", 0, "wb_fixed"),
    ];
    for (name, raw, key) in cases {
        let items = run(&with_props(&[(name, prop(raw, ""))]), &config_with(json!({})), true);
        assert_eq!(ok(&items, key), Some(false), "{key}");
    }
}

#[test]
fn 카드가_raw만이어도_통과한다() {
    // PC로는 작은 JPG가 따로 온다 (실기 확인) — 카드 기록 형식은 촬영과 무관하다
    let items = run(&with_props(&[("file_type", prop(2, "RAW"))]), &config_with(json!({})), true);
    assert_eq!(ok(&items, "file_type"), Some(true));
}

#[test]
fn 배터리는_30퍼센트_밑에서만_빨강이다() {
    for (percent, expected) in [(74, true), (31, true), (30, false), (5, false)] {
        let status = with_props(&[("battery_remain", prop(percent, &percent.to_string()))]);
        assert_eq!(ok(&run(&status, &config_with(json!({})), true), "battery"), Some(expected), "{percent}");
    }
}

#[test]
fn 연결_안_되면_연결_항목만_빨강이고_나머지는_모름() {
    let items = run(&json!({"connection": "disconnected", "properties": {}}), &config_with(json!({})), true);
    assert_eq!(ok(&items, "connection"), Some(false));
    assert_eq!(ok(&items, "m_mode"), None);
}

#[test]
fn 연결_직후_자리표시자는_모름으로_둔다() {
    let items = run(&with_props(&[("focus_mode", prop(0xFFFE, ""))]), &config_with(json!({})), true);
    assert_eq!(ok(&items, "mf"), None);
}

#[test]
fn 카드는_찍을_예정_장수와_비교한다() {
    let status = with_props(&[("media_slot1_remaining_number", prop(1000, "1000"))]);
    let items = run(&status, &config_with(json!({})), true);
    assert_eq!(ok(&items, "card"), Some(false));
    assert!(detail(&items, "card").contains("1516"));
}

#[test]
fn 인터벌이_셔터_최대값보다_짧으면_빨강() {
    let items = run(&good_status(), &config_with(json!({"interval_s": 18})), true);
    assert_eq!(ok(&items, "interval"), Some(false));
    assert!(detail(&items, "interval").contains("19")); // 15" 다 쓰려면 16 + 2.74 -> 19초 필요
    assert!(detail(&items, "interval").contains("15.3")); // 18초로는 셔터를 15.3초까지만
}

#[test]
fn 현재_노출이_한도_밖이면_빨강() {
    let status = with_props(&[("iso", prop_with(12800, "ISO 12800", json!({"iso": 12800})))]);
    assert_eq!(ok(&run(&status, &config_with(json!({})), true), "exposure_in_limits"), Some(false));
}

#[test]
fn 예약_야간고정을_쓰는데_시계가_안_맞으면_빨강() {
    let night = config_with(json!({"night_lock_scheduled": true}));
    assert_eq!(ok(&run(&good_status(), &night, false), "time_sync"), Some(false));
    assert_eq!(ok(&run(&good_status(), &config_with(json!({})), false), "time_sync"), Some(true));
}

#[test]
fn 시작_설정이_낮_쪽_끝이_아니면_정리를_제안한다() {
    let status = with_props(&[("iso", prop_with(200, "ISO 200", json!({"iso": 200})))]);
    assert_eq!(ok(&run(&status, &config_with(json!({})), true), "day_end"), Some(false));
}

fn controller_good() -> Value {
    json!({"temp_c": 48.0, "under_voltage_now": false, "disk_free_bytes": 21_000_000_000_u64})
}

#[test]
fn 컨트롤러_3줄() {
    let items = run_system(controller_good());
    for key in ["controller_temp", "controller_disk", "controller_power"] {
        assert_eq!(ok(&items, key), Some(true), "{key}");
    }
    assert_eq!(detail(&items, "controller_temp"), "지금: 48°C");
}

#[test]
fn 컨트롤러가_뜨겁거나_꽉_찼거나_전원이_모자라면_빨강() {
    let items = run_system(json!({"temp_c": 71.0, "under_voltage_now": true, "disk_free_bytes": 900_000_000}));
    for key in ["controller_temp", "controller_disk", "controller_power"] {
        assert_eq!(ok(&items, key), Some(false), "{key}");
    }
}

#[test]
fn 맥에서는_컨트롤러_줄이_회색이다() {
    let items = run_system(json!({"temp_c": null, "under_voltage_now": null, "disk_free_bytes": 21_000_000_000_u64}));
    assert_eq!(ok(&items, "controller_temp"), None);
    assert_eq!(ok(&items, "controller_power"), None);
    assert!(detail(&items, "controller_temp").contains("못 읽음"));
    assert_eq!(ok(&items, "controller_disk"), Some(true));
}

#[test]
fn 카메라를_못_읽으면_설명칸을_비운다() {
    // 값이 없을 때 " · "만 남아 점 하나가 덩그러니 보이면 안 된다
    let items = run(&json!({"connection": "disconnected", "properties": {}}), &config_with(json!({})), true);
    assert_eq!(detail(&items, "file_type"), "");
}

#[test]
fn 시간대가_폰과_다르면_빨강이다() {
    let config = cfg(json!({"reference_ramp": true}));
    let items = by_key(judge(&good_status(), &config, &a7r4_caps(), true, None, Some(false), None));
    assert_eq!(ok(&items, "timezone"), Some(false));
    assert!(items["timezone"].label.contains("시간대"));
}

#[test]
fn 시계를_안_쓰면_시간대_항목도_없다() {
    let items = by_key(judge(&good_status(), &cfg(json!({})), &a7r4_caps(), true, None, Some(false), None));
    assert!(!items.contains_key("timezone"));
}

/// 켜져 있으면 컷 하나가 두 배 걸려 밤에 컷이 통째로 밀린다 (검토 A2).
#[test]
fn 장노출_nr이_켜져_있으면_빨강이다() {
    let status = with_props(&[("long_exposure_nr", prop(2, "ON"))]);
    assert_eq!(ok(&run(&status, &cfg(json!({})), true), "long_exposure_nr"), Some(false));
}

#[test]
fn 장노출_nr이_꺼져_있으면_초록이다() {
    let status = with_props(&[("long_exposure_nr", prop(1, "OFF"))]);
    assert_eq!(ok(&run(&status, &cfg(json!({})), true), "long_exposure_nr"), Some(true));
}

#[test]
fn iso가_auto면_빨강이다() {
    let status = with_props(&[("iso", prop_with(0xFFFFFF, "ISO AUTO", json!({"iso": 0, "is_auto": true})))]);
    assert_eq!(ok(&run(&status, &cfg(json!({})), true), "iso_manual"), Some(false));
}

#[test]
fn 고온_자동꺼짐이_높음이_아니면_빨강이다() {
    let status = with_props(&[("auto_power_off_temperature", prop(1, "STANDARD"))]);
    assert_eq!(ok(&run(&status, &cfg(json!({})), true), "auto_power_off"), Some(false));
}

#[test]
fn 슬롯2에만_카드가_있어도_장수를_센다() {
    let status = with_props(&[
        ("media_slot1_remaining_number", prop(0, "0")),
        ("media_slot1_status", prop(1, "NO_CARD")),
        ("media_slot2_remaining_number", prop(3000, "3000")),
    ]);
    assert_eq!(ok(&run(&status, &cfg(json!({"planned_shots": 1500})), true), "card"), Some(true));
}

// --- A3: 카메라에 없는 항목은 화면에서 지운다 ---

/// 다른 바디를 꽂으면 그 바디에 없는 항목이 '못 읽음'으로 남아 고장으로 보인다.
#[test]
fn 카메라가_안_가진_항목은_아예_빼_버린다() {
    let supported: HashSet<String> = CAMERA_ITEM_PROPS
        .iter()
        .flat_map(|(_, props)| props.iter())
        .filter(|p| **p != "dro")
        .map(|p| p.to_string())
        .collect();
    let items = run_supported(Some(&supported));
    assert!(!items.contains_key("dro_off"));
    assert!(items.contains_key("mf")); // 나머지는 그대로
}

/// 옛 데몬이거나 덤프가 실패한 경우 — 멀쩡한 항목을 지우는 쪽이 더 나쁘다.
#[test]
fn 지원_목록을_모르면_아무것도_안_숨긴다() {
    assert!(run_supported(None).contains_key("dro_off"));
}

#[test]
fn 카메라와_상관없는_항목은_안_숨긴다() {
    let items = run_supported(Some(&HashSet::new()));
    assert!(items.contains_key("connection") && items.contains_key("interval"));
    assert!(!items.contains_key("mf"));
}

// --- 카메라에 노출을 맡기는 방식 (촬영방식 검토 3장 4·6) ---

fn keys(config: &Config) -> Vec<String> {
    judge(&good_status(), config, &json!({}), true, None, None, None).iter().map(|i| i.key.to_string()).collect()
}

#[test]
fn 카메라가_노출을_쥐면_m모드와_한도를_안_따진다() {
    let camera = keys(&cfg(json!({"exposure_by": "camera"})));
    for key in ["m_mode", "iso_manual", "exposure_in_limits", "day_end"] {
        assert!(!camera.contains(&key.to_string()), "{key}");
    }
}

/// 화이트밸런스 자동·DRO는 누가 노출을 쥐든 컷마다 밝기를 흔든다.
#[test]
fn 깜빡임을_만드는_항목은_그대로_본다() {
    let camera = keys(&cfg(json!({"exposure_by": "camera"})));
    assert!(camera.contains(&"wb_fixed".to_string()) && camera.contains(&"dro_off".to_string()));
}

#[test]
fn 컨트롤러가_노출을_쥐면_그대로_다_본다() {
    assert!(keys(&cfg(json!({}))).contains(&"m_mode".to_string()));
}

#[test]
fn 안_쓰는_예약_때문에_시간_동기화가_빨개지지_않는다() {
    let config = cfg(json!({"exposure_by": "camera", "night_lock_scheduled": true, "reference_ramp": true}));
    let items = by_key(judge(&good_status(), &config, &json!({}), false, None, None, None));
    assert_eq!(ok(&items, "time_sync"), Some(true));
}

// --- 2차 시뮬레이션 P1: 카메라가 셔터 목록을 안 줄 때 (A 모드) ---

fn a_mode_caps() -> Value {
    let mut caps = a7r4_caps();
    caps["shutter_speed"]["values"] = json!([]);
    caps
}

#[test]
fn 셔터_목록이_비어도_점검이_죽지_않는다() {
    for exposure_by in ["camera", "controller"] {
        let config = cfg(json!({"exposure_by": exposure_by}));
        let items = by_key(judge(&good_status(), &config, &a_mode_caps(), true, None, None, None));
        if exposure_by == "controller" {
            assert_eq!(ok(&items, "day_end"), None);
        }
    }
}

#[test]
fn 틀려도_찍히는_항목은_참고로_표시하고_필수는_그대로다() {
    let items = run(&good_status(), &config_with(json!({})), true);
    let advisory = |key: &str| items[key].advisory;
    assert!(advisory("dro_off") && advisory("auto_power_off"));
    assert!(!advisory("long_exposure_nr") && !advisory("drive_single"));
    assert!(!advisory("priority_key") && !advisory("connection"));
}

#[test]
fn 손떨림_보정이_켜져_있으면_빨강이다() {
    let items = run(&with_props(&[("steady_shot", prop(2, "ON"))]), &cfg(json!({})), true);
    assert_eq!(ok(&items, "steady_shot"), Some(false));
    assert!(detail(&items, "steady_shot").contains("켜짐"));
}

#[test]
fn 손떨림_보정이_꺼져_있으면_초록이다() {
    let items = run(&with_props(&[("steady_shot", prop(1, "OFF"))]), &cfg(json!({})), true);
    assert_eq!(ok(&items, "steady_shot"), Some(true));
}

/// a7R4는 SDK가 이 값을 안 준다 (데몬이 null로 보낸다) — 모름으로 띄우지 말고 넘어간다.
#[test]
fn 손떨림_보정을_안_알려주는_카메라는_항목이_없다() {
    let items = run(&with_props(&[("steady_shot", Value::Null)]), &cfg(json!({})), true);
    assert!(!items.contains_key("steady_shot"));
}

fn gap(changes: Value) -> Config {
    let mut merged = json!({"trigger": "usb", "interval_ramp": true, "night_lock_scheduled": true,
                            "night_lock_start": "19:40", "night_lock_end": "04:50",
                            "interval_ramp_start": "18:00", "interval_ramp_dawn_start": "04:55",
                            "interval_ramp_dawn_end": "06:30"});
    merged.as_object_mut().expect("객체").extend(changes.as_object().expect("객체").clone());
    cfg(merged)
}

/// 랩핑이 끝나야 셔터 상한이 풀린다 — 그 분에 고정이 걸리면 셔터를 못 늘린 채 고정된다 (2026-10-05).
#[test]
fn 간격_랩핑이_야간_고정과_맞붙으면_알린다() {
    let items = run(&good_status(), &gap(json!({"interval_ramp_end": "19:40"})), true);
    assert_eq!(ok(&items, "lock_gap"), Some(false));
    assert!(items["lock_gap"].advisory);
}

#[test]
fn 간격_랩핑이_5분_먼저_끝나면_통과() {
    let items = run(&good_status(), &gap(json!({"interval_ramp_end": "19:35"})), true);
    assert_eq!(ok(&items, "lock_gap"), Some(true));
}

#[test]
fn 새벽도_5분_틈이_있어야_한다() {
    let config = gap(json!({"interval_ramp_dawn_start": "04:50", "interval_ramp_end": "19:35"}));
    assert_eq!(ok(&run(&good_status(), &config, true), "lock_gap"), Some(false));
}

#[test]
fn 둘_중_하나만_쓰면_틈_항목이_없다() {
    let config = gap(json!({"night_lock_scheduled": false, "interval_ramp_end": "19:40"}));
    assert!(!run(&good_status(), &config, true).contains_key("lock_gap"));
}

#[test]
fn 셔터_최대는_카메라_표기로_적는다() {
    let items = run(&good_status(), &config_with(json!({"shutter_max": 1.0 / 3.0, "interval_s": 20})), true);
    assert!(detail(&items, "interval").contains("셔터 최대 1/3"), "{}", detail(&items, "interval"));
}
