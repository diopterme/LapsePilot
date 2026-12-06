//! 하늘의 위치 (skymath: Meeus "Astronomical Algorithms" 25장 해, 47장 달)와 높이가 기준을 지나는 때 찾기.

use chrono::{DateTime, FixedOffset, TimeDelta};
use skymath::{
    Angle, Equatorial, Location, alt_az, moon_illumination, moon_position, moon_position_topocentric, sun_position,
    to_ecliptic,
};
use time::OffsetDateTime;

type Moment = DateTime<FixedOffset>;

// 해·달은 하루에 한 번 남짓 오르내린다 — 10분 안에 기준을 두 번 지나는 일은 없다
const SCAN_STEP: TimeDelta = TimeDelta::minutes(10);
const PRECISION: TimeDelta = TimeDelta::seconds(1);

// 은하수 중심 (궁수자리 A*, J2000). 그 날짜의 적경·적위로는 alt_az가 세차를 넣어 옮긴다
const GALACTIC_CENTER_RA: f64 = (17.0 + 45.0 / 60.0 + 40.04 / 3600.0) * 15.0;
const GALACTIC_CENTER_DEC: f64 = -(29.0 + 28.1 / 3600.0);

pub(super) fn site(latitude: f64, longitude: f64) -> Location {
    Location::new(Angle::from_degrees(latitude), Angle::from_degrees(longitude), 0.0)
        .expect("위경도 범위는 부르는 쪽(서비스)이 이미 검사했다")
}

fn instant(moment: Moment) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(moment.timestamp()).expect("몇천 년 안쪽")
}

/// 해 가운데의 높이 (도, 굴절 없음).
pub(super) fn sun_altitude(site: &Location, moment: Moment) -> f64 {
    let at = instant(moment);
    alt_az(sun_position(at), at, site).altitude.degrees()
}

/// 이 자리에서 본 달 가운데의 높이 (도, 굴절 없음). 달은 가까워 시차(최대 1°)를 넣어야 한다.
pub(super) fn moon_altitude(site: &Location, moment: Moment) -> f64 {
    let at = instant(moment);
    alt_az(moon_position_topocentric(at, site), at, site).altitude.degrees()
}

/// 은하수 중심의 높이 (도, 굴절 없음).
pub(super) fn milky_altitude(site: &Location, moment: Moment) -> f64 {
    let at = instant(moment);
    let center = Equatorial::j2000(Angle::from_degrees(GALACTIC_CENTER_RA), Angle::from_degrees(GALACTIC_CENTER_DEC))
        .expect("상수 좌표");
    alt_az(center, at, site).altitude.degrees()
}

/// 달의 나이를 0~28로 (0 삭, 7 상현, 14 보름, 21 하현)와 밝은 면 비율.
///
/// 나이는 해와 달의 황경 차이다 — 위상각만으로는 차오르는지 이우는지 모른다.
pub(super) fn moon_phase(moment: Moment) -> (f64, f64) {
    let at = instant(moment);
    let longitude = |position| to_ecliptic(position, at).lambda.degrees();
    let elongation = (longitude(moon_position(at)) - longitude(sun_position(at))).rem_euclid(360.0);
    (elongation / 360.0 * super::MOON_PHASE_CYCLE, moon_illumination(at))
}

/// from~to에서 altitude가 threshold를 지나는 첫 때 (rising이면 아래→위, 아니면 위→아래). 1초 안쪽.
pub(super) fn crossing(
    altitude: impl Fn(Moment) -> f64,
    threshold: f64,
    rising: bool,
    from: Moment,
    to: Moment,
) -> Option<Moment> {
    let above = |t| altitude(t) >= threshold;
    let (mut lo, mut lo_above) = (from, above(from));
    while lo < to {
        let hi = (lo + SCAN_STEP).min(to);
        let hi_above = above(hi);
        if lo_above != hi_above && hi_above == rising {
            return Some(bisect(&above, lo, hi, rising));
        }
        (lo, lo_above) = (hi, hi_above);
    }
    None
}

/// lo는 !target, hi는 target인 상태 사이를 반씩 좁힌다.
fn bisect(above: &impl Fn(Moment) -> bool, mut lo: Moment, mut hi: Moment, target: bool) -> Moment {
    while hi - lo > PRECISION {
        let mid = lo + (hi - lo) / 2;
        if above(mid) == target {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}
