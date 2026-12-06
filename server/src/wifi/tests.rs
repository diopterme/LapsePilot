use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Map, Value, json};

use super::commands::{cmd_ap, cmd_connect, cmd_order, cmd_retry, cmd_save, watch};
use super::nmcli::{Kind, active, saved_list, scan};
use super::state::{Mode, State, apply, boot_plan, decide, read};
use super::*;

const HOME: &str = "11111111-1111-1111-1111-111111111111";
const OFFICE: &str = "22222222-2222-2222-2222-222222222222";
const NEW: &str = "33333333-3333-3333-3333-333333333333";
const AP_UP: [&str; 3] = ["up", "id", "lapsepilot-ap"];

enum UpFails {
    Never,
    All,
    Only(&'static [&'static str]),
}

/// nmcli 흉내. 목록 와이파이 둘(집 · 사무실) + 쏘기 연결.
struct Fake {
    calls: Vec<Vec<String>>,
    systemctl: Vec<Vec<String>>,
    up_fails: UpFails,
    profiles: Vec<(&'static str, (&'static str, &'static str, i64))>,
    active_rows: String,
    broken: bool,
    has_ap: bool,
}

#[derive(Clone)]
struct FakeNmcli(Arc<Mutex<Fake>>);

impl FakeNmcli {
    fn new(up_fails: UpFails) -> Self {
        FakeNmcli(Arc::new(Mutex::new(Fake {
            calls: Vec::new(),
            systemctl: Vec::new(),
            up_fails,
            profiles: vec![(HOME, ("home", "집_5G", 2)), (OFFICE, ("office", "Office", 1))],
            active_rows: String::new(),
            broken: false,
            has_ap: true,
        })))
    }

    fn nm(&self) -> Nm {
        let fake = self.clone();
        Nm::with_run(Box::new(move |cmd, _, _| fake.0.lock().respond(cmd)))
    }

    fn calls(&self) -> Vec<Vec<String>> {
        self.0.lock().calls.clone()
    }
}

fn ok_output(code: i32, stdout: &str) -> Output {
    Output { code, stdout: stdout.into(), stderr: if code != 0 { "실패".into() } else { String::new() } }
}

impl Fake {
    fn respond(&mut self, cmd: &[String]) -> std::io::Result<Output> {
        if cmd[0] == "systemctl" {
            self.systemctl.push(cmd.to_vec());
            return Ok(ok_output(0, ""));
        }
        self.calls.push(cmd[1..].to_vec());
        if self.broken {
            return Err(std::io::Error::other("nmcli 없음"));
        }
        let args: Vec<&str> = cmd[1..].iter().map(String::as_str).collect();
        let has = |word: &str| args.contains(&word);
        let (out, code) = if has("--active") {
            (self.active_rows.clone(), 0)
        } else if args.last() == Some(&"device") && has("DEVICE,TYPE") {
            ("eth0:ethernet\nwlan0:wifi\n".into(), 0)
        } else if args.starts_with(&["-t", "-f", "NAME,UUID,TYPE,AUTOCONNECT,AUTOCONNECT-PRIORITY", "connection"]) {
            let mut rows: Vec<String> =
                self.profiles.iter().map(|(u, (n, _, p))| format!("{n}:{u}:802-11-wireless:yes:{p}")).collect();
            rows.push(format!("lapsepilot-ap:{}:802-11-wireless:no:0", "4".repeat(36)));
            (rows.join("\n") + "\n", 0)
        } else if args.ends_with(&["id", "lapsepilot-ap"]) && has("show") && !self.has_ap {
            (String::new(), 10)
        } else if args.starts_with(&["-g", "802-11-wireless.ssid,802-11-wireless.mode"]) {
            let (_, (_, ssid, _)) = self.profiles.iter().find(|(u, _)| Some(u) == args.last()).expect("있는 uuid");
            (format!("{}\ninfrastructure\n", ssid.replace(':', "\\:")), 0)
        } else if has("wifi") && has("list") {
            ("집_5G:80:WPA2\nOffice:40:WPA2\nOffice:60:WPA2\n:30:WPA2\nCafe\\:Free:20:\n".into(), 0)
        } else if has("add") {
            self.profiles.push((NEW, ("Cafe", "Cafe", 0)));
            (format!("Connection 'Cafe' ({NEW}) successfully added.\n"), 0)
        } else if has("up") && has("uuid") && self.up_fails(args.last().copied().unwrap_or("")) {
            (String::new(), 4)
        } else {
            (String::new(), 0)
        };
        Ok(ok_output(code, &out))
    }

    fn up_fails(&self, uuid: &str) -> bool {
        match self.up_fails {
            UpFails::Never => false,
            UpFails::All => true,
            UpFails::Only(uuids) => uuids.contains(&uuid),
        }
    }
}

fn body(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => panic!("객체가 아니다"),
    }
}

fn ends(call: &[String], tail: &[&str]) -> bool {
    call.len() >= tail.len() && call[call.len() - tail.len()..].iter().zip(tail).all(|(a, b)| a == b)
}

fn priorities(calls: &[Vec<String>]) -> Vec<(String, String)> {
    calls
        .iter()
        .filter(|c| c.iter().any(|a| a == "connection.autoconnect-priority"))
        .map(|c| (c[3].clone(), c[5].clone()))
        .collect()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn state_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("s.json")
}

fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir().expect("임시 폴더")
}

#[test]
fn terse_칸_나누기는_이스케이프를_푼다() {
    assert_eq!(split_terse(r"Cafe\:Free:20:WPA2"), ["Cafe:Free", "20", "WPA2"]);
    assert_eq!(split_terse(r"a\\b:c"), ["a\\b", "c"]);
    assert_eq!(split_terse("x::"), ["x", "", ""]);
}

#[test]
fn 주변_찾기는_같은_이름을_센_것_하나로_숨은_이름은_뺀다() {
    let found = scan(&FakeNmcli::new(UpFails::Never).nm()).expect("찾기");
    let got: Vec<(&str, i64)> = found.iter().map(|x| (x.ssid.as_str(), x.signal)).collect();
    assert_eq!(got, [("집_5G", 80), ("Office", 60), ("Cafe:Free", 20)]);
    assert!(!found.last().expect("하나는").secure);
}

// --- 판단

#[test]
fn 붙어_있으면_아무것도_안_한다() {
    let (state, turn_ap) = decide(State { fallback_at: Some(5.0), ..State::default() }, Some(Kind::Client), 100.0);
    assert!(!turn_ap && state.fallback_at.is_none());
}

#[test]
fn 끊기면_5분_기다렸다가_자체_와이파이() {
    let (state, turn_ap) = decide(State::default(), None, 100.0);
    assert!(!turn_ap && state.fallback_at == Some(100.0 + LOST_S));
    let (state, turn_ap) = decide(state, None, 100.0 + LOST_S - 1.0);
    assert!(!turn_ap);
    let (state, turn_ap) = decide(state, None, 100.0 + LOST_S);
    assert!(turn_ap && state.fallback_at.is_none());
}

#[test]
fn _5분_안에_다시_붙으면_그대로() {
    let (state, _) = decide(State::default(), None, 100.0);
    let (state, turn_ap) = decide(state, Some(Kind::Client), 200.0);
    assert!(!turn_ap && state.fallback_at.is_none());
}

#[test]
fn 자체_와이파이로_넘어간_뒤엔_그대로_둔다() {
    let state = State { fallback_at: Some(1.0), pending_until: Some(1.0), ..State::default() };
    assert_eq!(decide(state, Some(Kind::Ap), 999.0), (State::default(), false));
}

#[test]
fn 바꾼_뒤_폰이_5분_안에_안_오면_자체_와이파이() {
    let (state, turn_ap) = decide(State { pending_until: Some(500.0), ..State::default() }, Some(Kind::Client), 499.0);
    assert!(!turn_ap && state.pending_until == Some(500.0));
    let (state, turn_ap) = decide(state, Some(Kind::Client), 500.0);
    assert!(turn_ap && state.pending_until.is_none());
}

#[test]
fn 늘_자체_와이파이_방식이면_꺼져_있을_때_바로_켠다() {
    assert!(decide(State { mode: Mode::Ap, ..State::default() }, None, 1.0).1);
}

#[test]
fn 켜질_때_목록_와이파이가_하나도_없으면_바로_자체_와이파이() {
    assert!(boot_plan(State::default(), None, false, 0.0).1);
}

#[test]
fn 켜질_때_목록_와이파이가_보이면_잠깐_기다린다() {
    let (state, turn_ap) = boot_plan(State::default(), None, true, 10.0);
    assert!(!turn_ap && state.fallback_at == Some(10.0 + BOOT_WAIT_S));
}

#[test]
fn 켜질_때_이미_붙어_있으면_그대로() {
    let state = State { pending_until: Some(3.0), ..State::default() };
    assert_eq!(boot_plan(state, Some(Kind::Client), true, 0.0), (State::default(), false));
}

#[test]
fn 켜질_때_늘_자체_방식이면_자체_와이파이() {
    let ap = State { mode: Mode::Ap, ..State::default() };
    assert!(boot_plan(ap, Some(Kind::Client), true, 0.0).1);
    assert!(!boot_plan(ap, Some(Kind::Ap), true, 0.0).1);
}

// --- 명령 (root 쪽)

#[test]
fn 새_와이파이는_목록_맨_뒤_순위로_들어간다() {
    let dir = tempdir();
    let fake = FakeNmcli::new(UpFails::Never);
    let out = cmd_save(&fake.nm(), &body(json!({"ssid": "Cafe", "psk": "12345678"})), &state_path(&dir));
    assert_eq!(out, Ok(json!({"ok": true, "uuid": NEW})));
    let calls = fake.calls();
    assert_eq!(priorities(&calls), pairs(&[(HOME, "3"), (OFFICE, "2"), (NEW, "1")]));
    let add = calls.iter().find(|c| c.iter().any(|a| a == "add")).expect("add");
    assert!(add.iter().any(|a| a == "12345678") && add.iter().any(|a| a == "wlan0"));
}

#[test]
fn 잘못된_이름_비밀번호는_막는다() {
    let dir = tempdir();
    // 경계 경우: 바이트 수(한글 11자 = 33바이트), 긴 비밀번호, 빈칸 이름, 글자 아닌 비밀번호, DEL
    let cases = [
        json!({"ssid": ""}),
        json!({"ssid": "x".repeat(33)}),
        json!({"ssid": "a", "psk": "short"}),
        json!({"ssid": 3}),
        json!({"ssid": "가".repeat(11)}),
        json!({"ssid": "a", "psk": "x".repeat(64)}),
        json!({"ssid": "   "}),
        json!({"ssid": "a", "psk": 12345678}),
        json!({"ssid": "a", "psk": "1234567\u{7f}"}),
    ];
    for case in cases {
        let result = cmd_save(&FakeNmcli::new(UpFails::Never).nm(), &body(case.clone()), &state_path(&dir));
        assert!(result.is_err(), "{case}");
    }
}

#[test]
fn 순서_바꾸기는_목록과_같아야_한다() {
    let dir = tempdir();
    let fake = FakeNmcli::new(UpFails::Never);
    cmd_order(&fake.nm(), &body(json!({"uuids": [OFFICE, HOME]})), &state_path(&dir)).expect("순서");
    assert_eq!(priorities(&fake.calls()), pairs(&[(OFFICE, "2"), (HOME, "1")]));
    assert!(cmd_order(&fake.nm(), &body(json!({"uuids": [OFFICE]})), &state_path(&dir)).is_err());
}

#[test]
fn 바꾸다_못_붙으면_바로_자체_와이파이() {
    let dir = tempdir();
    let fake = FakeNmcli::new(UpFails::All);
    let out = cmd_connect(&fake.nm(), &body(json!({"uuid": OFFICE})), &state_path(&dir)).expect("결과");
    assert_eq!(out["ok"], false);
    assert!(out["error"].as_str().expect("까닭").contains("Office"));
    assert!(ends(fake.calls().last().expect("부름"), &AP_UP));
    assert_eq!(read(&state_path(&dir)).pending_until, None);
}

#[test]
fn 바꾸어_붙으면_폰_확인을_기다린다() {
    let dir = tempdir();
    let out = cmd_connect(&FakeNmcli::new(UpFails::Never).nm(), &body(json!({"uuid": OFFICE})), &state_path(&dir));
    assert_eq!(out, Ok(json!({"ok": true})));
    assert!(read(&state_path(&dir)).pending_until.is_some_and(|p| p > 0.0));
    assert_eq!(CONFIRM_S, 300.0);
}

#[test]
fn 목록에_없는_번호로는_못_바꾼다() {
    let dir = tempdir();
    for uuid in [json!("../etc"), json!(NEW), json!(3), json!(format!("{HOME}\n"))] {
        let result = cmd_connect(&FakeNmcli::new(UpFails::Never).nm(), &body(json!({"uuid": uuid})), &state_path(&dir));
        assert!(result.is_err(), "{uuid}");
    }
}

#[test]
fn 감시는_켜질_때_목록이_안_보이면_자체_와이파이를_켠다() {
    let dir = tempdir();
    let fake = FakeNmcli::new(UpFails::Never);
    fake.0.lock().profiles.clear(); // 목록이 비었다
    watch(&fake.nm(), &state_path(&dir), &|| 0.0, &|_| {}, Some(0));
    assert!(ends(fake.calls().last().expect("부름"), &AP_UP));
}

// --- 웹 서버 쪽

type Calls = Arc<Mutex<Vec<(Vec<String>, Option<String>)>>>;

/// 차례로 돌려준다. 마지막 것은 계속.
fn run_sequence(outputs: Vec<Output>) -> (Run, Calls) {
    let calls: Calls = Arc::default();
    let queue = Mutex::new(VecDeque::from(outputs));
    let seen = Arc::clone(&calls);
    let run: Run = Box::new(move |cmd, input, _| {
        seen.lock().push((cmd.to_vec(), input.map(str::to_owned)));
        let mut queue = queue.lock();
        Ok(if queue.len() > 1 { queue.pop_front() } else { queue.front().cloned() }.expect("결과"))
    });
    (run, calls)
}

fn run_returning(stdout: &str, code: i32, stderr: &str) -> (Run, Calls) {
    run_sequence(vec![Output { code, stdout: stdout.into(), stderr: stderr.into() }])
}

fn now_spawn() -> remote::Spawn {
    Box::new(|job| job())
}

fn remote_with(run: Run, spawn: remote::Spawn) -> WifiRemote {
    WifiRemote::with(PathBuf::from("/opt/lapsepilot/deploy/wifi.sh"), run, spawn)
}

fn last_cmd(calls: &Calls) -> String {
    calls.lock().last().expect("부름").0.last().expect("명령").clone()
}

#[test]
fn 원격은_여러_핸들러가_같이_쓴다() {
    fn shared<T: Send + Sync>() {}
    shared::<WifiRemote>();
}

#[test]
fn 원격_부르기는_sudo로_비밀번호는_stdin으로() {
    let (run, calls) = run_returning("{\"ok\": true}\n", 0, "");
    remote_with(run, now_spawn()).call("save", Some(&body(json!({"ssid": "a", "psk": "12345678"})))).expect("부름");
    let (cmd, stdin) = calls.lock()[0].clone();
    assert_eq!(&cmd[..2], ["sudo", "-n"]);
    assert_eq!(cmd.last().map(String::as_str), Some("save"));
    assert!(!cmd.iter().any(|a| a.contains("12345678")));
    let stdin: Value = serde_json::from_str(&stdin.expect("stdin")).expect("JSON");
    assert_eq!(stdin["psk"], "12345678");
}

#[test]
fn 허락이_없는_기계면_알아듣게_말한다() {
    let (run, _) = run_returning("", 1, "sudo: a password is required");
    let error = remote_with(run, now_spawn()).call("status", None).expect_err("실패");
    assert!(error.0.contains("와이파이를 못 바꿉니다"));
}

#[test]
fn 바꾸기에_성공하면_밖에서_온_요청을_확인으로_친다() {
    let (run, calls) = run_returning("{\"ok\": true}\n", 0, "");
    let remote = remote_with(run, now_spawn());
    remote.start("connect", Some(body(json!({"uuid": OFFICE})))).expect("시작");
    assert!(remote.awaiting() && remote.busy().is_empty());
    remote.seen(Some("127.0.0.1")); // 컨트롤러에 붙은 화면은 폰이 아니다
    assert!(remote.awaiting());
    remote.seen(Some("192.168.0.23"));
    assert!(!remote.awaiting());
    assert_eq!(last_cmd(&calls), "confirm");
}

#[test]
fn 바꾸기에_실패하면_확인을_안_기다리고_까닭을_남긴다() {
    let (run, _) =
        run_returning("{\"ok\": false, \"error\": \"Office에 못 붙어 자체 와이파이로 돌아왔습니다\"}\n", 0, "");
    let remote = remote_with(run, now_spawn());
    remote.start("connect", Some(body(json!({"uuid": OFFICE})))).expect("시작");
    assert!(!remote.awaiting() && remote.last_error().contains("Office"));
}

#[test]
fn 바꾸는_중에는_또_못_바꾼다() {
    let remote = remote_with(run_returning("{}", 0, "").0, Box::new(|_| {})); // 끝나지 않은 채로
    remote.start("retry", None).expect("시작");
    assert!(remote.start("connect", Some(body(json!({"uuid": OFFICE})))).is_err());
}

#[test]
fn 붙는_중은_붙은_것으로_안_친다() {
    let fake = FakeNmcli::new(UpFails::Never);
    fake.0.lock().active_rows = format!("home:{HOME}:wlan0:activating\n");
    assert_eq!(active(&fake.nm(), "wlan0"), Ok((None, String::new())));
    fake.0.lock().active_rows = format!("home:{HOME}:wlan0:activated\n");
    assert_eq!(active(&fake.nm(), "wlan0"), Ok((Some(Kind::Client), HOME.to_owned())));
    fake.0.lock().active_rows = format!("lapsepilot-ap:{}:wlan0:activating\n", "4".repeat(36));
    assert_eq!(active(&fake.nm(), "wlan0").expect("결과").0, Some(Kind::Ap));
}

#[test]
fn 목록의_이름도_이스케이프를_푼다() {
    let fake = FakeNmcli::new(UpFails::Never);
    fake.0.lock().profiles = vec![(HOME, ("cafe", "Cafe:Free", 1))];
    assert_eq!(saved_list(&fake.nm()).expect("목록")[0].ssid, "Cafe:Free");
}

#[test]
fn 목록을_깨뜨리거나_헷갈리게_하는_이름은_막는다() {
    let dir = tempdir();
    for ssid in ["a\nb", "-x", "lapsepilot-ap"] {
        let result = cmd_save(&FakeNmcli::new(UpFails::Never).nm(), &body(json!({"ssid": ssid})), &state_path(&dir));
        assert!(result.is_err(), "{ssid:?}");
    }
}

#[test]
fn 감시는_시작이_실패해도_자체_와이파이를_켜_본다() {
    let dir = tempdir();
    let fake = FakeNmcli::new(UpFails::Never);
    fake.0.lock().broken = true;
    watch(&fake.nm(), &state_path(&dir), &|| 0.0, &|_| {}, Some(2)); // 안 죽는다
    assert!(fake.calls().iter().any(|c| ends(c, &AP_UP)));
}

#[test]
fn 상태_파일을_못_써도_판단은_한다() {
    let dir = tempdir();
    let blocked = dir.path().join("file");
    std::fs::write(&blocked, "").expect("쓰기");
    let path = blocked.join("s.json");
    assert!(!apply(&path, |state| decide(state, None, 0.0)));
    assert!(apply(&path, |state| decide(State { fallback_at: Some(0.0), ..state }, None, 1.0)));
}

#[test]
fn 확정_부르기가_실패하면_다음_요청에_다시() {
    let (run, _) = run_sequence(vec![ok_output(0, "{\"ok\": true}\n"), Output { code: 1, ..Output::default() }]);
    let remote = remote_with(run, now_spawn());
    remote.start("connect", Some(body(json!({"uuid": OFFICE})))).expect("시작");
    assert!(remote.awaiting());
    remote.seen(Some("192.168.0.23"));
    assert!(remote.awaiting());
}

#[test]
fn 다시_찾기는_보이는_목록_와이파이에_순서대로_직접_붙는다() {
    let dir = tempdir();
    let fake = FakeNmcli::new(UpFails::Only(&[HOME])); // 1순위는 비번이 바뀌었다
    let out = cmd_retry(&fake.nm(), &Map::new(), &state_path(&dir));
    assert_eq!(out, Ok(json!({"ok": true, "ssid": "Office"})));
    let ups: Vec<String> = fake
        .calls()
        .into_iter()
        .filter(|c| c.iter().any(|a| a == "up"))
        .map(|c| c.last().expect("끝").clone())
        .collect();
    assert_eq!(ups, [HOME, OFFICE]);
}

#[test]
fn 다시_찾기에서_다_못_붙으면_도로_자체_와이파이() {
    let dir = tempdir();
    let fake = FakeNmcli::new(UpFails::All);
    let out = cmd_retry(&fake.nm(), &Map::new(), &state_path(&dir)).expect("결과");
    assert_eq!(out["ok"], false);
    assert!(ends(fake.calls().last().expect("부름"), &AP_UP));
}

#[test]
fn 자체_와이파이가_없으면_만들고_감시를_켠다() {
    let dir = tempdir();
    let fake = FakeNmcli::new(UpFails::Never);
    fake.0.lock().has_ap = false;
    let path = state_path(&dir);
    assert!(cmd_ap(&fake.nm(), &body(json!({"ssid": "LapsePilot"})), &path).is_err()); // 처음엔 비밀번호가 꼭
    let out = cmd_ap(&fake.nm(), &body(json!({"ssid": "LapsePilot", "psk": "12345678"})), &path).expect("만듦");
    assert_eq!(out["created"], true);
    let calls = fake.calls();
    let add = calls.iter().find(|c| c.iter().any(|a| a == "add")).expect("add");
    let after = |key: &str| add[add.iter().position(|a| a == key).expect(key) + 1].clone();
    assert_eq!(after("con-name"), "lapsepilot-ap");
    assert!(add.iter().any(|a| a == "ap") && add.iter().any(|a| a == "12345678"));
    assert_eq!(after("connection.autoconnect"), "no");
    assert_eq!(fake.0.lock().systemctl, [["systemctl", "enable", WATCH_UNIT]]);
}

#[test]
fn 자체_와이파이가_있으면_이름만_또는_비밀번호까지_바꾼다() {
    let dir = tempdir();
    let path = state_path(&dir);
    let fake = FakeNmcli::new(UpFails::Never);
    let out = cmd_ap(&fake.nm(), &body(json!({"ssid": "새이름", "psk": ""})), &path).expect("바꿈");
    assert_eq!(out["created"], false);
    let calls = fake.calls();
    assert_eq!(
        calls.last().expect("부름"),
        &["connection", "modify", "id", "lapsepilot-ap", "802-11-wireless.ssid", "새이름"]
    );
    cmd_ap(&fake.nm(), &body(json!({"ssid": "새이름", "psk": "abcdefgh"})), &path).expect("바꿈");
    assert_eq!(fake.calls().last().expect("부름").last().map(String::as_str), Some("abcdefgh"));
    for bad in [json!({"ssid": "a\nb", "psk": "12345678"}), json!({"ssid": "x", "psk": "short"}), json!({"ssid": "-x"})]
    {
        assert!(cmd_ap(&fake.nm(), &body(bad.clone()), &path).is_err(), "{bad}");
    }
    assert!(fake.0.lock().systemctl.is_empty(), "있을 땐 감시를 안 건드린다");
}

// --- 명령줄 (nmcli를 부르기 전에 끝나는 것만)

#[test]
fn 모르는_명령은_코드_2() {
    let mut out = Vec::new();
    assert_eq!(run_cli(&["nope".into()], &b""[..], &mut out), 2);
    assert_eq!(String::from_utf8(out).expect("글"), "{\"error\":\"모르는 명령: nope\"}\n");
}

#[test]
fn 입력이_객체가_아니면_코드_1() {
    let mut out = Vec::new();
    assert_eq!(run_cli(&["save".into()], &b"[1]"[..], &mut out), 1);
    assert_eq!(String::from_utf8(out).expect("글"), "{\"error\":\"입력이 잘못됐습니다\"}\n");
}

#[cfg(unix)]
#[test]
fn 명령은_stdin을_넘기고_제한_시간을_넘기면_죽인다() {
    let sh = |script: &str| ["sh", "-c", script].map(str::to_owned);
    let out = run_process(&sh("cat; echo 틀림 >&2; exit 3"), Some("{\"a\": 1}"), Duration::from_secs(5)).expect("돎");
    assert_eq!(out, Output { code: 3, stdout: "{\"a\": 1}".into(), stderr: "틀림\n".into() });
    let late = run_process(&sh("sleep 5"), None, Duration::from_millis(200)).expect_err("제한 시간");
    assert_eq!(late.kind(), std::io::ErrorKind::TimedOut);
}
