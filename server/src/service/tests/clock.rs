//! 서비스 — 촬영 시계(USB 셔터)·빠진 컷·이어 찍기, 촬영 한도.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::service::CAMERA_SETTLE_S;

fn usb19(stop_on_missed: bool) -> Config {
    cfg(json!({"trigger": "usb", "interval_s": 19, "shutter_max": 15.0, "stop_on_missed": stop_on_missed}))
}

fn shoot(rig: &Rig, config: Config) -> Arc<Service> {
    let (service, _) = rig.with_config(config);
    ctrl(&service).on_image(&rig.cut(0.0), false);
    service.start_shooting("none", true, 0.0).expect("시작");
    service
}

fn new_image(rig: &Rig) -> Value {
    json!({"event": "new_image", "path": rig.cut(0.0), "first_after_connect": false})
}

#[test]
fn 촬영_한도를_다_찍으면_멈춘다() {
    let rig = Rig::new();
    let service = shoot(&rig, with(&base(), json!({"planned_shots": 2})));
    for _ in 0..2 {
        service.handle_event(&wire(new_image(&rig))).expect("사건");
    }
    assert_eq!(ctrl(&service).cut(), 2);
    assert!(!service.running());
    assert!(log_texts(&service).iter().any(|t| t.contains("한도")));
}

#[test]
fn 한도_전에는_안_멈춘다() {
    let rig = Rig::new();
    let service = shoot(&rig, with(&base(), json!({"planned_shots": 5})));
    service.handle_event(&wire(new_image(&rig))).expect("사건");
    assert!(service.running());
}

#[test]
fn usb_촬영이면_시작할_때_촬영_시계가_돈다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(with(&base(), json!({"trigger": "usb", "interval_s": 19})));
    ctrl(&service).on_image(&rig.cut(0.0), false);
    service.start_shooting("none", true, 0.0).expect("시작");
    std::thread::sleep(Duration::from_millis(100));
    assert!(service.lock().capture_clock.as_ref().is_some_and(|c| c.running()));
    assert!(client.requests.lock().contains(&("capture".to_string(), json!({}))));
    service.stop_shooting().expect("멈춤");
    assert!(service.lock().capture_clock.is_none());
    assert!(!service.running());
}

// --- H2: 이어받은 촬영 알림 ---

#[test]
fn 이어받은_촬영을_화면에_알린다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    ctrl(&service).start(None).expect("시작");
    let (again, _) = rig.with_config(base());
    assert_eq!(json(again.state(None))["resumed"], true);
}

// --- M9: 촬영 중 인터벌을 바꿔도 그 순간 찍지 않는다 ---

#[test]
fn 인터벌을_바꿔도_남은_시간을_이어받는다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(usb19(true));
    service.start_shooting("none", false, 0.0).expect("시작");
    std::thread::sleep(Duration::from_millis(200)); // 첫 장을 찍고 다음 셔터까지 19초 남은 상태
    let before = service.lock().capture_clock.clone().expect("촬영 시계");
    let left = before.seconds_to_next().expect("남은 초");
    service.update_config(&changes(json!({"interval_s": 25}))).expect("설정");
    let after = service.lock().capture_clock.clone().expect("촬영 시계");
    assert!(!Arc::ptr_eq(&before, &after));
    assert!((after.seconds_to_next().expect("남은 초") - left).abs() < 1.0);
}

// --- N2: 다시 켜져 이어 찍을 때 첫 장은 원래 간격대로 ---

fn resume_left(service: &Service) -> f64 {
    service.lock().capture_clock.as_ref().and_then(|c| c.seconds_to_next()).expect("이어 찍기 시계")
}

#[test]
fn 다시_켜지면_마지막_사진에서_간격만큼_뒤에_찍는다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(usb19(false));
    service.start_shooting("none", false, 0.0).expect("시작");
    service.stop_capture_clock();
    ctrl(&service).on_image(&rig.cut(0.0), false);
    let (again, _) = rig.with_config(usb19(false));
    assert!((resume_left(&again) - 19.0).abs() < 1.0);
}

#[test]
fn 다시_켜졌는데_차례가_지났으면_카메라가_준비되자마자_찍는다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(usb19(false));
    service.start_shooting("none", false, 0.0).expect("시작");
    service.stop_capture_clock();
    let (again, _) = rig.with_config(usb19(false));
    assert!((resume_left(&again) - CAMERA_SETTLE_S).abs() < 0.5);
}

#[test]
fn 셔터를_못_누르면_영상에_구멍이_났다고_남긴다() {
    // 컨트롤러가 누르는 방식에서는 한 컷이라도 빠지면 그 타임랩스는 못 쓴다
    let rig = Rig::new();
    let (service, _) = rig.with_config(with(&base(), json!({"trigger": "usb", "stop_on_missed": false})));
    let ctrl = ctrl(&service);
    ctrl.start(None).expect("시작");
    service.on_missed(&ctrl, 1, "셔터 누르기 실패: no camera");
    service.on_missed(&ctrl, 2, "촬영이 밀려 칸을 건너뜀");
    assert_eq!(ctrl.lock().missed_cuts, 3);
    assert_eq!(json(service.state(None))["verdict"]["level"], "bad");
}

#[test]
fn 카메라가_다시_붙어도_촬영_시계는_그대로다() {
    // USB 순단이 인터벌보다 짧으면 한 컷도 안 놓친다 — 다시 붙었다고 시계를 새로 만들면 그 컷을 스스로 버린다
    let rig = Rig::new();
    let (service, _) = rig.with_config(with(&base(), json!({"trigger": "usb"})));
    ctrl(&service).start(None).expect("시작");
    service.start_capture_clock(None);
    let clock = service.lock().capture_clock.clone().expect("촬영 시계");
    service.refresh_after_connect().expect("다시 읽기");
    assert!(service.lock().capture_clock.as_ref().is_some_and(|c| Arc::ptr_eq(c, &clock)));
}

// --- USB로 누를 때 한 장이라도 빠지면 멈춘다 (재연결 정리 2026-09-29) ---

fn failing_capture(client: &FakeClient) {
    client.intercept(|cmd, _| (cmd == "capture").then(|| Err(IpcError::Closed("camera gone".into()))));
}

#[test]
fn usb_촬영에서_한_장_빠지면_멈춘다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(usb19(true));
    failing_capture(&client);
    service.start_shooting("none", false, 0.0).expect("시작");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!service.running());
    assert!(service.lock().capture_clock.is_none());
    let kinds: Vec<Kind> = ctrl(&service).lock().log.iter().map(|e| e.kind).collect();
    assert!(kinds.contains(&Kind::MissedCut) && kinds.last() == Some(&Kind::Stop), "{kinds:?}");
}

#[test]
fn 빠져도_이어_찍기로_두면_계속_찍는다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(usb19(false));
    failing_capture(&client);
    service.start_shooting("none", false, 0.0).expect("시작");
    std::thread::sleep(Duration::from_millis(300));
    assert!(service.running());
    assert!(service.lock().capture_clock.as_ref().is_some_and(|c| c.running()));
}

#[test]
fn usb_촬영이_꺼졌다_켜지면_이어받지_않고_멈춘다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(usb19(true));
    service.start_shooting("none", false, 0.0).expect("시작");
    service.stop_capture_clock();
    let (again, _) = rig.with_config(usb19(true));
    assert!(!again.running());
    assert!(again.lock().capture_clock.is_none());
    assert!(log_texts(&again).iter().any(|t| t.contains("꺼졌다 켜져")));
}

#[test]
fn 릴리즈_촬영은_꺼졌다_켜져도_이어받는다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    ctrl(&service).start(None).expect("시작");
    let (again, _) = rig.with_config(base());
    assert!(again.running());
}

#[test]
fn 멈춘_뒤에는_촬영_시계가_다시_안_켜진다() {
    // 설정 저장이 시계를 갈아 끼우는 사이 [멈춤]을 누르면 멈춘 뒤에도 셔터가 밤새 눌렸다 (검토 1)
    let rig = Rig::new();
    let (service, _) = rig.with_config(usb19(true));
    service.start_shooting("none", false, 0.0).expect("시작");
    service.stop_capture_clock(); // 저장이 옛 시계를 뺀 순간
    service.stop_shooting().expect("멈춤"); // 그때 [멈춤]
    service.start_capture_clock(None); // 저장이 새 시계를 넣으려 한다
    assert!(service.lock().capture_clock.is_none());
}

#[test]
fn 첫_컷이_바로_실패해도_멈추기가_시계를_찾는다() {
    // 시계를 상태에 넣기 전에 켜면, 첫 컷 실패로 부른 멈추기가 꺼낼 시계가 없었다 (검토 2)
    let rig = Rig::new();
    let (service, client) = rig.with_config(usb19(true));
    client.intercept(|cmd, _| (cmd == "capture").then(|| Err(IpcError::Closed("not connected".into()))));
    service.start_shooting("none", false, 0.0).expect("시작");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!service.running());
    assert!(service.lock().capture_clock.is_none());
}

// --- 카메라가 바쁠 때 누름을 무시해도 데몬은 "눌렀음"으로 답한다 (gphoto2 a7R5 실기) ---

#[test]
fn 앞_누름에서_사진이_안_왔으면_무시된_누름으로_센다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(with(&base(), json!({"trigger": "usb"})));
    let ctrl = ctrl(&service);
    ctrl.start(None).expect("시작");
    assert!(!ctrl.on_capture_sent());
    assert!(!ctrl.on_capture_sent(), "첫 사진 전에는 안 센다 — 연결 직후 첫 누름은 자주 씹힌다");
    ctrl.on_image(&rig.cut(0.0), false);
    assert!(!ctrl.on_capture_sent(), "사진이 왔다");
    assert!(ctrl.on_capture_sent(), "사진 없이 또 눌렀다");
    ctrl.on_capture_failed();
    assert!(!ctrl.on_capture_sent(), "누르기 실패는 그때 이미 셌다");
    ctrl.lock().count_gap_next = true; // 다시 켜져 이어 찍는 중 — 빈 칸은 다음 사진이 시간으로 센다
    assert!(!ctrl.on_capture_sent(), "같은 칸을 두 번 세지 않는다");
}
