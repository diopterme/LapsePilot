//! 컷 루프 (계획 7장 판단 루프, Phase 3-2).
//!
//! 사진 도착 -> EXIF 판정 -> 밝기 분석 -> 램핑 판단 -> 노출 변경 보냄.
//! 카메라는 [`Camera`] 트레이트만 있으면 된다 (데몬 통로 또는 테스트용 가짜).
//! 촬영 기록은 촬영마다 파일 하나(JSONL). 서비스가 다시 켜지면 그 파일로 이어간다.
//!
//! 상태는 전부 [`Inner`] 하나에 있고 잠금 하나로 지킨다. 카메라에 값을 보내는 동안은 잠금을 푼다 —
//! 보내기는 몇 초 걸리고, 그동안 화면이 상태를 물어도 막히면 안 된다.

mod cut;
mod entry;
mod inner;
mod log;
mod view;

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::Invalid;
use crate::config::{Config, Trigger};
use crate::exposure_table::{Ladders, Param, PerParam, build_ladders, change_text, index_of};
use crate::ipc_control::{Camera, Capabilities};
use crate::overhead::OverheadMonitor;
use crate::ramping::{Decision, RampState, Sizes};
use chrono::NaiveDateTime;
use parking_lot::{Mutex, MutexGuard};

pub use self::entry::{Detail, Entry, Kind};
pub use self::log::MAX_LOG_ENTRIES;
pub use self::view::{Choice, LastImage, Verify};

const BIG_JUMP_EV: f64 = 0.4; // 한 칸(1/3스톱)은 평소 따라가기와 같다. 그보다 크면 영상에서 튄다
const RAMP_EXTRA_OVERHEAD_S: f64 = 1.0; // 간격 랩핑 중에만 오버헤드에 더한다 (2026-10-05 사용자 결정)
// 또렷함은 절대 크기가 장면마다 다르다 -> 이 촬영의 처음 몇 컷을 기준으로 삼는다 (검토 A1)
pub const SHARPNESS_BASE_CUTS: usize = 5;
pub const SHARPNESS_STREAK: u32 = 3; // 연속 이만큼이어야 알린다 (구름 한 조각에 안 속게)
/// 값 보내는 순서 — 서비스의 시작 정리도 같은 순서
pub const SET_ORDER: [Param; 3] = [Param::Iso, Param::FNumber, Param::ShutterSpeed];

/// 벽시계 (epoch 초).
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;
/// 컨트롤러 시간대의 지금 시각 — 예약·랩핑의 시:분을 본다.
pub type LocalClock = Arc<dyn Fn() -> NaiveDateTime + Send + Sync>;
/// 다음 셔터까지 남은 초 (USB로 누를 때만. 서비스가 촬영 시계를 물려 준다).
pub type NextCapture = Arc<dyn Fn() -> Option<f64> + Send + Sync>;
/// 사진에 적힌 촬영 시각 — 컨트롤러에 시계가 없을 때 서비스가 이걸로 시계를 맞춘다.
pub type PhotoTime = Arc<dyn Fn(f64) + Send + Sync>;

pub fn wall_clock() -> Clock {
    Arc::new(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()))
}

/// 흐른 시간 (초). 오버헤드 재기용 — 벽시계를 맞춰도 안 흔들린다.
pub fn monotonic() -> Clock {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    Arc::new(move || start.elapsed().as_secs_f64())
}

pub fn local_clock() -> LocalClock {
    Arc::new(|| chrono::Local::now().naive_local())
}

/// HH:MM 문자열 비교. 자정을 넘는 창(23:00~03:30)도 된다.
pub fn in_window(hm: &str, start: &str, end: &str) -> bool {
    if start <= end {
        return start <= hm && hm < end;
    }
    hm >= start || hm < end
}

pub struct Controller {
    inner: Mutex<Inner>,
    camera: Arc<dyn Camera>,
}

/// 컨트롤러의 모든 상태. 상태 셈은 controller/inner.rs, 촬영 기록 쓰기·이어받기는 log.rs, 컷 처리는 cut.rs.
pub struct Inner {
    pub(crate) clock: Clock,
    pub(crate) timer: Clock,
    pub(crate) localtime: LocalClock,
    pub(crate) next_capture_in: NextCapture,
    pub(crate) on_photo_time: PhotoTime,
    pub(crate) log_dir: PathBuf,
    pub(crate) config: Config,
    pub(crate) ladders: Ladders,
    pub(crate) state: RampState,
    pub(crate) monitor: OverheadMonitor,

    pub(crate) running: bool,
    pub(crate) log_path: Option<PathBuf>,
    pub(crate) started_at: Option<f64>,
    pub(crate) cut: i64,
    /// 컷마다 한 줄 — 그래프용
    pub(crate) cuts: Vec<Entry>,
    /// 바꾼 것·경고·알림 — 사람이 읽는 기록
    pub(crate) log: Vec<Entry>,
    // 그래프·기록이 바뀔 때마다 오르는 판 번호. 화면은 같은 판이면 둘을 다시 안 받는다 (폰 데이터).
    // 앞머리는 이 컨트롤러만의 값 — 다시 켜져 0부터 세도 옛 판 번호와 안 겹친다
    pub(crate) history_rev: u64,
    pub(crate) history_base: String,
    pub(crate) manual_night_lock: bool,
    /// 예약 고정을 이번 예약 창 동안 풀어 둠
    pub(crate) lock_released: bool,
    /// 촬영 중에 사람이 옮긴 기준 밝기 (EV)
    pub(crate) reference_nudge: f64,
    /// 보냈는데 아직 EXIF로 확인 안 한 값 (보낸 순서대로)
    pub(crate) pending: Vec<(Param, f64)>,
    /// 사람이 고른 다음 컷 노출 (사다리 칸). 다음 사진 뒤에 보낸다
    pub(crate) manual_exposure: Vec<(Param, usize)>,
    /// 그 값이 먹으면 밝아질 양 (안 먹었으면 밝기 기록을 이만큼 되돌린다)
    pub(crate) pending_ev: f64,
    pub(crate) last_verify: Option<Verify>,
    pub(crate) last_decision: Option<Decision>,
    pub(crate) last_image: Option<LastImage>,
    /// 지난 촬영을 이어받았다 — 화면 맨 위에 알린다
    pub(crate) resumed: bool,
    /// 컨트롤러가 셔터를 못 눌러 영영 빠진 컷
    pub(crate) missed_cuts: i64,
    pub(crate) sharpness: Option<f64>,
    /// 이 촬영의 기준 (처음 몇 컷 평균)
    pub(crate) sharpness_base: Option<f64>,
    /// 초점·이슬·구름 — 화면이 흐려졌다
    pub(crate) blurred: bool,
    pub(crate) sharpness_samples: Vec<f64>,
    pub(crate) blur_streak: u32,
    pub(crate) last_cut_time: Option<f64>,
    // 셔터를 누른 벽시계 시각. 사진 도착은 노출·전송만큼 늦다 — 이어 찍기 간격은 누른 시각에서 잰다
    pub(crate) pressed_at: Option<f64>,
    // 다음 사진 때 못 받은 컷을 시간으로 센다 (다시 켜짐·다시 연결 뒤). resumed(화면 알림)와 다르다
    pub(crate) count_gap_next: bool,
    // 누른·찍힌 때의 timer() 값 — 오버헤드 재기용. pressed_at은 벽시계라 따로 둔다
    pub(crate) press_t: Option<f64>,
    pub(crate) captured_t: Option<f64>,
    // 누른 뒤 아직 사진이 안 왔다. 다음 누름 때도 그대로면 카메라가 그 누름을 무시한 것이다 (gphoto2 실측)
    pub(crate) unanswered_press: bool,
}

fn random_hex() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64));
    format!("{:08x}", hasher.finish() as u32)
}

fn positions_from_capabilities(capabilities: &Capabilities, ladders: &Ladders) -> PerParam<usize> {
    PerParam::from_fn(|p| {
        let current = capabilities[p].as_ref().and_then(|c| c.current.as_ref());
        match current.and_then(|c| c.natural(p)) {
            Some(natural) if natural != 0.0 => index_of(&ladders[p], natural, p),
            _ => 0,
        }
    })
}

impl Controller {
    pub fn new(
        config: Config,
        capabilities: &Capabilities,
        camera: Arc<dyn Camera>,
        data_dir: &Path,
    ) -> Result<Self, Invalid> {
        Controller::with_clock(config, capabilities, camera, data_dir, wall_clock())
    }

    pub fn with_clock(
        config: Config,
        capabilities: &Capabilities,
        camera: Arc<dyn Camera>,
        data_dir: &Path,
        clock: Clock,
    ) -> Result<Self, Invalid> {
        let ladders = build_ladders(capabilities, &config)?;
        let state = RampState::new(positions_from_capabilities(capabilities, &ladders));
        let monitor = OverheadMonitor::new(config.overhead_s, config.interval_s, config.trigger);
        let mut inner = Inner {
            clock,
            timer: monotonic(),
            localtime: local_clock(),
            next_capture_in: Arc::new(|| None),
            on_photo_time: Arc::new(|_| {}),
            log_dir: data_dir.join("logs"),
            config,
            ladders,
            state,
            monitor,
            running: false,
            log_path: None,
            started_at: None,
            cut: 0,
            cuts: Vec::new(),
            log: Vec::new(),
            history_rev: 0,
            history_base: random_hex(),
            manual_night_lock: false,
            lock_released: false,
            reference_nudge: 0.0,
            pending: Vec::new(),
            manual_exposure: Vec::new(),
            pending_ev: 0.0,
            last_verify: None,
            last_decision: None,
            last_image: None,
            resumed: false,
            missed_cuts: 0,
            sharpness: None,
            sharpness_base: None,
            blurred: false,
            sharpness_samples: Vec::new(),
            blur_streak: 0,
            last_cut_time: None,
            pressed_at: None,
            count_gap_next: false,
            press_t: None,
            captured_t: None,
            unanswered_press: false,
        };
        inner.restore();
        Ok(Controller { inner: Mutex::new(inner), camera })
    }

    /// 상태 한 덩어리를 잠그고 꺼낸다. 화면 상태 만들기·서비스·시험이 쓴다.
    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock()
    }

    pub fn running(&self) -> bool {
        self.lock().running
    }

    pub fn cut(&self) -> i64 {
        self.lock().cut
    }

    pub fn config(&self) -> Config {
        self.lock().config.clone()
    }

    pub fn ladders(&self) -> Ladders {
        self.lock().ladders.clone()
    }

    pub fn last_image(&self) -> Option<LastImage> {
        self.lock().last_image.clone()
    }

    pub fn has_pending(&self) -> bool {
        !self.lock().pending.is_empty()
    }

    pub fn set_next_capture_in(&self, next: NextCapture) {
        self.lock().next_capture_in = next;
    }

    pub fn set_on_photo_time(&self, on_photo_time: PhotoTime) {
        self.lock().on_photo_time = on_photo_time;
    }

    pub fn sizes(&self) -> Sizes {
        self.lock().sizes()
    }

    pub fn current(&self) -> PerParam<f64> {
        self.lock().current()
    }

    pub fn current_display(&self) -> PerParam<String> {
        self.lock().current_display()
    }

    pub fn current_interval(&self) -> f64 {
        self.lock().current_interval()
    }

    pub fn seconds_to_resume(&self) -> Option<f64> {
        self.lock().seconds_to_resume()
    }

    pub fn reference_offset(&self) -> f64 {
        self.lock().reference_offset()
    }

    pub fn night_lock_active(&self) -> bool {
        self.lock().night_lock_active()
    }

    pub fn warnings(&self) -> Vec<Entry> {
        self.lock().warnings()
    }

    /// reference는 시작 때 고른 목표 밝기 (EV). 없으면("그대로") 첫 컷 밝기가 기준이 된다.
    /// 기록 폴더를 못 만들면 시작하지 않는다 — 기록 없이 찍으면 밤중에 다시 켜졌을 때 이어 찍지 못한다.
    pub fn start(&self, reference: Option<f64>) -> std::io::Result<()> {
        self.lock().start(reference)
    }

    pub fn stop(&self) {
        let mut inner = self.lock();
        if inner.running {
            let text = format!("촬영 끝 · {}컷", inner.cut);
            inner.record(Kind::Stop, text);
        }
        inner.running = false;
        inner.resumed = false;
    }

    /// 켜기: 풀어 둔 예약이 있으면 예약으로 되돌리고, 없으면 손으로 건다. 풀기: 손 고정도 예약 고정도 푼다.
    pub fn set_night_lock(&self, on: bool) {
        let mut inner = self.lock();
        let scheduled = inner.scheduled_lock_now();
        if on {
            if scheduled && inner.lock_released {
                inner.lock_released = false;
            } else {
                inner.manual_night_lock = true;
            }
        } else {
            inner.manual_night_lock = false;
            inner.lock_released = scheduled;
        }
        let detail = Detail {
            on: Some(on),
            manual: Some(inner.manual_night_lock),
            released: Some(inner.lock_released),
            ..Detail::default()
        };
        inner.record_with(Kind::NightLock, if on { "야간 고정 켬" } else { "야간 고정 끔" }, detail);
    }

    /// 기준 밝기를 시작 때보다 ev만큼 올리거나 내린다. 첫 컷 기준값은 그대로 둔다.
    pub fn set_reference_nudge(&self, ev: f64) {
        let mut inner = self.lock();
        inner.reference_nudge = ev;
        inner.record_with(Kind::Nudge, format!("기준 밝기 {ev:+.1} EV"), Detail { ev: Some(ev), ..Detail::default() });
    }

    /// 직접 조정 창에 띄울 값. 셔터는 인터벌 안에 끝나는 데까지만. ev는 사진이 밝아지는 쪽이 +다.
    pub fn exposure_choices(&self) -> PerParam<Choice> {
        let inner = self.lock();
        let sizes = inner.sizes();
        PerParam::from_fn(|p| {
            let usable = &inner.ladders[p][..sizes[p].min(inner.ladders[p].len())];
            Choice {
                values: usable.iter().map(|r| r.display.clone()).collect(),
                evs: usable.iter().map(|r| r.ev * p.brighter_step() as f64).collect(),
                current: inner.state.positions[p],
            }
        })
    }

    /// 다음 사진이 온 직후 이 값들로 바꾼다. 야간 고정 중에도 된다 — 사람이 고른 것이다.
    pub fn request_exposure(&self, targets: &[(Param, i64)]) -> Result<(), Invalid> {
        let mut inner = self.lock();
        if !inner.running {
            return Err(Invalid("촬영 중이 아닙니다".into()));
        }
        if inner.config.camera_exposure() {
            return Err(Invalid("카메라가 노출을 정하는 방식이라 바꿀 수 없습니다".into()));
        }
        let sizes = inner.sizes();
        for &(param, index) in targets {
            if !(0..sizes[param] as i64).contains(&index) {
                return Err(Invalid(format!("고를 수 없는 값입니다 ({})", param.label())));
            }
        }
        let positions = inner.state.positions;
        inner.manual_exposure =
            targets.iter().map(|&(p, i)| (p, i as usize)).filter(|&(p, i)| i != positions[p]).collect();
        if !inner.manual_exposure.is_empty() {
            let texts: Vec<String> = inner
                .manual_exposure
                .iter()
                .map(|&(p, i)| change_text(p, &inner.ladders[p][positions[p]].display, &inner.ladders[p][i].display))
                .collect();
            inner.record(Kind::Info, format!("다음 컷에 직접 바꿈 · {}", texts.join(" · ")));
        }
        Ok(())
    }

    /// 촬영 시작 전 정리처럼 카메라 값을 한 번에 바꾼 뒤 위치를 맞춘다.
    pub fn apply_positions(&self, values: &PerParam<f64>) {
        let mut inner = self.lock();
        let changes: Vec<(Param, usize)> =
            values.iter().map(|(p, &v)| (p, index_of(&inner.ladders[p], v, p))).collect();
        inner.state = inner.state.with_positions(changes);
    }

    pub fn update_config(&self, config: Config, capabilities: &Capabilities) -> Result<(), Invalid> {
        let mut inner = self.lock();
        let before = inner.current();
        inner.ladders = build_ladders(capabilities, &config)?;
        inner.monitor = OverheadMonitor::new(config.overhead_s, config.interval_s, config.trigger);
        inner.config = config;
        // 사람이 고른 칸 번호는 옛 사다리 기준이다 — 새 사다리에서는 엉뚱한 값이거나 사다리 밖이다
        inner.manual_exposure.clear();
        let changes: Vec<(Param, usize)> =
            before.iter().map(|(p, &v)| (p, index_of(&inner.ladders[p], v, p))).collect();
        inner.state = inner.state.with_positions(changes);
        if inner.running {
            inner.record(Kind::Info, "설정 바뀜");
            inner.warn_jump(&before);
        }
        Ok(())
    }

    /// 앞 누름에서 사진이 안 왔으면 true — 카메라가 바쁠 때 누름을 무시해도 데몬은 "눌렀음"으로 답한다.
    /// 촬영의 첫 사진 전에는 안 센다: 연결 직후 첫 누름은 자주 씹히고, 영상이 아직 시작되지 않았다.
    /// 사진이 다음 누름보다 늦게 와도 센다: 카메라는 사진을 내보내는 동안과 그 뒤 잠깐 누름을 거부하므로
    /// (소니 SDK·gphoto2 실측) 그때 누른 컷이 비고, 빈 칸 수는 같다.
    pub fn on_capture_sent(&self) -> bool {
        let mut inner = self.lock();
        // count_gap_next면 다음 사진이 빈 칸을 시간으로 센다 — 여기서 또 세면 같은 칸이 두 번 들어간다
        let ignored = inner.running && inner.unanswered_press && inner.last_cut_time.is_some() && !inner.count_gap_next;
        inner.unanswered_press = true;
        inner.press_t = Some((inner.timer)());
        inner.captured_t = None;
        inner.pressed_at = Some((inner.clock)());
        ignored
    }

    /// 누르기 자체가 실패했다 — 그 칸은 실패로 이미 센다. 다음 누름에서 또 세지 않게 지운다.
    pub fn on_capture_failed(&self) {
        self.lock().unanswered_press = false;
    }

    pub fn on_captured(&self) {
        let mut inner = self.lock();
        inner.captured_t = Some((inner.timer)());
    }

    /// 릴리즈는 끊긴 동안에도 카드에 찍었다 — 다음 사진 때 못 받은 컷을 시간으로 센다.
    /// USB 셔터는 안 한다: 못 누른 칸은 촬영 시계가 이미 센다.
    pub fn on_reconnected(&self) {
        let mut inner = self.lock();
        if inner.running && inner.config.trigger != Trigger::Usb {
            inner.count_gap_next = true;
        }
    }

    /// 컨트롤러가 셔터를 눌러야 하는데 못 눌렀다. 그 컷은 영영 없고 영상에 구멍이 남는다.
    pub fn note_missed(&self, count: i64, reason: &str) {
        let mut inner = self.lock();
        inner.missed_cuts += count;
        let text = format!("{reason} — {count}컷 못 찍음 (영상에 구멍)");
        inner.record_with(Kind::MissedCut, text, Detail { count: Some(count), ..Detail::default() });
    }

    /// 바깥(서비스·워치독)에서 생긴 일을 촬영 기록에 남긴다.
    pub fn note(&self, kind: Kind, text: &str) {
        self.lock().record(kind, text);
    }

    /// 이어받은 촬영이 계획 시간을 넘겼으면 닫는다. 컨트롤러 시계는 켤 때 틀려 있다가 나중에 맞춰진다 (검토 P5).
    pub fn close_if_stale(&self) -> bool {
        self.lock().close_if_stale()
    }
}

#[cfg(test)]
pub(crate) mod tests;
