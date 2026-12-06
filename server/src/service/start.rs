//! 서비스 — 촬영 시작 계산. 시험 사진으로 시작 밝기를 제안하고, 시작 값을 계산해 카메라에 넣는다.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::{DEFAULT_TIMEOUT, Result, Service, ServiceError};
use crate::controller::{Controller, LastImage, SET_ORDER};
use crate::exposure_table::{Ladders, Param, PerParam, axis_ev, index_of, is_on_rung};
use crate::ipc_control::{SetProperty, SetReply, call};
use crate::numfmt::round_to;
use crate::prep::{CorrectionKind, correct_exposure, prepare};

const MIN_CORRECTION_EV: f64 = 1.0 / 3.0; // 한 칸보다 작게 벗어나면 고칠 게 없다
const NUDGE_EV: f64 = 0.5; // "조금 어둡게 / 조금 밝게"가 목표에서 움직이는 양
pub const BRIGHTNESS_KINDS: [&str; 5] = ["standard", "darker", "brighter", "none", "custom"];
const MANUAL_EV_MAX: f64 = 3.0; // 사람이 직접 넣는 밝기의 한도 — 그보다 크면 잘못 넣은 것이다
const TEST_SHOT_FRESH_S: f64 = 120.0; // 시험 사진이 이보다 오래되면 지금 밝기를 못 믿는다

/// 시작 값 하나를 정리했을 때.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StartWay {
    #[serde(rename = "final")]
    pub values: PerParam<String>,
    pub residual_ev: f64,
}

/// 밝기 선택지 하나. prep은 낮 쪽 끝으로 정리, keep은 셔터 길이를 지킨다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StartOption {
    pub kind: &'static str,
    pub target_ev: Option<f64>,
    pub prep: StartWay,
    pub keep: StartWay,
}

/// 시작 창이 받는 것. 카메라가 노출을 쥐면 고를 것이 없다 (camera_exposure만 참).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Proposal {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub camera_exposure: bool,
    pub image: Option<LastImage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<PerParam<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deviation: Option<f64>,
    pub stale: String,
    pub options: Vec<StartOption>,
}

/// 시작했다. 카메라가 노출을 쥐면 넣은 값이 없다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Started {
    pub started: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<PerParam<String>>,
}

pub(crate) fn checked_ev(ev: f64, what: &str) -> Result<f64> {
    if !ev.is_finite() || ev.abs() > MANUAL_EV_MAX {
        return Err(ServiceError(format!("{what}는 -{MANUAL_EV_MAX} ~ +{MANUAL_EV_MAX} EV 안에서 넣어 주세요")));
    }
    Ok(round_to(ev, 2))
}

/// 중간에 실패하면 이미 바뀐 값이 카메라에 남는다 — 무엇이 바뀌었는지 알려야 다시 맞출 수 있다.
fn partly(done: &[String]) -> String {
    if done.is_empty() { String::new() } else { format!(" (이미 {}로 바뀐 상태입니다)", done.join(", ")) }
}

fn log_folder(exc: std::io::Error) -> ServiceError {
    ServiceError(format!("촬영 기록 폴더를 못 만들어 시작하지 않았습니다: {exc}"))
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

pub(crate) fn displays(ladders: &Ladders, values: &PerParam<f64>) -> PerParam<String> {
    values.map(|p, &v| ladders[p][index_of(&ladders[p], v, p)].display.clone())
}

impl Service {
    pub(crate) fn current_from_camera(&self) -> Result<PerParam<f64>> {
        let status = self.refresh_status()?;
        let ladders = self.require_controller()?.ladders();
        let mut values = PerParam::default();
        for param in Param::ALL {
            values[param] = match status.current(param) {
                Some(natural) => natural,
                None if ladders[param].len() > 1 => {
                    return Err(ServiceError("카메라에서 지금 노출 값을 못 읽었습니다".into()));
                }
                None => ladders[param][0].natural, // 고정된 항목 (수동 렌즈의 조리개 등)
            };
        }
        Ok(values)
    }

    /// 고른 밝기가 노리는 값. "그대로"는 목표가 없다.
    fn target_ev(&self, brightness: &str, custom_ev: f64) -> Result<Option<f64>> {
        let base = self.config().target_ev;
        match brightness {
            "standard" => Ok(Some(base)),
            "darker" => Ok(Some(base - NUDGE_EV)),
            "brighter" => Ok(Some(base + NUDGE_EV)),
            "none" => Ok(None),
            "custom" => Ok(Some(base + custom_ev)),
            other => Err(ServiceError(format!("모르는 밝기 선택: {other}"))),
        }
    }

    /// 고른 밝기로 가는 시작 설정과, 한도에 막혀 못 맞춘 양.
    ///
    /// 기본(keep_shutter=false)은 셔터로 고친 뒤 낮 쪽 끝으로 정리한다. 정리가 ISO·조리개를
    /// 끝까지 밀어 고정하므로 어느 쪽으로 고쳐도 결과가 같다 — 그래서 고치는 길은 안 묻는다.
    /// 셔터 길이를 지키고 싶으면 조리개로만 고치고 정리도 건너뛴다.
    fn start_values(
        &self,
        ctrl: &Controller,
        current: &PerParam<f64>,
        brightness: &str,
        keep_shutter: bool,
        custom_ev: f64,
    ) -> Result<(PerParam<f64>, f64)> {
        let target = self.target_ev(brightness, custom_ev)?;
        let measured = ctrl.last_image().map(|i| i.brightness);
        let ladders = ctrl.ladders();
        let (mut values, mut residual) = (*current, 0.0);
        if let (Some(target), Some(measured)) = (target, measured) {
            let deviation = measured - target;
            if deviation.abs() >= MIN_CORRECTION_EV {
                let kind = if keep_shutter { CorrectionKind::Aperture } else { CorrectionKind::Shutter };
                let options = correct_exposure(deviation, &ladders, current);
                if let Some(option) = options.into_iter().find(|o| o.kind == kind) {
                    (values, residual) = (option.values, option.residual_ev);
                }
            }
        }
        if !keep_shutter {
            let plan = prepare(&ladders, &values, &self.config().order);
            (values, residual) = (plan.final_values, residual + plan.residual_ev);
        }
        Ok((values, residual))
    }

    fn start_option(
        &self,
        ctrl: &Controller,
        current: &PerParam<f64>,
        brightness: &'static str,
        custom_ev: f64,
    ) -> Result<StartOption> {
        let ladders = ctrl.ladders();
        let way = |keep_shutter| -> Result<StartWay> {
            let (values, residual) = self.start_values(ctrl, current, brightness, keep_shutter, custom_ev)?;
            Ok(StartWay { values: displays(&ladders, &values), residual_ev: residual })
        };
        Ok(StartOption {
            kind: brightness,
            target_ev: self.target_ev(brightness, custom_ev)?,
            prep: way(false)?,
            keep: way(true)?,
        })
    }

    pub fn start_proposal(&self, custom_ev: f64) -> Result<Proposal> {
        let custom_ev = checked_ev(custom_ev, "밝기")?;
        let ctrl = self.require_controller()?;
        if ctrl.running() {
            return Err(ServiceError("이미 촬영 중입니다".into()));
        }
        // 카메라가 노출을 쥐면 컨트롤러가 고를 밝기도, 맞춰 볼 시험 사진도 없다 — 시작 버튼 하나다
        if self.config().camera_exposure() {
            return Ok(Proposal {
                camera_exposure: true,
                image: ctrl.last_image(),
                current: None,
                deviation: None,
                stale: String::new(),
                options: Vec::new(),
            });
        }
        let Some(image) = ctrl.last_image() else {
            return Err(ServiceError("시험 사진이 아직 없습니다. 한 장 찍어 주세요".into()));
        };
        let current = self.current_from_camera()?;
        let stale = stale_test_shot(&ctrl, &image, &current);
        ctrl.apply_positions(&current);
        let options: Result<Vec<StartOption>> =
            BRIGHTNESS_KINDS.into_iter().map(|kind| self.start_option(&ctrl, &current, kind, custom_ev)).collect();
        Ok(Proposal {
            camera_exposure: false,
            current: Some(displays(&ctrl.ladders(), &current)),
            deviation: Some(image.brightness - self.config().target_ev),
            stale,
            options: options?,
            image: Some(image),
        })
    }

    pub fn start_shooting(&self, brightness: &str, keep_shutter: bool, custom_ev: f64) -> Result<Started> {
        let _start = self.start_guard(); // 폰 두 대에서 동시에 눌러도 한 번만 시작한다
        let ctrl = self.require_controller()?;
        if ctrl.running() {
            return Err(ServiceError("이미 촬영 중입니다".into()));
        }
        if self.config().camera_exposure() {
            // 노출 정리도 값 보내기도 없다 — 그냥 켠다
            ctrl.start(None).map_err(log_folder)?;
            self.start_capture_clock(None);
            self.keep_awake(true);
            return Ok(Started { started: true, values: None });
        }
        let current = self.current_from_camera()?;
        let custom_ev = checked_ev(custom_ev, "밝기")?;
        let (values, _) = self.start_values(&ctrl, &current, brightness, keep_shutter, custom_ev)?;
        self.apply_values(&ctrl, &current, &values)?;
        ctrl.apply_positions(&values);
        // 고른 밝기가 촬영 내내 기준이다 — 첫 컷이 한도에 막혀 어둡게 찍혀도 밝아지면 따라간다
        ctrl.start(self.target_ev(brightness, custom_ev)?).map_err(log_folder)?;
        self.start_capture_clock(None);
        self.keep_awake(true);
        Ok(Started { started: true, values: Some(ctrl.current_display()) })
    }

    /// 촬영 전이라 깜빡일 영상이 없다 — 한 번에 점프하고 되읽어 확인한다 (계획 7장).
    fn apply_values(&self, ctrl: &Controller, current: &PerParam<f64>, values: &PerParam<f64>) -> Result<()> {
        let ladders = ctrl.ladders();
        let mut done: Vec<String> = Vec::new();
        for param in SET_ORDER {
            let target = index_of(&ladders[param], values[param], param);
            let entry = &ladders[param][target];
            if ladders[param].len() <= 1 || is_on_rung(entry, current[param], param) {
                continue;
            }
            let args = SetProperty { property: param.name(), value: entry.raw, window_ms: None, verify: true };
            let reply: SetReply = call(&*self.client, "set_property", args.args(), DEFAULT_TIMEOUT)
                .map_err(|exc| ServiceError(format!("{} 설정 실패{}: {exc}", entry.display, partly(&done))))?;
            if !reply.verified {
                return Err(ServiceError(format!("{} 설정이 카메라에 안 먹었습니다{}", entry.display, partly(&done))));
            }
            done.push(entry.display.clone());
        }
        Ok(())
    }
}

/// 시험 사진이 지금 카메라 상태를 못 나타내면 보정이 몇 스톱씩 틀어진다.
fn stale_test_shot(ctrl: &Controller, image: &LastImage, current: &PerParam<f64>) -> String {
    let ladders = ctrl.ladders();
    let changed: Vec<&str> = Param::ALL
        .into_iter()
        .filter(|&p| {
            // 칸 번호로 비교하면 한도 밖 두 값이 같은 끝 칸으로 읽혀 바뀐 줄 모른다
            ladders[p].len() > 1 && image.exposure[p].is_some_and(|value| axis_ev(p, value) != axis_ev(p, current[p]))
        })
        .map(Param::label)
        .collect();
    if !changed.is_empty() {
        return format!("시험 사진을 찍은 뒤 {}이(가) 바뀌었습니다 — 한 장 다시 찍어 주세요", changed.join("·"));
    }
    let taken = image.t;
    if now() - taken > TEST_SHOT_FRESH_S {
        let minutes = ((now() - taken) / 60.0).floor() as i64;
        return format!("시험 사진이 {minutes}분 전 것입니다 — 한 장 다시 찍어 주세요");
    }
    String::new()
}
