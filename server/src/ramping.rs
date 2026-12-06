//! 램핑 판단 (계획 7장). 순수 계산 — 카메라도 파일도 안 만진다.
//!
//! 위치(positions)는 파라미터마다 사다리 index다. 사다리는 사용자 한도로 이미 잘려 있다.
//! 편차 = 최근 N장 가운데값 - 기준값. 음수면 어두워졌으니 밝게 한 칸.

use serde::{Deserialize, Serialize};

use crate::Invalid;
use crate::exposure_table::{Param, PerParam};

pub type Positions = PerParam<usize>;
pub type Sizes = PerParam<usize>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    High,
    #[default]
    Normal,
    Low,
}

impl Sensitivity {
    pub const NAMES: [&'static str; 3] = ["high", "normal", "low"];

    /// (평균낼 장수 N, 역치 EV, 바꾼 뒤 쉬는 장수 M). 근거: ExpoFlow T5 (계획 7장)
    pub fn ramp(self) -> (usize, f64, u32) {
        match self {
            Sensitivity::High => (3, 0.2, 1),
            Sensitivity::Normal => (3, 0.2, 2),
            Sensitivity::Low => (5, 0.3, 3),
        }
    }
}

/// "23:00" -> 1380 (자정부터 몇 분). 모양은 Config가 이미 검사했다.
pub fn minutes(hm: &str) -> i64 {
    let (hour, minute) = hm.split_once(':').unwrap_or((hm, "0"));
    hour.parse::<i64>().unwrap_or(0) * 60 + minute.parse::<i64>().unwrap_or(0)
}

/// 하루 동안 0(낮) -> 1(밤) -> 0(낮)으로 오가는 진행도.
///
/// ```text
///     00:00 ─1─ 새벽시작 ╲ 새벽끝 ─0─ 저녁시작 ╱ 저녁끝 ─1─ 24:00
/// ```
///
/// 새벽 창을 안 주면 자정에 0으로 되돌아간다 — 시:분만으로는 하루가 바뀐 것을 알 수 없다.
/// 그래서 자정을 넘겨 찍으면 새벽 창을 켜야 한다 (Config 기본값이 켜짐).
/// 창은 둘 다 자정을 안 넘고 새벽이 저녁보다 먼저 끝난다 — Config가 막는다.
pub fn ramp_progress(hm: &str, start: &str, end: &str, dawn: Option<(&str, &str)>) -> f64 {
    let now = minutes(hm) as f64;
    if let Some((dawn_start, dawn_end)) = dawn {
        let (first, last) = (minutes(dawn_start) as f64, minutes(dawn_end) as f64);
        if now <= first {
            return 1.0; // 자정 넘어 아직 새벽 전 — 밤이 이어진다
        }
        if now < last {
            return 1.0 - (now - first) / (last - first);
        }
    }
    let (first, last) = (minutes(start) as f64, minutes(end) as f64);
    if now <= first {
        return 0.0;
    }
    if now >= last {
        return 1.0;
    }
    (now - first) / (last - first)
}

#[derive(Debug, Clone, PartialEq)]
pub struct RampConfig {
    order: Vec<Param>, // 어두워질 때 움직이는 순서
    sensitivity: Sensitivity,
}

impl Default for RampConfig {
    fn default() -> Self {
        RampConfig { order: Param::ALL.to_vec(), sensitivity: Sensitivity::Normal }
    }
}

impl RampConfig {
    pub fn new(order: Vec<Param>, sensitivity: Sensitivity) -> Result<Self, Invalid> {
        if order.is_empty() {
            return Err(Invalid("조정 순서가 비었다".into()));
        }
        if order.iter().enumerate().any(|(i, p)| order[..i].contains(p)) {
            return Err(Invalid("조정 순서에 같은 항목이 두 번 있다".into()));
        }
        Ok(RampConfig { order, sensitivity })
    }

    pub fn order(&self) -> &[Param] {
        &self.order
    }

    pub fn ramp(&self) -> (usize, f64, u32) {
        self.sensitivity.ramp()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    pub parameter: Param,
    pub from_index: usize,
    pub to_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NightLock,
    ReferenceSet,
    Warmup,
    Waiting,
    WithinThreshold,
    Move,
    Swap,
    AtLimit,
    OverLimit,
    /// 사람이 고른 값을 보내는 컷 (컨트롤러가 붙인다)
    Manual,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub reason: Reason,
    pub step: Option<Move>,
    /// 맞바꾸기에서 step과 같은 컷에 반대로 움직이는 칸
    pub extra: Option<Move>,
    pub smoothed: Option<f64>,
    pub deviation: Option<f64>,
    pub wait_left: u32,
}

impl Decision {
    pub fn new(reason: Reason) -> Self {
        Decision { reason, step: None, extra: None, smoothed: None, deviation: None, wait_left: 0 }
    }

    pub fn parameter(&self) -> Option<Param> {
        self.step.map(|m| m.parameter)
    }
}

/// index에서 step만큼 옮긴 칸. 사다리 밖이면 None.
fn shifted_index(index: usize, step: i64, size: usize) -> Option<usize> {
    let target = index as i64 + step;
    (0..size as i64).contains(&target).then_some(target as usize)
}

/// 한도가 줄어 사다리 밖에 남은 항목을 한 칸 되돌린다.
///
/// 인터벌이 짧아지면 셔터 상한이 내려온다. 그때 위쪽에 서 있던 셔터는 choose_move로는
/// 못 내려온다 (한 칸 아래도 상한 밖이라 막힌다). 평소엔 조건에 안 걸려 아무 일도 안 한다.
pub fn over_limit_move(positions: &Positions, sizes: &Sizes, order: &[Param]) -> Option<Move> {
    order.iter().find_map(|&param| {
        let current = positions[param];
        (current >= sizes[param] && current > 0).then(|| Move {
            parameter: param,
            from_index: current,
            to_index: current - 1,
        })
    })
}

/// 순서대로 한 칸 옮길 수 있는 첫 항목. 밝아질 때는 순서를 뒤집는다.
pub fn choose_move(deviation: f64, positions: &Positions, sizes: &Sizes, order: &[Param]) -> Option<Move> {
    let brighter = deviation < 0.0;
    let pick = |&param: &Param| {
        let step = if brighter { param.brighter_step() } else { -param.brighter_step() };
        let current = positions[param];
        shifted_index(current, step, sizes[param]).map(|to| Move {
            parameter: param,
            from_index: current,
            to_index: to,
        })
    };
    if brighter { order.iter().find_map(pick) } else { order.iter().rev().find_map(pick) }
}

/// 밝기는 그대로 두고 순서 앞 항목이 뒤 항목 몫을 한 칸 넘겨받는다 (2026-10-05 사용자).
///
/// 셔터가 인터벌에 막힌 동안 ISO를 올렸다면, 인터벌이 늘어 셔터 칸이 풀렸을 때 ISO를 되돌린다.
/// 넘겨줄 쪽은 가장 뒤 순서부터 — 어두워질 때 마지막에 올린 항목이다.
pub fn swap_moves(positions: &Positions, sizes: &Sizes, order: &[Param]) -> Option<(Move, Move)> {
    for (i, &first) in order.iter().enumerate() {
        let Some(up) = shifted_index(positions[first], first.brighter_step(), sizes[first]) else {
            continue;
        };
        for &last in order[i + 1..].iter().rev() {
            if let Some(down) = shifted_index(positions[last], -last.brighter_step(), sizes[last]) {
                return Some((
                    Move { parameter: first, from_index: positions[first], to_index: up },
                    Move { parameter: last, from_index: positions[last], to_index: down },
                ));
            }
        }
    }
    None
}

pub fn decide(
    deviation: f64,
    positions: &Positions,
    sizes: &Sizes,
    config: &RampConfig,
    cuts_since_change: Option<u32>,
    night_lock: bool,
    smoothed: Option<f64>,
) -> Decision {
    let (_, threshold, wait_cuts) = config.ramp();
    let with = |reason| Decision { smoothed, deviation: Some(deviation), ..Decision::new(reason) };
    if night_lock {
        return with(Reason::NightLock);
    }
    if let Some(over) = over_limit_move(positions, sizes, config.order()) {
        // 안전 장치라 역치도 대기 장수도 기다리지 않는다
        return Decision { step: Some(over), ..with(Reason::OverLimit) };
    }
    if let Some(since) = cuts_since_change.filter(|since| *since < wait_cuts) {
        return Decision { wait_left: wait_cuts - since, ..with(Reason::Waiting) };
    }
    if deviation.abs() < threshold {
        return match swap_moves(positions, sizes, config.order()) {
            Some((first, last)) => Decision { step: Some(first), extra: Some(last), ..with(Reason::Swap) },
            None => with(Reason::WithinThreshold),
        };
    }
    match choose_move(deviation, positions, sizes, config.order()) {
        Some(step) => Decision { step: Some(step), ..with(Reason::Move) },
        None => with(Reason::AtLimit),
    }
}

/// 가운데값. 전조등처럼 한 컷만 튀는 밝기에 평균은 끌려가지만 가운데값은 안 끌려간다.
pub fn smooth(history: &[f64]) -> f64 {
    let mut sorted = history.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 { sorted[mid] } else { (sorted[mid - 1] + sorted[mid]) / 2.0 }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RampState {
    pub positions: Positions,
    pub reference: Option<f64>,
    pub history: Vec<f64>,
    pub cuts_since_change: Option<u32>,
}

impl RampState {
    pub fn new(positions: Positions) -> Self {
        RampState { positions, reference: None, history: Vec::new(), cuts_since_change: None }
    }

    pub fn reset_reference(&self) -> Self {
        RampState { reference: None, history: Vec::new(), ..self.clone() }
    }

    pub fn with_positions(&self, changes: impl IntoIterator<Item = (Param, usize)>) -> Self {
        let mut positions = self.positions;
        for (param, index) in changes {
            positions[param] = index;
        }
        RampState { positions, ..self.clone() }
    }

    /// 값을 바꾸면 다음 컷부터 그만큼 밝아진다. 옛 밝기 기록도 같이 옮겨야 평균이 같은 편차를 두 번 세지 않는다.
    pub fn shifted(&self, ev: f64) -> Self {
        RampState { history: self.history.iter().map(|h| h + ev).collect(), ..self.clone() }
    }
}

/// 컷 하나. 새 상태와 판단을 돌려준다. 움직이기로 했으면 위치는 기대값으로 옮겨 둔다
/// (실제 값은 다음 컷 EXIF가 with_positions로 덮는다).
///
/// reference_offset은 기준밝기 랩핑이 목표를 옮긴 양. 음수면 목표가 내려가 화면이 어두워진다.
/// state.reference에는 안 더한다 — 첫 컷에 잡은 기준은 그대로 두고 매 컷 다시 계산한다.
/// 기준을 처음 잡을 때만 빼 둔다. 그래야 랩핑 창 한가운데서 시작해도 지금 밝기가 지금 목표가 된다.
pub fn advance(
    state: &RampState,
    brightness: f64,
    sizes: &Sizes,
    config: &RampConfig,
    night_lock: bool,
    reference_offset: f64,
) -> (RampState, Decision) {
    let (n, _, _) = config.ramp();
    let mut history = state.history.clone();
    history.push(brightness);
    let history = history.split_off(history.len().saturating_sub(n));
    let since = state.cuts_since_change.map(|c| c + 1);
    let state = RampState { history, cuts_since_change: since, ..state.clone() };

    let Some(reference) = state.reference else {
        let set = RampState { reference: Some(brightness - reference_offset), ..state };
        return (set, Decision::new(Reason::ReferenceSet));
    };
    if state.history.len() < n && !night_lock {
        return (state, Decision::new(Reason::Warmup));
    }

    let smoothed = smooth(&state.history);
    let decision = decide(
        smoothed - (reference + reference_offset),
        &state.positions,
        sizes,
        config,
        since,
        night_lock,
        Some(smoothed),
    );
    let moves: Vec<(Param, usize)> =
        [decision.step, decision.extra].into_iter().flatten().map(|m| (m.parameter, m.to_index)).collect();
    if moves.is_empty() {
        return (state, decision);
    }
    let moved = RampState { cuts_since_change: Some(0), ..state.with_positions(moves) };
    (moved, decision)
}

#[cfg(test)]
mod tests;
