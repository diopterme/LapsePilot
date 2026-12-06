//! 서비스 — 시각. 컨트롤러·카메라 시계 맞추기, 야간 고정 예약을 오늘 암흑에 맞추기, 해·달 시각.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::json;

use super::{DEFAULT_TIMEOUT, Result, Service, ServiceError};
use crate::ipc_control::{CameraTime, call};
use crate::sun::{self, MilkyWay, Moon, SkyTrack, Span, Times};
use crate::timesync::{self, Source, TimeSync};

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// 오늘 달 — 뜨고 지는 시각과 하늘에 떠 있는 구간.
#[derive(Debug, Clone, Serialize)]
pub struct MoonToday {
    #[serde(flatten)]
    pub moon: Moon,
    pub up: Vec<Span>,
}

/// 해질녘 화면이 받는 것.
#[derive(Debug, Clone, Serialize)]
pub struct SunTimes {
    pub date: String,
    pub time_synced: bool,
    pub latitude: f64,
    pub longitude: f64,
    pub moon: MoonToday,
    pub moonless: Option<Span>,
    pub milky: Option<MilkyWay>,
    pub track: SkyTrack,
    #[serde(flatten)]
    pub times: Times,
}

impl Service {
    pub fn sync_time(&self, browser_epoch_ms: f64, tz_offset_min: Option<i64>) -> TimeSync {
        self.adopt_time(browser_epoch_ms / 1000.0, Source::Phone, tz_offset_min)
    }

    /// 시각을 받아 컨트롤러 시계를 맞춘다. 폰 > 카메라 > 사진 순으로 믿는다.
    ///
    /// 컨트롤러에는 시계 배터리가 없어 껐다 켜면 시각을 잃는다. 예약 야간고정·랩핑은 시각이 맞아야 돈다.
    pub fn adopt_time(&self, epoch_s: f64, source: Source, tz_offset_min: Option<i64>) -> TimeSync {
        let current = self.lock().time_sync.clone();
        if !timesync::prefer(source, current.source) {
            return TimeSync { changed: false, skipped: Some(source), ..current };
        }
        let machine = self.machine.clone();
        let result =
            timesync::sync(epoch_s, now(), |t| machine.set_clock(t), tz_offset_min, Some(timesync::local_offset_min()));
        let result = TimeSync { source: if result.synced { Some(source) } else { current.source }, ..result };
        self.lock().time_sync = result.clone();
        if result.changed {
            self.close_stale_resume();
            // 파이는 켤 때 시계가 틀려 엉뚱한 날짜의 암흑을 넣었다 — 시계가 맞으면 다시 넣는다
            self.fit_night_lock_to_dark();
        }
        result
    }

    /// 야간 고정 예약을 오늘의 암흑 시작 ~ 암흑 끝으로. 켤 때마다·시계를 맞출 때마다 부른다 (2026-10-05 사용자).
    pub fn fit_night_lock_to_dark(&self) {
        let config = self.config();
        if !config.night_lock_scheduled || self.running() {
            return;
        }
        let times = match self.sun_times(None, None) {
            Ok(sun) => sun.times,
            Err(exc) => {
                ::log::warn!("night lock fit: {exc}");
                return;
            }
        };
        let (Some(dark), Some(dark_end)) = (times.dark, times.dark_end) else {
            return; // 완전한 암흑이 안 오는 날 — 있던 시각을 그대로 쓴다
        };
        if (&dark, &dark_end) == (&config.night_lock_start, &config.night_lock_end) {
            return;
        }
        let changes = json!({"night_lock_start": dark, "night_lock_end": dark_end});
        let changes = changes.as_object().cloned().unwrap_or_default();
        if let Err(exc) = self.update_config(&changes) {
            ::log::warn!("night lock fit: {exc}");
        }
    }

    /// 켤 때는 틀린 시계로 "계획 안"이라 이어 찍었다 — 시계가 맞으면 다시 본다 (검토 P5).
    fn close_stale_resume(&self) {
        if self.controller().is_some_and(|c| c.close_if_stale()) {
            self.stop_capture_clock();
            self.keep_awake(false);
        }
    }

    /// 카메라 시계를 읽어 컨트롤러 시계를 맞춘다. a7R4처럼 지원 안 하는 기종은 None.
    pub fn read_camera_time(&self) -> Option<TimeSync> {
        let data: CameraTime = match call(&*self.client, "get_camera_time", json!({}), DEFAULT_TIMEOUT) {
            Ok(data) => data,
            Err(exc) => {
                ::log::info!("camera time: {exc}");
                return None;
            }
        };
        let epoch = timesync::parse_camera_time(data.date_time.as_deref())?;
        Some(self.adopt_time(epoch, Source::Camera, None))
    }

    /// 컨트롤러 시계를 카메라에 넣는다 (버튼). 사진에 적히는 시각이 이걸로 맞는다.
    pub fn push_camera_time(&self) -> Result<()> {
        self.client
            .request("set_camera_time", json!({"epoch": now()}), DEFAULT_TIMEOUT)
            .map_err(|exc| ServiceError(format!("카메라 시계를 못 맞췄습니다: {exc}")))?;
        Ok(())
    }

    /// 오늘 이 자리의 해질녘 시각들. 컨트롤러 시계와 시간대를 그대로 쓴다 — 시계가 틀리면 날짜가 틀린다.
    ///
    /// 좌표를 주면 그걸로 계산한다 — 설정 화면에서 고치는 중인 좌표를 저장하지 않고 물어볼 수 있다.
    pub fn sun_times(&self, latitude: Option<f64>, longitude: Option<f64>) -> Result<SunTimes> {
        let config = self.config();
        let (lat, lon) = (latitude.unwrap_or(config.latitude), longitude.unwrap_or(config.longitude));
        if !(lat.abs() <= 90.0 && lon.abs() <= 180.0) {
            return Err(ServiceError("좌표가 범위를 벗어났습니다".into()));
        }
        let local = chrono::Local::now();
        let (date, tz) = (local.date_naive(), *local.offset());
        Ok(SunTimes {
            date: date.format("%Y-%m-%d").to_string(),
            time_synced: self.lock().time_sync.synced,
            latitude: lat,
            longitude: lon,
            moon: MoonToday { moon: sun::moon(lat, lon, date, tz), up: sun::moon_up(lat, lon, date, tz) },
            moonless: sun::moonless(lat, lon, date, tz),
            milky: sun::milky_way(lat, lon, date, tz),
            track: sun::sky_track(lat, lon, date, tz),
            times: sun::times(lat, lon, date, tz),
        })
    }
}
