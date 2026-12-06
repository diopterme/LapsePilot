//! 컷 루프 — 다시 켜졌을 때 이어받기·빠진 컷 세기, 계획을 넘긴 촬영 닫기.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::storage;

fn plan() -> Config {
    config(json!({"trigger": "usb", "interval_s": 10, "planned_shots": 6})) // 계획 60초
}

fn last_log(rig: &Rig) -> PathBuf {
    let mut files: Vec<PathBuf> = std::fs::read_dir(rig.data().join("logs"))
        .expect("기록 폴더")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    files.pop().expect("기록 파일")
}

fn last_kind(rig: &Rig) -> Option<Kind> {
    storage::read_log(&last_log(rig)).last().map(|e| e.kind)
}

#[test]
fn 재시작으로_빠진_컷을_적는다() {
    let rig = Rig::new();
    let hands = Hands::at(1000.0);
    let ctrl = rig.ctrl(Arc::default(), usb(), hands.clock());
    on(&ctrl, &rig.cut(0.0, EXIF));
    hands.set(1019.0);
    on(&ctrl, &rig.cut(0.0, EXIF));
    let again = rig.bare(usb(), &rig.caps, Arc::default(), fixed(1019.0 + 19.0 * 4.0));
    on(&again, &rig.cut(0.0, EXIF));
    assert_eq!(again.cut(), 6); // 2 + 빠진 3 + 이번 1
    let log = again.lock().log.clone();
    assert!(log.iter().any(|e| e.text.contains("재시작으로 빠짐 3컷")));
    assert_eq!(again.lock().missed_cuts, 3); // 컨트롤러가 누르는 방식이면 꺼진 동안 못 찍었다 — 구멍
    let later = rig.bare(usb(), &rig.caps, Arc::default(), fixed(1019.0 + 19.0 * 5.0));
    assert_eq!(later.lock().missed_cuts, 3); // 또 다시 켜져도 빠진 수를 잊지 않는다
}

#[test]
fn 릴리즈는_꺼진_동안_찍힌_컷을_구멍으로_안_센다() {
    let rig = Rig::new();
    let external = config(json!({"shutter_max": 15.0, "trigger": "external"}));
    let ctrl = rig.ctrl(Arc::default(), external.clone(), fixed(1000.0));
    on(&ctrl, &rig.cut(0.0, EXIF));
    let again = rig.bare(external, &rig.caps, Arc::default(), fixed(1000.0 + 19.0 * 4.0));
    on(&again, &rig.cut(0.0, EXIF));
    assert_eq!(again.lock().missed_cuts, 0);
}

#[test]
fn 멈추면_로그를_닫고_다시_안_이어간다() {
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    on(&ctrl, &rig.cut(0.0, EXIF));
    ctrl.stop();
    let again = rig.bare(config(json!({"shutter_max": 15.0})), &rig.caps, Arc::default(), fixed(1000.0));
    assert!(!again.running());
}

#[test]
fn 첫_컷_전에_다시_켜도_시작_기준을_지킨다() {
    let rig = Rig::new();
    rig.bare(usb(), &rig.caps, Arc::default(), fixed(1000.0)).start(Some(0.0)).expect("시작");
    let again = rig.bare(usb(), &rig.caps, Arc::default(), fixed(1000.0));
    assert!(again.running());
    assert!(approx(again.lock().state.reference.expect("기준"), 0.0, 1e-9));
}

/// 옛 판(파이썬판)이 사용자 파이에 남긴 촬영 기록 — null 칸, 모르는 칸·종류가 섞여 있다.
const OLD_LOG: &str = r#"{"t": 1000.0, "cut": 0, "kind": "start", "text": "촬영 시작 · 1\" f/8 ISO 200", "config": {"trigger": "usb", "interval_s": 19, "old_only": true}, "reference": null}
{"t": 1019.0, "cut": 1, "kind": "cut", "text": "DSC00001.JPG", "brightness": -0.5, "smoothed": null, "deviation": null, "reference": -0.5, "reference_ramped": null, "reason": "reference_set", "positions": {"shutter_speed": 20, "f_number": 6, "iso": 3}, "cuts_since_change": null, "exposure": {"shutter_speed": "1\"", "f_number": "f/8", "iso": "ISO 200"}, "night_lock": false, "analysis_s": 0.01, "pressed_at": 1018.5}
{"t": 1020.0, "cut": 1, "kind": "night_lock", "text": "야간 고정 켬", "on": true}
{"t": 1021.0, "cut": 1, "kind": "python_only_kind", "text": "옛 판만 아는 줄"}
"#;

#[test]
fn 옛_판이_쓴_기록으로도_이어_찍는다() {
    let rig = Rig::new();
    let logs = rig.data().join("logs");
    std::fs::create_dir_all(&logs).expect("기록 폴더");
    std::fs::write(logs.join("20260920-190000.jsonl"), OLD_LOG).expect("옛 기록");
    let again = rig.bare(usb(), &rig.caps, Arc::default(), fixed(1030.0));
    assert!(again.running());
    let inner = again.lock();
    assert_eq!((inner.cut, inner.started_at, inner.pressed_at), (1, Some(1000.0), Some(1018.5)));
    assert_eq!(inner.state.reference, Some(-0.5));
    assert_eq!(inner.state.positions.shutter_speed, 20);
    assert_eq!(inner.state.history, vec![-0.5]);
    assert!(inner.manual_night_lock); // 옛 판은 on만 적었다
    assert_eq!(kinds(&inner.log), [Kind::Start, Kind::NightLock, Kind::Other]);
}

// --- H2: 계획을 한참 넘긴 촬영은 안 이어간다 ---

#[test]
fn 계획한_시간을_한참_넘긴_촬영은_안_이어간다() {
    let rig = Rig::new();
    let ctrl = rig.bare(plan(), &rig.caps, Arc::default(), fixed(1000.0));
    ctrl.start(None).expect("시작");
    ctrl.note(Kind::Warning, "카메라 배터리 10%");
    let again = rig.bare(plan(), &rig.caps, Arc::default(), fixed(1000.0 + 73.0));
    assert!(!again.running());
    assert!(again.warnings().is_empty());
    assert_eq!(last_kind(&rig), Some(Kind::Stop));
}

#[test]
fn 시계가_늦게_맞춰져_계획을_넘긴_걸_알면_이어_찍기를_닫는다() {
    // 컨트롤러는 시계 배터리가 없다 — 켤 때는 틀린 시계로 "계획 안"이라 보고 이어 간다 (검토 P5)
    let rig = Rig::new();
    rig.bare(plan(), &rig.caps, Arc::default(), fixed(1000.0)).start(None).expect("시작");
    let hands = Hands::at(1030.0);
    let again = rig.bare(plan(), &rig.caps, Arc::default(), hands.clock());
    assert!(again.running());
    again.note(Kind::Warning, "카메라 배터리 10%");
    hands.set(1000.0 + 86400.0);
    assert!(again.close_if_stale());
    assert!(!again.running() && !again.lock().resumed);
    assert!(again.warnings().is_empty()); // 지난 촬영 경고가 모니터에 남지 않는다
    assert_eq!(last_kind(&rig), Some(Kind::Stop));
}

#[test]
fn 새로_시작한_촬영은_시계가_맞춰져도_안_닫는다() {
    let rig = Rig::new();
    let hands = Hands::at(1000.0);
    let ctrl = rig.bare(plan(), &rig.caps, Arc::default(), hands.clock());
    ctrl.start(None).expect("시작");
    hands.set(1000.0 + 86400.0);
    assert!(!ctrl.close_if_stale());
    assert!(ctrl.running());
}

#[test]
fn 계획_안이면_그대로_이어간다() {
    let rig = Rig::new();
    rig.bare(plan(), &rig.caps, Arc::default(), fixed(1000.0)).start(None).expect("시작");
    let again = rig.bare(plan(), &rig.caps, Arc::default(), fixed(1000.0 + 30.0));
    assert!(again.running());
    assert!(again.lock().resumed);
}

#[test]
fn 옮긴_기준_밝기는_다시_켜도_남는다() {
    let rig = Rig::new();
    let ctrl = rig.bare(plan(), &rig.caps, Arc::default(), fixed(1000.0));
    ctrl.start(None).expect("시작");
    ctrl.set_reference_nudge(-0.5);
    let again = rig.bare(plan(), &rig.caps, Arc::default(), fixed(1030.0));
    assert!(approx(again.lock().reference_nudge, -0.5, 1e-9));
}

#[test]
fn 새로_시작하면_옮긴_기준_밝기가_풀린다() {
    let rig = Rig::new();
    let ctrl = rig.bare(plan(), &rig.caps, Arc::default(), fixed(1000.0));
    ctrl.start(None).expect("시작");
    ctrl.set_reference_nudge(-0.5);
    ctrl.start(None).expect("시작");
    assert_eq!(ctrl.lock().reference_nudge, 0.0);
}

#[test]
fn 새로_시작하면_이어받은_표시가_풀린다() {
    let rig = Rig::new();
    rig.bare(plan(), &rig.caps, Arc::default(), fixed(1000.0)).start(None).expect("시작");
    let again = rig.bare(plan(), &rig.caps, Arc::default(), fixed(1030.0));
    again.start(None).expect("시작");
    assert!(!again.lock().resumed);
}

// --- N2 실기: 이어 찍기 첫 장은 사진이 도착한 시각이 아니라 셔터를 누른 시각에서 잰다 ---

#[test]
fn 다시_켜지면_마지막으로_누른_시각에서_간격을_잰다() {
    let rig = Rig::new();
    let hands = Hands::at(1000.0);
    let ctrl = rig.ctrl(Arc::default(), usb(), hands.clock());
    ctrl.on_capture_sent();
    hands.set(1003.4); // 1초 노출 + 전송 — 실기에서 3.4초 늦게 잡혔다
    on(&ctrl, &rig.cut(0.0, EXIF));
    let again = rig.bare(usb(), &rig.caps, Arc::default(), fixed(1010.0));
    assert!(approx(again.seconds_to_resume().expect("남은 초"), 1000.0 + 20.0 - 1010.0, 1e-9));
}

#[test]
fn 다시_켜진_뒤_버리는_첫_사진은_빠진_컷이_아니다() {
    // 실기: 다시 연결된 뒤 첫 사진은 버린다 — 그걸 없는 사진으로 세어 빨강이 떴다
    let rig = Rig::new();
    let ctrl = rig.ctrl(Arc::default(), usb(), fixed(1000.0));
    on(&ctrl, &rig.cut(0.0, EXIF));
    let hands = Hands::at(1019.0);
    let again = rig.bare(usb(), &rig.caps, Arc::default(), hands.clock());
    again.on_image(&rig.cut(0.0, EXIF), true);
    hands.set(1038.0);
    on(&again, &rig.cut(0.0, EXIF));
    assert_eq!(again.lock().missed_cuts, 0);
}

#[test]
fn 릴리즈는_다시_붙은_뒤_못_받은_컷을_시간으로_센다() {
    let rig = Rig::new();
    let hands = Hands::at(1000.0);
    let ctrl = rig.ctrl(Arc::default(), config(json!({"shutter_max": 15.0, "trigger": "external"})), hands.clock());
    on(&ctrl, &rig.cut(0.0, EXIF));
    let before = ctrl.cut();
    ctrl.on_reconnected();
    hands.set(1000.0 + 19.0 * 4.0); // 끊긴 동안 카메라는 3컷을 카드에만 찍었다
    ctrl.on_image(&rig.cut(0.0, EXIF), true);
    assert_eq!(ctrl.cut(), before + 3);
    assert_eq!(ctrl.lock().missed_cuts, 0); // 카드에 있다 — 영상 구멍이 아니다
    let log = ctrl.lock().log.clone();
    assert!(log.iter().any(|e| e.text.contains("파이로 못 받은 컷 3개")));
}

#[test]
fn usb_셔터는_다시_붙어도_시간으로_안_센다() {
    let rig = Rig::new();
    let hands = Hands::at(1000.0);
    let ctrl = rig.ctrl(Arc::default(), usb(), hands.clock());
    on(&ctrl, &rig.cut(0.0, EXIF));
    let before = ctrl.cut();
    ctrl.on_reconnected(); // 못 누른 칸은 촬영 시계가 이미 센다 — 두 번 세면 안 된다
    hands.set(1000.0 + 19.0 * 4.0);
    ctrl.on_image(&rig.cut(0.0, EXIF), true);
    assert_eq!(ctrl.cut(), before);
}
