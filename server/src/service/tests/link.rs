//! 서비스 — 카메라 연결 지키기: 연결·사건 처리, PC 우선, 워치독·데몬 되살리기, 값 목록 다시 읽기, 꽂힘.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::ipc_control::Connection;
use crate::service::LIMIT_WARNING;
use crate::service::link::{PLUG_RETRIES, STORAGE_FULL_TEXT};
use crate::watchdog::Health;

fn read_json(path: PathBuf) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).expect("파일")).expect("JSON")
}

#[test]
fn 연결되면_컷_루프를_만들고_값_목록을_덤프한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    assert!(service.controller().is_some());
    let caps = read_json(rig.data().join("capabilities-ILCE-7RM4.json"));
    assert!(!caps["iso"]["values"].as_array().expect("값 목록").is_empty());
}

#[test]
fn 연결되면_카메라가_가진_속성_전부를_남긴다() {
    let rig = Rig::new();
    rig.with_config(base());
    let dump = read_json(rig.data().join("properties-ILCE-7RM4.json"));
    assert_eq!(dump["model"], "ILCE-7RM4");
    assert!(dump["properties"].as_array().expect("속성").iter().any(|p| p["code"] == "0x0102"));
}

fn plain(rig: &Rig) -> (Arc<Service>, Arc<FakeClient>) {
    let client = FakeClient::new(rig.caps.clone(), "connected", 2, "M");
    (rig.bare(client.clone(), None, false), client)
}

#[test]
fn 속성_덤프를_지원_안_하면_그냥_넘어간다() {
    let rig = Rig::new();
    let (service, client) = plain(&rig);
    client.dump_fails.store(true, Ordering::SeqCst);
    service.connect_ipc();
    service.refresh_status().expect("상태");
    assert!(service.controller().is_some()); // 덤프가 없어도 촬영 준비는 끝난다
    assert!(!rig.data().join("properties-ILCE-7RM4.json").exists());
}

#[test]
fn 데몬이_없으면_기다리는_상태를_보여준다() {
    let rig = Rig::new();
    let (service, client) = plain(&rig);
    client.fail_connect.store(true, Ordering::SeqCst);
    assert!(!service.connect_ipc());
    let state = json(service.state(None));
    assert_eq!(state["camera"]["connection"], "daemon_down");
    assert_eq!(state["running"], false);
}

#[test]
fn 연결_직후_상태를_못_읽으면_곧_다시_읽는다() {
    // 실기: connected 사건 직후 get_status가 0x8402로 실패한다 (2026-09-19)
    let rig = Rig::fast();
    let (service, client) = rig.with_config(base());
    let fails = Arc::new(Mutex::new(2));
    let left = fails.clone();
    client.intercept(move |cmd, _| {
        let mut left = left.lock();
        (cmd == "get_status" && *left > 0).then(|| {
            *left -= 1;
            Err(IpcError::Command("get_properties_failed 0x8402".into()))
        })
    });
    service.lock().camera_status.connection = Connection::Connecting;
    service.handle_event(&wire(json!({"event": "connected", "model": "ILCE-7RM4"}))).expect("사건");
    assert_eq!(*fails.lock(), 0);
    assert_eq!(service.connection(), Connection::Connected);
}

#[test]
fn pc_우선이_풀려_있으면_조용히_다시_건다() {
    // USB가 잠깐 끊겼다 붙을 때마다 풀린다 — 다시 걸었으면 경고할 일이 아니다 (2026-10-05 사용자)
    let rig = Rig::new();
    let (service, client) = rig.make(Make { config: Some(base()), priority: 1, ..Default::default() });
    assert_eq!(*client.priority.lock(), 2);
    assert!(!notices(&service).iter().any(|n| n.contains("PC 우선")));
}

#[test]
fn pc_우선을_다시_못_걸면_경고한다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    *client.priority.lock() = 1;
    client.intercept(|cmd, args| {
        (cmd == "set_property" && args["property"] == "priority_key_settings")
            .then(|| Ok(json!({"accepted": false, "verified": false})))
    });
    service.refresh_status().expect("상태");
    assert!(notices(&service).iter().any(|n| n.contains("PC 우선")));
}

fn shooting(rig: &Rig) -> (Arc<Service>, Arc<FakeClient>) {
    let (service, client) = rig.with_config(base());
    ctrl(&service).on_image(&rig.cut(0.0), false);
    service.start_shooting("none", true, 0.0).expect("시작");
    (service, client)
}

#[test]
fn 사진_사건이_컷_루프로_간다() {
    let rig = Rig::new();
    let (service, _) = shooting(&rig);
    let path = rig.cut_exif(0.0, 200.0, 1.0, 8.0);
    service
        .handle_event(&wire(json!({"event": "new_image", "path": path, "first_after_connect": false})))
        .expect("사건");
    assert_eq!(ctrl(&service).cut(), 1);
}

#[test]
fn 끊김_사건은_기록된다() {
    let rig = Rig::new();
    let (service, _) = shooting(&rig);
    service.handle_event(&wire(json!({"event": "disconnected", "sdk_error": "0x8201"}))).expect("사건");
    assert_eq!(service.connection(), Connection::Disconnected);
    assert_eq!(ctrl(&service).warnings().last().expect("경고").kind, Kind::Disconnected);
}

#[test]
fn 워치독_건강검사() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    assert_eq!(service.health(), Health::Ok);
    *client.connection.lock() = "reconnecting".into();
    assert_eq!(service.health(), Health::Reconnecting);
    client.connected.store(false, Ordering::SeqCst);
    client.fail_connect.store(true, Ordering::SeqCst);
    assert_eq!(service.health(), Health::Bad);
}

#[test]
fn 카메라_연결_오류는_사람_말로_바꾼다() {
    // 0x8208은 "다른 프로그램이 잡고 있다"는 뜻이다. 코드만 보여주면 뭘 해야 할지 모른다
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    client.intercept(|cmd, _| {
        (cmd == "reconnect").then(|| Err(IpcError::Command("connect_timeout_or_error 0x8208".into())))
    });
    assert!(service.reconnect().expect_err("실패").0.contains("껐다 켜"));
}

#[test]
fn 한도_경고는_값_목록을_받으면_사라진다() {
    // 연결되는 동안 잠깐 나는 경고다. 붙고 나서도 남아 있으면 고장으로 오해한다 (2026-09-20 실기)
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    {
        let mut state = service.lock();
        state.notices =
            vec![format!("{LIMIT_WARNING}: 한도 안에 카메라가 가진 값이 없다: ['shutter_speed']"), "다른 경고".into()];
        state.capabilities = None;
        state.controller = None;
    }
    service.refresh_status().expect("상태");
    assert!(service.controller().is_some());
    assert_eq!(notices(&service), vec!["다른 경고"]);
}

// --- M2·M3: 워치독과 데몬 되살리기 ---

#[test]
fn 연결_중이면_복구하지_않고_기다린다() {
    // 데몬을 다시 켠 직후 카메라는 10초쯤 connecting이다 — 실패로 보면 USB 리셋까지 간다 (검토 M2)
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    *client.connection.lock() = "connecting".into();
    assert_eq!(service.health(), Health::Reconnecting);
}

#[test]
fn 다른_쪽이_카메라를_찾는_중이면_실패로_안_본다() {
    // [다시 연결]로 찾는 동안 워치독이 실패로 보면 데몬 다시 켜기까지 간다
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    client.searching.store(true, Ordering::SeqCst);
    assert_eq!(service.health(), Health::Reconnecting);
}

#[test]
fn 카메라_프로그램이_답을_안_하면_점검_첫_줄이_할_일을_말한다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    client.intercept(|_, _| Some(Err(IpcError::Timeout("no response in 10s".into()))));
    let first = json(service.run_checks())["items"][0].clone();
    assert_eq!(first["ok"], false);
    assert_eq!(first["detail"], "카메라 프로그램 멈춤, [다시 연결]을 누르세요");
}

#[test]
fn 카메라를_찾는_중이면_점검_첫_줄이_그렇게_말한다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    client.searching.store(true, Ordering::SeqCst);
    let detail = json(service.run_checks())["items"][0]["detail"].as_str().unwrap_or_default().to_string();
    assert!(detail.contains("카메라를 찾는 중"), "{detail}");
}

#[test]
fn 촬영_중이_아니어도_죽은_데몬을_다시_켠다() {
    let rig = Rig::fast();
    let daemon = FakeDaemon::alive();
    let (service, _) = rig.make(Make { config: Some(base()), daemon: Some(daemon.clone()), ..Default::default() });
    daemon.0.lock().alive = false;
    service.background_once().expect("한 바퀴");
    assert_eq!(daemon.0.lock().restarts, 1);
}

#[test]
fn 카메라가_붙었는지_데몬_쪽에_알려_준다() {
    let rig = Rig::new();
    let daemon = FakeDaemon::alive();
    let (service, client) = rig.make(Make { config: Some(base()), daemon: Some(daemon.clone()), ..Default::default() });
    assert!(daemon.camera_connected());
    *client.connection.lock() = "connecting".into();
    service.refresh_status().expect("상태");
    assert!(!daemon.camera_connected());
}

#[test]
fn 데몬이_살아_있으면_그냥_둔다() {
    let rig = Rig::new();
    let daemon = FakeDaemon::alive();
    let (service, _) = rig.make(Make { config: Some(base()), daemon: Some(daemon.clone()), ..Default::default() });
    service.background_once().expect("한 바퀴");
    assert_eq!(daemon.0.lock().restarts, 0);
}

fn disconnected(rig: &Rig) -> (Arc<Service>, Arc<FakeClient>) {
    rig.make(Make { config: Some(base()), connection: "disconnected", ..Default::default() })
}

fn reconnects(client: &FakeClient) -> usize {
    client.commands().iter().filter(|c| *c == "reconnect").count()
}

#[test]
fn 촬영_전_카메라가_없으면_다시_찾는다() {
    // 실기 2026-09-23: 서버를 켠 뒤 꽂은 카메라를 23분 동안 안 잡았다 — 데몬은 켤 때 한 번만 찾는다
    let rig = Rig::new();
    let (service, client) = disconnected(&rig);
    service.background_once().expect("한 바퀴");
    assert!(client.requests.lock().contains(&("reconnect".to_string(), json!({}))));
}

#[test]
fn 카메라가_아직_없으면_조용히_넘어간다() {
    let rig = Rig::new();
    let (service, client) = disconnected(&rig);
    client.intercept(|cmd, _| (cmd == "reconnect").then(|| Err(IpcError::Command("no_camera_found 0x0000".into()))));
    service.background_once().expect("던지면 10초마다 경고를 남긴다");
    assert_eq!(json(service.state(None))["camera"]["connection"], "disconnected");
}

#[test]
fn 카메라가_붙어_있으면_다시_찾지_않는다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    service.background_once().expect("한 바퀴");
    assert_eq!(reconnects(&client), 0);
}

// --- M6: 렌즈나 카메라를 바꾸면 값 목록을 다시 읽는다 ---

fn narrow_lens(client: &FakeClient) {
    let mut caps = client.caps.lock();
    let values: Vec<Value> = caps["f_number"]["values"]
        .as_array()
        .expect("값 목록")
        .iter()
        .filter(|v| v["f"].as_f64().is_some_and(|f| f >= 4.0))
        .cloned()
        .collect();
    caps["f_number"]["values"] = json!(values);
}

#[test]
fn 다시_붙을_때_값_목록을_다시_읽는다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    let before = service.lock().capabilities.clone();
    narrow_lens(&client);
    service.refresh_after_connect().expect("다시 읽기");
    assert_ne!(service.lock().capabilities, before);
    assert!(ctrl(&service).ladders().f_number.iter().all(|r| r.natural >= 4.0));
}

#[test]
fn 값_목록이_그대로면_아무_말도_안_한다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    service.refresh_after_connect().expect("다시 읽기");
    assert_eq!(json(service.state(None))["notices"], json!([]));
}

#[test]
fn 노출만_바뀌고_다시_붙으면_렌즈_교체라고_안_한다() {
    // 값 목록에는 지금 값도 들어 있다 — 밤새 노출이 바뀌면 통째 비교는 늘 다르다 (거짓 경고)
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    ctrl(&service).start(None).expect("시작");
    client.set_current(Param::Iso, 800.0);
    service.refresh_after_connect().expect("다시 읽기");
    assert!(!log_texts(&service).iter().any(|t| t.contains("렌즈")));
    assert!(ctrl(&service).warnings().is_empty());
}

#[test]
fn 렌즈를_바꾸면_경고가_아니라_기록에_남긴다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    ctrl(&service).start(None).expect("시작");
    narrow_lens(&client);
    service.refresh_after_connect().expect("다시 읽기");
    assert!(log_texts(&service).iter().any(|t| t.contains("렌즈")));
    assert!(ctrl(&service).warnings().is_empty());
}

// --- M11: 카메라가 보낸 오류를 기록한다 ---

fn started(rig: &Rig) -> Arc<Service> {
    let (service, _) = rig.with_config(base());
    ctrl(&service).start(None).expect("시작");
    service
}

fn pending(service: &Service) {
    ctrl(service).lock().pending = vec![(Param::Iso, 400.0)];
}

#[test]
fn 카메라_오류를_기록에_남긴다() {
    let rig = Rig::new();
    let service = started(&rig);
    service.handle_event(&wire(json!({"event": "camera_error", "code": "0x8209"}))).expect("사건");
    assert!(log_texts(&service).iter().any(|t| t.contains("0x8209")));
}

#[test]
fn 값을_보내는_중에_온_오류는_안_남긴다() {
    // 값 거부는 set_property 응답으로 이미 기록된다 — 두 줄로 남기면 기록이 두 배가 된다
    let rig = Rig::new();
    let service = started(&rig);
    pending(&service);
    service.handle_event(&wire(json!({"event": "camera_error", "code": "0x8209"}))).expect("사건");
    assert!(!log_texts(&service).iter().any(|t| t.contains("0x8209")));
}

#[test]
fn 컴퓨터_저장공간이_차면_알아볼_말로_남긴다() {
    // SDK 문서: 이 통보는 카메라 카드가 아니라 사진을 받는 컴퓨터 쪽 저장공간이 찼다는 뜻이다
    for event in [json!({"event": "storage_full"}), json!({"event": "camera_error", "code": "0x8109"})] {
        let rig = Rig::new();
        let service = started(&rig);
        pending(&service); // 값을 보내는 중이어도 빠지면 안 된다
        service.handle_event(&wire(event.clone())).expect("사건");
        assert_eq!(log_texts(&service).last().map(String::as_str), Some(STORAGE_FULL_TEXT), "{event}");
    }
}

#[test]
fn 같은_알림은_한_줄만_남긴다() {
    // M 모드가 아니면 30초마다 같은 경고를 다시 낸다 — 줄이 계속 늘었다 (검토 S3)
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    for _ in 0..3 {
        service.note(Kind::Warning, "카메라가 A 모드입니다");
    }
    assert_eq!(notices(&service).iter().filter(|n| *n == "카메라가 A 모드입니다").count(), 1);
}

#[test]
fn 다시_붙으면_연결_끊김_알림을_지운다() {
    let rig = Rig::new();
    let (service, _) = rig.with_config(base());
    service.handle_event(&wire(json!({"event": "disconnected"}))).expect("사건");
    assert!(notices(&service).iter().any(|n| n.contains("연결 끊김")));
    service.handle_event(&wire(json!({"event": "connected"}))).expect("사건");
    assert!(!notices(&service).iter().any(|n| n.contains("연결 끊김")));
}

#[test]
fn 옛_연결의_끊김_통보는_무시한다() {
    // 데몬을 다시 켠 뒤 늦게 도착한 통보가 멀쩡한 상태를 30초 동안 "데몬 멈춤"으로 덮었다 (검토 L12)
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    *client.generation.lock() = 2;
    service.handle_event(&wire(json!({"event": "ipc_closed", "generation": 1}))).expect("사건");
    assert_ne!(json(service.state(None))["camera"]["connection"], "daemon_down");
}

#[test]
fn 지금_연결의_끊김_통보는_반영한다() {
    let rig = Rig::new();
    let (service, client) = rig.with_config(base());
    *client.generation.lock() = 2;
    client.fail_connect.store(true, Ordering::SeqCst); // 다시 붙기도 실패해야 상태가 남는다
    client.connected.store(false, Ordering::SeqCst);
    service.handle_event(&wire(json!({"event": "ipc_closed", "generation": 2}))).expect("사건");
    assert_eq!(json(service.state(None))["camera"]["connection"], "daemon_down");
}

fn check_keys(service: &Service) -> Vec<String> {
    let checks = json(service.run_checks());
    checks["items"].as_array().expect("항목").iter().filter_map(|i| i["key"].as_str().map(str::to_string)).collect()
}

#[test]
fn 카메라가_안_가진_점검_항목은_안_보여준다() {
    let rig = Rig::new();
    let (service, client) = plain(&rig);
    client.unsupported.lock().insert("dro".into());
    service.connect_ipc();
    service.refresh_status().expect("상태");
    let keys = check_keys(&service);
    assert!(!keys.contains(&"dro_off".to_string()));
    assert!(keys.contains(&"mf".to_string()));
}

#[test]
fn 덤프를_못_받으면_점검_항목을_안_숨긴다() {
    let rig = Rig::new();
    let (service, client) = plain(&rig);
    client.dump_fails.store(true, Ordering::SeqCst);
    service.connect_ipc();
    service.refresh_status().expect("상태");
    assert!(check_keys(&service).contains(&"dro_off".to_string()));
}

#[test]
fn 바디가_바뀌면_지원_목록도_다시_읽는다() {
    // 렌즈·기종 교체를 알아채는 곳에서 점검 항목 목록도 같이 갱신해야 한다
    let rig = Rig::new();
    let (service, client) = plain(&rig);
    service.connect_ipc();
    service.refresh_status().expect("상태");
    assert!(service.lock().supported_props.as_ref().is_some_and(|s| s.contains("dro")));
    client.unsupported.lock().insert("dro".into());
    {
        let mut caps = client.caps.lock();
        let mut values = caps["iso"]["values"].as_array().expect("값 목록").clone();
        values.pop(); // 값 목록이 달라졌다
        caps["iso"]["values"] = json!(values);
    }
    service.recheck_capabilities().expect("다시 읽기");
    assert!(service.lock().supported_props.as_ref().is_some_and(|s| !s.contains("dro")));
}

#[test]
fn 감시_루프는_뜻밖의_오류에도_죽지_않는다() {
    // 2차 시뮬레이션 P4: 한 바퀴가 실패하면 스레드가 죽어 그 뒤로 아무도 안 지켜봤다
    let rig = Rig::fast();
    let (service, client) = rig.with_config(base());
    let rounds = Arc::new(Mutex::new(0));
    let (count, stopper) = (rounds.clone(), service.clone());
    client.intercept(move |cmd, _| {
        if cmd != "get_status" {
            return None;
        }
        let mut count = count.lock();
        *count += 1;
        if *count == 1 {
            panic!("daemon binary missing");
        }
        stopper.stop.set();
        Some(Err(IpcError::Closed("끝".into())))
    });
    service.background();
    assert_eq!(*rounds.lock(), 2);
}

// --- 꽂히면 바로 다시 붙기 ---

#[test]
fn 끊긴_뒤_카메라가_꽂히면_바로_다시_붙인다() {
    let rig = Rig::fast();
    let (service, client) = disconnected(&rig);
    client.requests.lock().clear();
    service.on_camera_plugged();
    assert!(client.requests.lock().contains(&("reconnect".to_string(), json!({}))));
}

#[test]
fn 연결돼_있거나_sdk가_붙이는_중이면_꽂혀도_안_건드린다() {
    for connection in ["connected", "reconnecting"] {
        let rig = Rig::fast();
        let (service, client) = rig.make(Make { config: Some(base()), connection, ..Default::default() });
        client.requests.lock().clear();
        service.on_camera_plugged();
        assert_eq!(reconnects(&client), 0, "{connection}");
    }
}

#[test]
fn 꽂힌_직후_못_붙으면_몇_번_더_해_본다() {
    let rig = Rig::fast();
    let (service, client) = disconnected(&rig);
    let tries = Arc::new(Mutex::new(Vec::new()));
    let sink = tries.clone();
    client.intercept(move |cmd, _| {
        sink.lock().push(cmd.to_string());
        Some(Err(IpcError::Command("no_camera_found 0x0000".into())))
    });
    service.on_camera_plugged(); // 던지면 꽂힘 감시가 죽는다
    assert_eq!(*tries.lock(), vec!["reconnect".to_string(); PLUG_RETRIES]);
}

#[test]
fn 워치독이_고치는_중에_꽂히면_끝날_때까지_기다렸다가_다시_본다() {
    // 워치독의 USB 리셋도 꽂힘 신호를 낸다 — 같이 reconnect하면 워치독이 붙인 연결을 끊는다
    let rig = Rig::fast();
    let (service, client) = disconnected(&rig);
    client.requests.lock().clear();
    let guard = service.recover_lock.lock();
    let plugged = service.clone();
    let plug = std::thread::spawn(move || plugged.on_camera_plugged());
    std::thread::sleep(Duration::from_millis(200));
    assert!(!plug.is_finished()); // 워치독이 끝나기를 기다린다
    service.lock().camera_status.connection = Connection::Connected;
    drop(guard);
    plug.join().expect("꽂힘 처리");
    assert_eq!(reconnects(&client), 0);
}

#[test]
fn 다시_붙으면_릴리즈_컷_세기를_맞추게_한다() {
    let rig = Rig::new();
    let (service, _) = shooting(&rig);
    let ctrl = ctrl(&service);
    for name in ["reconnected", "connected"] {
        ctrl.lock().count_gap_next = false;
        service.handle_event(&wire(json!({"event": name}))).expect("사건");
        assert!(ctrl.lock().count_gap_next, "{name}"); // 릴리즈 촬영이면 다음 사진 때 못 받은 컷을 센다
    }
}
