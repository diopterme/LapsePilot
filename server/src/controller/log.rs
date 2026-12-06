//! 컷 루프 — 촬영 기록. 촬영마다 파일 하나(JSONL)에 쓰고, 화면용 기록은 같은 경고를 합쳐 들고 있는다.
//! 서비스가 다시 켜지면 마지막 파일로 촬영을 이어받는다. 계획 시간을 넘긴 지난 촬영은 닫는다.

use std::fs;
use std::path::PathBuf;

use super::{Detail, Entry, Inner, Kind};
use crate::exposure_table::PerParam;
use crate::ramping::RampState;
use crate::storage;

const RESUME_MARGIN: f64 = 1.2; // 계획한 촬영 시간의 이만큼을 넘겼으면 "지난 촬영"이다
pub const MAX_LOG_ENTRIES: usize = 500; // 밤새 도는 프로그램이라 기록을 끝없이 들고 있으면 안 된다

impl Inner {
    /// 기록 한 줄.
    pub(crate) fn record(&mut self, kind: Kind, text: impl Into<String>) -> Entry {
        self.record_with(kind, text, Detail::default())
    }

    pub(crate) fn record_with(&mut self, kind: Kind, text: impl Into<String>, detail: Detail) -> Entry {
        let entry = Entry { t: self.now(), cut: self.cut, kind, text: text.into(), detail };
        self.remember(entry.clone());
        if kind.is_warning() {
            ::log::warn!("{}", entry.text);
        }
        if let Some(path) = &self.log_path
            && let Err(exc) = storage::write_log(path, &entry)
        {
            ::log::error!("cannot write log {}: {exc}", path.display());
        }
        entry
    }

    fn remember(&mut self, entry: Entry) {
        self.history_rev += 1;
        match entry.kind {
            Kind::Cut => self.cuts.push(entry),
            Kind::Verified => {
                // 화면 기록은 "셔터 10\" -> 13\" (+1/3) 확정" 한 줄로 (계획 8.2장 ④). 파일에는 따로 남는다
                if let Some(change) = self.log.iter_mut().rev().find(|e| e.kind == Kind::Change) {
                    change.detail.status = Some(entry.text);
                }
            }
            kind => {
                // 카메라가 밤새 끊기면 같은 경고가 컷마다 쌓인다. 화면으로 통째로 나가기 전에 합친다
                if let Some(last) = self.log.last_mut()
                    && last.kind == kind
                    && last.text == entry.text
                {
                    last.detail.count = Some(last.detail.count.unwrap_or(1) + 1);
                    last.t = entry.t;
                    last.cut = entry.cut;
                    return;
                }
                if self.log.len() >= MAX_LOG_ENTRIES {
                    self.log.drain(..self.log.len() + 1 - MAX_LOG_ENTRIES);
                }
                self.log.push(entry);
            }
        }
    }

    fn planned_seconds(&self) -> f64 {
        let config = &self.config;
        let interval =
            if config.interval_ramp { config.interval_s.max(config.interval_ramp_to_s) } else { config.interval_s };
        config.planned_shots as f64 * interval as f64
    }

    fn last_log_file(&self) -> Option<PathBuf> {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&self.log_dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
            .collect();
        files.sort();
        files.pop().map(|(_, path)| path)
    }

    pub(crate) fn restore(&mut self) {
        let Some(path) = self.last_log_file() else {
            return;
        };
        let entries = storage::read_log(&path);
        let Some(start_at) = entries.iter().position(|e| e.kind == Kind::Start) else {
            return;
        };
        if entries[start_at..].iter().any(|e| e.kind == Kind::Stop) {
            return;
        }
        self.log_path = Some(path);
        for entry in &entries {
            self.remember(entry.clone());
        }
        let start = &entries[start_at];
        self.started_at = Some(start.t);
        self.missed_cuts =
            entries.iter().filter(|e| e.kind == Kind::MissedCut).map(|e| e.detail.count.unwrap_or(0)).sum();
        self.pressed_at = entries.iter().rev().find_map(|e| e.detail.pressed_at);
        self.restore_ramp(start.detail.reference);
        // 멈추기를 안 누르고 전원을 뽑은 어제 촬영을 되살리면 카메라가 붙자마자 혼자 찍는다 (검토 H2)
        if self.past_plan() {
            self.close_stale();
            return;
        }
        self.running = true;
        self.count_gap_next = true;
        self.resumed = true;
        let last_lock = self.log.iter().rev().find(|e| e.kind == Kind::NightLock).map(|e| e.detail.clone());
        let last_lock = last_lock.unwrap_or_default();
        self.manual_night_lock = last_lock.manual.or(last_lock.on).unwrap_or(false);
        self.lock_released = last_lock.released.unwrap_or(false);
        self.reference_nudge =
            self.log.iter().rev().find(|e| e.kind == Kind::Nudge).and_then(|e| e.detail.ev).unwrap_or(0.0);
    }

    /// 마지막 컷에서 램핑 상태를 되살린다. 첫 컷 전이면 시작 때 고른 기준만.
    fn restore_ramp(&mut self, start_reference: Option<f64>) {
        let Some(last) = self.cuts.last().cloned() else {
            // 첫 컷 전에 다시 켜졌다 — 시작 때 고른 기준을 잃으면 첫 컷 밝기가 기준이 돼 버린다
            self.state.reference = start_reference;
            return;
        };
        self.cut = last.cut;
        self.last_cut_time = Some(last.t);
        let saved: PerParam<usize> = last.detail.positions.unwrap_or(self.state.positions);
        let n = self.config.ramp_config().ramp().0;
        let history = self.cuts[self.cuts.len().saturating_sub(n)..].iter().filter_map(|c| c.detail.brightness);
        self.state = RampState {
            positions: saved.map(|p, &i| i.min(self.ladders[p].len() - 1)),
            reference: last.detail.reference,
            history: history.collect(),
            cuts_since_change: last.detail.cuts_since_change,
        };
    }

    fn past_plan(&self) -> bool {
        self.started_at.is_some_and(|started| self.now() - started > self.planned_seconds() * RESUME_MARGIN)
    }

    pub(crate) fn close_if_stale(&mut self) -> bool {
        if !(self.running && self.resumed && self.past_plan()) {
            return false;
        }
        self.close_stale();
        self.running = false;
        self.resumed = false;
        true
    }

    /// 파일에는 닫았다고 남기고, 화면에서는 지난 촬영 경고·기록을 치운다.
    fn close_stale(&mut self) {
        let text = format!("지난 촬영을 닫았다 — 계획한 시간이 지남 · {}컷", self.cut);
        self.record(Kind::Stop, text);
        self.log_path = None;
        self.started_at = None;
        self.last_cut_time = None;
        self.pressed_at = None;
        self.cuts.clear();
        self.log.clear();
        self.missed_cuts = 0;
        self.history_rev += 1;
    }
}
