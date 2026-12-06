//! root 쪽 명령과 감시. 웹 서버가 sudo로 `lapsepilot wifi <명령>`을 부른다.

use std::io::{Read, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use super::nmcli::{Kind, Saved, active, ap_up, saved_list, scan, wifi_device};
use super::state::{Mode, State, apply, boot_plan, decide, read, with_state};
use super::{
    AP_ADDR, AP_NAME, BOOT_SCAN_GAP_S, BOOT_SCAN_TRIES, CONFIRM_S, CONNECT_WAIT_S, LOOP_S, NMCLI_TIMEOUT_S, Nm,
    PSK_MAX, PSK_MIN, RETRY_MAX_TRIES, SSID_MAX_BYTES, STATE_FILE, WATCH_UNIT, WifiError,
};

type Body = Map<String, Value>;
type Command = fn(&Nm, &Body, &Path) -> Result<Value, WifiError>;

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36 && text.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn update(path: &Path, f: impl FnOnce(State) -> State) -> Result<(), WifiError> {
    with_state(path, |state| (f(state), ())).map_err(|exc| WifiError(format!("와이파이 상태 파일을 못 씀: {exc}")))
}

fn up(nm: &Nm, uuid: &str) -> Result<String, WifiError> {
    let wait = CONNECT_WAIT_S.to_string();
    nm.call_timeout(&["--wait", &wait, "connection", "up", "uuid", uuid], (CONNECT_WAIT_S + 10) as f64)
}

/// 목록 와이파이 중 지금 보이는 것 — 목록 순서대로.
fn visible_saved(nm: &Nm, sleep: &dyn Fn(Duration)) -> Result<Vec<Saved>, WifiError> {
    let saved = saved_list(nm)?;
    if saved.is_empty() {
        return Ok(saved);
    }
    for i in 0..BOOT_SCAN_TRIES {
        let found: Vec<String> = scan(nm)?.into_iter().map(|x| x.ssid).collect();
        if !found.is_empty() {
            return Ok(saved.into_iter().filter(|x| found.contains(&x.ssid)).collect());
        }
        if i < BOOT_SCAN_TRIES - 1 {
            sleep(Duration::from_secs_f64(BOOT_SCAN_GAP_S));
        }
    }
    Ok(Vec::new())
}

fn check_uuid(nm: &Nm, uuid: Option<&Value>) -> Result<Saved, WifiError> {
    let Some(uuid) = uuid.and_then(Value::as_str).filter(|u| is_uuid(u)) else {
        return Err(WifiError("잘못된 와이파이 번호입니다".into()));
    };
    saved_list(nm)?.into_iter().find(|x| x.uuid == uuid).ok_or_else(|| WifiError("목록에 없는 와이파이입니다".into()))
}

fn set_order(nm: &Nm, uuids: &[&str]) -> Result<(), WifiError> {
    for (i, uuid) in uuids.iter().enumerate() {
        let priority = (uuids.len() - i).to_string();
        nm.call(&["connection", "modify", "uuid", uuid, "connection.autoconnect-priority", &priority])?;
    }
    Ok(())
}

pub fn cmd_status(nm: &Nm, _: &Body, path: &Path) -> Result<Value, WifiError> {
    let device = wifi_device(nm)?;
    let (kind, uuid) = active(nm, &device)?;
    let saved = saved_list(nm)?;
    let mut ssid = saved.iter().find(|x| x.uuid == uuid).map(|x| x.ssid.clone()).unwrap_or_default();
    let ap_ssid = match nm.call(&["-g", "802-11-wireless.ssid", "connection", "show", "id", AP_NAME]) {
        Ok(out) => out.trim().to_owned(),
        Err(_) => String::new(), // 설치 때 쏘기를 안 켰다
    };
    if kind == Some(Kind::Ap) {
        ssid = ap_ssid.clone();
    }
    let state = read(path);
    let host = sysinfo::System::host_name().unwrap_or_default();
    Ok(json!({"mode": state.mode.as_str(), "active": {"kind": kind, "ssid": ssid}, "saved": saved,
              "ap_ssid": ap_ssid, "ap_address": AP_ADDR, "host": format!("http://{host}.local"),
              "pending_until": state.pending_until, "fallback_at": state.fallback_at}))
}

pub fn cmd_scan(nm: &Nm, _: &Body, _: &Path) -> Result<Value, WifiError> {
    Ok(json!({"found": scan(nm)?}))
}

fn check_ssid_psk(body: &Body) -> Result<(&str, &str), WifiError> {
    let ssid = body.get("ssid").and_then(Value::as_str);
    let Some(ssid) = ssid.filter(|s| !s.trim().is_empty() && s.len() <= SSID_MAX_BYTES) else {
        return Err(WifiError(format!("와이파이 이름은 1~{SSID_MAX_BYTES}바이트로 넣어 주세요")));
    };
    let psk = match body.get("psk") {
        None => "",
        Some(Value::String(psk)) if psk.is_empty() || (PSK_MIN..=PSK_MAX).contains(&psk.chars().count()) => psk,
        Some(_) => return Err(WifiError(format!("비밀번호는 {PSK_MIN}~{PSK_MAX}자입니다"))),
    };
    // 줄바꿈 같은 글자는 nmcli 목록을 깨뜨려 감시가 멈춘다. '-'로 시작하면 nmcli가 옵션으로 읽을 수 있다.
    // 쏘기 연결 이름과 같으면 어느 쪽을 켤지 헷갈린다
    if ssid.chars().chain(psk.chars()).any(|c| c.is_ascii_control()) || ssid.starts_with('-') || ssid == AP_NAME {
        return Err(WifiError("그 이름이나 비밀번호는 쓸 수 없습니다".into()));
    }
    Ok((ssid, psk))
}

fn security(psk: &str) -> Vec<&str> {
    vec!["802-11-wireless-security.key-mgmt", "wpa-psk", "802-11-wireless-security.psk", psk]
}

pub fn cmd_save(nm: &Nm, body: &Body, path: &Path) -> Result<Value, WifiError> {
    let (ssid, psk) = check_ssid_psk(body)?;
    let saved = saved_list(nm)?;
    let secure = if psk.is_empty() { Vec::new() } else { security(psk) };
    if let Some(same) = saved.iter().find(|x| x.ssid == ssid) {
        // 같은 이름이면 비밀번호만 바꾼다 (순서 그대로)
        if !psk.is_empty() {
            nm.call(&[&["connection", "modify", "uuid", &same.uuid][..], &secure[..]].concat())?;
        }
        return Ok(json!({"ok": true, "uuid": same.uuid}));
    }
    let autoconnect = if read(path).mode == Mode::List { "yes" } else { "no" };
    let device = wifi_device(nm)?;
    let add = ["connection", "add", "type", "wifi", "ifname", &device, "con-name", ssid, "ssid", ssid];
    let out = nm.call(&[&add[..], &["connection.autoconnect", autoconnect][..], &secure[..]].concat())?;
    let mut words = out.split_whitespace().map(|w| w.trim_matches(|c| c == '(' || c == ')'));
    let uuid = match words.find(|w| is_uuid(w)) {
        Some(uuid) => uuid.to_owned(),
        None => saved_list(nm)?
            .into_iter()
            .find(|x| x.ssid == ssid)
            .map(|x| x.uuid)
            .ok_or_else(|| WifiError("목록에 없는 와이파이입니다".into()))?,
    };
    let order: Vec<&str> = saved.iter().map(|x| x.uuid.as_str()).chain([uuid.as_str()]).collect();
    set_order(nm, &order)?; // 새것은 맨 뒤 순위
    Ok(json!({"ok": true, "uuid": uuid}))
}

pub fn cmd_remove(nm: &Nm, body: &Body, _: &Path) -> Result<Value, WifiError> {
    let item = check_uuid(nm, body.get("uuid"))?;
    nm.call(&["connection", "delete", "uuid", &item.uuid])?;
    Ok(json!({"ok": true}))
}

pub fn cmd_order(nm: &Nm, body: &Body, _: &Path) -> Result<Value, WifiError> {
    let uuids: Option<Vec<&str>> =
        body.get("uuids").and_then(Value::as_array).and_then(|a| a.iter().map(Value::as_str).collect());
    let mut current: Vec<String> = saved_list(nm)?.into_iter().map(|x| x.uuid).collect();
    current.sort();
    let Some(uuids) = uuids.filter(|u| {
        let mut sorted = u.clone();
        sorted.sort();
        sorted == current
    }) else {
        return Err(WifiError("목록이 그새 바뀌었습니다 — 화면을 다시 열어 주세요".into()));
    };
    set_order(nm, &uuids)?;
    Ok(json!({"ok": true}))
}

pub fn cmd_mode(nm: &Nm, body: &Body, path: &Path) -> Result<Value, WifiError> {
    let Some(mode) = body.get("mode").and_then(Value::as_str).and_then(Mode::parse) else {
        return Err(WifiError("방식은 목록 먼저 / 늘 자체 와이파이 둘 중 하나입니다".into()));
    };
    // 늘 자체 와이파이면 켜질 때 NetworkManager가 목록 와이파이에 먼저 붙지 않게 한다. 다음에 켤 때부터
    let autoconnect = if mode == Mode::List { "yes" } else { "no" };
    for item in saved_list(nm)? {
        nm.call(&["connection", "modify", "uuid", &item.uuid, "connection.autoconnect", autoconnect])?;
    }
    update(path, |state| State { mode, ..state })?;
    Ok(json!({"ok": true}))
}

/// 화면에서 "지금 이 와이파이로". 폰은 여기서 끊긴다 — 결과는 웹 서버만 받는다.
pub fn cmd_connect(nm: &Nm, body: &Body, path: &Path) -> Result<Value, WifiError> {
    let item = check_uuid(nm, body.get("uuid"))?;
    update(path, |state| State { pending_until: None, fallback_at: None, ..state })?;
    if let Err(exc) = up(nm, &item.uuid) {
        log::warn!("{}에 못 붙었다: {exc} — 자체 와이파이로", item.ssid);
        ap_up(nm)?;
        return Ok(json!({"ok": false, "error": format!("{}에 못 붙어 자체 와이파이로 돌아왔습니다", item.ssid)}));
    }
    update(path, |state| State { pending_until: Some(now() + CONFIRM_S), ..state })?;
    Ok(json!({"ok": true}))
}

/// [목록 다시 찾기] — 쏘기를 멈추고 목록 와이파이를 다시 찾는다. 없으면 도로 쏜다.
pub fn cmd_retry(nm: &Nm, _: &Body, path: &Path) -> Result<Value, WifiError> {
    if read(path).mode == Mode::Ap {
        return Err(WifiError("지금은 '늘 자체 와이파이' 방식입니다".into()));
    }
    let _ = nm.call(&["connection", "down", "id", AP_NAME]); // 실패 = 이미 안 쏘고 있었다
    // 알아서 붙기(autoconnect)를 기다리지 않고 직접 붙는다. 손으로 끊었거나 오래 끊겨 다시 붙기를 다 쓴 와이파이는
    // NetworkManager가 알아서는 안 붙게 묶어 둔다 (2026-09-23 실기에서 이것 때문에 도로 쏘기로 돌아갔다)
    for item in visible_saved(nm, &thread::sleep)?.into_iter().take(RETRY_MAX_TRIES) {
        match up(nm, &item.uuid) {
            Ok(_) => return Ok(json!({"ok": true, "ssid": item.ssid})),
            Err(exc) => log::warn!("{}에 못 붙었다: {exc}", item.ssid),
        }
    }
    ap_up(nm)?;
    Ok(json!({"ok": false, "error": "목록 와이파이에 못 붙어 자체 와이파이로 돌아왔습니다"}))
}

pub fn cmd_confirm(_: &Nm, _: &Body, path: &Path) -> Result<Value, WifiError> {
    update(path, |state| State { pending_until: None, ..state })?;
    Ok(json!({"ok": true}))
}

/// 자체 와이파이 이름·비밀번호. 없으면 만들고(비밀번호 꼭), 있으면 바꾼다(비밀번호 빈 값 = 쓰던 것 그대로).
///
/// 지금 쏘는 중이어도 다시 켜지 않는다 — 폰이 끊기고, 새 설정으로 못 켜면 아무도 못 들어온다.
/// 다음에 쏠 때부터 바뀐다.
pub fn cmd_ap(nm: &Nm, body: &Body, _: &Path) -> Result<Value, WifiError> {
    let (ssid, psk) = check_ssid_psk(body)?;
    if nm.call(&["-g", "802-11-wireless.ssid", "connection", "show", "id", AP_NAME]).is_ok() {
        let secure = if psk.is_empty() { Vec::new() } else { security(psk) };
        nm.call(&[&["connection", "modify", "id", AP_NAME, "802-11-wireless.ssid", ssid][..], &secure[..]].concat())?;
        return Ok(json!({"ok": true, "created": false}));
    }
    if psk.is_empty() {
        return Err(WifiError(
            "처음 만들 때는 비밀번호가 있어야 합니다 — 화면에 로그인이 없어 옆 사람이 들어올 수 있습니다".into(),
        ));
    }
    // deploy/install.sh 12단계와 같은 모양
    let device = wifi_device(nm)?;
    let add = ["connection", "add", "type", "wifi", "ifname", &device, "con-name", AP_NAME, "ssid", ssid];
    let shape = ["802-11-wireless.mode", "ap", "802-11-wireless.band", "bg", "ipv4.method", "shared"];
    let tail = ["connection.autoconnect", "no", "connection.autoconnect-priority", "0"];
    nm.call(&[&add[..], &shape[..], &security(psk)[..], &tail[..]].concat())?;
    enable_watch(nm)?;
    Ok(json!({"ok": true, "created": true}))
}

/// 감시는 다음에 켤 때부터 돈다 — 지금 띄우면 붙어 있는 와이파이를 두고 판단을 새로 시작한다.
fn enable_watch(nm: &Nm) -> Result<(), WifiError> {
    let cmd = ["systemctl", "enable", WATCH_UNIT].map(str::to_owned);
    let fail = |exc: String| {
        WifiError(format!("자체 와이파이는 만들었지만 감시를 못 켰습니다 — 설치를 다시 돌려 주세요 ({exc})"))
    };
    let result = nm.exec(&cmd, NMCLI_TIMEOUT_S).map_err(|exc| fail(exc.to_string()))?;
    if result.code != 0 {
        return Err(fail(format!("{} returned non-zero exit status {}", cmd.join(" "), result.code)));
    }
    Ok(())
}

fn command(name: &str) -> Option<Command> {
    let command: Command = match name {
        "status" => cmd_status,
        "scan" => cmd_scan,
        "save" => cmd_save,
        "remove" => cmd_remove,
        "order" => cmd_order,
        "mode" => cmd_mode,
        "connect" => cmd_connect,
        "retry" => cmd_retry,
        "confirm" => cmd_confirm,
        "ap" => cmd_ap,
        _ => return None,
    };
    Some(command)
}

fn boot(nm: &Nm, path: &Path, clock: &dyn Fn() -> f64, sleep: &dyn Fn(Duration)) -> Result<(String, bool), WifiError> {
    let device = wifi_device(nm)?;
    let (kind, _) = active(nm, &device)?;
    let visible = kind.is_none() && read(path).mode == Mode::List && !visible_saved(nm, sleep)?.is_empty();
    Ok((device, apply(path, |state| boot_plan(state, kind, visible, clock()))))
}

fn tick(nm: &Nm, path: &Path, device: &mut String, clock: &dyn Fn() -> f64) -> Result<(), WifiError> {
    if device.is_empty() {
        *device = wifi_device(nm)?;
    }
    let (kind, _) = active(nm, device)?;
    if apply(path, |state| decide(state, kind, clock())) {
        ap_up(nm)?;
    }
    Ok(())
}

pub fn watch(nm: &Nm, path: &Path, clock: &dyn Fn() -> f64, sleep: &dyn Fn(Duration), loops: Option<usize>) {
    // 켜질 때 한 번. 무엇이 실패하든 폰이 못 찾는 컨트롤러가 되는 것보다 쏘는 게 낫다
    let (mut device, turn_ap) = boot(nm, path, clock, sleep).unwrap_or_else(|exc| {
        log::error!("와이파이 감시 시작 실패 — 자체 와이파이로: {exc}");
        (String::new(), true)
    });
    if turn_ap && let Err(exc) = ap_up(nm) {
        log::error!("자체 와이파이를 못 켬: {exc}");
    }
    let mut count = 0;
    while loops.is_none_or(|n| count < n) {
        count += 1;
        sleep(Duration::from_secs_f64(LOOP_S));
        // 한 바퀴 실패로 감시를 멈추지 않는다
        if let Err(exc) = tick(nm, path, &mut device, clock) {
            log::error!("와이파이 감시: {exc}");
        }
    }
}

fn print(stdout: &mut impl Write, value: &Value) {
    // 웹 서버가 끊고 나갔으면 쓸 곳이 없다 — 일은 이미 했다
    let _ = writeln!(stdout, "{value}");
}

fn read_body(stdin: &mut impl Read) -> Result<Body, WifiError> {
    let mut text = String::new();
    stdin.read_to_string(&mut text).map_err(|exc| WifiError(exc.to_string()))?;
    let text = if text.is_empty() { "{}" } else { &text };
    match serde_json::from_str::<Value>(text).map_err(|exc| WifiError(exc.to_string()))? {
        Value::Object(body) => Ok(body),
        _ => Err(WifiError("입력이 잘못됐습니다".into())),
    }
}

/// `lapsepilot wifi <명령>`. 종료 코드: 0 성공, 1 실패({"error"}), 2 모르는 명령.
pub fn run_cli(args: &[String], mut stdin: impl Read, mut stdout: impl Write) -> i32 {
    let nm = Nm::default();
    let path = Path::new(STATE_FILE);
    if args.len() == 1 && args[0] == "watch" {
        watch(&nm, path, &now, &thread::sleep, None);
        return 0;
    }
    let Some(command) = args.first().filter(|_| args.len() == 1).and_then(|name| command(name)) else {
        print(&mut stdout, &json!({"error": format!("모르는 명령: {}", args.join(" "))}));
        return 2;
    };
    match read_body(&mut stdin).and_then(|body| command(&nm, &body, path)) {
        Ok(result) => {
            print(&mut stdout, &result);
            0
        }
        Err(exc) => {
            print(&mut stdout, &json!({"error": exc.0}));
            1
        }
    }
}
