//! nmcli로 무선 상태를 읽고 쏘기를 켠다.

use serde::Serialize;

use super::{AP_NAME, CONNECT_WAIT_S, Nm, WifiError, split_terse};

/// 지금 무선이 하는 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Client,
    Ap,
}

/// 붙을 와이파이 하나. 화면에 이 모양 그대로 간다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Saved {
    pub uuid: String,
    pub ssid: String,
    pub autoconnect: bool,
    pub priority: i64,
}

/// 주변 와이파이 하나. 화면에 이 모양 그대로 간다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub ssid: String,
    pub signal: i64,
    pub secure: bool,
}

pub fn wifi_device(nm: &Nm) -> Result<String, WifiError> {
    for row in nm.rows(&["-t", "-f", "DEVICE,TYPE", "device"])? {
        if let [device, kind] = row.as_slice()
            && kind == "wifi"
        {
            return Ok(device.clone());
        }
    }
    Err(WifiError("이 기계에는 와이파이 장치가 없습니다".into()))
}

/// 붙을 와이파이 목록 — 우선순위 높은 순. 쏘기 연결은 뺀다. 파이 OS를 구울 때 넣은 집 와이파이도 여기 든다.
pub fn saved_list(nm: &Nm) -> Result<Vec<Saved>, WifiError> {
    let mut items = Vec::new();
    for row in nm.rows(&["-t", "-f", "NAME,UUID,TYPE,AUTOCONNECT,AUTOCONNECT-PRIORITY", "connection", "show"])? {
        let [name, uuid, kind, autoconnect, priority] = row.as_slice() else {
            continue; // 이름에 줄바꿈이 든 옛 연결 — nmcli가 줄을 나눠 보낸다
        };
        if !matches!(kind.as_str(), "802-11-wireless" | "wifi") || name == AP_NAME {
            continue;
        }
        // -g도 값 안의 ':'·'\'를 이스케이프해 보낸다
        let values =
            nm.call(&["-g", "802-11-wireless.ssid,802-11-wireless.mode", "connection", "show", "uuid", uuid])?;
        let mut lines = values.lines().map(|line| split_terse(line).swap_remove(0));
        let (ssid, mode) = (lines.next().unwrap_or_default(), lines.next().unwrap_or_default());
        if mode == "ap" {
            continue;
        }
        items.push(Saved {
            uuid: uuid.clone(),
            ssid: if ssid.is_empty() { name.clone() } else { ssid },
            autoconnect: autoconnect == "yes",
            priority: priority.parse().unwrap_or(0),
        });
    }
    items.sort_by_key(|x| std::cmp::Reverse(x.priority));
    Ok(items)
}

/// 지금 무선이 하는 일과 그 연결 uuid. 아무것도 안 하면 (None, "").
///
/// --active에는 붙는 중(activating)도 나온다. 틀린 비밀번호로 NetworkManager가 계속 다시 붙어 보는 것을
/// "붙음"으로 치면 5분 시계가 매번 처음으로 돌아가 자체 와이파이가 영영 안 켜진다 — 다 붙은 것만 센다.
pub fn active(nm: &Nm, device: &str) -> Result<(Option<Kind>, String), WifiError> {
    for row in nm.rows(&["-t", "-f", "NAME,UUID,DEVICE,STATE", "connection", "show", "--active"])? {
        let [name, uuid, dev, state] = row.as_slice() else { continue };
        if dev != device {
            continue;
        }
        if name == AP_NAME {
            return Ok((Some(Kind::Ap), uuid.clone())); // 쏘는 중이거나 켜는 중 — 또 켜지 않는다
        }
        if state == "activated" {
            return Ok((Some(Kind::Client), uuid.clone()));
        }
    }
    Ok((None, String::new()))
}

/// 주변 와이파이 — 같은 이름은 가장 센 것 하나로, 센 순.
pub fn scan(nm: &Nm) -> Result<Vec<Found>, WifiError> {
    let mut best: Vec<Found> = Vec::new();
    for row in nm.rows(&["-t", "-f", "SSID,SIGNAL,SECURITY", "device", "wifi", "list", "--rescan", "yes"])? {
        let field = |i: usize| row.get(i).map_or("", String::as_str);
        let (ssid, signal, security) = (field(0), field(1), field(2));
        if ssid.is_empty() {
            continue; // 이름을 숨긴 와이파이
        }
        let signal = if signal.is_empty() { 0 } else { signal.parse().map_err(|exc| WifiError(format!("{exc}")))? };
        let item = Found { ssid: ssid.to_owned(), signal, secure: !security.is_empty() && security != "--" };
        match best.iter_mut().find(|x| x.ssid == item.ssid) {
            Some(old) if item.signal > old.signal => *old = item,
            Some(_) => {}
            None => best.push(item),
        }
    }
    best.sort_by_key(|x| std::cmp::Reverse(x.signal));
    Ok(best)
}

pub fn ap_up(nm: &Nm) -> Result<(), WifiError> {
    let wait = CONNECT_WAIT_S.to_string();
    nm.call_timeout(&["--wait", &wait, "connection", "up", "id", AP_NAME], (CONNECT_WAIT_S + 10) as f64)?;
    log::warn!("자체 와이파이를 켰다");
    Ok(())
}
