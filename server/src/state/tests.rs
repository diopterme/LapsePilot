use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::controller::tests::{FakeCamera, Rig, config, exif, fixed};
use crate::controller::{Kind, LastImage};
use crate::exposure_table::index_of;
use crate::exposure_table::tests::caps_of;

fn shooting(ctrl: &Controller) -> Shooting {
    build_state(ctrl).shooting.expect("촬영 칸")
}

fn history(ctrl: &Controller) -> History {
    build_state(ctrl).history.expect("그래프·기록")
}

/// 10" · f/8 · ISO 800, 인터벌 19초, 시계 50초. 시작 안 함.
fn ctrl(rig: &Rig) -> Controller {
    let mut caps = rig.caps.clone();
    for (param, display) in [(Param::ShutterSpeed, "10\""), (Param::Iso, "ISO 800"), (Param::FNumber, "f/8")] {
        let values = caps[param.name()]["values"].as_array().expect("값 목록").clone();
        caps[param.name()]["current"] = values.into_iter().find(|v| v["display"] == display).expect("지금 값");
    }
    let usb = config(json!({"shutter_max": 15.0, "trigger": "usb", "interval_s": 19}));
    Controller::with_clock(usb, &caps_of(&caps), Arc::new(FakeCamera::default()), rig.dir.path(), fixed(50.0))
        .expect("컨트롤러")
}

fn describe_with(
    ctrl: &Controller,
    reference: Option<f64>,
    history: &[f64],
    since: Option<u32>,
    night: bool,
    positions: &[(Param, usize)],
) -> String {
    let inner = ctrl.lock();
    let mut at = inner.state.positions;
    for &(p, i) in positions {
        at[p] = i;
    }
    let state = RampState { positions: at, reference, history: history.to_vec(), cuts_since_change: since };
    describe_next(&state, &RampConfig::default(), &inner.ladders, night, &inner.sizes(), 0.0)
}

const DARK: [f64; 3] = [-0.34, -0.34, -0.34];

fn describe(ctrl: &Controller, positions: &[(Param, usize)]) -> String {
    describe_with(ctrl, Some(0.0), &DARK, None, false, positions)
}

fn top(ctrl: &Controller, param: Param) -> usize {
    ctrl.ladders()[param].len() - 1
}

#[test]
fn 다음_행동을_말로_설명한다() {
    // ISO가 바닥이고 조리개가 f/8 끝이라 맞바꿀 것도 없다
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    let text = describe_with(&ctrl, Some(0.0), &[-0.15; 3], None, false, &[(Param::Iso, 0)]);
    assert_eq!(text, "역치 미만 — 대기 중");
}

#[test]
fn 맞바꿀_거면_둘_다_알려준다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    assert_eq!(
        describe_with(&ctrl, Some(0.0), &[-0.15; 3], None, false, &[]),
        "다음 컷에 맞바꾸기 — 셔터 10\" -> 13\" · ISO 800 -> ISO 640 (밝기 그대로)"
    );
}

#[test]
fn 대기_중이면_몇_컷_남았는지_알려준다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    assert_eq!(describe_with(&ctrl, Some(0.0), &DARK, Some(0), false, &[]), "조정 대기 2컷 남음"); // 보통 = 2장 쉼
    assert_eq!(describe_with(&ctrl, Some(0.0), &DARK, Some(1), false, &[]), "다음 컷에 셔터 10\" -> 13\"");
}

#[test]
fn 움직일_거면_어디서_어디로_가는지_알려준다() {
    let rig = Rig::new();
    assert_eq!(describe(&ctrl(&rig), &[]), "다음 컷에 셔터 10\" -> 13\"");
}

#[test]
fn 앞_항목이_한계면_그걸_말하고_다음_항목을_말한다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    let text = describe(&ctrl, &[(Param::ShutterSpeed, top(&ctrl, Param::ShutterSpeed)), (Param::FNumber, 0)]);
    assert_eq!(text, "셔터·조리개 한계 도달 — 다음 컷에 ISO 800 -> ISO 1000");
}

#[test]
fn 전부_한계면_더_못_움직인다고_한다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    let at = [
        (Param::ShutterSpeed, top(&ctrl, Param::ShutterSpeed)),
        (Param::Iso, top(&ctrl, Param::Iso)),
        (Param::FNumber, 0),
    ];
    assert_eq!(describe(&ctrl, &at), "조정 순서 전부 한계 도달 — 더 못 움직임");
}

#[test]
fn 야간고정과_준비_단계() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    assert_eq!(describe_with(&ctrl, Some(0.0), &DARK, None, true, &[]), "야간 고정 중 — 측정만 한다");
    assert_eq!(describe_with(&ctrl, None, &[], None, false, &[]), "기준값 잡는 중");
    assert_eq!(describe_with(&ctrl, Some(0.0), &[0.0], None, false, &[]), "평균낼 사진 모으는 중 (1/3)");
}

#[test]
fn 사다리에서_현재_위치를_준다() {
    let rig = Rig::new();
    let ladder = ctrl(&rig).ladders().shutter_speed;
    let position = ladder_position(&ladder, index_of(&ladder, 10.0, Param::ShutterSpeed), None);
    assert_eq!(position.index, Some(ladder.len() - 2)); // 1부터 센다. 10" 13" 15" 순으로 끝에서 세 번째
    assert_eq!(position.count, Some(ladder.len()));
    assert_eq!((position.min.as_deref(), position.max.as_deref()), (Some("1/250"), Some("15\"")));
    assert_eq!(position.display, "10\"");
}

#[test]
fn 로그는_서버가_들고_있는다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    ctrl.start(None).expect("시작");
    ctrl.on_image(&rig.cut(0.0, exif(800.0, 10.0, 8.0)), false);
    ctrl.set_night_lock(true);
    let (shooting, history) = (shooting(&ctrl), history(&ctrl));
    let kinds: Vec<Kind> = history.log.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [Kind::Start, Kind::NightLock]);
    assert_eq!(shooting.cut, 1);
    assert_eq!(history.graph.len(), 1);
    assert!(shooting.night_lock.active);
    assert_eq!(shooting.exposure.iso.display, "ISO 800");
}

#[test]
fn 촬영_전_상태도_만든다() {
    let rig = Rig::new();
    let state = build_state(&ctrl(&rig));
    assert!(!state.running);
    assert_eq!(state.next_action, "촬영 전");
    assert!(state.shooting.is_some());
}

fn set_state(ctrl: &Controller, positions: &[(Param, usize)], history: &[f64]) {
    let mut inner = ctrl.lock();
    let mut at = inner.state.positions;
    for &(p, i) in positions {
        at[p] = i;
    }
    inner.state = RampState { positions: at, reference: Some(0.0), history: history.to_vec(), cuts_since_change: None };
}

#[test]
fn 움직여야_하는데_앞_항목이_끝이면_한계로_알려준다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    set_state(&ctrl, &[(Param::ShutterSpeed, top(&ctrl, Param::ShutterSpeed))], &DARK);
    assert_eq!(shooting(&ctrl).limits, Limits { blocked: vec![Param::ShutterSpeed], all: false });
}

#[test]
fn 조정_순서가_전부_끝이면_all() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    let at = [
        (Param::ShutterSpeed, top(&ctrl, Param::ShutterSpeed)),
        (Param::Iso, top(&ctrl, Param::Iso)),
        (Param::FNumber, 0),
    ];
    set_state(&ctrl, &at, &DARK);
    let all = Limits { blocked: Param::ALL.to_vec(), all: true };
    assert_eq!(shooting(&ctrl).limits, all);
}

#[test]
fn 역치_안이면_끝에_있어도_한계가_아니다() {
    // 시작할 때 낮 쪽 끝에 두므로, 안 움직여도 될 때 끝에 있는 건 문제가 아니다
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    let at = [
        (Param::ShutterSpeed, top(&ctrl, Param::ShutterSpeed)),
        (Param::Iso, top(&ctrl, Param::Iso)),
        (Param::FNumber, 0),
    ];
    set_state(&ctrl, &at, &[-0.1; 3]);
    assert_eq!(shooting(&ctrl).limits, Limits::default());
}

#[test]
fn 경고는_로그와_따로_전부_싣는다() {
    // 로그는 최근 몇 줄만 간다. 밤새 쌓이면 새벽 1시 경고가 밀려난다
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    ctrl.start(None).expect("시작");
    ctrl.note(Kind::Warning, "새벽 1시 경고");
    for i in 0..LOG_ENTRIES {
        ctrl.note(Kind::Info, &format!("조정 {i}")); // 같은 글은 한 줄로 합쳐지므로 서로 다르게
    }
    let history = history(&ctrl);
    let texts = |entries: &[Entry]| -> Vec<String> { entries.iter().map(|e| e.text.clone()).collect() };
    assert!(!texts(&history.log).contains(&"새벽 1시 경고".to_string()));
    assert_eq!(texts(&history.warnings), vec!["새벽 1시 경고"]);
}

#[test]
fn 촬영_전에는_다음_컷_시각이_없다() {
    let rig = Rig::new();
    assert_eq!(shooting(&ctrl(&rig)).next_cut_in_s, None);
}

#[test]
fn usb는_촬영_시계가_다음_셔터까지_남은_초를_준다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    ctrl.start(None).expect("시작");
    ctrl.set_next_capture_in(Arc::new(|| Some(7.5)));
    assert_eq!(shooting(&ctrl).next_cut_in_s, Some(7.5));
}

#[test]
fn 외부_릴리즈는_마지막_사진에서_어림잡는다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    ctrl.start(None).expect("시작");
    ctrl.lock().last_cut_time = Some(45.0); // clock()은 50.0, 인터벌 19초
    assert_eq!(shooting(&ctrl).next_cut_in_s, Some(14.0));
}

#[test]
fn 다음_컷_시각은_음수가_안_된다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    ctrl.start(None).expect("시작");
    ctrl.lock().last_cut_time = Some(10.0); // 이미 지났다
    assert_eq!(shooting(&ctrl).next_cut_in_s, Some(0.0));
}

#[test]
fn 못_찍은_컷_수를_화면에_싣는다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    ctrl.start(None).expect("시작");
    ctrl.note_missed(2, "셔터 누르기 실패");
    assert_eq!(shooting(&ctrl).missed_cuts, 2);
}

#[test]
fn 흐려졌는지를_화면에_싣는다() {
    let rig = Rig::new();
    let ctrl = ctrl(&rig);
    ctrl.start(None).expect("시작");
    ctrl.lock().blurred = true;
    assert!(shooting(&ctrl).blurred);
}

// --- 카메라에 노출을 맡기는 방식 (촬영방식 검토 3장 5·7) ---

fn camera_ctrl(rig: &Rig) -> Controller {
    let camera = config(json!({"shutter_max": 15.0, "trigger": "external", "exposure_by": "camera"}));
    Controller::with_clock(camera, &caps_of(&rig.caps), Arc::new(FakeCamera::default()), rig.dir.path(), fixed(50.0))
        .expect("컨트롤러")
}

#[test]
fn 노출_칸은_사진에_적힌_값을_보여준다() {
    // 카메라가 30초로 찍어도 컨트롤러 사다리는 한도(15초)에 갇혀 있다
    let rig = Rig::new();
    let ctrl = camera_ctrl(&rig);
    let exposure = PerParam { shutter_speed: Some(30.0), f_number: Some(2.8), iso: Some(12800.0) };
    ctrl.lock().last_image = Some(LastImage { path: "a.jpg".into(), t: 50.0, exposure, ..LastImage::default() });
    let exposure = shooting(&ctrl).exposure;
    assert_eq!(exposure.shutter_speed.display, "30\"");
    assert_eq!(exposure.iso.display, "ISO 12800");
    assert_eq!(exposure.shutter_speed.count, None); // 사다리 막대는 안 그린다
}

#[test]
fn 사진이_없으면_노출_칸은_비어_있다() {
    let rig = Rig::new();
    assert_eq!(shooting(&camera_ctrl(&rig)).exposure.f_number.display, "—");
}

#[test]
fn 전부_한계_경고를_안_한다() {
    // 컨트롤러가 안 움직이는데 "더 못 움직임"은 알릴 게 아니다
    let rig = Rig::new();
    let ctrl = camera_ctrl(&rig);
    ctrl.lock().state = RampState {
        positions: PerParam::default(),
        reference: Some(0.0),
        history: vec![-5.0],
        cuts_since_change: None,
    };
    assert_eq!(shooting(&ctrl).limits, Limits::default());
}

#[test]
fn 다음_동작은_카메라가_정한다고_쓴다() {
    let rig = Rig::new();
    let ctrl = camera_ctrl(&rig);
    ctrl.start(None).expect("시작");
    let state = build_state(&ctrl);
    assert_eq!(state.next_action, "카메라가 노출을 정합니다");
    assert_eq!(state.shooting.expect("촬영 칸").exposure_by, crate::config::ExposureBy::Camera);
}
