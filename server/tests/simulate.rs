//! 가짜 일몰/일출 시뮬레이션 (계획 Phase 1-6). 카메라 없이 램핑을 돌려본다.
//!
//! 장면 밝기 곡선에 가상 카메라 노출을 더해 "찍힌 밝기"를 만든다.
//! 판단으로 옮긴 값은 다음 컷부터 반영된다 (실기와 같다).

use lapsepilot_server::exposure_table::{Ladders, Param, PerParam, build_ladder, index_of, limit_ladder};
use lapsepilot_server::ipc_control::Capabilities;
use lapsepilot_server::ramping::{Positions, RampConfig, RampState, Reason, Sensitivity, Sizes, advance};

const SCENE_DROP_EV: f64 = 14.0; // 일몰 직전 ~ 완전한 밤 (계획 8.1장: 보통 10~14 스톱)
const SCENE_NOISE_EV: f64 = 0.03; // 측정 흔들림

#[derive(Clone, Copy, PartialEq)]
enum Profile {
    Sunset,
    Sunrise,
}

fn start(profile: Profile) -> PerParam<f64> {
    match profile {
        // 낮 쪽 끝
        Profile::Sunset => PerParam { shutter_speed: 1.0 / 15.0, f_number: 8.0, iso: 100.0 },
        // 밤 쪽
        Profile::Sunrise => PerParam { shutter_speed: 15.0, f_number: 2.8, iso: 1600.0 },
    }
}

struct SimResult {
    moves: usize,
    reversals: usize,
    max_steps_per_cut: usize,
    final_deviation: f64,
    reasons: Vec<Reason>,
    final_positions_at_limit: bool,
}

impl SimResult {
    fn count(&self, reason: Reason) -> usize {
        self.reasons.iter().filter(|r| **r == reason).count()
    }
}

/// 파이썬 random.gauss 대신 쓰는 결정적 흔들림 (splitmix64 + Box-Muller). 같은 수열은 아니고 크기만 같다.
struct Noise(u64);

impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn gauss(&mut self, sigma: f64) -> f64 {
        let u1 = 1.0 - self.uniform(); // (0, 1] — log(0)을 피한다
        let u2 = self.uniform();
        sigma * (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}

/// 부드러운 S자 하강(일몰) 또는 상승(일출) + 작은 흔들림.
fn scene_curve(profile: Profile, cuts: usize, seed: u64) -> Vec<f64> {
    let mut noise = Noise(seed);
    (0..cuts)
        .map(|i| {
            let t = (i as f64 / cuts.saturating_sub(1).max(1) as f64 - 0.5) * 10.0;
            let drop = SCENE_DROP_EV / (1.0 + (-t).exp());
            let base = if profile == Profile::Sunset { -drop } else { -SCENE_DROP_EV + drop };
            base + noise.gauss(SCENE_NOISE_EV)
        })
        .collect()
}

fn brightness(ladders: &Ladders, positions: &Positions) -> f64 {
    positions.iter().map(|(p, &i)| ladders[p][i].ev * p.brighter_step() as f64).sum()
}

fn a7r4_caps() -> Capabilities {
    serde_json::from_str(include_str!("data/capabilities_a7r4.json")).expect("a7R4 값 목록")
}

fn make_ladders(caps: &Capabilities, iso_max: f64) -> Ladders {
    let limits = PerParam { shutter_speed: (1.0 / 8000.0, 15.0), f_number: (2.8, 8.0), iso: (100.0, iso_max) };
    limits.map(|p, &(low, high)| {
        let values = &caps[p].as_ref().expect("값 목록").values;
        limit_ladder(&build_ladder(values, p), p, low, high)
    })
}

fn run_profile(
    caps: &Capabilities,
    profile: Profile,
    cuts: usize,
    sensitivity: Sensitivity,
    iso_max: f64,
) -> SimResult {
    let ladders = make_ladders(caps, iso_max);
    let sizes: Sizes = ladders.map(|_, ladder| ladder.len());
    let config = RampConfig::new(Param::ALL.to_vec(), sensitivity).expect("조정 순서");
    let begin = start(profile);
    let mut state = RampState::new(PerParam::from_fn(|p| index_of(&ladders[p], begin[p], p)));

    let mut reasons = Vec::new();
    let mut directions: Vec<i32> = Vec::new();
    let mut max_steps = 0;
    let mut deviation = 0.0;
    for scene in scene_curve(profile, cuts, 0) {
        let before = state.positions;
        let (next, decision) = advance(&state, scene + brightness(&ladders, &before), &sizes, &config, false, 0.0);
        state = next;
        reasons.push(decision.reason);
        if let Some(d) = decision.deviation {
            deviation = d;
        }
        let steps: usize = Param::ALL.iter().map(|&p| state.positions[p].abs_diff(before[p])).sum();
        max_steps = max_steps.max(steps);
        if decision.step.is_some() {
            // 컷 루프(controller)와 같게 — 값을 바꾼 만큼 옛 밝기 기록도 옮긴다
            state = state.shifted(brightness(&ladders, &state.positions) - brightness(&ladders, &before));
            directions.push(if decision.deviation.is_some_and(|d| d < 0.0) { 1 } else { -1 });
        }
    }

    let reversals = directions.windows(2).filter(|w| w[0] != w[1]).count();
    let toward = if profile == Profile::Sunset { 1 } else { -1 };
    let at_limit = config.order().iter().all(|&p| {
        let target = state.positions[p] as i64 + p.brighter_step() * toward;
        !(0..sizes[p] as i64).contains(&target)
    });
    SimResult {
        moves: directions.len(),
        reversals,
        max_steps_per_cut: max_steps,
        final_deviation: deviation,
        reasons,
        final_positions_at_limit: at_limit,
    }
}

fn run(profile: Profile) -> SimResult {
    run_profile(&a7r4_caps(), profile, 300, Sensitivity::Normal, 6400.0)
}

#[test]
fn 일몰에서_왔다갔다가_없다() {
    let result = run(Profile::Sunset);
    assert!(result.moves > 20, "{}", result.moves);
    assert_eq!(result.reversals, 0);
}

#[test]
fn 일출도_같은_규칙으로_따라간다() {
    let result = run(Profile::Sunrise);
    assert!(result.moves > 20, "{}", result.moves);
    assert_eq!(result.reversals, 0);
}

#[test]
fn 한_컷에_두_칸_뛴_적이_없다() {
    assert_eq!(run(Profile::Sunset).max_steps_per_cut, 1);
}

#[test]
fn 끝까지_따라가면_편차가_역치_근처로_남는다() {
    let result = run(Profile::Sunset);
    assert!(result.final_deviation.abs() < 0.5, "{}", result.final_deviation);
}

#[test]
fn 한도가_모자라면_한계에서_멈춘다() {
    let result = run_profile(&a7r4_caps(), Profile::Sunset, 300, Sensitivity::Normal, 400.0);
    assert!(result.count(Reason::AtLimit) > 0);
    assert!(result.final_positions_at_limit);
}

#[test]
fn 세_민감도_모두_왔다갔다가_없다() {
    for sensitivity in [Sensitivity::High, Sensitivity::Normal, Sensitivity::Low] {
        assert_eq!(run_profile(&a7r4_caps(), Profile::Sunset, 300, sensitivity, 6400.0).reversals, 0);
    }
}

#[test]
fn 장면_곡선은_일몰이면_어두워진다() {
    let curve = scene_curve(Profile::Sunset, 300, 1);
    assert!(curve[299] < curve[0] - 10.0);
}
