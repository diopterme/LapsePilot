//! 컷 루프 — 사진 한 장 처리: 빠진 컷 세기, 흐림, EXIF 판정, 램핑, 값 보내기, 오버헤드.

use std::path::Path;
use std::time::{Duration, Instant};

use super::{Controller, Detail, Inner, Kind, LastImage, SET_ORDER, SHARPNESS_BASE_CUTS, SHARPNESS_STREAK, Verify};
use crate::config::Trigger;
use crate::exif_verify::{Exposure, compare, read_photo};
use crate::exposure_table::{Param, Rung, change_text, display_of, index_of, param_prefix};
use crate::ipc_control::{IpcError, SetProperty, SetReply, call};
use crate::numfmt::round_to;
use crate::overhead::cut_overhead;
use crate::ramping::{Decision, Move, Reason, advance};
use crate::storage;

const SET_WINDOW_S: f64 = 3.0; // 데몬이 거부당한 값을 다시 보내는 창 (데몬 kSetRetryWindow와 같다)
const SHOT_GUARD_S: f64 = 0.2; // 다시 보내기는 셔터 차례보다 이만큼 먼저 멈춘다 — 셔터가 통로를 먼저 잡는다
const SET_REPLY_S: f64 = 0.5; // 데몬의 마지막 시도가 창을 조금 넘겨 끝난다 — 답을 그만큼 더 기다린다
const SHARPNESS_BAD_RATIO: f64 = 0.5; // 기준의 절반 아래면 흐려진 것
const SHARPNESS_OK_RATIO: f64 = 0.7; // 이만큼 돌아오면 풀린다 — 경계에서 켜졌다 꺼졌다 하지 않게

/// 오버헤드 재기에 쓰는 시각들: 누름, 찍힘, 도착 (timer), 분석 초, 이 사진의 실제 노출 초.
struct Timing {
    press: Option<f64>,
    captured: Option<f64>,
    arrived: f64,
    analysis_s: f64,
    exposure_s: f64,
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn step_text(step: f64) -> String {
    if (step - 1.0 / 3.0).abs() < 0.01 {
        "+1/3".into()
    } else if (step + 1.0 / 3.0).abs() < 0.01 {
        "-1/3".into()
    } else {
        format!("{step:+.2}")
    }
}

fn set_args(param: Param, raw: i64, window: f64) -> serde_json::Value {
    SetProperty { property: param.name(), value: raw, window_ms: Some((window * 1000.0) as i64), verify: false }.args()
}

fn set_timeout(window: f64) -> Duration {
    Duration::from_secs_f64(window + SET_REPLY_S)
}

impl Controller {
    fn set_property(&self, param: Param, raw: i64, window: f64) -> Result<SetReply, IpcError> {
        call(&*self.camera, "set_property", set_args(param, raw, window), set_timeout(window))
    }

    pub fn on_image(&self, path: &Path, first_after_connect: bool) -> Option<Decision> {
        let (timer, jpg_keep) = {
            let mut inner = self.lock();
            inner.unanswered_press = false;
            (inner.timer.clone(), inner.config.jpg_keep)
        };
        let arrived = timer();
        let started = Instant::now();
        let folder = path.parent().unwrap_or(Path::new("."));
        let photo = match read_photo(path) {
            Ok(photo) => photo,
            Err(exc) => {
                self.lock().record(Kind::ImageUnreadable, format!("사진을 못 읽음 {}: {exc}", file_name(path)));
                discard(path); // 못 읽는 파일은 정리 대상이 아니라 계속 쌓인다 (RAW가 잘못 넘어온 경우)
                prune(folder, jpg_keep);
                return None;
            }
        };
        let analysis_s = started.elapsed().as_secs_f64();
        // 촬영 중이 아닐 때 온 사진도 정리한다 — 릴리즈를 먼저 돌려 두면 여기서만 쌓인다 (검토 M4)
        prune(folder, jpg_keep);
        // 버리는 첫 장에도 시각은 적혀 있다 — 촬영 여부와 상관없이 먼저 알린다
        if let Some(taken_at) = photo.taken_at {
            let on_photo_time = self.lock().on_photo_time.clone();
            on_photo_time(taken_at);
        }

        let (decision, manual_moves, timing) = {
            let mut inner = self.lock();
            let mut timing = Timing { press: None, captured: None, arrived, analysis_s, exposure_s: 0.0 };
            match inner.take_cut(path, &photo, first_after_connect, &mut timing) {
                Some((decision, manual_moves)) => (decision, manual_moves, timing),
                None => return None,
            }
        };

        let accepted_t = if !manual_moves.is_empty() {
            self.send_moves(&manual_moves, "직접 바꿈", true)
        } else if decision.reason == Reason::Swap {
            let pair: Vec<Move> = [decision.step, decision.extra].into_iter().flatten().collect();
            self.send_moves(&pair, "맞바꾸기", false)
        } else if let Some(step) = decision.step {
            self.send(step)
        } else {
            None
        };
        self.check_overhead(&timing, accepted_t);
        Some(decision)
    }

    /// USB로 누를 때만 잰다. 외부 릴리즈는 누른 시각을 모른다 (Phase 3-3).
    fn check_overhead(&self, timing: &Timing, accepted_t: Option<f64>) {
        let mut inner = self.lock();
        let (Some(press), Some(captured)) = (timing.press, timing.captured) else {
            return;
        };
        if inner.config.trigger != Trigger::Usb {
            return;
        }
        let value = cut_overhead(press, captured, timing.arrived, timing.analysis_s, accepted_t, timing.exposure_s);
        let interval = inner.current_interval();
        if let Some(warning) = inner.monitor.record_overhead(value, timing.exposure_s, Some(interval)) {
            let detail = Detail { overhead_s: Some(round_to(value, 3)), ..Detail::default() };
            inner.record_with(Kind::OverheadExceeded, warning, detail);
        }
    }

    /// 보내고, 카메라가 받아들인 시각(timer)을 돌려준다. 거부·실패면 None.
    ///
    /// 미루지 않고 바로 보낸다. 셔터가 먼저다 — 다시 보내기는 셔터 차례 전에 멈추고,
    /// 놓친 값은 다음 컷 EXIF가 잡아 다시 보낸다 (계획 9장).
    fn send(&self, step: Move) -> Option<f64> {
        let param = step.parameter;
        let (after, text, window, timer) = {
            let mut inner = self.lock();
            let before = inner.ladders[param][step.from_index].clone();
            let after = inner.ladders[param][step.to_index].clone();
            let left = (inner.next_capture_in)();
            let window = left.map_or(SET_WINDOW_S, |left| SET_WINDOW_S.min(left - SHOT_GUARD_S));
            let ev = (after.ev - before.ev) * param.brighter_step() as f64;
            let text = format!("{} ({})", change_text(param, &before.display, &after.display), step_text(ev));
            if window <= 0.0 {
                let failed = format!("{text} 셔터 차례라 못 보냄 — 다음 컷에 다시 본다");
                inner.record_with(Kind::SetFailed, failed, Detail::param(param));
                return None;
            }
            inner.pending = vec![(param, after.natural)];
            inner.state = inner.state.shifted(ev);
            inner.pending_ev = ev;
            (after, text, window, inner.timer.clone())
        };
        let reply = match self.set_property(param, after.raw, window) {
            Ok(reply) => reply,
            Err(exc) => {
                self.lock().record_with(Kind::SetFailed, format!("{text} 보내기 실패: {exc}"), Detail::param(param));
                return None;
            }
        };
        let accepted_t = timer();
        let mut inner = self.lock();
        let detail = Detail {
            accepted: Some(reply.accepted),
            tries: reply.tries,
            elapsed_ms: reply.elapsed_ms,
            ..Detail::param(param)
        };
        inner.record_with(Kind::Change, text.clone(), detail);
        if !reply.accepted {
            let rejected = format!("{text} 카메라가 3초 동안 거부 — 다음 컷 EXIF로 다시 본다");
            inner.record_with(Kind::SetRejected, rejected, Detail::param(param));
            return None;
        }
        Some(accepted_t)
    }

    /// 여러 칸을 한 컷에 이어서 보낸다 (직접 바꿈·맞바꾸기). 받아들인 것만큼 밝기 기록을 옮긴다.
    ///
    /// 직접 바꿈은 기준 밝기도 같이 옮긴다 — 안 그러면 램핑이 몇 컷 뒤 원래 밝기로 끌고 간다 (2026-10-05 사용자).
    /// 맞바꾸기는 밝기가 그대로라 기준을 안 건드린다.
    /// 셔터 차례 전까지 못 보낸 값은 버린다 — 다음 컷 EXIF가 실제 값을 알려 주고 램핑이 이어 맞춘다.
    fn send_moves(&self, moves: &[Move], label: &str, follow_reference: bool) -> Option<f64> {
        let (timer, rungs) = {
            let mut inner = self.lock();
            let left = (inner.next_capture_in)();
            let deadline = left.map(|left| (inner.timer)() + left - SHOT_GUARD_S);
            inner.pending =
                moves.iter().map(|m| (m.parameter, inner.ladders[m.parameter][m.to_index].natural)).collect();
            let mut sorted = moves.to_vec();
            sorted.sort_by_key(|m| SET_ORDER.iter().position(|p| *p == m.parameter));
            let rungs: Vec<(Move, Rung, Rung)> = sorted
                .into_iter()
                .map(|m| {
                    (
                        m,
                        inner.ladders[m.parameter][m.from_index].clone(),
                        inner.ladders[m.parameter][m.to_index].clone(),
                    )
                })
                .collect();
            ((inner.timer.clone(), deadline), rungs)
        };
        let (timer, deadline) = timer;
        let mut sent: Vec<(Param, usize)> = Vec::new();
        let (mut step, mut texts, mut accepted_t) = (0.0, Vec::new(), None);
        for (m, before, after) in rungs {
            let param = m.parameter;
            let text = change_text(param, &before.display, &after.display);
            let window = deadline.map_or(SET_WINDOW_S, |d| SET_WINDOW_S.min(d - timer()));
            let failure = if window <= 0.0 {
                Some((Kind::SetFailed, format!("{text} 셔터 차례라 못 보냄 — 다시 눌러 주세요")))
            } else {
                match self.set_property(param, after.raw, window) {
                    Err(exc) => Some((Kind::SetFailed, format!("{text} 보내기 실패: {exc}"))),
                    Ok(reply) if !reply.accepted => {
                        Some((Kind::SetRejected, format!("{text} 카메라가 거부 — 다시 눌러 주세요")))
                    }
                    Ok(_) => None,
                }
            };
            if let Some((kind, failed)) = failure {
                self.lock().record_with(kind, failed, Detail::param(param));
                continue;
            }
            sent.push((param, m.to_index));
            step += (after.ev - before.ev) * param.brighter_step() as f64;
            texts.push(text);
            accepted_t = Some(timer());
        }
        self.lock().settle_moves(&sent, step, &texts, label, follow_reference);
        accepted_t
    }
}

impl Inner {
    /// 사진 한 장을 컷으로 받는다 (잠근 채). 보낼 판단과 사람이 고른 칸을 돌려준다. 촬영 중이 아니면 None.
    fn take_cut(
        &mut self,
        path: &Path,
        photo: &crate::exif_verify::Photo,
        first_after_connect: bool,
        timing: &mut Timing,
    ) -> Option<(Decision, Vec<Move>)> {
        let now = self.now();
        let name = file_name(path);
        // 노출도 같이 남긴다 — 시험 사진을 찍은 뒤 다이얼을 돌렸는지 시작할 때 본다
        self.last_image = Some(LastImage {
            path: path.to_string_lossy().into_owned(),
            name: name.clone(),
            t: now,
            brightness: photo.brightness,
            exposure: photo.exposure,
        });
        if !self.running {
            return None;
        }
        if first_after_connect {
            let text = format!("연결 후 첫 사진은 버림 ({name})");
            self.record_with(Kind::Info, text, Detail { pressed_at: self.pressed_at, ..Detail::default() });
            // 버려도 찍힌 사진이다 — 빠진 컷 세기의 기준 시각은 옮긴다
            self.count_missed(now);
            self.last_cut_time = Some(now);
            return None;
        }
        self.count_missed(now);
        self.note_sharpness(photo.sharpness);
        self.cut += 1;
        self.last_cut_time = Some(now);
        // 벽시계(now)가 아니라 흐른 시간으로 잰다 — 촬영 중 시계를 맞춰도 간격이 안 망가진다
        let interval = self.current_interval();
        if let Some(warning) = self.monitor.record_arrival(timing.arrived, Some(interval)) {
            self.record(Kind::IntervalMismatch, warning);
        }
        self.verify(&photo.exposure);
        let night = self.night_lock_active();
        let sizes = self.sizes();
        // 램핑이 위치를 옮기기 전에 — 이 사진이 찍힌 셔터로 오버헤드를 잰다.
        // 카메라가 노출을 쥐면 사다리는 컨트롤러 한도에 갇혀 있다 — 사진에 적힌 값이 실제다
        timing.exposure_s = photo
            .exposure
            .shutter_speed
            .unwrap_or_else(|| self.ladders.shutter_speed[self.state.positions.shutter_speed].seconds_true());
        let offset = self.reference_offset();
        let manual = std::mem::take(&mut self.manual_exposure);
        // 카메라에 맡긴 방식은 야간 고정과 같은 길을 탄다 — 밝기는 재되 값은 안 보낸다.
        // 사람이 고른 값을 보내는 컷도 같다 — 자동 조정이 같은 컷에 겹치면 두 번 움직인다
        let hold = night || self.config.camera_exposure() || !manual.is_empty();
        let (state, mut decision) =
            advance(&self.state, photo.brightness, &sizes, &self.config.ramp_config(), hold, offset);
        self.state = state;
        if !manual.is_empty() {
            decision.reason = Reason::Manual;
        }
        let positions = self.state.positions;
        let manual_moves: Vec<Move> = manual
            .into_iter()
            .filter(|&(p, i)| i != positions[p] && i < self.ladders[p].len())
            .map(|(p, i)| Move { parameter: p, from_index: positions[p], to_index: i })
            .collect();
        self.last_decision = Some(decision.clone());
        self.record_cut(&name, photo.brightness, &decision, night, timing.analysis_s, offset);
        timing.press = self.press_t.take();
        timing.captured = self.captured_t.take();
        Some((decision, manual_moves))
    }

    /// 화면이 흐려졌나. 초점이 나가도, 렌즈에 이슬이 맺혀도, 구름이 끼어도 같이 떨어진다.
    ///
    /// 절대 크기는 뜻이 없어서 이 촬영의 처음 몇 컷을 기준으로 잡는다.
    /// 결이 없는 장면(기준 0)은 판단하지 않는다 — 나눌 게 없다.
    fn note_sharpness(&mut self, value: f64) {
        self.sharpness = Some(value);
        let Some(base) = self.sharpness_base else {
            self.sharpness_samples.push(value);
            if self.sharpness_samples.len() >= SHARPNESS_BASE_CUTS {
                let samples = &self.sharpness_samples;
                self.sharpness_base = Some(samples.iter().sum::<f64>() / samples.len() as f64);
            }
            return;
        };
        if base <= 0.0 {
            return;
        }
        let ratio = value / base;
        if ratio < SHARPNESS_BAD_RATIO {
            self.blur_streak += 1;
            if self.blur_streak == SHARPNESS_STREAK && !self.blurred {
                self.blurred = true;
                let text =
                    format!("화면이 흐려졌습니다 (처음의 {:.0}%) — 초점·렌즈 이슬·구름을 확인하세요", ratio * 100.0);
                self.record(Kind::Blurred, text);
            }
            return;
        }
        self.blur_streak = 0;
        if self.blurred && ratio >= SHARPNESS_OK_RATIO {
            self.blurred = false;
            self.record(Kind::Info, "화면이 다시 또렷해졌습니다");
        }
    }

    /// 서비스가 꺼져 있던 동안 온 사진은 new_image를 놓친다 -> 컷 번호를 시간으로 맞춘다 (Phase 4-3).
    fn count_missed(&mut self, now: f64) {
        let Some(last) = self.last_cut_time.filter(|_| self.count_gap_next) else {
            return;
        };
        self.count_gap_next = false;
        let missed = ((now - last) / self.current_interval()).round() as i64 - 1;
        if missed <= 0 {
            return;
        }
        self.cut += missed;
        // 릴리즈는 꺼진 동안에도 찍었다 — 사진을 못 받았을 뿐이다. 컨트롤러가 누르는 방식이면 그 칸은 비었다
        if self.config.trigger == Trigger::Usb {
            self.missed_cuts += missed;
            let text = format!("재시작으로 빠짐 {missed}컷 (영상에 구멍)");
            self.record_with(Kind::MissedCut, text, Detail { count: Some(missed), ..Detail::default() });
        } else {
            self.record(Kind::Info, format!("파이로 못 받은 컷 {missed}개 (카드에는 있음)"));
        }
    }

    /// 보낸 값이 먹었나 EXIF로 본다. 그리고 EXIF 값을 지금 값으로 쓴다 (계획 6장).
    fn verify(&mut self, exposure: &Exposure) {
        if !self.pending.is_empty() {
            let pending = std::mem::take(&mut self.pending);
            let mismatches = compare(&pending, exposure, &self.ladders);
            let unknown = pending.iter().find(|(p, _)| exposure[*p].is_none());
            if let Some(&(param, sent, actual)) = mismatches.first() {
                let text = format!(
                    "[!] EXIF 불일치 — {}{} 보냈는데 실제 {}",
                    param_prefix(param),
                    self.display(param, sent),
                    display_of(param, Some(actual)) // 한도 밖 값일 수 있다 — 칸 이름으로 바꾸지 않는다
                );
                self.record_with(Kind::ExposureChangeFailed, text.clone(), Detail::param(param));
                self.last_verify = Some(Verify { cut: self.cut, ok: Some(false), text });
                self.state = self.state.shifted(-self.pending_ev); // 안 먹었다 — 옮겨 둔 밝기 기록을 되돌린다
            } else if let Some((param, _)) = unknown {
                let text = format!("EXIF에 {} 값이 없어 판정 못함", param.label());
                self.last_verify = Some(Verify { cut: self.cut, ok: None, text });
            } else {
                self.last_verify = Some(Verify { cut: self.cut, ok: Some(true), text: "확정".into() });
                let detail = Detail { sent: Some(pending.iter().copied().collect()), ..Detail::default() };
                self.record_with(Kind::Verified, "확정", detail);
            }
        }
        let actual: Vec<(Param, usize)> =
            Param::ALL.into_iter().filter_map(|p| exposure[p].map(|v| (p, index_of(&self.ladders[p], v, p)))).collect();
        self.state = self.state.with_positions(actual);
    }

    fn display(&self, param: Param, natural: f64) -> String {
        let ladder = &self.ladders[param];
        ladder[index_of(ladder, natural, param)].display.clone()
    }

    // reference는 첫 컷에 잡은 기준 그대로 — 다시 켤 때 이 값을 읽는다 (restore).
    // 랩핑이 옮긴 목표는 따로 남겨 그래프가 그리게 한다
    fn record_cut(
        &mut self,
        name: &str,
        brightness: f64,
        decision: &Decision,
        night: bool,
        analysis_s: f64,
        offset: f64,
    ) {
        let ramped = self.state.reference.filter(|_| offset != 0.0).map(|r| r + offset);
        let detail = Detail {
            brightness: Some(brightness),
            smoothed: decision.smoothed,
            deviation: decision.deviation,
            reference: self.state.reference,
            reference_ramped: ramped,
            reason: Some(decision.reason),
            positions: Some(self.state.positions),
            cuts_since_change: self.state.cuts_since_change,
            exposure: Some(self.current_display()),
            night_lock: Some(night),
            analysis_s: Some(round_to(analysis_s, 4)),
            pressed_at: self.pressed_at,
            ..Detail::default()
        };
        self.record_with(Kind::Cut, name, detail);
    }

    /// 여러 칸 보내기의 끝 — 받아들인 칸만 위치·밝기 기록·기준에 반영한다.
    fn settle_moves(&mut self, sent: &[(Param, usize)], step: f64, texts: &[String], label: &str, follow: bool) {
        self.pending = sent.iter().map(|&(p, i)| (p, self.ladders[p][i].natural)).collect();
        let Some(&(first, _)) = sent.first() else {
            return;
        };
        self.state = self.state.with_positions(sent.iter().copied()).shifted(step);
        self.state.cuts_since_change = Some(0);
        self.pending_ev = step;
        let amount = if follow { format!("({step:+.2} EV)") } else { "(밝기 그대로)".to_string() };
        self.record_with(Kind::Change, format!("{label} · {} {amount}", texts.join(" · ")), Detail::param(first));
        if follow {
            self.reference_nudge += step;
            let text = format!("기준 밝기 {:+.1} EV (직접 바꾼 만큼)", self.reference_nudge);
            self.record_with(Kind::Nudge, text, Detail { ev: Some(self.reference_nudge), ..Detail::default() });
        }
    }
}

fn prune(folder: &Path, keep: i64) {
    if let Err(exc) = storage::prune_jpgs(folder, keep.max(0) as usize) {
        ::log::warn!("prune {}: {exc}", folder.display());
    }
}

fn discard(path: &Path) {
    if let Err(exc) = std::fs::remove_file(path) {
        ::log::warn!("cannot delete {}: {exc}", path.display());
    }
}
