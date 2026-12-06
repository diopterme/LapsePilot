//! 해와 달 (기준밝기 랩핑의 추천 시간).
//!
//! 순수 계산이라 인터넷이 없어도 된다. 해·달·별의 위치는 skymath(Meeus 식)에서 받고,
//! 뜨고 지는 때와 박명은 높이가 기준을 지나는 때를 찾아서 낸다 — 백야·극야도 같은 길로 처리된다.
//! 필요한 건 맞는 시계(timesync)와 위경도뿐이다 — 100km 틀려도 결과는 몇 분 차이다.
//!
//! 박명 = 해가 진 뒤 하늘에 남는 빛. 태양이 지평선 아래 몇 도까지 내려갔나로 나눈다.
//!   시민박명 끝 (-6°)   눈으로 "어두워졌다"고 느끼는 때
//!   항해박명 끝 (-12°)  하늘에 푸른 기만 남음
//!   천문박명 끝 (-18°)  완전한 암흑
//!
//! 달도 같이 본다 — 밤 밝기를 실제로 바꾸는 건 달이다. 보름달이 뜨면 몇 스톱이 밝아지고
//! 지면 다시 어두워진다. 랩핑이 그걸 모르면 달이 뜨고 지는 때에 엉뚱한 방향으로 움직인다.
//!
//! 은하수 중심도 본다 (밤 시간표에 "언제 찍을 수 있나"를 그리려고).

mod sky;

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, TimeDelta};
use serde::Serialize;
use skymath::Location;

// 달의 나이는 0~28 (0 삭, 7 상현, 14 보름, 21 하현) — 화면이 이 눈금으로 달 모양을 그린다
const MOON_PHASE_CYCLE: f64 = 28.0;
const MOON_PHASE_NAMES: [&str; 8] =
    ["삭", "초승달", "상현달", "상현 지난 달", "보름달", "보름 지난 달", "하현달", "그믐달"];

// 윗가장자리가 지평선에 걸치는 때의 가운데 높이: 대기 굴절 34′ + 겉보기 반지름 16′ (USNO·NOAA와 같은 정의)
const RISE_SET: f64 = -50.0 / 60.0;
const CIVIL: f64 = -6.0;
const NAUTICAL: f64 = -12.0;
const ASTRONOMICAL: f64 = -18.0;
const MOON_STEP: TimeDelta = TimeDelta::minutes(5);

type Moment = DateTime<FixedOffset>;

/// HH:MM 문자열. 그 날 해가 그만큼 안 내려가거나 안 올라오면 None (고위도 백야·극야).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Times {
    pub sunrise: Option<String>,
    pub sunset: Option<String>,
    pub civil_dusk: Option<String>,
    pub nautical_dusk: Option<String>,
    pub dark: Option<String>,
    pub dark_end: Option<String>,
    pub civil_dawn: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moon {
    pub phase: f64,
    pub phase_name: &'static str,
    pub illumination: f64,
    pub rise: Option<String>,
    pub set: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Span {
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MilkyWay {
    pub start: String,
    pub end: String,
    pub peak: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkyTrack {
    pub step_min: i64,
    pub moon: Vec<f64>,
    pub milky: Vec<f64>,
}

/// 가장 가까운 분으로 (천문력 표가 그렇게 적는다).
fn hm(moment: Moment) -> String {
    (moment + TimeDelta::seconds(30)).format("%H:%M").to_string()
}

fn at_local(date: NaiveDate, hour: u32, tz: FixedOffset) -> Moment {
    let local = date.and_time(NaiveTime::from_hms_opt(hour, 0, 0).expect("0~23시"));
    local.and_local_timezone(tz).single().expect("고정 시차는 한 가지로 정해진다")
}

/// 그 날짜(현지) 0시부터 다음 날 0시까지.
fn day(date: NaiveDate, tz: FixedOffset) -> (Moment, Moment) {
    let start = at_local(date, 0, tz);
    (start, start + TimeDelta::days(1))
}

fn noon(date: NaiveDate, tz: FixedOffset) -> Moment {
    at_local(date, 12, tz)
}

pub fn times(latitude: f64, longitude: f64, date: NaiveDate, tz: FixedOffset) -> Times {
    let site = sky::site(latitude, longitude);
    let (start, end) = day(date, tz);
    let sun = |threshold, rising| sky::crossing(|t| sky::sun_altitude(&site, t), threshold, rising, start, end).map(hm);
    Times {
        sunrise: sun(RISE_SET, true),
        sunset: sun(RISE_SET, false),
        civil_dusk: sun(CIVIL, false),
        nautical_dusk: sun(NAUTICAL, false),
        dark: sun(ASTRONOMICAL, false),
        dark_end: sun(ASTRONOMICAL, true),
        civil_dawn: sun(CIVIL, true),
    }
}

/// 그 날 달이 뜨고 지는 때와 얼마나 찼는가.
///
/// 뜨기만 하고 자정을 넘겨 지는 날이 있다 — 그런 날의 set은 None이다 (다음 날짜에 잡힌다).
pub fn moon(latitude: f64, longitude: f64, date: NaiveDate, tz: FixedOffset) -> Moon {
    let site = sky::site(latitude, longitude);
    let (start, end) = day(date, tz);
    let event = |rising| sky::crossing(|t| sky::moon_altitude(&site, t), RISE_SET, rising, start, end).map(hm);
    // 오늘 밤 한가운데의 달 — 밤 밝기를 정하는 건 그때의 달이다
    let (phase, illumination) = sky::moon_phase(noon(date, tz) + TimeDelta::hours(12));
    let eighth = MOON_PHASE_CYCLE / MOON_PHASE_NAMES.len() as f64;
    Moon {
        phase,
        phase_name: MOON_PHASE_NAMES[((phase + eighth / 2.0) / eighth) as usize % MOON_PHASE_NAMES.len()],
        illumination,
        rise: event(true),
        set: event(false),
    }
}

fn samples(start: Moment, end: Moment) -> Vec<Moment> {
    let micros = |delta: TimeDelta| delta.num_microseconds().expect("몇십만 년 안쪽");
    let count = micros(end - start) / micros(MOON_STEP);
    (0..=count).map(|i| start + MOON_STEP * i as i32).collect()
}

/// start~end를 5분마다 보고 keep(시각)이 참인 동안을 잇는다. 양 끝은 5분 안쪽으로 잘린다. 한 점짜리는 버린다.
fn runs(start: Moment, end: Moment, keep: impl Fn(Moment) -> bool) -> Vec<(Moment, Moment)> {
    let flagged: Vec<(Moment, bool)> = samples(start, end).into_iter().map(|t| (t, keep(t))).collect();
    flagged
        .chunk_by(|a, b| a.1 == b.1)
        .filter(|group| group[0].1 && group.len() > 1)
        .map(|group| (group[0].0, group[group.len() - 1].0))
        .collect()
}

/// 가장 긴 때. 길이가 같으면 먼저 온 것.
fn longest(runs: Vec<(Moment, Moment)>) -> Option<(Moment, Moment)> {
    runs.into_iter().reduce(|best, run| if run.1 - run.0 > best.1 - best.0 { run } else { best })
}

/// 달이 떠 있는(up) / 진 동안. 뜨고 지는 시각과 같은 기준(윗가장자리)으로 본다.
///
/// 달이 뜨고 지는 시각은 날짜마다 따로 잡혀 자정을 넘는 밤을 잇기 어렵다 — 그래서 고도를 직접 본다.
fn moon_runs(site: &Location, start: Moment, end: Moment, up: bool) -> Vec<(Moment, Moment)> {
    runs(start, end, |t| (sky::moon_altitude(site, t) >= RISE_SET) == up)
}

/// 오늘 밤(낮 12시 ~ 다음 날 낮 12시) 완전한 암흑의 시작과 끝. 암흑이 안 오는 밤은 None.
fn dark(site: &Location, date: NaiveDate, tz: FixedOffset) -> Option<(Moment, Moment)> {
    let (start, end) = (noon(date, tz), noon(date, tz) + TimeDelta::days(1));
    let sun = |t| sky::sun_altitude(site, t);
    let dusk = sky::crossing(sun, ASTRONOMICAL, false, start, end)?;
    Some((dusk, sky::crossing(sun, ASTRONOMICAL, true, dusk, end)?))
}

fn span((start, end): (Moment, Moment)) -> Span {
    Span { start: hm(start), end: hm(end) }
}

/// 하늘 막대(그 날 낮 12시 ~ 다음 날 낮 12시)에서 달이 떠 있는 때들. 초승달도 달로 친다.
pub fn moon_up(latitude: f64, longitude: f64, date: NaiveDate, tz: FixedOffset) -> Vec<Span> {
    let start = noon(date, tz);
    moon_runs(&sky::site(latitude, longitude), start, start + TimeDelta::days(1), true).into_iter().map(span).collect()
}

/// 오늘 밤 완전한 암흑 가운데 달이 지평선 아래 있는 가장 긴 때 (야간 고정 "달 없을 때만").
///
/// 어느 끝이든 5분 안쪽으로 잘린다 (달이 뜨기 전에 먼저 끝난다). 초승달도 달로 친다.
/// 밤새 달이 떠 있거나 완전한 암흑이 안 오는 밤은 None.
pub fn moonless(latitude: f64, longitude: f64, date: NaiveDate, tz: FixedOffset) -> Option<Span> {
    let site = sky::site(latitude, longitude);
    let (start, end) = dark(&site, date, tz)?;
    longest(moon_runs(&site, start, end, false)).map(span)
}

/// 그 시각 은하수 중심의 높이 (도). 지평선 아래면 음수.
pub fn milky_elevation(latitude: f64, longitude: f64, moment: Moment) -> f64 {
    sky::milky_altitude(&sky::site(latitude, longitude), moment)
}

/// 오늘 밤 완전한 암흑 가운데 은하수 중심이 지평선 위에 있는 가장 긴 때와 그동안 가장 높은 높이.
///
/// 달은 안 본다 (달이 밝은 밤인지는 달 표시가 따로 알려 준다). 암흑에 안 뜨는 철(겨울)은 None.
pub fn milky_way(latitude: f64, longitude: f64, date: NaiveDate, tz: FixedOffset) -> Option<MilkyWay> {
    let site = sky::site(latitude, longitude);
    let (start, end) = dark(&site, date, tz)?;
    let (a, b) = longest(runs(start, end, |t| sky::milky_altitude(&site, t) > 0.0))?;
    let peak = samples(a, b).into_iter().map(|t| sky::milky_altitude(&site, t)).fold(f64::MIN, f64::max);
    Some(MilkyWay { start: hm(a), end: hm(b), peak: peak.round() as i64 })
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// 하늘 막대(그 날 낮 12시 ~ 다음 날 낮 12시)의 높이 곡선: 5분마다 달과 은하수 중심의 높이 (도).
pub fn sky_track(latitude: f64, longitude: f64, date: NaiveDate, tz: FixedOffset) -> SkyTrack {
    let site = sky::site(latitude, longitude);
    let start = noon(date, tz);
    let moments = samples(start, start + TimeDelta::days(1));
    SkyTrack {
        step_min: MOON_STEP.num_minutes(),
        moon: moments.iter().map(|&t| round1(sky::moon_altitude(&site, t))).collect(),
        milky: moments.iter().map(|&t| round1(sky::milky_altitude(&site, t))).collect(),
    }
}

#[cfg(test)]
mod tests;
