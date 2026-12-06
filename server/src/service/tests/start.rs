//! 서비스 — 촬영 시작: 시작 밝기 제안, 시작 값 계산·보내기, 수동 렌즈, 오래된 시험 사진, 카메라에 노출 맡기기.

use std::sync::Arc;

use super::*;
use crate::controller::tests::approx;
use crate::prep::{correct_exposure, prepare};
use crate::service::LIMIT_WARNING;
use crate::service::start::displays;
use crate::service::{Proposal, StartOption};

fn option<'a>(proposal: &'a Proposal, kind: &str) -> &'a StartOption {
    proposal.options.iter().find(|o| o.kind == kind).expect("밝기")
}

fn primed(rig: &Rig, ev: f64) -> Arc<Service> {
    let (service, _) = rig.with_config(base());
    ctrl(&service).on_image(&rig.cut(ev), false);
    service
}

#[test]
fn 시험_사진이_없으면_시작_제안을_못_한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    assert!(service.start_proposal(0.0).is_err());
}

#[test]
fn 시작_제안은_밝기_다섯_가지를_준다() {
    let rig = Rig::new();
    let proposal = primed(&rig, 2.0).start_proposal(0.0).expect("제안");
    let kinds: Vec<&str> = proposal.options.iter().map(|o| o.kind).collect();
    assert_eq!(kinds, vec!["standard", "darker", "brighter", "none", "custom"]);
    assert!(approx(proposal.deviation.expect("편차"), 2.0, 0.01));
}

#[test]
fn 직접_넣은_밝기로_목표를_잡는다() {
    let rig = Rig::new();
    let service = primed(&rig, 2.0);
    let custom = option(&service.start_proposal(-0.7).expect("제안"), "custom").clone();
    assert!(approx(custom.target_ev.expect("목표"), -0.7, 1e-9));
    // 표준(EV 0)보다 어둡게 가므로 시작 셔터가 더 짧다
    let standard = option(&service.start_proposal(0.0).expect("제안"), "standard").clone();
    assert_ne!(custom.prep.values, standard.prep.values);
}

#[test]
fn 밝기를_너무_크게_넣으면_막는다() {
    let rig = Rig::new();
    assert!(primed(&rig, 2.0).start_proposal(9.0).is_err());
}

#[test]
fn 촬영_중_기준_밝기를_옮긴다() {
    let rig = Rig::new();
    let service = primed(&rig, 0.0);
    service.start_shooting("standard", false, 0.0).expect("시작");
    service.set_reference_nudge(-0.5).expect("옮김");
    assert!(approx(ctrl(&service).reference_offset(), -0.5, 1e-9));
    assert!(service.set_reference_nudge(9.0).is_err());
}

#[test]
fn 고른_밝기가_촬영_내내_기준이_된다() {
    // 첫 컷이 목표보다 어둡게 찍혀도 기준은 고른 값이다 — 밝아지면 그 값으로 따라간다
    let rig = Rig::new();
    let service = primed(&rig, 0.0);
    service.start_shooting("darker", false, 0.0).expect("시작");
    assert!(approx(ctrl(&service).lock().state.reference.expect("기준"), -0.5, 1e-9));
    ctrl(&service).on_image(&rig.cut(-1.5), false);
    assert!(approx(ctrl(&service).lock().state.reference.expect("기준"), -0.5, 1e-9));
}

#[test]
fn 그대로를_고르면_첫_컷이_기준이_된다() {
    let rig = Rig::new();
    let service = primed(&rig, 0.0);
    service.start_shooting("none", false, 0.0).expect("시작");
    assert_eq!(ctrl(&service).lock().state.reference, None);
    ctrl(&service).on_image(&rig.cut(-1.5), false);
    assert!(approx(ctrl(&service).lock().state.reference.expect("기준"), -1.5, 0.05));
}

#[test]
fn 고치는_길은_안_묻는다_정리가_결과를_하나로_모은다() {
    // 셔터로 고치든 조리개로 고치든 정리가 ISO·조리개를 끝까지 밀어 같은 곳에 세운다
    let rig = Rig::new();
    let service = primed(&rig, 1.0);
    let ctrl = ctrl(&service);
    let current = service.current_from_camera().expect("지금 값");
    ctrl.apply_positions(&current);
    let ladders = ctrl.ladders();
    let order = service.config().order;
    let finals: Vec<_> = correct_exposure(1.0, &ladders, &current)
        .iter()
        .map(|o| displays(&ladders, &prepare(&ladders, &o.values, &order).final_values))
        .collect();
    assert!(finals.windows(2).all(|w| w[0] == w[1]), "{finals:?}");
}

#[test]
fn 밝기_선택마다_시작_설정을_준다() {
    let rig = Rig::new();
    let proposal = primed(&rig, 2.0).start_proposal(0.0).expect("제안");
    let want = json!({"shutter_speed": "1/60", "f_number": "f/8", "iso": "ISO 100"});
    assert_eq!(json(&option(&proposal, "standard").prep)["final"], want);
}

#[test]
fn 정리는_iso를_낮춘다() {
    // 정리가 주는 것은 낮은 ISO와 조인 조리개, 곧 화질이다
    let rig = Rig::new();
    let proposal = primed(&rig, 2.0).start_proposal(0.0).expect("제안");
    let standard = option(&proposal, "standard");
    assert_eq!(standard.prep.values.iso, "ISO 100");
    assert_eq!(standard.keep.values.iso, "ISO 200");
}

fn exposure_sets(client: &FakeClient) -> Vec<Value> {
    client.sets().into_iter().filter(|a| a["property"] != "priority_key_settings").collect()
}

#[test]
fn 기본으로_정리해서_카메라에_한번에_보내고_촬영을_시작한다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    ctrl(&service).on_image(&rig.cut(0.0), false);
    let result = json(service.start_shooting("none", false, 0.0).expect("시작"));
    assert_eq!(result["values"], json!({"shutter_speed": "1/15", "f_number": "f/8", "iso": "ISO 100"}));
    let sets: Vec<Value> = exposure_sets(&client).iter().map(|a| a["property"].clone()).collect();
    assert_eq!(sets, vec![json!("iso"), json!("f_number"), json!("shutter_speed")]);
    assert!(client.sets().iter().all(|a| a["verify"] == true));
    assert!(service.running());
}

#[test]
fn 카메라_값이_한도_밖이면_가장_가까운_칸이어도_보낸다() {
    // a7R5 실기: 카메라 15", 한도 8" -> 8" 칸으로 읽혀 셔터를 안 보냈고 15"로 찍혔다
    let rig = Rig::new();
    let (service, client) = rig.with_config(with(&base(), json!({"shutter_max": 1.0 / 30.0})));
    ctrl(&service).on_image(&rig.cut(0.0), false);
    client.set_current(Param::ShutterSpeed, 1.0 / 8.0);
    let values = service.start_shooting("none", false, 0.0).expect("시작").values.expect("넣은 값");
    assert_eq!(values.shutter_speed, "1/30");
    assert!(exposure_sets(&client).iter().any(|a| a["property"] == "shutter_speed"));
}

#[test]
fn 셔터를_그대로_두라면_카메라를_안_건드린다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    ctrl(&service).on_image(&rig.cut(0.0), false);
    service.start_shooting("none", true, 0.0).expect("시작");
    assert!(exposure_sets(&client).is_empty());
}

#[test]
fn 셔터를_그대로_두면_조리개로만_고친다() {
    let rig = Rig::new();
    let service = primed(&rig, 1.0);
    let before = service.current_from_camera().expect("지금 값");
    let before = displays(&ctrl(&service).ladders(), &before);
    let values = service.start_shooting("standard", true, 0.0).expect("시작").values.expect("넣은 값");
    assert_eq!(values.shutter_speed, before.shutter_speed);
    assert_ne!(values.f_number, before.f_number);
}

#[test]
fn 모르는_밝기_선택은_거절한다() {
    let rig = Rig::new();
    assert!(primed(&rig, 0.0).start_shooting("아무거나", false, 0.0).is_err());
}

// --- H4: 수동 렌즈 ---

fn manual_caps(rig: &Rig) -> Value {
    let mut caps = rig.caps.clone();
    caps["f_number"] = json!({"current": null, "values": []});
    caps
}

#[test]
fn 수동_렌즈여도_촬영을_시작한다() {
    let rig = Rig::new();
    let manual = cfg(json!({"trigger": "usb", "order": ["shutter_speed", "iso"], "shutter_min": 1.0 / 8000.0,
                            "shutter_max": 15.0, "iso_min": 100, "iso_max": 6400}));
    let (service, _) = rig.make(Make { config: Some(manual), caps: Some(manual_caps(&rig)), ..Default::default() });
    assert!(service.controller().is_some());
    assert_eq!(json(service.start_shooting("none", false, 0.0).expect("시작"))["started"], true);
    assert_eq!(json(service.state(None))["exposure"]["f_number"]["display"], "f/--");
}

#[test]
fn m_모드가_아니면_그렇게_알려준다() {
    let rig = Rig::new();
    let mut caps = rig.caps.clone();
    caps["shutter_speed"] = json!({"current": null, "values": []}); // A 모드면 셔터 목록이 안 온다
    let (service, _) = rig.make(Make { config: Some(base()), caps: Some(caps), mode: "A", ..Default::default() });
    assert!(service.controller().is_none());
    assert!(notices(&service).iter().any(|n| n.contains("M 모드")));
}

// --- M5: 오래된 시험 사진 ---

#[test]
fn 시험_사진이_오래되면_알려준다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let ctrl = ctrl(&service);
    ctrl.on_image(&rig.cut_exif(0.0, 200.0, 1.0, 8.0), false);
    let old = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("시각").as_secs_f64() - 600.0;
    ctrl.lock().last_image.as_mut().expect("사진").t = old;
    assert!(json(service.start_proposal(0.0).expect("제안"))["stale"].as_str().is_some_and(|s| s.contains("다시")));
}

#[test]
fn 시험_사진_뒤_카메라를_만지면_알려준다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    ctrl(&service).on_image(&rig.cut_exif(0.0, 200.0, 1.0, 8.0), false);
    client.set_current(Param::Iso, 800.0); // 시험 사진을 찍은 뒤 다이얼을 돌렸다
    assert!(json(service.start_proposal(0.0).expect("제안"))["stale"].as_str().is_some_and(|s| s.contains("다시")));
}

#[test]
fn 한도_밖에서_다이얼을_돌려도_알려준다() {
    // 한도 8": 시험 사진 15", 지금 20" — 둘 다 8" 칸으로 읽히면 바뀐 줄 모른다
    let rig = Rig::new();
    let (service, client) = rig.with_config(with(&base(), json!({"shutter_max": 8.0})));
    client.set_current(Param::ShutterSpeed, 15.0);
    ctrl(&service).on_image(&rig.cut_exif(0.0, 200.0, 15.0, 4.0), false);
    client.set_current(Param::ShutterSpeed, 20.0);
    assert!(json(service.start_proposal(0.0).expect("제안"))["stale"].as_str().is_some_and(|s| s.contains("셔터")));
}

#[test]
fn 방금_찍은_시험_사진이면_조용하다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    for (p, v) in [(Param::ShutterSpeed, 1.0), (Param::FNumber, 8.0), (Param::Iso, 200.0)] {
        client.set_current(p, v);
    }
    ctrl(&service).on_image(&rig.cut_exif(0.0, 200.0, 1.0, 8.0), false);
    assert_eq!(json(service.start_proposal(0.0).expect("제안"))["stale"], "");
}

#[test]
fn 두_곳에서_동시에_시작을_눌러도_한_번만_시작한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(cfg(json!({"trigger": "usb", "shutter_max": 15.0})));
    let presses: Vec<_> = (0..4)
        .map(|_| {
            let service = service.clone();
            std::thread::spawn(move || service.start_shooting("none", false, 0.0).is_ok())
        })
        .collect();
    let started = presses.into_iter().map(|t| t.join()).filter(|r| matches!(r, Ok(true))).count();
    assert_eq!(started, 1);
}

// --- 카메라에 노출을 맡기는 방식 (촬영방식 검토 3장 2, 6-3장) ---

fn aps(rig: &Rig) -> Value {
    crate::controller::tests::manual::aps_caps(&rig.caps)
}

fn monitor_only() -> Config {
    cfg(json!({"trigger": "external", "exposure_by": "camera"})) // 지켜보기만 (릴리즈 + 카메라 노출)
}

fn interval_only() -> Config {
    cfg(json!({"trigger": "usb", "exposure_by": "camera"})) // 인터벌만 (컨트롤러가 셔터, 카메라 노출)
}

fn a_mode(rig: &Rig, config: Config) -> (Arc<Service>, Arc<FakeClient>) {
    rig.make(Make { config: Some(config), caps: Some(aps(rig)), mode: "A", ..Default::default() })
}

#[test]
fn a모드여도_컷_루프를_만든다() {
    // 값 목록이 없다고 컨트롤러를 안 만들면 사진조차 안 받는다
    let rig = Rig::new();
    let (service, _) = a_mode(&rig, monitor_only());
    assert!(service.controller().is_some());
    assert!(!notices(&service).iter().any(|n| n.contains(LIMIT_WARNING)));
}

#[test]
fn 시험_사진_없이도_시작한다() {
    let rig = Rig::new();
    let (service, _) = a_mode(&rig, monitor_only());
    assert!(service.start_proposal(0.0).expect("제안").camera_exposure);
    assert!(service.start_shooting("standard", false, 0.0).expect("시작").started);
    assert!(ctrl(&service).running());
}

#[test]
fn 시작할_때_카메라에_아무_값도_안_보낸다() {
    let rig = Rig::new();
    let (service, client) = a_mode(&rig, interval_only());
    let before = client.sets().len();
    service.start_shooting("standard", false, 0.0).expect("시작");
    assert_eq!(client.sets().len(), before);
}

#[test]
fn 인터벌만은_컨트롤러가_셔터를_누른다() {
    let rig = Rig::new();
    let (service, _) = a_mode(&rig, interval_only());
    service.start_shooting("standard", false, 0.0).expect("시작");
    assert!(service.lock().capture_clock.is_some());
}

#[test]
fn 지켜보기만은_셔터를_안_누른다() {
    let rig = Rig::new();
    let (service, _) = a_mode(&rig, monitor_only());
    service.start_shooting("standard", false, 0.0).expect("시작");
    assert!(service.lock().capture_clock.is_none());
}

#[test]
fn a모드에서_컨트롤러_랩핑으로_되돌리면_m모드를_말한다() {
    // "한도 안에 값이 없다"는 원인이 아니라 증상이다 — 카메라가 M 모드가 아닌 것이 원인이다
    let rig = Rig::new();
    let (service, _) = a_mode(&rig, monitor_only());
    let error = service.update_config(&changes(json!({"exposure_by": "controller"}))).expect_err("거부");
    assert!(error.0.contains("M 모드"), "{error}");
}

#[test]
fn m모드인데_한도가_좁으면_한도_탓이라고_말한다() {
    // M 모드면 원인이 진짜 한도다 — 엉뚱하게 모드를 바꾸라고 하면 안 된다
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let error = service.update_config(&changes(json!({"iso_min": 25, "iso_max": 50}))).expect_err("거부"); // 카메라가 가진 것보다 아래
    assert!(!error.0.contains("M 모드") && error.0.contains("한도"), "{error}");
}
