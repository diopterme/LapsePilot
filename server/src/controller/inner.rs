//! 컷 루프 — 상태에서 바로 셈하는 것: 쓸 수 있는 칸 수, 지금 값, 다음 컷, 간격·기준 랩핑, 야간 고정, 시작.

use super::{BIG_JUMP_EV, Detail, Entry, Inner, Kind, RAMP_EXTRA_OVERHEAD_S, in_window};
use crate::exposure_table::{Param, PerParam, axis_ev};
use crate::overhead::shutter_cap;
use crate::ramping::{Sizes, ramp_progress};

impl Inner {
    pub(crate) fn now(&self) -> f64 {
        (self.clock)()
    }

    /// 램핑이 쓸 수 있는 사다리 칸 수. 셔터는 인터벌 안에 끝나는 데까지만 (9.3장).
    pub fn sizes(&self) -> Sizes {
        let mut sizes = self.ladders.map(|_, ladder| ladder.len());
        // 랩핑 중 간격은 0.1초 단위라 고정 간격의 1초 올림 여유가 없다 — 그만큼 더 비운다
        let progress = self.interval_progress();
        let ramping = 0.0 < progress && progress < 1.0;
        let overhead = self.config.overhead_s + if ramping { RAMP_EXTRA_OVERHEAD_S } else { 0.0 };
        sizes.shutter_speed = shutter_cap(&self.ladders.shutter_speed, overhead, self.current_interval()) + 1;
        sizes
    }

    pub fn history_tag(&self) -> String {
        format!("{}-{}", self.history_base, self.history_rev)
    }

    pub fn current(&self) -> PerParam<f64> {
        self.state.positions.map(|p, &i| self.ladders[p][i].natural)
    }

    pub fn current_display(&self) -> PerParam<String> {
        self.state.positions.map(|p, &i| self.ladders[p][i].display.clone())
    }

    pub fn warnings(&self) -> Vec<Entry> {
        self.log.iter().filter(|e| e.kind.is_warning()).cloned().collect()
    }

    /// 다음 컷까지 남은 초. USB는 촬영 시계가 알려주고, 외부 릴리즈는 마지막 사진에서 어림잡는다.
    pub fn seconds_to_next_cut(&self) -> Option<f64> {
        if !self.running {
            return None;
        }
        let left = match (self.next_capture_in)() {
            Some(left) => left,
            None => self.last_cut_time? + self.current_interval() - self.now(),
        };
        Some(left.max(0.0))
    }

    /// 다시 켜졌을 때 첫 장까지. 마지막으로 누른 시각(없으면 도착 시각) + 간격. 이미 지났으면 0.
    pub fn seconds_to_resume(&self) -> Option<f64> {
        let base = self.pressed_at.or(self.last_cut_time)?;
        Some((base + self.current_interval() - self.now()).max(0.0))
    }

    /// 지금 이 칸에 쓸 인터벌. 랩핑이 꺼져 있으면 설정값 그대로.
    ///
    /// 촬영 시계가 칸마다 이걸 물어본다. 늘어나는 인터벌은 셔터 상한(sizes)도 같이 올린다.
    pub fn current_interval(&self) -> f64 {
        let config = &self.config;
        if !config.interval_ramp {
            return config.interval_s as f64;
        }
        let span = (config.interval_ramp_to_s - config.interval_s) as f64;
        // 설정은 정수 초, 사이만 0.1초 단위로 부드럽게 채운다
        crate::numfmt::round_to(config.interval_s as f64 + self.interval_progress() * span, 1)
    }

    fn hm(&self) -> String {
        (self.localtime)().format("%H:%M").to_string()
    }

    /// 간격 랩핑 진행도. 0 = 설정 간격, 1 = 목표 간격, 사이 = 늘거나 주는 중. 꺼져 있으면 0.
    fn interval_progress(&self) -> f64 {
        let config = &self.config;
        if !config.interval_ramp {
            return 0.0;
        }
        ramp_progress(&self.hm(), &config.interval_ramp_start, &config.interval_ramp_end, config.interval_dawn())
    }

    /// 지금 목표를 옮겨 둔 양 (EV) — 기준밝기 랩핑 + 사람이 옮긴 만큼.
    pub fn reference_offset(&self) -> f64 {
        let config = &self.config;
        if !config.reference_ramp {
            return self.reference_nudge;
        }
        let progress = ramp_progress(
            &self.hm(),
            &config.reference_ramp_start,
            &config.reference_ramp_end,
            config.reference_dawn(),
        );
        progress * config.reference_ramp_ev + self.reference_nudge
    }

    pub fn scheduled_lock_now(&self) -> bool {
        self.config.night_lock_scheduled
            && in_window(&self.hm(), &self.config.night_lock_start, &self.config.night_lock_end)
    }

    pub fn night_lock_active(&mut self) -> bool {
        if self.manual_night_lock {
            return true;
        }
        if !self.scheduled_lock_now() {
            self.lock_released = false; // 풀어 둔 건 그 밤 예약까지만 — 다음 예약은 다시 걸린다
            return false;
        }
        !self.lock_released
    }

    pub(super) fn start(&mut self, reference: Option<f64>) -> std::io::Result<()> {
        let now = self.now();
        std::fs::create_dir_all(&self.log_dir)?;
        self.log_path = Some(self.log_dir.join(format!("{}.jsonl", (self.localtime)().format("%Y%m%d-%H%M%S"))));
        self.running = true;
        self.started_at = Some(now);
        self.cut = 0;
        self.cuts.clear();
        self.log.clear();
        self.pending.clear();
        self.manual_exposure.clear();
        self.history_rev += 1;
        self.state = self.state.reset_reference();
        self.last_cut_time = None;
        self.pressed_at = None;
        self.unanswered_press = false;
        self.count_gap_next = false;
        self.resumed = false;
        self.manual_night_lock = false;
        self.lock_released = false;
        self.reference_nudge = 0.0;
        if let Some(reference) = reference {
            // 랩핑 창 한가운데서 시작해도 고른 값이 지금 목표가 되게 옮긴 양을 빼 둔다 (advance와 같다)
            self.state.reference = Some(reference - self.reference_offset());
        }
        self.missed_cuts = 0;
        self.sharpness = None;
        self.sharpness_base = None;
        self.blurred = false;
        self.sharpness_samples.clear();
        self.blur_streak = 0;
        let display = self.current_display();
        // 카메라가 노출을 쥐면 사다리 위치는 아직 아무 뜻이 없다 — 값을 적으면 거짓말이 된다
        let what = if self.config.camera_exposure() {
            "노출은 카메라가 정함".to_string()
        } else {
            format!("{} {} {}", display.shutter_speed, display.f_number, display.iso)
        };
        let detail = Detail { config: Some(self.config.clone()), reference: self.state.reference, ..Detail::default() };
        self.record_with(Kind::Start, format!("촬영 시작 · {what}"), detail);
        Ok(())
    }

    /// 한계를 지금 값 너머로 좁히면 가장 가까운 칸으로 한 번에 옮겨진다 — 영상이 거기서 튄다 (검토 N9).
    pub(super) fn warn_jump(&mut self, before: &PerParam<f64>) {
        let after = self.current();
        let jump: f64 =
            Param::ALL.iter().map(|&p| p.brighter_step() as f64 * (axis_ev(p, after[p]) - axis_ev(p, before[p]))).sum();
        if jump.abs() > BIG_JUMP_EV {
            self.record(Kind::Warning, format!("한계가 좁아져 다음 사진 밝기가 크게 바뀝니다 ({jump:+.1} EV)"));
        }
    }
}
