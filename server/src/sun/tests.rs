//! 기준값은 미국 해군 천문대(USNO) Astronomical Applications 자료다 (2026-11-13에 받음):
//!   해·시민박명·달 뜨고 짐·위상 시각 — https://aa.usno.navy.mil/api/rstt/oneday?date=…&coords=…&tz=…
//!   항해·천문박명 — https://aa.usno.navy.mil/calculated/rstt/year (task=3 항해, task=4 천문, 표준시)
//! USNO는 분 단위로 반올림해 적는다. 식·대기 가정이 조금씩 달라 ±2분 안이면 맞는 것으로 본다.

use chrono::{FixedOffset, NaiveDate, NaiveTime, TimeZone};

use super::*;

const OKCHEON: (f64, f64) = (36.3064, 127.5714);
const TROMSO: (f64, f64) = (69.65, 18.96);
const OSLO: (f64, f64) = (59.91, 10.75);
const SYDNEY: (f64, f64) = (-33.87, 151.21);
const NEW_YORK: (f64, f64) = (40.71, -74.01);
const TOLERANCE_MIN: i64 = 2;

fn offset(hours: i32) -> FixedOffset {
    FixedOffset::east_opt(hours * 3600).unwrap()
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn minutes(text: &str) -> i64 {
    let time = NaiveTime::parse_from_str(text, "%H:%M").unwrap();
    (time - NaiveTime::MIN).num_minutes()
}

/// got이 want와 몇 분 안인가. 자정 건너편끼리도 견준다 (23:59 ↔ 00:01은 2분).
fn within(got: &str, want: &str, limit: i64) -> bool {
    let diff = (minutes(got) - minutes(want)).rem_euclid(1440);
    diff.min(1440 - diff) <= limit
}

/// want가 None이면 got도 None, 아니면 ±2분.
fn assert_near(got: &Option<String>, want: Option<&str>, what: &str) {
    match (got.as_deref(), want) {
        (Some(got), Some(want)) => assert!(within(got, want, TOLERANCE_MIN), "{what}: {got} != {want}"),
        (got, want) => assert_eq!(got, want, "{what}"),
    }
}

#[test]
fn 해_뜨고_지는_때와_시민박명이_usno와_맞는다() {
    // (이름, 자리, 시차, 날짜, [해 뜸, 해 짐, 시민박명 시작, 시민박명 끝])
    let cases = [
        ("옥천 추분", OKCHEON, 9, date(2026, 9, 20), [Some("06:16"), Some("18:30"), Some("05:50"), Some("18:56")]),
        ("옥천 하지", OKCHEON, 9, date(2026, 6, 21), [Some("05:12"), Some("19:51"), Some("04:42"), Some("20:21")]),
        ("옥천 동지", OKCHEON, 9, date(2026, 12, 21), [Some("07:37"), Some("17:18"), Some("07:08"), Some("17:47")]),
        ("시드니 하지", SYDNEY, 11, date(2026, 12, 21), [Some("05:41"), Some("20:05"), Some("05:11"), Some("20:35")]),
        ("뉴욕(서경)", NEW_YORK, -4, date(2026, 3, 10), [Some("07:16"), Some("18:57"), Some("06:48"), Some("19:25")]),
        // 백야: 해가 안 지고 시민박명도 안 끝난다
        ("트롬쇠 하지", TROMSO, 2, date(2026, 6, 21), [None, None, None, None]),
        // 극야: 해는 안 뜨지만 한낮에 시민박명은 온다
        ("트롬쇠 동지", TROMSO, 1, date(2026, 12, 21), [None, None, Some("09:31"), Some("13:53")]),
        // 지난 저녁의 시민박명이 자정을 넘겨 00:28에 끝난다
        ("오슬로 하지", OSLO, 2, date(2026, 6, 21), [Some("03:54"), Some("22:44"), Some("02:10"), Some("00:28")]),
    ];
    for (name, (lat, lon), tz, day, want) in cases {
        let t = times(lat, lon, day, offset(tz));
        let got = [&t.sunrise, &t.sunset, &t.civil_dawn, &t.civil_dusk];
        for ((got, want), what) in got.into_iter().zip(want).zip(["해 뜸", "해 짐", "시민 시작", "시민 끝"])
        {
            assert_near(got, want, &format!("{name} {what}"));
        }
    }
}

#[test]
fn 항해_천문박명이_usno와_맞는다() {
    // (이름, 자리, 표준시, 날짜, 항해박명 끝, 천문박명 시작, 천문박명 끝)
    let cases = [
        ("옥천 추분", OKCHEON, 9, date(2026, 9, 20), Some("19:26"), Some("04:49"), Some("19:57")),
        ("옥천 하지", OKCHEON, 9, date(2026, 6, 21), Some("20:59"), Some("03:22"), Some("21:41")),
        ("옥천 동지", OKCHEON, 9, date(2026, 12, 21), Some("18:19"), Some("06:05"), Some("18:51")),
        ("시드니 하지", SYDNEY, 10, date(2026, 12, 21), Some("20:10"), Some("02:56"), Some("20:50")),
        // 하지 무렵 오슬로는 해가 -12°까지 안 내려간다
        ("오슬로 하지", OSLO, 1, date(2026, 6, 21), None, None, None),
        ("트롬쇠 하지", TROMSO, 1, date(2026, 6, 21), None, None, None),
    ];
    for (name, (lat, lon), tz, day, nautical, dark_end, dark) in cases {
        let t = times(lat, lon, day, offset(tz));
        assert_near(&t.nautical_dusk, nautical, &format!("{name} 항해 끝"));
        assert_near(&t.dark_end, dark_end, &format!("{name} 천문 시작"));
        assert_near(&t.dark, dark, &format!("{name} 천문 끝"));
    }
}

#[test]
fn 순서가_일몰_시민_항해_천문() {
    let t = times(OKCHEON.0, OKCHEON.1, date(2026, 6, 21), offset(9));
    let evening = [&t.sunset, &t.civil_dusk, &t.nautical_dusk, &t.dark].map(|v| v.clone().unwrap());
    assert!(evening.windows(2).all(|pair| pair[0] < pair[1]), "{evening:?}");
}

// --- 달 — 밤 밝기를 실제로 바꾸는 건 달이다 ---

#[test]
fn 달_뜨고_지는_때가_usno와_맞는다() {
    // (이름, 자리, 시차, 날짜, 뜸, 짐)
    let cases = [
        ("옥천", OKCHEON, 9, date(2026, 10, 5), Some("00:14"), Some("15:08")),
        ("옥천", OKCHEON, 9, date(2026, 9, 22), Some("16:09"), Some("01:24")),
        ("옥천 삭", OKCHEON, 9, date(2026, 9, 11), Some("05:58"), Some("18:39")),
        ("옥천 보름", OKCHEON, 9, date(2026, 9, 26), Some("17:57"), Some("05:35")),
        // 뜨기만 하고 자정을 넘겨 지는 날 — 없는 시각을 지어내면 안 된다
        ("옥천 안 짐", OKCHEON, 9, date(2026, 9, 20), Some("14:56"), None),
        ("옥천 안 뜸", OKCHEON, 9, date(2026, 10, 4), None, Some("14:26")),
        ("시드니", SYDNEY, 11, date(2026, 12, 21), Some("17:06"), Some("02:29")),
        ("뉴욕", NEW_YORK, -4, date(2026, 3, 10), Some("01:44"), Some("10:33")),
        ("오슬로", OSLO, 2, date(2026, 6, 21), Some("12:54"), Some("00:57")),
        // 극야의 보름 무렵 달은 하루 내내 떠 있다
        ("트롬쇠 동지", TROMSO, 1, date(2026, 12, 21), None, None),
    ];
    for (name, (lat, lon), tz, day, rise, set) in cases {
        let m = moon(lat, lon, day, offset(tz));
        assert_near(&m.rise, rise, &format!("{name} {day} 달 뜸"));
        assert_near(&m.set, set, &format!("{name} {day} 달 짐"));
    }
}

#[test]
fn 달의_나이가_usno_위상_시각과_맞는다() {
    // USNO closestphase (서울 시각). 하루에 나이가 0.95쯤 바뀐다 — 0.1이면 2시간 남짓
    let cases = [
        ((2026, 9, 11, 12, 27), 0.0, 0.0),
        ((2026, 9, 19, 5, 44), 7.0, 0.5),
        ((2026, 9, 27, 1, 49), 14.0, 1.0),
        ((2026, 10, 3, 22, 25), 21.0, 0.5),
    ];
    for ((year, month, day, hour, minute), age, lit) in cases {
        let moment = offset(9).with_ymd_and_hms(year, month, day, hour, minute, 0).unwrap();
        let (phase, illumination) = sky::moon_phase(moment);
        let off = (phase - age).rem_euclid(MOON_PHASE_CYCLE);
        assert!(off.min(MOON_PHASE_CYCLE - off) <= 0.1, "{moment}: 나이 {phase} != {age}");
        assert!((illumination - lit).abs() <= 0.02, "{moment}: 밝은 면 {illumination} != {lit}");
    }
}

#[test]
fn 보름이면_보름달이라고_부른다() {
    let full = moon(OKCHEON.0, OKCHEON.1, date(2026, 9, 26), offset(9));
    assert_eq!(full.phase_name, "보름달");
    assert!(full.illumination > 0.98);
}

#[test]
fn 삭이면_달_없는_밤이다() {
    let new = moon(OKCHEON.0, OKCHEON.1, date(2026, 9, 11), offset(9));
    assert_eq!(new.phase_name, "삭");
    assert!(new.illumination < 0.02);
}

// --- 야간 고정 "달 없을 때만" — 자정을 넘는 밤을 하나로 본다. 5분마다 보므로 끝은 5분 안쪽으로 잘린다 ---

const STEP_MIN: i64 = 5;

fn assert_span(got: &Span, start: &str, end: &str, what: &str) {
    let ok = within(&got.start, start, STEP_MIN) && within(&got.end, end, STEP_MIN);
    assert!(ok, "{what}: {}~{} != {start}~{end}", got.start, got.end);
}

fn okcheon_moonless(day: NaiveDate) -> Option<Span> {
    moonless(OKCHEON.0, OKCHEON.1, day, offset(9))
}

#[test]
fn 삭인_밤은_암흑_내내_달이_없다() {
    // 천문박명 9/11 20:11 끝 ~ 9/12 04:42 시작 (USNO), 달은 18:39에 졌다
    assert_span(&okcheon_moonless(date(2026, 9, 11)).unwrap(), "20:11", "04:42", "9/11");
}

#[test]
fn 달이_자정_넘어_지면_그때부터() {
    // 9/23 02:26에 짐 ~ 04:52 천문박명 시작 (USNO) — 날짜별 시각으로는 9/22 밤에 안 잡힌다
    assert_span(&okcheon_moonless(date(2026, 9, 22)).unwrap(), "02:26", "04:52", "9/22");
}

#[test]
fn 달이_자정_넘어_뜨면_그때까지() {
    // 19:35 천문박명 끝 ~ 10/5 00:14에 뜸 (USNO) — 뜨기 전에 끝낸다
    assert_span(&okcheon_moonless(date(2026, 10, 4)).unwrap(), "19:35", "00:14", "10/4");
}

#[test]
fn 보름은_달_없는_때가_없다() {
    assert_eq!(okcheon_moonless(date(2026, 9, 26)), None);
}

#[test]
fn 암흑이_안_오면_none() {
    assert_eq!(moonless(TROMSO.0, TROMSO.1, date(2026, 6, 21), offset(2)), None);
    assert_eq!(moonless(OSLO.0, OSLO.1, date(2026, 6, 21), offset(2)), None);
}

#[test]
fn 하늘_막대의_달은_자정을_넘겨_이어진다() {
    // 9/22 16:09 뜸 · 9/23 02:26 짐 (USNO)
    let up = moon_up(OKCHEON.0, OKCHEON.1, date(2026, 9, 22), offset(9));
    assert_eq!(up.len(), 1, "{up:?}");
    assert_span(&up[0], "16:09", "02:26", "9/22");
}

#[test]
fn 낮에_걸친_달은_막대_끝에서_잘린다() {
    // 10/4 14:26 짐 · 10/5 00:14 뜸 (USNO)
    let up = moon_up(OKCHEON.0, OKCHEON.1, date(2026, 10, 4), offset(9));
    assert_eq!(up.len(), 2, "{up:?}");
    assert_span(&up[0], "12:00", "14:26", "10/4 낮");
    assert_span(&up[1], "00:14", "12:00", "10/5 새벽");
}

// --- 은하수 중심 — 암흑 가운데 지평선 위에 있는 때 ---

#[test]
fn 은하수_중심_높이가_astropy와_맞는다() {
    // astropy 6 (ICRS → AltAz, 굴절 없음)로 낸 값
    let cases =
        [((2026, 10, 5, 20), 14.69), ((2026, 7, 14, 23), 24.61), ((2026, 3, 10, 4), 11.26), ((2026, 10, 5, 22), -2.62)];
    for ((year, month, day, hour), expected) in cases {
        let moment = offset(9).with_ymd_and_hms(year, month, day, hour, 0, 0).unwrap();
        let got = milky_elevation(OKCHEON.0, OKCHEON.1, moment);
        assert!((got - expected).abs() <= 0.1, "{moment}: {got} != {expected}");
    }
}

#[test]
fn 가을에는_은하수가_초저녁에_진다() {
    // 암흑 19:33 시작 (USNO 10/5 천문박명 끝), astropy로는 21:45에 진다.
    // 지는 중이라 암흑이 시작할 때 가장 높다 — 20:00에 14.7°(astropy), 시간당 9°쯤 내려가니 그때 17.6°
    let milky = milky_way(OKCHEON.0, OKCHEON.1, date(2026, 10, 5), offset(9)).unwrap();
    assert_span(&Span { start: milky.start, end: milky.end }, "19:33", "21:45", "10/5");
    assert_eq!(milky.peak, 18);
}

#[test]
fn 여름에는_은하수가_밤새_떠_있다() {
    // 암흑 21:35 시작 (USNO 7/14 천문박명 끝). 가장 높을 때 = 90° − 위도 − |적위| = 24.7°
    let milky = milky_way(OKCHEON.0, OKCHEON.1, date(2026, 7, 14), offset(9)).unwrap();
    assert!(within(&milky.start, "21:35", TOLERANCE_MIN), "{milky:?}");
    assert_eq!(milky.peak, 25);
}

#[test]
fn 겨울에는_은하수가_밤에_안_뜬다() {
    assert_eq!(milky_way(OKCHEON.0, OKCHEON.1, date(2026, 12, 20), offset(9)), None);
}

#[test]
fn 암흑이_안_오면_은하수도_none() {
    assert_eq!(milky_way(TROMSO.0, TROMSO.1, date(2026, 6, 21), offset(2)), None);
}

#[test]
fn 높이_곡선은_낮_12시부터_5분마다_하루치다() {
    let track = sky_track(OKCHEON.0, OKCHEON.1, date(2026, 10, 4), offset(9));
    assert_eq!(track.step_min, 5);
    assert_eq!(track.moon.len(), 289); // 12:00 ~ 다음 날 12:00, 양 끝 포함
    assert_eq!(track.milky.len(), 289);
    // 달은 14:26에 졌다가 00:14에 다시 뜬다 (USNO) — 14:00엔 떠 있고 15:00·00:00엔 없고 00:30엔 있다
    let at = |hour: usize, minute: usize| track.moon[((hour + 12) % 24 * 60 + minute) / 5];
    assert!(at(14, 0) > 0.0 && at(15, 0) < 0.0 && at(0, 0) < 0.0 && at(0, 30) > 0.0);
    let highest = track.milky.iter().copied().fold(f64::MIN, f64::max);
    assert!((highest - 24.7).abs() <= 0.2, "{highest}"); // 90° − 위도 − |적위|
}
