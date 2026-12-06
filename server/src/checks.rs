//! 촬영 전 점검 (계획 8.1장). 카메라 상태(get_status)와 설정을 보고 항목마다 초록/빨강을 준다.
//!
//! ok: true = 정상, false = 이상, null = 아직 모름(연결 안 됨·연결 직후 자리표시자).

use std::collections::HashSet;

use serde::Serialize;

use crate::config::{Config, Trigger};
use crate::exposure_table::{Param, PerParam, axis_ev, build_ladders, display_of};
use crate::ipc_control::{Capabilities, Connection, Status};
use crate::overhead::min_interval;
use crate::prep::prepare;
use crate::ramping::minutes;
use crate::system::{DISK_WARN_BYTES, Snapshot, TEMP_WARN_C};

// 연결 직후 속성 캐시가 차기 전 값 (overhead_tool 실기). ISO AUTO(0xFFFFFF)와 겹쳐 ISO에는 안 쓴다
pub const PLACEHOLDER_RAWS: [i64; 3] = [0xFFFFFFFF, 0x00FFFFFF, 0xFFFE];
pub const EXPOSURE_PROGRAM_M: i64 = 1;
pub const FOCUS_MF: i64 = 1;
pub const DRIVE_SINGLE: i64 = 1;
pub const TRANS_SIZE_SMALL: i64 = 1;
pub const STORE_PC_AND_CARD: i64 = 3;
pub const PRIORITY_KEY_PC: i64 = 2;
pub const DRO_OFF: i64 = 0;
pub const WB_AUTO: [i64; 2] = [0x0000, 0x0001];
pub const LONG_EXPOSURE_NR_OFF: i64 = 1;
pub const STEADY_SHOT_OFF: i64 = 1;
pub const AUTO_POWER_OFF_TEMP_HIGH: i64 = 2;
pub const ISO_AUTO: i64 = 0xFFFFFF;
// 전원선을 꽂고 찍는 게 보통이라 "완충으로 시작"은 안 따진다. 이 밑이면 밤새 못 간다
pub const BATTERY_LOW_PERCENT: i64 = 30;
// 간격 랩핑이 끝나야 셔터 상한이 풀린다. 야간 고정이 걸리기 전에 맞바꾸기로 그 칸을 쓸 컷이 있어야 한다 (2026-10-05)
pub const LOCK_GAP_MIN: i64 = 5;
pub const DAY_MIN: i64 = 24 * 60;

pub const NOTE: &str = "장시간 노출 노이즈 감소(NR)는 끄고, RAW는 압축으로 두세요.";
pub const USB_WARNING: &str = "USB로 누르면 컨트롤러가 멈출 때 촬영도 멈춥니다.";
pub const NOT_READABLE: &str = "확인 못 함 (이 기기에서는 못 읽음)";

pub const CARD_SLOTS: [&str; 2] = ["media_slot1_remaining_number", "media_slot2_remaining_number"];

// 점검 항목 <- 그 항목이 읽는 카메라 속성 (get_status의 이름과 같다).
// 바디가 그 속성을 아예 안 내놓으면 "못 읽음"이 아니라 없는 항목이다 -> 화면에서 뺀다 (검토 A3).
// 여기 없는 항목(연결·인터벌·랩핑·시계·컨트롤러)은 카메라와 무관하므로 언제나 남는다
pub const CAMERA_ITEM_PROPS: [(&str, &[&str]); 14] = [
    ("m_mode", &["exposure_program_mode"]),
    ("mf", &["focus_mode"]),
    ("file_type", &["file_type", "still_image_trans_size"]),
    ("pc_transfer", &["still_image_store_destination"]),
    ("priority_key", &["priority_key_settings"]),
    ("drive_single", &["drive_mode"]),
    ("dro_off", &["dro"]),
    ("long_exposure_nr", &["long_exposure_nr"]),
    ("steady_shot", &["steady_shot"]),
    ("auto_power_off", &["auto_power_off_temperature"]),
    ("iso_manual", &["iso"]),
    ("wb_fixed", &["white_balance"]),
    ("battery", &["battery_remain"]),
    ("card", &["media_slot1_remaining_number", "media_slot2_remaining_number"]),
];

// 틀려도 촬영은 되는 항목 — "고쳐야 함"에 안 센다. 늘 빨간 게 떠 있으면 진짜 빨강을 놓친다.
// 장노출 NR·단사는 컷이 두 배로 밀리거나 한 번에 여러 장 찍혀 컷 수가 틀어지므로 필수에 남긴다
pub const ADVISORY_KEYS: [&str; 14] = [
    "dro_off",
    "wb_fixed",
    "file_type",
    "interval",
    "exposure_in_limits",
    "day_end",
    "interval_ramp",
    "lock_gap",
    "reference_ramp",
    "time_sync",
    "timezone",
    "auto_power_off",
    "battery",
    "controller_temp",
];

// 카메라가 노출을 쥐면 물어볼 게 아닌 항목들 (촬영방식 검토 3장 4).
// 화이트밸런스 고정·DRO 꺼짐은 남긴다 — 누가 노출을 쥐든 깜빡임을 만든다
pub const CAMERA_EXPOSURE_SKIP: [&str; 4] = ["m_mode", "iso_manual", "exposure_in_limits", "day_end"];

// 데몬이 주는 표시값(영어 약자·16진수) -> 사람이 읽는 말. 없는 값은 그대로 보인다
const VALUE_TEXT: [(&str, &[(&str, &str)]); 11] = [
    ("exposure_program_mode", &[("P", "P (자동)"), ("A", "A (조리개 우선)"), ("S", "S (셔터 우선)")]),
    ("still_image_trans_size", &[("SMALL", "작게"), ("ORIGINAL", "원본 크기")]),
    ("still_image_store_destination", &[("PC", "PC만"), ("CARD", "카드만"), ("PC+CARD", "PC와 카드")]),
    ("priority_key_settings", &[("PC", "PC 우선"), ("CAMERA", "카메라 우선")]),
    ("drive_mode", &[("SINGLE", "단사")]),
    ("dro", &[("OFF", "꺼짐"), ("0x1", "켜짐"), ("0x20", "자동")]),
    ("long_exposure_nr", &[("ON", "켜짐"), ("OFF", "꺼짐")]),
    ("steady_shot", &[("ON", "켜짐"), ("OFF", "꺼짐")]),
    ("auto_power_off_temperature", &[("STANDARD", "표준"), ("HIGH", "높음")]),
    ("iso", &[("ISO AUTO", "AUTO")]),
    ("white_balance", &[("AWB", "자동 (AWB)"), ("DAYLIGHT", "태양광"), ("K", "색온도 (K)")]),
];
// 목록에 없는 16진수는 "아닌 쪽"으로만 말한다 — 숫자를 보여 봐야 아무도 못 읽는다
const OTHER_TEXT: [(&str, &str); 3] = [("drive_mode", "단사 아님"), ("dro", "켜짐"), ("white_balance", "기타 고정값")];
fn connection_text(connection: Connection) -> &'static str {
    match connection {
        Connection::Connected => "연결됨",
        Connection::Disconnected => "안 붙음",
        Connection::Connecting => "찾는 중",
        Connection::Reconnecting => "다시 붙는 중",
        Connection::DaemonDown => "카메라 프로그램 꺼짐",
        Connection::Unknown => "unknown",
    }
}

fn lookup<'a>(table: &[(&str, &'a str)], key: &str) -> Option<&'a str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// 점검 항목 하나. ok가 None이면 아직 모른다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub key: &'static str,
    pub label: String,
    pub ok: Option<bool>,
    pub detail: String,
    /// 틀려도 촬영은 된다 — "고쳐야 함"에 안 센다
    pub advisory: bool,
}

/// 점검 화면이 받는 것.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub items: Vec<Item>,
    pub note: &'static str,
    pub usb_warning: &'static str,
}

fn item(key: &'static str, label: impl Into<String>, ok: Option<bool>, detail: impl Into<String>) -> Item {
    Item { key, label: label.into(), ok, detail: detail.into(), advisory: ADVISORY_KEYS.contains(&key) }
}

fn raw_of(props: &Status, name: &str, allow_placeholder: bool) -> Option<i64> {
    let raw = props.prop(name)?.raw;
    (allow_placeholder || !PLACEHOLDER_RAWS.contains(&raw)).then_some(raw)
}

fn raw(props: &Status, name: &str) -> Option<i64> {
    raw_of(props, name, false)
}

fn equals(props: &Status, name: &str, expected: i64) -> Option<bool> {
    raw(props, name).map(|r| r == expected)
}

fn display(props: &Status, name: &str) -> String {
    props.prop(name).map(|p| p.display.clone()).unwrap_or_default()
}

fn value_text(props: &Status, name: &str) -> String {
    let shown = display(props, name);
    if shown.is_empty() {
        return shown;
    }
    let known = VALUE_TEXT.iter().find(|(n, _)| *n == name).map_or(&[][..], |(_, table)| *table);
    if let Some(text) = lookup(known, &shown) {
        return text.into();
    }
    match lookup(&OTHER_TEXT, name) {
        Some(other) if shown.starts_with("0x") => other.into(),
        _ => shown,
    }
}

/// 오른쪽 칸 — 지금 카메라 값. 이름 칸은 "해야 할 것"이라 둘을 섞으면 꺼졌다는 건지 꺼야 한다는 건지 모른다.
fn now(props: &Status, name: &str) -> String {
    let text = value_text(props, name);
    if text.is_empty() { text } else { format!("지금: {text}") }
}

fn current(props: &Status) -> Option<PerParam<f64>> {
    let mut values = PerParam::default();
    for p in Param::ALL {
        values[p] = props.current(p)?;
    }
    Some(values)
}

/// 기록에 쓸 수 있는 카드의 남은 장수. 슬롯 하나만 보면 카드를 2번에 넣었을 때 "가득 참"이 된다.
pub fn card_remaining(props: &Status) -> Option<i64> {
    CARD_SLOTS.iter().filter_map(|name| raw(props, name)).max()
}

/// 랩핑 창과 야간고정 창이 겹치나. 랩핑 창은 자정을 안 넘고(Config가 막는다), 야간고정은 넘을 수 있다.
///
/// 야간고정 중에는 램핑이 통째로 멈추므로, 겹치면 기준밝기 랩핑도 그만큼 안 먹는다.
fn overlaps(start: &str, end: &str, lock_start: &str, lock_end: &str) -> bool {
    if lock_start <= lock_end {
        return start < lock_end && lock_start < end;
    }
    start < lock_end || lock_start < end
}

fn connection_item(status: &Status) -> Item {
    let connection = connection_text(status.connection);
    let detail = status
        .detail
        .clone()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| format!("지금: {} {connection}", status.model).replace("  ", " "));
    item("connection", "카메라 연결", Some(status.connection == Connection::Connected), detail)
}

fn camera_setting_items(props: &Status) -> Vec<Item> {
    let card_type = display(props, "file_type");
    let card_type = if card_type.is_empty() { card_type } else { format!("카드: {card_type}") };
    let file_type_detail: Vec<String> =
        [now(props, "still_image_trans_size"), card_type].into_iter().filter(|t| !t.is_empty()).collect();
    let setting = |key, label: &str, name, expected| item(key, label, equals(props, name, expected), now(props, name));
    vec![
        setting("m_mode", "촬영 모드 M", "exposure_program_mode", EXPOSURE_PROGRAM_M),
        setting("mf", "초점 MF", "focus_mode", FOCUS_MF),
        // 카드 기록 형식은 안 따진다 — RAW만으로 두어도 PC로는 작은 JPG가 온다 (실기 확인)
        item(
            "file_type",
            "PC로 보내는 사진 '작게'",
            equals(props, "still_image_trans_size", TRANS_SIZE_SMALL),
            file_type_detail.join(" · "),
        ),
        setting("pc_transfer", "저장 위치 'PC와 카드'", "still_image_store_destination", STORE_PC_AND_CARD),
        setting("priority_key", "PC 원격 우선", "priority_key_settings", PRIORITY_KEY_PC),
        setting("drive_single", "드라이브 단사", "drive_mode", DRIVE_SINGLE),
        setting("dro_off", "DRO 끄기", "dro", DRO_OFF),
        // 켜져 있으면 노출만큼 다시 찍어 컷 하나가 두 배 걸린다 — 밤에 컷이 통째로 밀린다
        setting("long_exposure_nr", "장노출 노이즈 감소 끄기", "long_exposure_nr", LONG_EXPOSURE_NR_OFF),
        // 밤새 돌다 카메라가 혼자 꺼지지 않게
        setting("auto_power_off", "자동 전원 OFF 온도 '높음'", "auto_power_off_temperature", AUTO_POWER_OFF_TEMP_HIGH),
    ]
}

fn camera_state_items(props: &Status, config: &Config) -> Vec<Item> {
    let mut items = Vec::new();
    // 삼각대 위에서 켜 두면 장노출이 흐려질 수 있다. a7R4처럼 이 값을 안 주는 카메라는 항목 없이 넘어간다
    if props.prop("steady_shot").is_some() {
        let ok = equals(props, "steady_shot", STEADY_SHOT_OFF);
        items.push(item("steady_shot", "손떨림 보정 끄기", ok, now(props, "steady_shot")));
    }
    let iso_manual = raw_of(props, "iso", true).map(|r| (r & ISO_AUTO) != ISO_AUTO);
    items.push(item("iso_manual", "ISO 수동 (AUTO 아님)", iso_manual, now(props, "iso")));
    let wb_fixed = raw(props, "white_balance").map(|wb| !WB_AUTO.contains(&wb));
    items.push(item("wb_fixed", "화이트밸런스 고정 (AWB 아님)", wb_fixed, now(props, "white_balance")));

    let battery = raw(props, "battery_remain");
    let low = battery.is_some_and(|b| b <= BATTERY_LOW_PERCENT);
    let battery_detail = battery.map_or(String::new(), |b| {
        format!("지금: {b}%{}", if low { " — 밤새 찍으려면 전원선을 꽂으세요" } else { "" })
    });
    let label = format!("카메라 배터리 {BATTERY_LOW_PERCENT}% 넘게");
    items.push(item("battery", label, battery.map(|_| !low), battery_detail));

    let shots = config.planned_shots;
    let remaining = card_remaining(props);
    let left = remaining.map_or("?".to_string(), |r| r.to_string());
    let card_detail = format!("찍을 예정 {shots}장 / 지금 남은 {left}장");
    items.push(item("card", "카드 남은 장수 충분", remaining.map(|r| shots <= r), card_detail));
    items
}

const IN_LIMITS_LABEL: &str = "셔터·조리개·ISO를 한도 안에";
const DAY_END_LABEL: &str = "ISO·조리개를 어두워질 때 쓸 자리에";

fn exposure_items(props: &Status, config: &Config, capabilities: Option<&Capabilities>) -> Vec<Item> {
    let (Some(current), Some(capabilities)) = (current(props), capabilities) else {
        return vec![item("exposure_in_limits", IN_LIMITS_LABEL, None, ""), item("day_end", DAY_END_LABEL, None, "")];
    };
    let limits = config.limits();
    let outside: Vec<String> = Param::ALL
        .into_iter()
        .filter(|&p| {
            let (a, b) = (axis_ev(p, limits[p].0), axis_ev(p, limits[p].1));
            let (low, high) = if a <= b { (a, b) } else { (b, a) };
            let ev = axis_ev(p, current[p]);
            !(low - 1e-9 <= ev && ev <= high + 1e-9)
        })
        .map(|p| display(props, p.name()))
        .collect();
    let in_limits_detail =
        if outside.is_empty() { String::new() } else { format!("지금 한도 밖: {}", outside.join(", ")) };
    let in_limits = item("exposure_in_limits", IN_LIMITS_LABEL, Some(outside.is_empty()), in_limits_detail);
    if !outside.is_empty() {
        return vec![in_limits, item("day_end", DAY_END_LABEL, None, "한도 밖이라 계산 안 함")];
    }
    // 촬영이 쓰는 사다리 그대로. 못 만들면(M 모드가 아니라 값 목록이 빔) 점검은 죽지 않고 모름으로 둔다
    let Ok(ladders) = build_ladders(capabilities, config) else {
        return vec![in_limits, item("day_end", DAY_END_LABEL, None, "카메라가 값 목록을 안 줘 계산 안 함")];
    };
    let plan = prepare(&ladders, &current, &config.order);
    let detail = if plan.steps.is_empty() { "" } else { "촬영 시작 때 정리 제안 있음" };
    vec![in_limits, item("day_end", DAY_END_LABEL, Some(plan.steps.is_empty()), detail)]
}

fn interval_item(config: &Config) -> Item {
    let shortest = min_interval(config.shutter_max, config.overhead_s);
    // 랩핑 중엔 짧은 쪽이 빡빡하다. 긴 쪽에서는 셔터가 더 풀린다
    let interval =
        if config.interval_ramp { config.interval_s.min(config.interval_ramp_to_s) } else { config.interval_s };
    let enough = interval >= shortest;
    let max = display_of(Param::ShutterSpeed, Some(config.shutter_max));
    let detail = if enough {
        format!("설정 {interval}초 / 셔터 최대 {max}면 최소 {shortest}초")
    } else {
        format!(
            "인터벌 {interval}초라 셔터를 {:.1}초까지만 씁니다 — 최대 {max}를 다 쓰려면 {shortest}초 필요",
            interval as f64 - config.overhead_s
        )
    };
    item("interval", "인터벌 충분", Some(enough), detail)
}

const DAWN_OFF: &str = " · 새벽 창 꺼짐 (자정 넘겨 찍으면 값이 튑니다)";

fn dawn_text(on: bool, start: &str, end: &str) -> String {
    if on { format!(" · 새벽 {start}~{end}에 되돌아옴") } else { DAWN_OFF.into() }
}

fn interval_ramp_item(c: &Config) -> Item {
    let usb = c.trigger == Trigger::Usb;
    let detail = format!(
        "저녁 {}~{} {}초 → {}초{}{}",
        c.interval_ramp_start,
        c.interval_ramp_end,
        c.interval_s,
        c.interval_ramp_to_s,
        dawn_text(c.interval_ramp_dawn, &c.interval_ramp_dawn_start, &c.interval_ramp_dawn_end),
        if usb { "" } else { " — 외부 릴리즈로는 안 됩니다" }
    );
    item("interval_ramp", "간격 랩핑은 USB 셔터로", Some(usb), detail)
}

fn reference_ramp_item(c: &Config) -> Item {
    let mut windows = vec![(&c.reference_ramp_start, &c.reference_ramp_end)];
    if c.reference_ramp_dawn {
        windows.push((&c.reference_ramp_dawn_start, &c.reference_ramp_dawn_end));
    }
    let clash =
        c.night_lock_scheduled && windows.iter().any(|(a, b)| overlaps(a, b, &c.night_lock_start, &c.night_lock_end));
    let mut detail = format!(
        "저녁 {}~{} {:+.1} EV{}",
        c.reference_ramp_start,
        c.reference_ramp_end,
        c.reference_ramp_ev,
        dawn_text(c.reference_ramp_dawn, &c.reference_ramp_dawn_start, &c.reference_ramp_dawn_end)
    );
    if clash {
        detail += &format!(
            " — 야간 고정 예약({}~{})과 겹쳐 겹친 동안은 랩핑이 멈춥니다",
            c.night_lock_start, c.night_lock_end
        );
    }
    item("reference_ramp", "기준밝기 랩핑이 야간 고정과 안 겹침", Some(!clash), detail)
}

/// start에서 end까지 앞으로 몇 분. 자정을 넘으면 돌아간다.
fn ahead(start: &str, end: &str) -> i64 {
    (minutes(end) - minutes(start)).rem_euclid(DAY_MIN)
}

/// 간격 랩핑과 야간 고정 사이 틈. 붙어 있으면 셔터를 다 못 늘린 채 고정된다 (8번 검토).
fn lock_gap_item(c: &Config) -> Item {
    let mut pairs = vec![("저녁", &c.interval_ramp_end, &c.night_lock_start)];
    if c.interval_ramp_dawn {
        pairs.push(("새벽", &c.night_lock_end, &c.interval_ramp_dawn_start));
    }
    // 틈이 반나절을 넘으면 거꾸로 겹친 것이다 (랩핑이 고정 뒤에 끝남)
    let bad: Vec<&str> = pairs
        .iter()
        .filter(|(_, a, b)| !(LOCK_GAP_MIN..=DAY_MIN / 2).contains(&ahead(a, b)))
        .map(|(n, _, _)| *n)
        .collect();
    let mut detail =
        format!("간격 랩핑 끝 {} · 야간 고정 {}~{}", c.interval_ramp_end, c.night_lock_start, c.night_lock_end);
    if c.interval_ramp_dawn {
        detail += &format!(" · 새벽 랩핑 시작 {}", c.interval_ramp_dawn_start);
    }
    if !bad.is_empty() {
        detail += &format!(
            " — {} 틈이 {LOCK_GAP_MIN}분보다 짧습니다. 셔터를 다 못 늘린 채 고정됩니다 (간격 랩핑 [시간 알아서 채우기]를 누르면 맞춰집니다)",
            bad.join("·")
        );
    }
    item("lock_gap", format!("간격 랩핑과 야간 고정 사이 {LOCK_GAP_MIN}분 틈"), Some(bad.is_empty()), detail)
}

fn ramp_items(config: &Config) -> Vec<Item> {
    let mut items = Vec::new();
    if config.interval_ramp {
        items.push(interval_ramp_item(config));
    }
    if config.interval_ramp && config.night_lock_scheduled {
        items.push(lock_gap_item(config));
    }
    if config.reference_ramp {
        items.push(reference_ramp_item(config));
    }
    items
}

fn clock_items(config: &Config, time_synced: bool, tz_match: Option<bool>) -> Vec<Item> {
    let needs_clock = config.uses_clock();
    let detail = match (time_synced, needs_clock) {
        (true, _) => "지금: 맞춤",
        (false, true) => "지금: 안 맞춤 — 예약 야간고정·기준밝기 랩핑에 필요",
        (false, false) => "예약을 안 써서 필요 없음",
    };
    let mut items = vec![item("time_sync", "시간 맞추기", Some(time_synced || !needs_clock), detail)];
    if needs_clock {
        // 시각이 맞아도 시간대가 다르면 "시:분"이 통째로 어긋난다 (컨트롤러 기본은 UTC)
        let detail = match tz_match {
            Some(true) => "지금: 같음",
            Some(false) => "지금: 다름 — 예약·랩핑 시각이 어긋납니다",
            None => "폰에서 화면을 한 번 열면 확인됩니다",
        };
        items.push(item("timezone", "컨트롤러 시간대를 폰과 같게", tz_match, detail));
    }
    items
}

/// 시작 전에 컨트롤러가 이미 뜨겁거나 꽉 찼으면 그때 알아야 한다 (웹화면 계획 5장).
fn controller_items(system: &Snapshot) -> Vec<Item> {
    let temp = system.temp_c;
    let under_voltage = system.under_voltage_now;
    let free = system.disk_free_bytes.map(|f| f as f64);
    vec![
        item(
            "controller_temp",
            format!("컨트롤러 온도 {TEMP_WARN_C:.0}°C 밑"),
            temp.map(|t| t < TEMP_WARN_C),
            temp.map_or(NOT_READABLE.to_string(), |t| format!("지금: {t:.0}°C")),
        ),
        item(
            "controller_disk",
            "컨트롤러 저장공간 충분",
            free.map(|f| f >= DISK_WARN_BYTES as f64),
            free.map_or(String::new(), |f| format!("지금: {:.1}GB 남음", f / 1e9)),
        ),
        item(
            "controller_power",
            "컨트롤러 전원 충분",
            under_voltage.map(|u| !u),
            under_voltage.map_or(NOT_READABLE, |u| if u { "지금: 모자람" } else { "지금: 충분" }),
        ),
    ]
}

/// 지원 목록을 모르면 아무것도 안 숨긴다 — 멀쩡한 항목을 지우는 게 더 나쁘다.
fn is_shown(key: &str, supported: Option<&HashSet<String>>) -> bool {
    let Some(supported) = supported else {
        return true;
    };
    match CAMERA_ITEM_PROPS.iter().find(|(k, _)| *k == key) {
        Some((_, props)) => props.iter().any(|p| supported.contains(*p)),
        None => true,
    }
}

pub fn evaluate(
    status: &Status,
    config: &Config,
    capabilities: Option<&Capabilities>,
    time_synced: bool,
    system: Option<&Snapshot>,
    tz_match: Option<bool>,
    supported: Option<&HashSet<String>>,
) -> Vec<Item> {
    let props = status;
    let mut items = vec![connection_item(status)];
    items.extend(camera_setting_items(props));
    items.extend(camera_state_items(props, config));
    items.extend(exposure_items(props, config, capabilities));
    items.push(interval_item(config));
    items.extend(ramp_items(config));
    items.extend(clock_items(config, time_synced, tz_match));
    if let Some(system) = system {
        items.extend(controller_items(system));
    }
    items
        .into_iter()
        .filter(|i| !(config.camera_exposure() && CAMERA_EXPOSURE_SKIP.contains(&i.key)))
        .filter(|i| is_shown(i.key, supported))
        .collect()
}

#[cfg(test)]
mod tests;
