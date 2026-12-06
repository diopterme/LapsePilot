use super::*;
use Param::{FNumber, Iso, ShutterSpeed};

const ORDER: [Param; 3] = [ShutterSpeed, FNumber, Iso];
const SIZES: Sizes = PerParam { shutter_speed: 10, f_number: 10, iso: 10 };
const MID: Positions = PerParam { shutter_speed: 5, f_number: 5, iso: 5 };
// 뒤 항목(조리개·ISO)이 어두운 끝에 있어 맞바꿀 게 없는 자리 — 밝기 판단만 볼 때 쓴다
const BALANCED: Positions = PerParam { shutter_speed: 5, f_number: 9, iso: 0 };

fn at(changes: &[(Param, usize)]) -> Positions {
    let mut positions = MID;
    for &(p, i) in changes {
        positions[p] = i;
    }
    positions
}

fn config(order: &[Param], sensitivity: Sensitivity) -> RampConfig {
    RampConfig::new(order.to_vec(), sensitivity).expect("조정 순서")
}

fn run(deviation: f64, positions: Positions) -> Decision {
    run_with(deviation, positions, &ORDER, None, false)
}

fn run_with(deviation: f64, positions: Positions, order: &[Param], since: Option<u32>, night: bool) -> Decision {
    decide(deviation, &positions, &SIZES, &config(order, Sensitivity::Normal), since, night, None)
}

// 셔터·ISO는 index가 클수록 밝고, 조리개는 작을수록 밝다
const SHUTTER_MAX: (Param, usize) = (ShutterSpeed, 9);
const APERTURE_OPEN: (Param, usize) = (FNumber, 0);
const ISO_MAX: (Param, usize) = (Iso, 9);

#[test]
fn 역치_안이면_가만히_있는다() {
    let decision = run(0.1, BALANCED);
    assert_eq!(decision.step, None);
    assert_eq!(decision.reason, Reason::WithinThreshold);
}

#[test]
fn 한_번에_한_칸만_움직인다() {
    let step = run(2.0, MID).step.expect("움직임");
    assert_eq!(step.to_index.abs_diff(step.from_index), 1);
}

#[test]
fn 어두워지면_셔터부터_늘린다() {
    let step = run(-0.5, MID).step.expect("움직임");
    assert_eq!(step.parameter, ShutterSpeed);
    assert_eq!(step.to_index, 6);
}

#[test]
fn 셔터가_한계면_조리개로_넘어간다() {
    let step = run(-0.5, at(&[SHUTTER_MAX])).step.expect("움직임");
    assert_eq!(step.parameter, FNumber);
    assert_eq!(step.to_index, 4); // 조리개는 열어야 밝다
}

#[test]
fn 셔터와_조리개가_한계면_iso로_넘어간다() {
    assert_eq!(run(-0.5, at(&[SHUTTER_MAX, APERTURE_OPEN])).parameter(), Some(Iso));
}

#[test]
fn 밝아지면_iso부터_내린다() {
    let step = run(0.5, MID).step.expect("움직임");
    assert_eq!(step.parameter, Iso);
    assert_eq!(step.to_index, 4);
}

#[test]
fn 대기_장수_안에는_안_움직인다() {
    let decision = run_with(2.0, MID, &ORDER, Some(1), false); // 보통 = 2장 쉼
    assert_eq!(decision.step, None);
    assert_eq!(decision.reason, Reason::Waiting);
    assert_eq!(decision.wait_left, 1);
}

#[test]
fn 대기_장수가_지나면_움직인다() {
    assert!(run_with(2.0, MID, &ORDER, Some(2), false).step.is_some());
}

#[test]
fn 야간고정이면_안_움직인다() {
    let decision = run_with(2.0, MID, &ORDER, None, true);
    assert_eq!(decision.step, None);
    assert_eq!(decision.reason, Reason::NightLock);
}

#[test]
fn 목록에_없는_항목은_안_쓴다() {
    assert_eq!(run_with(-0.5, at(&[SHUTTER_MAX]), &[ShutterSpeed, Iso], None, false).parameter(), Some(Iso));
}

#[test]
fn 순서를_바꾸면_그대로_따른다() {
    assert_eq!(run_with(-0.5, MID, &[FNumber, ShutterSpeed, Iso], None, false).parameter(), Some(FNumber));
}

#[test]
fn 밝아질_때는_목록을_뒤집어_쓴다() {
    assert_eq!(run(0.5, MID).parameter(), Some(Iso));
}

#[test]
fn 목록이_전부_한계면_한계도달을_알린다() {
    let decision = run_with(-0.5, at(&[SHUTTER_MAX, ISO_MAX]), &[ShutterSpeed, Iso], None, false);
    assert_eq!(decision.parameter(), None);
    assert_eq!(decision.reason, Reason::AtLimit);
}

#[test]
fn 중복은_거부한다() {
    assert!(RampConfig::new(vec![Iso, Iso], Sensitivity::Normal).is_err());
}

#[test]
fn 빈_목록은_거부한다() {
    assert!(RampConfig::new(vec![], Sensitivity::Normal).is_err());
}

#[test]
fn 민감도_보통은_3장_0점2_2장() {
    assert_eq!(config(&ORDER, Sensitivity::Normal).ramp(), (3, 0.2, 2));
    assert_eq!(config(&ORDER, Sensitivity::High).ramp(), (3, 0.2, 1));
    assert_eq!(config(&ORDER, Sensitivity::Low).ramp(), (5, 0.3, 3));
}

#[test]
fn 해질녘_해뜰녘_같은_규칙으로_돈다() {
    assert_eq!(run(-0.5, MID).parameter(), Some(ShutterSpeed));
    assert_eq!(run(0.5, MID).parameter(), Some(Iso));
}

// --- advance: 컷 하나를 받아 상태를 넘긴다 ---

fn feed(state: RampState, values: &[f64], night_lock: bool) -> (RampState, Vec<Decision>) {
    let config = RampConfig::default();
    let mut state = state;
    let mut decisions = Vec::new();
    for &v in values {
        let (next, decision) = advance(&state, v, &SIZES, &config, night_lock, 0.0);
        state = next;
        decisions.push(decision);
    }
    (state, decisions)
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn 첫_밝기가_기준값이_된다() {
    let (state, decisions) = feed(RampState::new(MID), &[1.5], false);
    assert_eq!(state.reference, Some(1.5));
    assert_eq!(decisions[0].reason, Reason::ReferenceSet);
}

#[test]
fn 평균낼_장수가_찰_때까지_기다린다() {
    let (_, decisions) = feed(RampState::new(MID), &[0.0, -1.0], false);
    assert_eq!(decisions.last().expect("판단").reason, Reason::Warmup);
}

#[test]
fn 최근_n장_가운데값으로_편차를_잰다() {
    let (_, decisions) = feed(RampState::new(BALANCED), &[0.0, -0.1, -0.3, -0.6], false);
    assert_eq!(decisions[2].reason, Reason::WithinThreshold); // (0, -0.1, -0.3) 가운데 -0.1
    assert!(approx(decisions[3].smoothed.expect("가운데값"), -0.3));
    assert!(decisions[3].step.is_some());
}

#[test]
fn 움직이면_위치와_카운터가_바뀐다() {
    let (state, decisions) = feed(RampState::new(MID), &[0.0, -1.0, -1.0], false); // 3장째 첫 판단
    assert_eq!(decisions[2].reason, Reason::Move);
    assert_eq!(state.positions.shutter_speed, 6);
    assert_eq!(state.cuts_since_change, Some(0));
    let (state, decisions) = feed(state, &[-1.0], false);
    assert_eq!(decisions[0].reason, Reason::Waiting);
    assert_eq!(state.cuts_since_change, Some(1));
}

#[test]
fn 야간고정_중에도_밝기는_쌓인다() {
    let (state, _) = feed(RampState::new(MID), &[0.0, 1.0, 1.0], true);
    assert_eq!(state.history.len(), 3);
}

#[test]
fn 상태는_새로_만든다() {
    let start = RampState::new(MID);
    feed(start.clone(), &[0.0, -1.0, -1.0, -1.0], false);
    assert_eq!(start.positions.shutter_speed, 5);
    assert_eq!(start.reference, None);
}

#[test]
fn 기준_재설정() {
    let (state, _) = feed(RampState::new(MID), &[0.0, -1.0, -1.0, -1.0], false);
    let reset = state.reset_reference();
    assert_eq!(reset.reference, None);
    assert!(reset.history.is_empty());
    assert_eq!(reset.positions, state.positions);
}

#[test]
fn 인터벌이_셔터_상한을_막는다() {
    // 셔터 칸 수를 6으로 깎으면 index 5 위로는 못 간다 — 조리개로 넘어간다
    let capped = PerParam { shutter_speed: 6, ..SIZES };
    let step = decide(-0.5, &MID, &capped, &RampConfig::default(), None, false, None).step.expect("움직임");
    assert_eq!(step.parameter, FNumber);
}

#[test]
fn 상한_밖에_남은_셔터는_역치도_대기도_안_기다리고_내려온다() {
    // 인터벌이 짧아져 상한이 내려온 경우. 조정 대기 중이어도 바로 되돌린다
    let capped = PerParam { shutter_speed: 6, ..SIZES };
    let decision = decide(0.0, &at(&[(ShutterSpeed, 8)]), &capped, &RampConfig::default(), Some(0), false, None);
    assert_eq!(decision.reason, Reason::OverLimit);
    let step = decision.step.expect("움직임");
    assert_eq!((step.parameter, step.to_index), (ShutterSpeed, 7));
}

#[test]
fn 야간고정_중에는_상한_되돌리기도_안_한다() {
    let capped = PerParam { shutter_speed: 6, ..SIZES };
    let decision = decide(0.0, &at(&[(ShutterSpeed, 8)]), &capped, &RampConfig::default(), None, true, None);
    assert_eq!(decision.reason, Reason::NightLock);
}

// --- 기준밝기 랩핑 ---

#[test]
fn 새벽_창을_주면_하루를_돌아_0으로_돌아온다() {
    let dawn = Some(("04:30", "06:00"));
    assert_eq!(ramp_progress("02:00", "18:30", "20:00", dawn), 1.0); // 아직 밤
    assert!(approx(ramp_progress("05:15", "18:30", "20:00", dawn), 0.5));
    assert_eq!(ramp_progress("06:00", "18:30", "20:00", dawn), 0.0); // 낮
    assert!(approx(ramp_progress("19:15", "18:30", "20:00", dawn), 0.5));
    assert_eq!(ramp_progress("23:00", "18:30", "20:00", dawn), 1.0);
}

#[test]
fn 창_앞은_0_뒤는_1_가운데는_곧게_오른다() {
    assert_eq!(ramp_progress("18:00", "18:30", "20:00", None), 0.0);
    assert_eq!(ramp_progress("18:30", "18:30", "20:00", None), 0.0);
    assert!(approx(ramp_progress("19:15", "18:30", "20:00", None), 0.5));
    assert_eq!(ramp_progress("20:00", "18:30", "20:00", None), 1.0);
    assert_eq!(ramp_progress("23:59", "18:30", "20:00", None), 1.0);
}

fn settled(positions: Positions, reference: f64) -> RampState {
    RampState { positions, reference: Some(reference), history: vec![0.0, 0.0], cuts_since_change: Some(9) }
}

#[test]
fn 기준을_내리면_어둡게_움직인다() {
    // 측정 밝기는 기준과 같은데, 목표가 1스톱 내려가 있으면 어둡게 가야 한다
    let (_, decision) = advance(&settled(MID, 0.0), 0.0, &SIZES, &RampConfig::default(), false, -1.0);
    assert!(approx(decision.deviation.expect("편차"), 1.0));
    let step = decision.step.expect("움직임");
    assert_eq!(step.parameter, Iso); // 밝아질 때 순서는 거꾸로 = ISO부터
    assert_eq!(step.to_index, 4); // 한 칸 어둡게
}

#[test]
fn 랩핑은_첫_기준값을_안_건드린다() {
    // 매 컷 다시 계산하므로 state.reference는 그대로여야 한다 (다시 켤 때 이 값을 읽는다)
    let (new, _) = advance(&settled(MID, 0.3), 0.0, &SIZES, &RampConfig::default(), false, -1.0);
    assert_eq!(new.reference, Some(0.3));
}

// --- M1: 랩핑 창 안에서 시작해도 처음엔 안 움직인다 ---

#[test]
fn 기준은_랩핑이_옮겨_둔_만큼_빼고_잡는다() {
    let (state, decision) = advance(&RampState::new(MID), 0.0, &SIZES, &RampConfig::default(), false, -1.0);
    assert_eq!(decision.reason, Reason::ReferenceSet);
    assert_eq!(state.reference, Some(1.0)); // 목표 = reference + offset = 0.0 = 지금 밝기
}

#[test]
fn 랩핑_창_안에서_시작해도_곧바로_안_움직인다() {
    let mut state = RampState::new(BALANCED);
    let mut decision = Decision::new(Reason::Warmup);
    for _ in 0..4 {
        (state, decision) = advance(&state, 0.0, &SIZES, &RampConfig::default(), false, -1.0);
    }
    assert_eq!(decision.reason, Reason::WithinThreshold);
}

#[test]
fn 한_컷만_튀면_움직이지_않는다() {
    // 2차 시뮬레이션 P7: 전조등이 한 컷 지나가면 평균은 끌려가지만 가운데값은 그대로다
    let (_, decisions) = feed(RampState::new(BALANCED), &[0.0, 0.0, 0.0, 3.0, 0.0], false);
    let reasons: Vec<Reason> = decisions[3..].iter().map(|d| d.reason).collect();
    assert_eq!(reasons, vec![Reason::WithinThreshold, Reason::WithinThreshold]);
}

// --- 맞바꾸기 (2026-10-05 사용자): 밝기가 맞을 때, 순서 앞 항목에 자리가 있으면 뒤 항목 몫을 넘겨받는다 ---

fn pair(decision: &Decision) -> ((Param, usize), (Param, usize)) {
    let (step, extra) = (decision.step.expect("앞 칸"), decision.extra.expect("뒤 칸"));
    ((step.parameter, step.to_index), (extra.parameter, extra.to_index))
}

#[test]
fn 셔터에_자리가_있으면_iso와_맞바꾼다() {
    let decision = run(0.0, at(&[(FNumber, 0)])); // 조리개는 이미 다 열림
    assert_eq!(decision.reason, Reason::Swap);
    assert_eq!(pair(&decision), ((ShutterSpeed, 6), (Iso, 4)));
}

#[test]
fn 맞바꿀_때는_가장_뒤_순서부터_줄인다() {
    let decision = run(0.0, MID); // 조리개도 ISO도 일을 맡고 있다
    assert_eq!(decision.extra.map(|m| m.parameter), Some(Iso));
}

#[test]
fn iso가_바닥이면_조리개를_조인다() {
    let decision = run(0.0, at(&[(Iso, 0)]));
    assert_eq!(decision.reason, Reason::Swap);
    assert_eq!(pair(&decision).1, (FNumber, 6));
}

#[test]
fn 셔터가_상한이면_맞바꿀_게_없다() {
    assert_eq!(run(0.0, at(&[SHUTTER_MAX, (FNumber, 0)])).reason, Reason::WithinThreshold);
}

#[test]
fn 뒤_항목이_전부_바닥이면_맞바꿀_게_없다() {
    assert_eq!(run(0.0, at(&[(FNumber, 9), (Iso, 0)])).reason, Reason::WithinThreshold);
}

#[test]
fn 맞바꾸기도_조정_순서를_따른다() {
    // ISO가 먼저면 ISO에 자리가 있을 때 ISO를 올리고 맨 뒤(조리개)를 조인다
    let decision = run_with(0.0, MID, &[Iso, ShutterSpeed, FNumber], None, false);
    assert_eq!((pair(&decision).0.0, pair(&decision).1.0), (Iso, FNumber));
}

#[test]
fn 어두워지는_중이면_맞바꾸지_않고_밝게_한다() {
    assert_eq!(run(-0.5, MID).reason, Reason::Move);
}

#[test]
fn 쉬는_중이거나_야간고정이면_맞바꾸지_않는다() {
    assert_eq!(run_with(0.0, MID, &ORDER, Some(0), false).reason, Reason::Waiting);
    assert_eq!(run_with(0.0, MID, &ORDER, None, true).reason, Reason::NightLock);
}

#[test]
fn 맞바꾸면_두_칸이_같이_옮겨지고_쉰다() {
    let state = RampState { cuts_since_change: None, ..settled(at(&[(FNumber, 0)]), 0.0) };
    let (state, decision) = advance(&state, 0.0, &SIZES, &RampConfig::default(), false, 0.0);
    assert_eq!(decision.reason, Reason::Swap);
    assert_eq!((state.positions.shutter_speed, state.positions.iso), (6, 4));
    assert_eq!(state.cuts_since_change, Some(0));
}

#[test]
fn 가운데값은_짝수면_둘의_평균() {
    assert_eq!(smooth(&[1.0, 3.0]), 2.0);
    assert_eq!(smooth(&[3.0, 1.0, 2.0]), 2.0);
}
