//! 서비스 — 상태·설정·점검·사진, 전원·프로그램 끄기, 잠자기 막기.

use std::sync::Arc;

use super::*;
use crate::controller::Controller;
use crate::controller::tests::FakeCamera;
use crate::exposure_table::tests::caps_of;

#[test]
fn 틀린_설정은_거부하고_저장하지_않는다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    assert!(service.update_config(&changes(json!({"sensitivity": "extreme"}))).is_err());
    assert!(service.update_config(&changes(json!({"iso_min": 200000, "iso_max": 300000}))).is_err()); // 카메라에 없는 범위
    assert_eq!(service.config(), base());
}

#[test]
fn 맞는_설정은_저장하고_컷_루프에_반영한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    service.update_config(&changes(json!({"sensitivity": "low", "iso_max": 3200}))).expect("설정");
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(rig.data().join("config.json")).expect("파일")).expect("JSON");
    assert_eq!(saved["sensitivity"], "low");
    assert_eq!(ctrl(&service).ladders().iso.last().expect("칸").natural, 3200.0);
}

#[test]
fn 사진은_목록에_있는_이름만_준다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    rig.cut(0.0);
    assert!(service.image_path("CAM00001.JPG").expect("사진").exists());
    assert!(service.image_path("../data/config.json").is_err());
}

#[test]
fn 점검은_항목을_준다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let result = json(service.run_checks());
    let keys: Vec<&str> = result["items"].as_array().expect("항목").iter().filter_map(|i| i["key"].as_str()).collect();
    for key in ["connection", "priority_key", "card", "interval", "day_end"] {
        assert!(keys.contains(&key), "{key}");
    }
}

#[test]
fn 상태에_컨트롤러와_판정과_경고가_실린다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let state = json(service.state(None));
    assert!(state["system"].get("temp_c").is_some() && state["system"]["disk_free_bytes"].as_u64() > Some(0));
    assert_eq!(state["verdict"]["level"], "idle");
    assert_eq!(state["warnings"], json!([]));
}

#[test]
fn 카메라가_없어도_컨트롤러_상태와_판정은_준다() {
    let rig = Rig::new();
    let client = FakeClient::new(rig.caps.clone(), "connected", 2, "M");
    client.fail_connect.store(true, Ordering::SeqCst);
    let service = rig.bare(client, None, false);
    service.connect_ipc();
    let state = json(service.state(None));
    assert!(state["system"].get("disk_free_bytes").is_some());
    assert_eq!(state["verdict"]["level"], "idle");
}

fn pi(rig: &Rig, yes: bool) {
    rig.machine.pi.store(yes, Ordering::SeqCst);
}

#[test]
fn 컨트롤러_끄기는_라즈베리파이에서만() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    pi(&rig, false);
    assert!(service.power("shutdown").expect_err("거부").0.contains("라즈베리파이에서만"));
}

#[test]
fn 촬영_중이면_컨트롤러_끄기를_거부한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    ctrl(&service).on_image(&rig.cut(0.0), false);
    service.start_shooting("none", true, 0.0).expect("시작");
    pi(&rig, true);
    assert!(service.power("shutdown").expect_err("거부").0.contains("촬영을 멈추"));
}

/// 명령이 code로 끝나고 stderr를 남기게 한다. 부른 명령은 rig.machine.runs에 모인다.
fn fake_run(rig: &Rig, code: i32, stderr: &str) -> Arc<FakeMachine> {
    *rig.machine.exit_code.lock() = code;
    *rig.machine.stderr.lock() = stderr.into();
    rig.machine.clone()
}

#[test]
fn 끄기_다시켜기_명령을_부른다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    pi(&rig, true);
    let calls = fake_run(&rig, 0, "");
    service.power("shutdown").expect("끄기");
    service.power("reboot").expect("다시 켜기");
    let want: Vec<Vec<&str>> =
        vec![vec!["sudo", "-n", "shutdown", "-h", "now"], vec!["sudo", "-n", "shutdown", "-r", "now"]];
    assert_eq!(*calls.runs.lock(), want);
}

#[test]
fn 끄기_허락이_없으면_알려준다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    pi(&rig, true);
    fake_run(&rig, 1, "sudo: a password is required");
    assert!(service.power("shutdown").expect_err("거부").0.contains("허락 설정"));
}

#[test]
fn 모르는_전원_명령은_거부한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    assert!(service.power("format").is_err());
}

fn quit_calls(service: &Service) -> Arc<Mutex<u32>> {
    let calls = Arc::new(Mutex::new(0));
    let sink = calls.clone();
    service.set_on_quit(Box::new(move || *sink.lock() += 1));
    calls
}

#[test]
fn 내_컴퓨터에서는_프로그램을_끈다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    service.lock().desktop = true;
    let calls = quit_calls(&service);
    service.quit().expect("끄기");
    assert_eq!(*calls.lock(), 1);
}

#[test]
fn 전용_기계에서는_프로그램_끄기를_거절한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let calls = quit_calls(&service);
    assert!(service.quit().expect_err("거절").0.contains("내 컴퓨터에서만"));
    assert_eq!(*calls.lock(), 0);
}

#[test]
fn 촬영_중이면_프로그램_끄기를_거부한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    service.lock().desktop = true;
    let calls = quit_calls(&service);
    ctrl(&service).on_image(&rig.cut(0.0), false);
    service.start_shooting("none", true, 0.0).expect("시작");
    assert!(service.quit().expect_err("거부").0.contains("촬영을 멈추"));
    assert_eq!(*calls.lock(), 0);
}

// --- N1: 노트북은 찍는 동안 잠들지 않는다 ---

#[test]
fn 내_컴퓨터에서는_찍는_동안만_잠들지_않게_한다() {
    let rig = Rig::new();
    let awake = FakeAwake::default();
    let (service, _) = rig.make(Make { config: Some(base()), awake: Some(awake.0.clone()), ..Default::default() });
    ctrl(&service).on_image(&rig.cut(0.0), false);
    assert!(!awake.held());
    service.start_shooting("none", false, 0.0).expect("시작");
    assert!(awake.held());
    service.stop_shooting().expect("멈춤");
    assert!(!awake.held());
}

#[test]
fn 다시_켜져_이어_찍어도_잠들지_않게_한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    ctrl(&service).start(None).expect("시작");
    let awake = FakeAwake::default();
    rig.make(Make { config: Some(base()), awake: Some(awake.0.clone()), ..Default::default() });
    assert!(awake.held());
}

#[test]
fn 컨트롤러에서는_잠자기를_건드리지_않는다() {
    let rig = Rig::new();
    let client = FakeClient::new(rig.caps.clone(), "connected", 2, "M");
    assert!(rig.bare(client.clone(), None, false).awake.lock().is_none());
    assert!(rig.bare(client, None, true).awake.lock().is_some());
}

#[test]
fn 촬영_중에는_테스트_촬영과_다시_연결을_막는다() {
    // 2차 시뮬레이션 C4: 둘 다 데몬 통로를 잡아 셔터 차례를 민다. 끊기면 워치독이 알아서 다시 붙인다
    for action in ["test_capture", "reconnect"] {
        let rig = Rig::new();
        let (service, client) = rig.with_config(base());
        service.start_shooting("none", false, 0.0).expect("시작");
        let sent = client.requests.lock().len();
        let result = if action == "test_capture" { service.test_capture() } else { service.reconnect() };
        assert!(result.expect_err("거부").0.contains("촬영 중"), "{action}");
        let later = client.commands()[sent..].to_vec();
        assert!(!later.iter().any(|c| c == "capture" || c == "reconnect"), "{action}");
    }
}

// --- 폰 데이터: 그래프·기록은 바뀔 때만 보낸다 ---

#[test]
fn 같은_판이면_그래프와_기록을_빼고_보낸다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    ctrl(&service).start(Some(0.0)).expect("시작");
    ctrl(&service).on_image(&rig.cut(0.0), false);
    let full = json(service.state(None));
    assert!(!full["graph"].as_array().expect("그래프").is_empty() && !full["log"].as_array().expect("기록").is_empty());
    let light = json(service.state(full["history"].as_str()));
    for key in ["graph", "log", "warnings"] {
        assert!(light.get(key).is_none(), "{key}");
    }
    assert_eq!(light["cut"], full["cut"]);
    assert_eq!(light["verdict"], full["verdict"]);
}

#[test]
fn 컷이_오거나_기록이_생기면_판이_바뀐다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    let ctrl = ctrl(&service);
    ctrl.start(Some(0.0)).expect("시작");
    let first = json(service.state(None))["history"].clone();
    assert_eq!(json(service.state(None))["history"], first); // 아무 일도 없으면 그대로
    ctrl.on_image(&rig.cut(0.0), false);
    let after_cut = json(service.state(None))["history"].clone();
    assert_ne!(after_cut, first);
    ctrl.note(Kind::Warning, "카메라 연결 끊김");
    assert_ne!(json(service.state(None))["history"], after_cut);
    assert!(json(service.state(first.as_str())).get("graph").is_some()); // 옛 판을 가졌으면 통째로
}

#[test]
fn 컨트롤러가_새로_만들어지면_판_번호가_안_겹친다() {
    // 서비스가 다시 켜지면 번호를 0부터 다시 센다 — 화면이 가진 옛 판과 같은 번호로 보이면 안 된다
    let rig = Rig::new();
    let make = |dir: &str| {
        Controller::new(base(), &caps_of(&rig.caps), Arc::new(FakeCamera::default()), &rig.dir.path().join(dir))
            .expect("컨트롤러")
    };
    let (a, b) = (make("a"), make("b"));
    let (a, b) = (a.lock(), b.lock());
    assert_eq!(a.history_rev, b.history_rev);
    assert_ne!(a.history_tag(), b.history_tag());
}
