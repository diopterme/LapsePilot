//! 컷 루프 — 사람이 바꾸기(기준 밝기 옮기기, 다음 컷 노출 직접 조정, 맞바꾸기)와 카메라에 노출을 맡기는 방식.

use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::ramping::Reason;

#[test]
fn 기준_밝기를_옮기면_목표가_그만큼_움직인다() {
    // 첫 컷에 잡은 기준값은 그대로 두고 목표만 옮긴다 — 기준밝기 랩핑과 같은 길이다
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    darken_until_move(&ctrl, &rig);
    let before = ctrl.lock().state.reference;
    ctrl.set_reference_nudge(-0.5);
    assert!(approx(ctrl.reference_offset(), -0.5, 1e-9));
    assert_eq!(ctrl.lock().state.reference, before);
}

// --- 다음 컷 노출 직접 조정 (2026-10-05 사용자) ---

fn index(ctrl: &Controller, param: Param, natural: f64) -> i64 {
    ctrl.ladders()[param].iter().position(|r| r.natural == natural).expect("칸") as i64
}

#[test]
fn 고른_노출을_다음_사진_뒤에_한꺼번에_보낸다() {
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    on(&ctrl, &rig.cut(0.0, EXIF));
    let targets =
        [(Param::ShutterSpeed, index(&ctrl, Param::ShutterSpeed, 2.0)), (Param::Iso, index(&ctrl, Param::Iso, 100.0))];
    ctrl.request_exposure(&targets).expect("고름");
    assert!(camera.requests.lock().is_empty()); // 누른 때가 아니라 다음 사진이 온 뒤에 보낸다
    on(&ctrl, &rig.cut(0.0, EXIF));
    let mut sent = camera.properties();
    sent.sort();
    assert_eq!(sent, vec!["iso", "shutter_speed"]);
}

#[test]
fn 직접_바꾸면_기준_밝기도_같이_옮긴다() {
    // 셔터 +1스톱이면 사진이 1스톱 밝아진다 — 기준도 옮겨야 램핑이 원래대로 끌고 가지 않는다
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    on(&ctrl, &rig.cut(0.0, EXIF));
    ctrl.request_exposure(&[(Param::ShutterSpeed, index(&ctrl, Param::ShutterSpeed, 2.0))]).expect("고름");
    on(&ctrl, &rig.cut(0.0, EXIF));
    assert!(approx(ctrl.lock().reference_nudge, 1.0, 0.01));
}

#[test]
fn 야간_고정_중에도_직접_바꿀_수_있다() {
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    ctrl.set_night_lock(true);
    on(&ctrl, &rig.cut(0.0, EXIF));
    ctrl.request_exposure(&[(Param::Iso, index(&ctrl, Param::Iso, 400.0))]).expect("고름");
    on(&ctrl, &rig.cut(0.0, EXIF));
    assert_eq!(camera.properties(), vec!["iso"]);
}

#[test]
fn 인터벌을_넘는_셔터는_못_고른다() {
    let rig = Rig::new();
    let ctrl = rig.ctrl(
        Arc::default(),
        config(json!({"shutter_max": 30.0, "trigger": "usb", "interval_s": 10})),
        fixed(1000.0),
    );
    let too_long = index(&ctrl, Param::ShutterSpeed, 30.0);
    assert!(ctrl.request_exposure(&[(Param::ShutterSpeed, too_long)]).is_err());
}

// --- 맞바꾸기 (2026-10-05 사용자) ---

#[test]
fn 밝기가_맞고_셔터에_자리가_있으면_셔터와_iso를_같은_컷에_맞바꾼다() {
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb(); // 시작 ISO 200 — 한도 바닥(100)보다 위
    let mut decision = None;
    for _ in 0..3 {
        decision = on(&ctrl, &rig.cut(0.0, EXIF));
    }
    assert_eq!(decision.expect("판단").reason, Reason::Swap);
    assert_eq!(camera.properties(), vec!["iso", "shutter_speed"]);
    assert_eq!(ctrl.lock().reference_nudge, 0.0); // 밝기는 그대로라 기준을 안 옮긴다
    let inner = ctrl.lock();
    let change = inner.log.iter().rev().find(|e| e.kind == Kind::Change).expect("바꾼 줄");
    assert!(change.text.contains("맞바꾸기"));
}

#[test]
fn 야간_고정_중에는_맞바꾸지_않는다() {
    let rig = Rig::new();
    let (ctrl, camera) = rig.usb();
    ctrl.set_night_lock(true);
    for _ in 0..4 {
        on(&ctrl, &rig.cut(0.0, EXIF));
    }
    assert!(camera.requests.lock().is_empty());
}

// --- 카메라에 노출을 맡기는 방식 (촬영방식 검토 3장 1·3·8) ---

fn camera_mode() -> Config {
    config(json!({"trigger": "usb", "exposure_by": "camera", "shutter_max": 15.0}))
}

/// A·S·P 모드의 카메라. 자기가 정하는 항목(셔터·조리개)은 값 목록을 안 준다.
pub(crate) fn aps_caps(caps: &serde_json::Value) -> serde_json::Value {
    let mut aps = caps.clone();
    aps["shutter_speed"] = json!({"current": null, "values": []});
    aps["f_number"] = json!({"current": null, "values": []});
    aps
}

#[test]
fn a모드여도_컨트롤러가_만들어진다() {
    // 값 목록이 없어도 거부하면 안 된다 — 사진조차 안 받게 된다
    let rig = Rig::new();
    let ctrl = rig.bare(camera_mode(), &aps_caps(&rig.caps), Arc::default(), fixed(1.0));
    assert_eq!(ctrl.sizes().shutter_speed, 1);
}

#[test]
fn 밝기가_아무리_튀어도_값을_안_보낸다() {
    let rig = Rig::new();
    let camera = Arc::new(FakeCamera::default());
    let ctrl = rig.bare(camera_mode(), &rig.caps, camera.clone(), fixed(1000.0));
    ctrl.start(None).expect("시작");
    let mut decision = None;
    for ev in [0.0, -3.0, -3.0, -3.0, 3.0, 3.0] {
        decision = on(&ctrl, &rig.cut(ev, EXIF));
    }
    assert!(camera.requests.lock().is_empty());
    assert_eq!(decision.expect("판단").reason, Reason::NightLock);
}

#[test]
fn 밝기는_그래도_잰다() {
    // 그래프와 기록은 그대로 돈다 — 옆에서 지켜보는 게 이 방식의 전부다
    let rig = Rig::new();
    let ctrl = rig.bare(camera_mode(), &rig.caps, Arc::default(), fixed(1000.0));
    ctrl.start(None).expect("시작");
    on(&ctrl, &rig.cut(-1.0, EXIF));
    let brightness = ctrl.lock().cuts.last().expect("컷").detail.brightness.expect("밝기");
    assert!(approx(brightness, -1.0, 0.1));
}

#[test]
fn 오버헤드는_사진에_적힌_셔터를_뺀다() {
    // 카메라가 30초로 찍어도 컨트롤러 사다리는 한도(15초)에 갇혀 있다 — EXIF가 실제 노출이다.
    // 사다리 값을 빼면 못 뺀 14초가 통째로 오버헤드로 잡혀 화면에 엉뚱한 숫자가 뜬다
    let rig = Rig::new();
    let ctrl = rig.bare(camera_mode(), &rig.caps, Arc::default(), fixed(1000.0));
    ctrl.start(None).expect("시작");
    ctrl.lock().timer = sequence(&[0.0, 30.0, 30.1]); // 셔터 누름 / 찍힘 / 사진 도착
    ctrl.on_capture_sent();
    ctrl.on_captured();
    on(&ctrl, &rig.cut(0.0, exif(200.0, 30.0, 8.0)));
    assert!(approx(ctrl.lock().monitor.last_overhead.expect("오버헤드"), 0.5, 0.2));
}

#[test]
fn 새_촬영은_지난_촬영의_야간_고정을_물려받지_않는다() {
    // 2차 시뮬레이션 P3
    let rig = Rig::new();
    let (ctrl, _) = rig.usb();
    ctrl.set_night_lock(true);
    ctrl.stop();
    ctrl.start(None).expect("시작");
    assert!(!ctrl.lock().manual_night_lock);
}
