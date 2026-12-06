//! 촬영 시작 전 정리 (계획 7장 "촬영 시작 전 정리"). 계획만 만든다. 카메라에 보내지 않는다.
//!
//! ① [`correct_exposure`]: 밝기가 틀렸을 때 셔터로 / 조리개로 고치는 안 두 개
//! ② [`prepare`]: 밝기는 그대로 두고 설정을 "낮 쪽 끝"으로 민다.
//!    조정 순서를 뒤집은 순서로 항목을 한 칸씩 낮 쪽으로, 셔터를 한 칸씩 길게 해서 보상한다.
//!
//! 값은 전부 사람이 보는 값(셔터 표시 초, F값, ISO)으로 주고받는다.

use serde::{Deserialize, Serialize};

use crate::exposure_table::{Ladders, Param, PerParam, index_of};
use crate::ramping::Positions;

const SHUTTER: Param = Param::ShutterSpeed;
const EV_TOLERANCE: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Done,
    ShutterAtLimit,
    StepMismatch,
    ShutterNotInOrder,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrepPlan {
    /// (항목, 전, 후). 항목이 이어서 움직인 구간 단위
    pub steps: Vec<(Param, f64, f64)>,
    pub final_values: PerParam<f64>,
    /// 정리 뒤 밝기 - 정리 전 밝기. 0이 아니면 화면에 적는다
    pub residual_ev: f64,
    pub stopped_because: StopReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CorrectionKind {
    Shutter,
    Aperture,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CorrectionOption {
    pub kind: CorrectionKind,
    pub values: PerParam<f64>,
    /// 고치고도 남는 밝기 차이 (+면 아직 밝다)
    pub residual_ev: f64,
}

fn naturals(ladders: &Ladders, positions: &Positions) -> PerParam<f64> {
    positions.map(|p, &i| ladders[p][i].natural)
}

/// 사다리 칸의 밝기 기여. 조리개는 EV 축과 밝기가 반대다.
fn brightness(ladders: &Ladders, param: Param, index: usize) -> f64 {
    ladders[param][index].ev * param.brighter_step() as f64
}

fn total_brightness(ladders: &Ladders, positions: &Positions) -> f64 {
    positions.iter().map(|(p, &i)| brightness(ladders, p, i)).sum()
}

fn positions_of(ladders: &Ladders, current: &PerParam<f64>) -> Positions {
    PerParam::from_fn(|p| index_of(&ladders[p], current[p], p))
}

fn plan(
    ladders: &Ladders,
    start: &Positions,
    positions: &Positions,
    steps: Vec<(Param, f64, f64)>,
    stopped: StopReason,
) -> PrepPlan {
    PrepPlan {
        steps,
        final_values: naturals(ladders, positions),
        residual_ev: total_brightness(ladders, positions) - total_brightness(ladders, start),
        stopped_because: stopped,
    }
}

fn shifted(index: usize, step: i64, size: usize) -> Option<usize> {
    let target = index as i64 + step;
    (0..size as i64).contains(&target).then_some(target as usize)
}

/// param을 낮 쪽으로 한 칸씩, 셔터를 한 칸씩 길게. 멈춘 이유가 있으면 같이 준다.
fn slide_to_day(ladders: &Ladders, start: Positions, param: Param) -> (Positions, Option<StopReason>) {
    let mut positions = start;
    let shutter_size = ladders[SHUTTER].len();
    while let Some(next_param) = shifted(positions[param], -param.brighter_step(), ladders[param].len()) {
        if positions[SHUTTER] + 1 >= shutter_size {
            return (positions, Some(StopReason::ShutterAtLimit));
        }
        let next_shutter = positions[SHUTTER] + 1;
        let change = brightness(ladders, param, next_param) - brightness(ladders, param, positions[param])
            + brightness(ladders, SHUTTER, next_shutter)
            - brightness(ladders, SHUTTER, positions[SHUTTER]);
        positions[param] = next_param;
        positions[SHUTTER] = next_shutter;
        if change.abs() > EV_TOLERANCE {
            return (positions, Some(StopReason::StepMismatch));
        }
    }
    (positions, None)
}

pub fn prepare(ladders: &Ladders, current: &PerParam<f64>, order: &[Param]) -> PrepPlan {
    let start = positions_of(ladders, current);
    if !order.contains(&SHUTTER) {
        return plan(ladders, &start, &start, Vec::new(), StopReason::ShutterNotInOrder);
    }
    let natural = |p: Param, i: usize| ladders[p][i].natural;
    let mut positions = start;
    let mut steps = Vec::new();
    for &param in order.iter().rev().filter(|p| **p != SHUTTER) {
        let (param_from, shutter_from) = (positions[param], positions[SHUTTER]);
        let (moved, stopped) = slide_to_day(ladders, positions, param);
        positions = moved;
        if positions[param] != param_from {
            steps.push((param, natural(param, param_from), natural(param, positions[param])));
            steps.push((SHUTTER, natural(SHUTTER, shutter_from), natural(SHUTTER, positions[SHUTTER])));
        }
        if let Some(stopped) = stopped {
            return plan(ladders, &start, &positions, steps, stopped);
        }
    }
    plan(ladders, &start, &positions, steps, StopReason::Done)
}

/// param을 밝기 기준 thirds칸 옮긴다 (+ = 밝게). 사다리 끝에서 멈춘다.
fn shift(ladders: &Ladders, positions: Positions, param: Param, thirds: i64) -> Positions {
    let target = positions[param] as i64 + thirds * param.brighter_step();
    let mut moved = positions;
    moved[param] = target.clamp(0, ladders[param].len() as i64 - 1) as usize;
    moved
}

/// deviation_ev만큼 밝다(+)/어둡다(-). 반대로 옮기는 안 두 개. 한 번에 점프한다.
/// 둘 다 모자란 만큼은 ISO로 채운다.
pub fn correct_exposure(deviation_ev: f64, ladders: &Ladders, current: &PerParam<f64>) -> Vec<CorrectionOption> {
    let start = positions_of(ladders, current);
    let thirds = -((deviation_ev * 3.0).round() as i64);
    let before = total_brightness(ladders, &start);
    let candidates = [(CorrectionKind::Shutter, SHUTTER), (CorrectionKind::Aperture, Param::FNumber)];
    candidates
        .into_iter()
        .map(|(kind, param)| {
            let positions = shift(ladders, start, param, thirds);
            // 셔터·조리개가 끝에 닿아 못 옮긴 만큼은 ISO로 채운다. 안 채우면 어두운 채로 시작한다
            let moved = ((total_brightness(ladders, &positions) - before) * 3.0).round() as i64;
            let filled = shift(ladders, positions, Param::Iso, thirds - moved);
            CorrectionOption {
                kind,
                values: naturals(ladders, &filled),
                residual_ev: deviation_ev + total_brightness(ladders, &filled) - before,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exposure_table::tests::{a7r4, items};
    use crate::exposure_table::{build_ladder, limit_ladder};
    use crate::ipc_control::{Capabilities, PropValue};
    use Param::{FNumber, Iso, ShutterSpeed};
    use serde_json::json;

    const ORDER: [Param; 3] = [ShutterSpeed, FNumber, Iso];
    const START: PerParam<f64> = PerParam { shutter_speed: 1.0 / 125.0, f_number: 4.0, iso: 200.0 };
    const FULL: PerParam<(f64, f64)> =
        PerParam { shutter_speed: (1.0 / 8000.0, 15.0), f_number: (2.8, 8.0), iso: (100.0, 6400.0) };

    fn values(caps: &Capabilities, p: Param) -> Vec<PropValue> {
        caps[p].as_ref().expect("값 목록").values.clone()
    }

    fn make_ladders(limits: PerParam<(f64, f64)>) -> Ladders {
        let caps = a7r4();
        limits.map(|p, &(low, high)| limit_ladder(&build_ladder(&values(&caps, p), p), p, low, high))
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs().max(1e-6)
    }

    #[test]
    fn iso를_최소까지_내리고_셔터로_보상한다() {
        let plan = prepare(&make_ladders(FULL), &START, &ORDER);
        assert_eq!(plan.steps[0], (Iso, 200.0, 100.0));
        assert_eq!(plan.steps[1], (ShutterSpeed, 1.0 / 125.0, 1.0 / 60.0));
    }

    #[test]
    fn 밝기가_변하지_않는다() {
        let plan = prepare(&make_ladders(FULL), &START, &ORDER);
        assert!(approx(plan.residual_ev, 0.0));
    }

    #[test]
    fn iso_다음에_조리개를_조인다() {
        let plan = prepare(&make_ladders(FULL), &START, &ORDER);
        assert_eq!(plan.steps[2], (FNumber, 4.0, 8.0));
        assert_eq!(plan.final_values, PerParam { shutter_speed: 1.0 / 15.0, f_number: 8.0, iso: 100.0 });
        assert_eq!(plan.stopped_because, StopReason::Done);
    }

    #[test]
    fn 셔터가_한도에_닿으면_거기서_멈춘다() {
        let plan =
            prepare(&make_ladders(PerParam { shutter_speed: (1.0 / 8000.0, 1.0 / 30.0), ..FULL }), &START, &ORDER);
        assert_eq!(plan.stopped_because, StopReason::ShutterAtLimit);
        assert_eq!(plan.final_values.shutter_speed, 1.0 / 30.0);
        assert_eq!(plan.final_values.f_number, 5.6); // 1/60 -> 1/30 = 3칸만 조였다
        assert!(plan.residual_ev.abs() < 0.01);
    }

    #[test]
    fn 이미_낮_쪽_끝이면_할_일이_없다() {
        let day_end = PerParam { shutter_speed: 1.0 / 15.0, f_number: 8.0, iso: 100.0 };
        assert!(prepare(&make_ladders(FULL), &day_end, &ORDER).steps.is_empty());
    }

    #[test]
    fn 조정_순서를_바꾸면_정리_순서도_바뀐다() {
        let plan = prepare(&make_ladders(FULL), &START, &[ShutterSpeed, Iso, FNumber]);
        assert_eq!(plan.steps[0].0, FNumber);
    }

    #[test]
    fn 순서에_없는_항목은_정리하지_않는다() {
        let plan = prepare(&make_ladders(FULL), &START, &[ShutterSpeed, Iso]);
        assert_eq!(plan.final_values.f_number, 4.0);
    }

    #[test]
    fn 셔터가_순서에_없으면_보상할_게_없어_안_한다() {
        let plan = prepare(&make_ladders(FULL), &START, &[FNumber, Iso]);
        assert!(plan.steps.is_empty());
        assert_eq!(plan.stopped_because, StopReason::ShutterNotInOrder);
    }

    #[test]
    fn 칸_크기가_안_맞으면_남은_오차를_알려준다() {
        let half_stop_iso =
            items(json!([100, 140, 200].map(|v| json!({"raw": v, "display": format!("ISO {v}"), "iso": v}))));
        let ladders = Ladders { iso: build_ladder(&half_stop_iso, Iso), ..make_ladders(FULL) };
        let plan = prepare(&ladders, &START, &ORDER);
        assert_eq!(plan.stopped_because, StopReason::StepMismatch);
        assert!(!approx(plan.residual_ev, 0.0));
    }

    #[test]
    fn 밝기가_틀리면_보정안_두_개를_준다() {
        let options = correct_exposure(2.0, &make_ladders(FULL), &START);
        let kinds: Vec<CorrectionKind> = options.iter().map(|o| o.kind).collect();
        assert_eq!(kinds, vec![CorrectionKind::Shutter, CorrectionKind::Aperture]);
        assert_eq!(options[0].values.shutter_speed, 1.0 / 500.0);
        assert_eq!(options[1].values.f_number, 8.0);
        assert!(options.iter().all(|o| approx(o.residual_ev, 0.0)));
    }

    #[test]
    fn 한도에_막히면_보정안에_남은_오차를_적는다() {
        // ISO도 이미 한도(200)라 채울 데가 없다
        let ladders = make_ladders(PerParam { f_number: (2.8, 5.6), iso: (200.0, 6400.0), ..FULL });
        let options = correct_exposure(2.0, &ladders, &START);
        let aperture = options.iter().find(|o| o.kind == CorrectionKind::Aperture).expect("조리개 안");
        assert_eq!(aperture.values.f_number, 5.6);
        assert!(approx(aperture.residual_ev, 1.0)); // 1스톱 못 줄였다
    }

    /// 2026-09-24 새벽: 15초·f/2.8·ISO 200에서 -1.5 EV 어두운데 ISO를 안 올려 그대로 시작했다.
    #[test]
    fn 셔터와_조리개가_끝이면_남은_만큼_iso로_채운다() {
        let night_end = PerParam { shutter_speed: 15.0, f_number: 2.8, iso: 200.0 };
        for option in correct_exposure(-1.5, &make_ladders(FULL), &night_end) {
            assert_eq!(option.values.shutter_speed, 15.0);
            assert_eq!(option.values.f_number, 2.8);
            // 1.5 EV는 1/3칸 사다리에서 4.5칸 — 절반은 올림이라 5칸(+1.67 EV)
            assert_eq!(option.values.iso, 640.0);
            assert!((option.residual_ev - 1.0 / 6.0).abs() <= 0.01);
        }
    }
}
