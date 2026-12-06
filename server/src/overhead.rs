//! 컷당 실제 오버헤드 측정과 인터벌 확인 (계획 9장, Phase 3-3).
//!
//! 오버헤드 = 촬영 지연 + max(받기 + 분석, 거부 대기) + 반영
//! 노출 시간은 뺀다. 뺄 때는 표시값이 아니라 실제 노출로 (9.1장).
//! 외부 릴리즈는 누른 시각을 모르므로 도착 간격만 설정과 비교한다.

use std::collections::VecDeque;

use crate::config::Trigger;
use crate::exposure_table::{Rung, true_exposure};

// ponytail: EXIF 방식에서는 반영 시간을 매 컷 잴 방법이 없다. overhead_tool 실측값을 더한다
pub const APPLY_S: f64 = 0.40;
pub const INTERVAL_TOLERANCE_S: f64 = 1.0; // 인터벌은 1초 단위라 1초 넘게 다르면 설정과 다른 것
pub const MISSED_CUT_RATIO: f64 = 1.5; // 설정의 1.5배 넘는 간격은 컷이 빠진 것 — 평균에서 뺀다
pub const INTERVAL_SAMPLES: usize = 5;

/// 셔터 최대값(표시값)으로 쓸 수 있는 가장 짧은 인터벌. 1초 단위로 올린다 (9.3장).
pub fn min_interval(shutter_max_shown: f64, overhead_s: f64) -> i64 {
    // 더하기 오차(19.000000001)로 한 칸 올라가지 않게
    let rounded = crate::numfmt::round_to(true_exposure(shutter_max_shown) + overhead_s, 6);
    rounded.ceil() as i64
}

/// 인터벌 안에 끝나는 가장 긴 셔터 칸의 index. 사다리는 노출 오름차순이다 (9.3장).
///
/// 노출 + 오버헤드가 인터벌을 넘으면 컷이 밀린다. 경고만 하지 말고 램핑이 아예 못 넘어가게 막는다.
/// 한 칸도 안 들어가면 제일 짧은 칸을 준다 — 밀리더라도 찍는 편이 안 찍는 것보다 낫다.
pub fn shutter_cap(ladder: &[Rung], overhead_s: f64, interval_s: f64) -> usize {
    let room = interval_s - overhead_s;
    (1..ladder.len()).rev().find(|&i| ladder[i].seconds_true() <= room).unwrap_or(0)
}

/// accepted = 변경 명령이 끝난 시각. 반영 시간이 이미 들어 있어 APPLY_S를 또 더하지 않는다.
pub fn cut_overhead(
    press: f64,
    captured: f64,
    arrived: f64,
    analysis_s: f64,
    accepted: Option<f64>,
    true_exposure_s: f64,
) -> f64 {
    let delay = (captured - press) - true_exposure_s;
    let receive = (arrived - captured) + analysis_s + APPLY_S;
    let applied = accepted.map_or(0.0, |a| a - captured);
    delay + receive.max(applied)
}

#[derive(Debug, Clone)]
pub struct OverheadMonitor {
    pub overhead_s: f64,
    pub interval_s: i64,
    pub trigger: Trigger,
    pub last_overhead: Option<f64>,
    /// 노출 + 오버헤드 = 컷 하나에 실제로 걸린 시간
    pub last_cut_s: Option<f64>,
    pub measured_interval: Option<f64>,
    last_arrival: Option<f64>,
    gaps: VecDeque<f64>,
    interval_warned: bool,
}

impl OverheadMonitor {
    pub fn new(overhead_s: f64, interval_s: i64, trigger: Trigger) -> Self {
        OverheadMonitor {
            overhead_s,
            interval_s,
            trigger,
            last_overhead: None,
            last_cut_s: None,
            measured_interval: None,
            last_arrival: None,
            gaps: VecDeque::with_capacity(INTERVAL_SAMPLES),
            interval_warned: false,
        }
    }

    /// 설정값보다 조금 넘는 건 재는 오차다. 노출+오버헤드가 인터벌을 넘을 때만 컷이 밀린다.
    ///
    /// interval_s를 주면 그걸로 본다 — 간격 랩핑 중에는 칸마다 인터벌이 다르다.
    pub fn record_overhead(&mut self, value: f64, exposure_s: f64, interval_s: Option<f64>) -> Option<String> {
        let interval = interval_s.unwrap_or(self.interval_s as f64);
        let cut_s = exposure_s + value;
        self.last_overhead = Some(value);
        self.last_cut_s = Some(cut_s);
        (cut_s > interval).then(|| {
            format!(
                "컷 하나에 {cut_s:.1}초 걸림 — 인터벌 {interval}초를 넘어 컷이 밀린다. 인터벌을 늘리거나 셔터 최대를 줄이세요"
            )
        })
    }

    /// t는 흐른 시간(monotonic)이다 — 벽시계로 재면 시계를 맞추는 순간 간격에 음수가 섞인다.
    pub fn record_arrival(&mut self, t: f64, interval_s: Option<f64>) -> Option<String> {
        let interval = interval_s.unwrap_or(self.interval_s as f64);
        let previous = self.last_arrival.replace(t)?;
        let gap = t - previous;
        if gap > interval * MISSED_CUT_RATIO {
            return None; // 간격 랩핑 중에는 칸마다 인터벌이 다르다
        }
        if self.gaps.len() == INTERVAL_SAMPLES {
            self.gaps.pop_front();
        }
        self.gaps.push_back(gap);
        let measured = self.gaps.iter().sum::<f64>() / self.gaps.len() as f64;
        self.measured_interval = Some(measured);
        if self.trigger != Trigger::External || self.gaps.len() < 3 {
            return None;
        }
        let off = (measured - self.interval_s as f64).abs() > INTERVAL_TOLERANCE_S;
        if !off {
            self.interval_warned = false;
            return None;
        }
        if self.interval_warned {
            return None;
        }
        self.interval_warned = true;
        Some(format!(
            "사진 도착 간격 {measured:.0}초 — 설정 인터벌 {}초와 다르다. 릴리즈 설정을 확인하세요",
            self.interval_s
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs().max(1e-6)
    }

    #[test]
    fn 인터벌_표와_같다() {
        let table = [(8.0, 11), (10.0, 13), (13.0, 16), (15.0, 19), (20.0, 23), (25.0, 29), (30.0, 35)];
        for (shown, expected) in table {
            assert_eq!(min_interval(shown, 2.74), expected, "{shown}");
        }
    }

    #[test]
    fn 실측_15초_컷의_오버헤드는_2점74() {
        // 누름 0, 완료 16.34 (실제 노출 16 + 지연 0.34), 도착 +1.92, 분석 0.01,
        // 받기 시작 +2.0, 반영 0.40 -> 변경 명령이 끝난 시각 +2.40
        let value = cut_overhead(0.0, 16.34, 18.26, 0.01, Some(18.74), 16.0);
        assert!((value - 2.74).abs() <= 1e-6);
    }

    #[test]
    fn 변경_명령이_끝난_시각엔_반영이_이미_들어_있다() {
        // 실기 2026-09-19: 반영 0.40을 두 번 더해 2.7초 컷이 3.1초로 나왔다
        let value = cut_overhead(0.0, 16.34, 18.24, 0.01, Some(18.70), 16.0);
        assert!(approx(value, 0.34 + 2.36));
    }

    #[test]
    fn 노출을_안_바꾼_컷은_받기만_잰다() {
        let value = cut_overhead(0.0, 1.34, 3.26, 0.01, None, 1.0);
        assert!(approx(value, 0.34 + 1.93 + 0.40));
    }

    #[test]
    fn 설정값을_조금_넘는_건_재는_오차라_경고하지_않는다() {
        let mut monitor = OverheadMonitor::new(2.74, 19, Trigger::Usb);
        assert_eq!(monitor.record_overhead(3.1, 1.0, None), None);
        assert_eq!(monitor.last_overhead, Some(3.1));
        assert!(approx(monitor.last_cut_s.expect("컷 시간"), 4.1));
    }

    #[test]
    fn 노출과_오버헤드를_더해_인터벌을_넘으면_경고한다() {
        let mut monitor = OverheadMonitor::new(2.74, 19, Trigger::Usb);
        assert_eq!(monitor.record_overhead(2.8, 15.0, None), None); // 17.8초 — 아직 들어간다
        assert_eq!(monitor.record_overhead(2.8, 16.0, None), None); // 18.8초
        let warning = monitor.record_overhead(2.8, 20.0, None).expect("경고");
        assert!(warning.contains("인터벌 19초"), "{warning}");
    }

    fn arrivals(monitor: &mut OverheadMonitor, times: &[f64]) -> Vec<Option<String>> {
        times.iter().map(|&t| monitor.record_arrival(t, None)).collect()
    }

    #[test]
    fn 외부_릴리즈는_도착_간격을_잰다() {
        let mut monitor = OverheadMonitor::new(2.74, 19, Trigger::External);
        assert_eq!(arrivals(&mut monitor, &[0.0, 19.1, 38.0, 57.2]), vec![None, None, None, None]);
        assert!((monitor.measured_interval.expect("간격") - 19.07).abs() <= 0.01);
    }

    #[test]
    fn 외부_릴리즈_간격이_설정과_다르면_경고한다() {
        let mut monitor = OverheadMonitor::new(2.74, 19, Trigger::External);
        let warnings = arrivals(&mut monitor, &[0.0, 23.0, 46.0, 69.0]);
        assert!(warnings[3].as_deref().expect("경고").contains("23"));
    }

    #[test]
    fn 같은_경고를_매_컷_반복하지_않는다() {
        let mut monitor = OverheadMonitor::new(2.74, 19, Trigger::External);
        let times: Vec<f64> = (0..8).map(|i| f64::from(i * 23)).collect();
        assert_eq!(arrivals(&mut monitor, &times).iter().flatten().count(), 1);
    }

    #[test]
    fn 컷이_하나_빠지면_간격_계산에서_뺀다() {
        let mut monitor = OverheadMonitor::new(2.74, 19, Trigger::External);
        let warnings = arrivals(&mut monitor, &[0.0, 19.0, 57.0, 76.0, 95.0]); // 38초 = 한 컷 빠짐
        assert!(warnings.iter().all(Option::is_none));
    }

    fn shutter_ladder() -> Vec<Rung> {
        // 2의 거듭제곱 초는 표시값과 실제 노출이 같다
        [1.0, 2.0, 4.0, 8.0, 16.0, 32.0]
            .iter()
            .map(|&s| Rung { raw: 0, display: String::new(), ev: f64::log2(s), natural: s })
            .collect()
    }

    #[test]
    fn 인터벌_안에_끝나는_가장_긴_셔터를_고른다() {
        // 19 - 2.74 = 16.26초 -> 16초 칸까지
        assert_eq!(shutter_cap(&shutter_ladder(), 2.74, 19.0), 4);
    }

    #[test]
    fn 인터벌이_짧으면_상한도_내려온다() {
        assert_eq!(shutter_cap(&shutter_ladder(), 2.74, 11.0), 3); // 8초
        assert_eq!(shutter_cap(&shutter_ladder(), 2.74, 7.0), 2); // 4초
    }

    #[test]
    fn 한_칸도_안_들어가면_제일_짧은_칸을_준다() {
        // 밀리더라도 찍는 편이 안 찍는 것보다 낫다
        assert_eq!(shutter_cap(&shutter_ladder(), 2.74, 3.0), 0);
    }

    /// 빠진 컷 기준이 처음 인터벌에 고정돼 있으면, 간격이 늘어난 뒤로는 전부 "빠진 컷"이 된다 (검토 L6).
    #[test]
    fn 간격_랩핑_중에도_잰_간격이_이어진다() {
        let mut monitor = OverheadMonitor::new(2.74, 19, Trigger::Usb);
        for i in 0..4 {
            monitor.record_arrival(f64::from(i) * 30.0, Some(30.0));
        }
        assert!(approx(monitor.measured_interval.expect("간격"), 30.0));
    }
}
