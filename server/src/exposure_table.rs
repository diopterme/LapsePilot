//! 카메라가 준 가능값 목록 -> EV 순으로 세운 사다리 (계획 7장 "사다리 만들기").
//!
//! 사다리 한 칸은 [`Rung`]이다. 데몬이 준 항목에서 계산값을 뽑아 새로 만든다 (원본은 안 바꾼다).
//!   셔터:   natural = 표시값 초, ev = log2(실제 노출)
//!   조리개: natural = F, ev = 2 x log2(F)
//!   ISO:    natural = iso, ev = log2(iso / 100)
//!
//! 사다리는 ev 오름차순. 밝게 하려면 셔터·ISO는 위로, 조리개는 아래로 간다.

use std::ops::{Index, IndexMut};

use serde::{Deserialize, Serialize};

use crate::Invalid;
use crate::config::Config;
use crate::ipc_control::{Capabilities, Capability, PropValue};

/// 노출 세 요소. JSON 이름은 데몬·화면과 같다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Param {
    ShutterSpeed,
    FNumber,
    Iso,
}

impl Param {
    pub const ALL: [Param; 3] = [Param::ShutterSpeed, Param::FNumber, Param::Iso];

    pub fn name(self) -> &'static str {
        match self {
            Param::ShutterSpeed => "shutter_speed",
            Param::FNumber => "f_number",
            Param::Iso => "iso",
        }
    }

    pub fn from_name(name: &str) -> Option<Param> {
        Param::ALL.into_iter().find(|p| p.name() == name)
    }

    pub fn label(self) -> &'static str {
        match self {
            Param::ShutterSpeed => "셔터",
            Param::FNumber => "조리개",
            Param::Iso => "ISO",
        }
    }

    /// 한 칸 밝게 갈 때 사다리 index가 움직이는 방향.
    pub fn brighter_step(self) -> i64 {
        match self {
            Param::FNumber => -1,
            _ => 1,
        }
    }

    /// 데몬 항목에서 사람이 고르는 값(한도·EXIF 비교)이 들어 있는 키. 데몬 JSON을 흉내 내는 시험이 쓴다.
    #[cfg(test)]
    pub fn natural_key(self) -> &'static str {
        match self {
            Param::ShutterSpeed => "seconds_shown",
            Param::FNumber => "f",
            Param::Iso => "iso",
        }
    }
}

/// 세 요소마다 값 하나씩. JSON으로는 `{"shutter_speed": .., "f_number": .., "iso": ..}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PerParam<T> {
    pub shutter_speed: T,
    pub f_number: T,
    pub iso: T,
}

impl<T> PerParam<T> {
    pub fn from_fn(mut f: impl FnMut(Param) -> T) -> Self {
        PerParam { shutter_speed: f(Param::ShutterSpeed), f_number: f(Param::FNumber), iso: f(Param::Iso) }
    }

    pub fn map<U>(&self, mut f: impl FnMut(Param, &T) -> U) -> PerParam<U> {
        PerParam::from_fn(|p| f(p, &self[p]))
    }

    pub fn iter(&self) -> impl Iterator<Item = (Param, &T)> {
        Param::ALL.into_iter().map(move |p| (p, &self[p]))
    }
}

impl<T> Index<Param> for PerParam<T> {
    type Output = T;
    fn index(&self, param: Param) -> &T {
        match param {
            Param::ShutterSpeed => &self.shutter_speed,
            Param::FNumber => &self.f_number,
            Param::Iso => &self.iso,
        }
    }
}

impl<T> IndexMut<Param> for PerParam<T> {
    fn index_mut(&mut self, param: Param) -> &mut T {
        match param {
            Param::ShutterSpeed => &mut self.shutter_speed,
            Param::FNumber => &mut self.f_number,
            Param::Iso => &mut self.iso,
        }
    }
}

/// 사다리 한 칸.
#[derive(Debug, Clone, PartialEq)]
pub struct Rung {
    pub raw: i64,
    pub display: String,
    pub ev: f64,
    /// 사람이 보는 값: 셔터 표시값 초, F값, ISO
    pub natural: f64,
}

impl Rung {
    /// 셔터 칸의 실제 노출 초. 15" = 16초.
    pub fn seconds_true(&self) -> f64 {
        true_exposure(self.natural)
    }
}

pub type Ladder = Vec<Rung>;
pub type Ladders = PerParam<Ladder>;

// 조리개·ISO 표시값은 반올림된 숫자라 EV가 1/3스톱에서 조금씩 어긋난다 (f/4.5 = 4.34).
// 1/6스톱 격자에 맞추면 1/3스톱·1/2스톱 사다리가 둘 다 정확히 떨어진다.
const EV_GRID: f64 = 6.0;
const EV_EPS: f64 = 1e-9;

/// 소니 셔터 표시값 -> 실제 노출 초 (계획 9.1장). 15" = 16초.
pub fn true_exposure(seconds_shown: f64) -> f64 {
    2f64.powf((seconds_shown.log2() * 3.0).round() / 3.0)
}

fn snap(ev: f64) -> f64 {
    (ev * EV_GRID).round() / EV_GRID
}

/// 사람이 보는 값 하나 -> 사다리 EV. 셔터는 표시값을 받는다.
pub fn axis_ev(axis: Param, natural: f64) -> f64 {
    match axis {
        Param::ShutterSpeed => true_exposure(natural).log2(),
        Param::FNumber => snap(2.0 * natural.log2()),
        Param::Iso => snap((natural / 100.0).log2()),
    }
}

fn is_usable(axis: Param, item: &PropValue) -> bool {
    let positive = item.natural(axis).unwrap_or(0.0) > 0.0;
    match axis {
        Param::ShutterSpeed => !item.is_bulb.unwrap_or(false) && positive,
        Param::FNumber => item.is_valid.unwrap_or(true) && positive,
        Param::Iso => !item.is_auto.unwrap_or(false) && positive,
    }
}

pub fn build_ladder(values: &[PropValue], axis: Param) -> Ladder {
    let mut ladder: Ladder = Vec::new();
    for item in values.iter().filter(|item| is_usable(axis, item)) {
        let natural = item.natural(axis).unwrap_or(0.0);
        let ev = axis_ev(axis, natural);
        // 같은 밝기 칸이 두 번 있으면 (기종에 따라 확장 ISO가 겹친다) 램핑이 제자리걸음을 한다 — 앞의 것만 둔다
        if ladder.iter().any(|r| r.ev == ev) {
            continue;
        }
        ladder.push(Rung { raw: item.raw, display: item.display.clone(), ev, natural });
    }
    ladder.sort_by(|a, b| a.ev.total_cmp(&b.ev));
    ladder
}

// 카메라가 값 목록을 안 주는 항목(수동 렌즈의 조리개 등)을 대신할 한 칸. EV 0이라 밝기 계산에 안 끼어든다.
// 표시값은 계산에 쓰이지 않는다 — index_of가 한 칸 사다리를 바로 0으로 돌려준다
fn fixed_natural(axis: Param) -> f64 {
    match axis {
        Param::Iso => 100.0,
        _ => 1.0,
    }
}

fn fixed_display(axis: Param) -> &'static str {
    match axis {
        Param::ShutterSpeed => "--\"",
        Param::FNumber => "f/--",
        Param::Iso => "ISO --",
    }
}

/// 값 목록이 빈 항목의 한 칸짜리 사다리. 카메라가 지금 값을 알려주면 그 표시를 쓴다.
pub fn fixed_entry(axis: Param, capability: Option<&Capability>) -> Rung {
    let current = capability.and_then(|c| c.current.as_ref());
    let raw = current.map_or(0, |c| c.raw);
    let display = current.map(|c| c.display.as_str()).filter(|d| !d.is_empty()).unwrap_or(fixed_display(axis));
    Rung { raw, display: display.to_string(), ev: 0.0, natural: fixed_natural(axis) }
}

/// 1/3"(0.333)과 0.4" 사이 — 이보다 길면 초로 적는다.
const SECONDS_FROM: f64 = 0.35;

/// 사다리 밖의 값도 카메라 표기로 쓴다 — 카메라가 노출을 쥐면 사진 값이 한도 밖일 수 있다.
pub fn display_of(axis: Param, natural: Option<f64>) -> String {
    let Some(natural) = natural.filter(|n| *n != 0.0) else {
        return "—".into();
    };
    match axis {
        // 소니 표기: 1/3까지는 분수, 0.4초부터는 초를 소수 한 자리로 (0.625 → 0.6")
        Param::ShutterSpeed if natural < SECONDS_FROM => format!("1/{}", (1.0 / natural).round()),
        Param::ShutterSpeed => format!("{}\"", (natural * 10.0).round() / 10.0),
        Param::FNumber => format!("f/{natural}"),
        Param::Iso => format!("ISO {natural}"),
    }
}

/// 사용자 한도(표시값 기준) 안의 칸만 남긴다. 한도는 EV로 비교해 반올림 차이를 흡수한다.
pub fn limit_ladder(ladder: &[Rung], axis: Param, low: f64, high: f64) -> Ladder {
    let (a, b) = (axis_ev(axis, low), axis_ev(axis, high));
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    ladder.iter().filter(|r| lo - EV_EPS <= r.ev && r.ev <= hi + EV_EPS).cloned().collect()
}

/// 가장 가까운 칸의 index. EXIF 값처럼 표시값·실제값 어느 쪽이 와도 같은 칸이 나온다.
/// 사다리는 늘 한 칸 이상이다 (build_ladders가 빈 항목을 고정 칸으로 채운다).
pub fn index_of(ladder: &[Rung], natural: f64, axis: Param) -> usize {
    if ladder.len() <= 1 {
        return 0; // 갈 곳이 한 칸뿐 — 고정 사다리의 가짜 표시값을 계산하지 않는다
    }
    let target = axis_ev(axis, natural);
    let mut best = 0;
    for (i, rung) in ladder.iter().enumerate() {
        if (rung.ev - target).abs() < (ladder[best].ev - target).abs() {
            best = i;
        }
    }
    best
}

/// 값이 정말 이 칸인가. index_of는 한도 밖 값도 가장 가까운 칸으로 바꾸므로 "같은 칸"을 그걸로 보면 안 된다
/// (카메라 15", 한도 8" -> 8" 칸으로 읽혀 셔터를 안 바꿨다).
pub fn is_on_rung(rung: &Rung, natural: f64, axis: Param) -> bool {
    (rung.ev - axis_ev(axis, natural)).abs() < EV_EPS
}

pub fn nearest(ladder: &[Rung], natural: f64, axis: Param) -> &Rung {
    &ladder[index_of(ladder, natural, axis)]
}

pub fn param_prefix(param: Param) -> String {
    // ISO 표시값에는 이미 "ISO"가 붙어 있다
    match param {
        Param::Iso => String::new(),
        other => format!("{} ", other.label()),
    }
}

pub fn change_text(param: Param, before: &str, after: &str) -> String {
    format!("{}{before} -> {after}", param_prefix(param))
}

/// 조정 순서에 든 항목만 값 목록이 꼭 있어야 한다.
///
/// 수동 렌즈는 조리개 목록을 안 준다. 그 항목을 조정 순서에서 뺐다면 한 칸짜리 고정 사다리로 두고 찍는다.
/// 카메라에 노출을 맡기면 A·S·P 모드라 카메라가 자기가 정하는 항목의 목록을 안 준다 — 조정 순서가 없는 셈이다.
pub fn build_ladders(capabilities: &Capabilities, config: &Config) -> Result<Ladders, Invalid> {
    let limits = config.limits();
    let mut empty = Vec::new();
    let ladders = PerParam::from_fn(|param| {
        let capability = capabilities[param].as_ref();
        let values = capability.map_or(&[][..], |c| c.values.as_slice());
        let (low, high) = limits[param];
        let ladder = limit_ladder(&build_ladder(values, param), param, low, high);
        if ladder.is_empty() {
            empty.push(param);
            return vec![fixed_entry(param, capability)];
        }
        ladder
    });
    let order: &[Param] = if config.camera_exposure() { &[] } else { &config.order };
    let blocked: Vec<&str> = order.iter().filter(|p| empty.contains(p)).map(|p| p.name()).collect();
    if !blocked.is_empty() {
        return Err(Invalid(format!("한도 안에 카메라가 가진 값이 없다: {}", blocked.join(", "))));
    }
    Ok(ladders)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// 데몬이 보내는 그대로의 JSON — 가짜 데몬과 값 목록을 고치는 시험이 쓴다.
    pub(crate) fn a7r4_caps() -> Value {
        let text = include_str!("../tests/data/capabilities_a7r4.json");
        serde_json::from_str(text).expect("a7R4 값 목록")
    }

    pub(crate) fn caps_of(caps: &Value) -> Capabilities {
        serde_json::from_value(caps.clone()).expect("값 목록 모양")
    }

    pub(crate) fn a7r4() -> Capabilities {
        caps_of(&a7r4_caps())
    }

    pub(crate) fn items(values: Value) -> Vec<PropValue> {
        serde_json::from_value(values).expect("값 모양")
    }

    fn values(caps: &Capabilities, param: Param) -> Vec<PropValue> {
        caps[param].as_ref().expect("값 목록").values.clone()
    }

    #[test]
    fn 셔터_목록을_ev_순으로_세운다() {
        let items = items(json!([
            {"raw": 2, "display": "15\"", "seconds_shown": 15.0},
            {"raw": 1, "display": "1/125", "seconds_shown": 0.008},
        ]));
        let ladder = build_ladder(&items, Param::ShutterSpeed);
        let seconds: Vec<f64> = ladder.iter().map(Rung::seconds_true).collect();
        assert_eq!(seconds, vec![0.0078125, 16.0]); // 표시값 아님
    }

    #[test]
    fn 표시값을_실제_노출로_바꾼다() {
        assert_eq!(true_exposure(15.0), 16.0);
        assert_eq!(true_exposure(30.0), 32.0);
        assert_eq!((true_exposure(13.0) * 1000.0).round() / 1000.0, 12.699);
        assert_eq!(true_exposure(8.0), 8.0);
    }

    #[test]
    fn ev는_실제_노출로_계산한다() {
        let one = items(json!([{"raw": 2, "display": "15\"", "seconds_shown": 15.0}]));
        let ladder = build_ladder(&one, Param::ShutterSpeed);
        assert_eq!(ladder[0].ev, 4.0);
    }

    #[test]
    fn 조리개와_iso는_1_3스톱이_정확히_맞게_ev를_준다() {
        let caps = a7r4();
        let f = build_ladder(&values(&caps, Param::FNumber), Param::FNumber);
        let iso = build_ladder(&values(&caps, Param::Iso), Param::Iso);
        let f4 = index_of(&f, 4.0, Param::FNumber);
        assert!((f[f4 + 1].ev - f[f4].ev - 1.0 / 3.0).abs() < 1e-9);
        let i100 = index_of(&iso, 100.0, Param::Iso);
        assert!((iso[i100 + 1].ev - iso[i100].ev - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn iso_auto와_bulb는_사다리에서_뺀다() {
        let caps = a7r4();
        let iso_values = values(&caps, Param::Iso);
        let ladder = build_ladder(&iso_values, Param::Iso);
        assert_eq!(ladder.len(), iso_values.len() - 1);
        let mut shutter = values(&caps, Param::ShutterSpeed);
        shutter.extend(items(json!([{"raw": 0, "display": "BULB", "is_bulb": true, "seconds_shown": 0.0}])));
        let ladder = build_ladder(&shutter, Param::ShutterSpeed);
        assert!(ladder.iter().all(|r| r.display != "BULB"));
    }

    #[test]
    fn exif_셔터값을_가장_가까운_칸으로_바꾼다() {
        let caps = a7r4();
        let ladder = build_ladder(&values(&caps, Param::ShutterSpeed), Param::ShutterSpeed);
        assert_eq!(nearest(&ladder, 15.0, Param::ShutterSpeed).display, "15\""); // 표시값으로 적혀도
        assert_eq!(nearest(&ladder, 16.0, Param::ShutterSpeed).display, "15\""); // 실제값으로 적혀도
    }

    #[test]
    fn 한도로_자르면_그_안의_칸만_남는다() {
        let caps = a7r4();
        let ladder = limit_ladder(&build_ladder(&values(&caps, Param::Iso), Param::Iso), Param::Iso, 100.0, 6400.0);
        assert_eq!(ladder[0].natural, 100.0);
        assert_eq!(ladder.last().expect("칸").natural, 6400.0);
    }

    #[test]
    fn 같은_밝기_칸이_두_번_나오면_하나만_남긴다() {
        // 다른 기종은 ISO 목록에 확장 ISO가 같은 숫자로 또 나온다 (검토 L10)
        let items = items(json!([
            {"raw": 100, "iso": 100, "is_auto": false},
            {"raw": 0x1000064, "iso": 100, "is_auto": false},
            {"raw": 200, "iso": 200, "is_auto": false},
        ]));
        let ladder = build_ladder(&items, Param::Iso);
        assert_eq!(ladder.iter().map(|r| r.natural).collect::<Vec<_>>(), vec![100.0, 200.0]);
        assert_eq!(ladder[0].raw, 100); // 앞의 것을 남긴다
    }

    #[test]
    fn 사다리_밖_값도_카메라_표기로_쓴다() {
        assert_eq!(display_of(Param::ShutterSpeed, Some(0.004)), "1/250");
        assert_eq!(display_of(Param::ShutterSpeed, Some(15.0)), "15\"");
        // 소니는 0.4초부터 초로 적는다 (1/3 다음 칸이 0.4")
        assert_eq!(display_of(Param::ShutterSpeed, Some(1.0 / 3.0)), "1/3");
        assert_eq!(display_of(Param::ShutterSpeed, Some(0.4)), "0.4\"");
        assert_eq!(display_of(Param::ShutterSpeed, Some(0.625)), "0.6\"");
        assert_eq!(display_of(Param::ShutterSpeed, Some(1.3)), "1.3\"");
        assert_eq!(display_of(Param::FNumber, Some(2.8)), "f/2.8");
        assert_eq!(display_of(Param::Iso, Some(6400.0)), "ISO 6400");
        assert_eq!(display_of(Param::Iso, None), "—");
    }
}
