//! 화면에 줄 상태 한 덩어리 (계획 8.2장, Phase 4-1). 화면은 이걸 그대로 띄우기만 한다.

mod screen;

pub use self::screen::*;
use crate::controller::{Controller, Entry, Inner};
use crate::exposure_table::{Ladders, Param, PerParam, Rung, change_text, display_of};
use crate::numfmt::round_to;
use crate::ramping::{Positions, RampConfig, RampState, Reason, Sizes, choose_move, decide, smooth};

const GRAPH_POINTS: usize = 300; // 19초 간격이면 약 1시간 반
pub(crate) const LOG_ENTRIES: usize = 200;

/// size는 실제로 쓸 수 있는 칸 수. 셔터는 인터벌 때문에 사다리보다 짧을 수 있다.
pub fn ladder_position(ladder: &[Rung], index: usize, size: Option<usize>) -> ExposureCell {
    let size = size.unwrap_or(ladder.len());
    ExposureCell {
        index: Some(index + 1),
        count: Some(size),
        display: ladder[index].display.clone(),
        min: Some(ladder[0].display.clone()),
        max: Some(ladder[size.min(ladder.len()) - 1].display.clone()),
    }
}

fn at_limit(param: Param, index: usize, size: usize, brighter: bool) -> bool {
    let step = if brighter { param.brighter_step() } else { -param.brighter_step() };
    !(0..size as i64).contains(&(index as i64 + step))
}

fn move_text(ladders: &Ladders, param: Param, from: usize, to: usize) -> String {
    change_text(param, &ladders[param][from].display, &ladders[param][to].display)
}

/// 다음 컷에 무엇을 할지 한 줄로. 숫자만으로는 '왜 안 움직이나'를 알 수 없다 (8.2장 ②).
pub fn describe_next(
    state: &RampState,
    config: &RampConfig,
    ladders: &Ladders,
    night_lock: bool,
    sizes: &Sizes,
    reference_offset: f64,
) -> String {
    let (n, _, _) = config.ramp();
    if night_lock {
        return "야간 고정 중 — 측정만 한다".into();
    }
    let Some(reference) = state.reference else {
        return "기준값 잡는 중".into();
    };
    if state.history.len() < n {
        return format!("평균낼 사진 모으는 중 ({}/{n})", state.history.len());
    }

    let deviation = smooth(&state.history[state.history.len() - n..]) - (reference + reference_offset);
    let since = state.cuts_since_change.map(|c| c + 1);
    let decision = decide(deviation, &state.positions, sizes, config, since, false, None);
    match (decision.reason, decision.step, decision.extra) {
        (Reason::OverLimit, Some(m), _) => {
            return format!("인터벌 안에 안 들어가 {}", move_text(ladders, m.parameter, m.from_index, m.to_index));
        }
        (Reason::Waiting, ..) => return format!("조정 대기 {}컷 남음", decision.wait_left + 1),
        (Reason::WithinThreshold, ..) => return "역치 미만 — 대기 중".into(),
        (Reason::Swap, Some(a), Some(b)) => {
            let texts = [a, b].map(|m| move_text(ladders, m.parameter, m.from_index, m.to_index));
            return format!("다음 컷에 맞바꾸기 — {} (밝기 그대로)", texts.join(" · "));
        }
        (Reason::AtLimit, ..) => return "조정 순서 전부 한계 도달 — 더 못 움직임".into(),
        _ => {}
    }

    let Some(m) = choose_move(deviation, &state.positions, sizes, config.order()) else {
        return "조정 순서 전부 한계 도달 — 더 못 움직임".into();
    };
    let text = format!("다음 컷에 {}", move_text(ladders, m.parameter, m.from_index, m.to_index));
    let brighter = deviation < 0.0;
    let ordered: Vec<Param> =
        if brighter { config.order().to_vec() } else { config.order().iter().rev().copied().collect() };
    let before = ordered.iter().position(|p| *p == m.parameter).unwrap_or(0);
    let blocked: Vec<&str> = ordered[..before]
        .iter()
        .filter(|&&p| at_limit(p, state.positions[p], sizes[p], brighter))
        .map(|p| p.label())
        .collect();
    if blocked.is_empty() { text } else { format!("{} 한계 도달 — {text}", blocked.join("·")) }
}

/// 움직여야 하는 쪽 끝에 닿은 항목. 시작할 때 낮 쪽 끝에 두므로 역치 안이면 끝에 있어도 한계가 아니다.
pub fn limits_hit(
    positions: &Positions,
    sizes: &Sizes,
    order: &[Param],
    deviation: Option<f64>,
    threshold: f64,
) -> Limits {
    let Some(deviation) = deviation.filter(|d| d.abs() >= threshold) else {
        return Limits::default();
    };
    let brighter = deviation < 0.0;
    let blocked: Vec<Param> =
        order.iter().copied().filter(|&p| at_limit(p, positions[p], sizes[p], brighter)).collect();
    let all = !order.is_empty() && blocked.len() == order.len();
    Limits { blocked, all }
}

/// 노출 칸. 카메라가 노출을 쥐면 사진에 적힌 값을 그대로 보여준다 — 사다리는 컨트롤러 한도에 갇혀 있다.
fn exposure(inner: &Inner, sizes: &Sizes) -> PerParam<ExposureCell> {
    if !inner.config.camera_exposure() {
        return inner.state.positions.map(|p, &i| ladder_position(&inner.ladders[p], i, Some(sizes[p])));
    }
    let shot = inner.last_image.as_ref().map(|i| i.exposure).unwrap_or_default();
    PerParam::from_fn(|p| ExposureCell { display: display_of(p, shot[p]), ..ExposureCell::default() })
}

fn next_action(inner: &Inner, ramp: &RampConfig, night: bool, sizes: &Sizes, offset: f64) -> String {
    if inner.config.camera_exposure() {
        return if inner.running { "카메라가 노출을 정합니다" } else { "촬영 전" }.into();
    }
    if !inner.running {
        return "촬영 전".into();
    }
    describe_next(&inner.state, ramp, &inner.ladders, night, sizes, offset)
}

fn graph(cuts: &[Entry]) -> Vec<GraphPoint> {
    cuts[cuts.len().saturating_sub(GRAPH_POINTS)..]
        .iter()
        .map(|c| GraphPoint {
            cut: c.cut,
            t: c.t,
            brightness: c.detail.brightness,
            smoothed: c.detail.smoothed,
            reference: c.detail.reference_ramped.or(c.detail.reference),
        })
        .collect()
}

fn tail<T: Clone>(items: &[T], count: usize) -> Vec<T> {
    items[items.len().saturating_sub(count)..].to_vec()
}

/// 컨트롤러가 아는 칸만 채운 상태. 서비스가 나머지(카메라·시계·컨트롤러 기계)를 얹는다.
pub fn build_state(ctrl: &Controller) -> State {
    let mut inner = ctrl.lock();
    let ramp = inner.config.ramp_config();
    let night = inner.night_lock_active();
    let (n, threshold, _) = ramp.ramp();
    let offset = inner.reference_offset();
    let deviation = match (inner.state.reference, inner.state.history.is_empty()) {
        (Some(reference), false) => {
            let history = &inner.state.history;
            Some(smooth(&history[history.len().saturating_sub(n)..]) - (reference + offset))
        }
        _ => None,
    };
    let sizes = inner.sizes();
    let inner = &*inner;
    let config = &inner.config;
    let limits = if night || config.camera_exposure() {
        Limits::default()
    } else {
        limits_hit(&inner.state.positions, &sizes, &config.order, deviation, threshold)
    };
    let shooting = Shooting {
        exposure_by: config.exposure_by,
        missed_cuts: inner.missed_cuts,
        blurred: inner.blurred,
        started_at: inner.started_at,
        last_cut_at: inner.last_cut_time,
        now: inner.now(),
        cut: inner.cut,
        trigger: config.trigger,
        interval_s: round_to(inner.current_interval(), 1),
        interval_ramp: IntervalRamp {
            on: config.interval_ramp,
            start: config.interval_ramp_start.clone(),
            end: config.interval_ramp_end.clone(),
            dawn: config.interval_ramp_dawn,
            dawn_start: config.interval_ramp_dawn_start.clone(),
            dawn_end: config.interval_ramp_dawn_end.clone(),
            from_s: config.interval_s,
            to_s: config.interval_ramp_to_s,
        },
        measured_interval_s: inner.monitor.measured_interval,
        last_cut_s: inner.monitor.last_cut_s,
        next_cut_in_s: inner.seconds_to_next_cut(),
        planned_shots: config.planned_shots,
        exposure: exposure(inner, &sizes),
        order: config.order.clone(),
        reference: inner.state.reference,
        deviation,
        threshold,
        night_lock: NightLock {
            manual: inner.manual_night_lock,
            scheduled: config.night_lock_scheduled,
            start: config.night_lock_start.clone(),
            end: config.night_lock_end.clone(),
            active: night,
            released: inner.lock_released,
        },
        reference_ramp: ReferenceRamp {
            on: config.reference_ramp,
            start: config.reference_ramp_start.clone(),
            end: config.reference_ramp_end.clone(),
            ev: config.reference_ramp_ev,
            dawn: config.reference_ramp_dawn,
            dawn_start: config.reference_ramp_dawn_start.clone(),
            dawn_end: config.reference_ramp_dawn_end.clone(),
            offset_ev: offset,
        },
        reference_nudge_ev: inner.reference_nudge,
        last_image: inner.last_image.clone(),
        last_verify: inner.last_verify.clone(),
        limits,
        history: inner.history_tag(),
    };
    State {
        running: inner.running,
        resumed: inner.resumed,
        next_action: next_action(inner, &ramp, night, &sizes, offset),
        shooting: Some(shooting),
        history: Some(History {
            graph: graph(&inner.cuts),
            log: tail(&inner.log, LOG_ENTRIES),
            warnings: tail(&inner.warnings(), LOG_ENTRIES),
        }),
        ..State::default()
    }
}

#[cfg(test)]
mod tests;
