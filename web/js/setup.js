// 처음 설정 5단계 (setup.html). 서버: /api/setup (server/src/web/setup.rs), 와이파이는 /api/wifi.
import { api, login } from "./api.js";
import { $, busy, el, toast } from "./dom.js";

const POLL_MS = 2000;
const RESTART_WAIT_MS = 120000;    // 소니 SDK를 넣은 뒤 서버가 다시 켜지기를 기다리는 한도
const PW_MIN = 4;                  // server/src/auth.rs MIN_LEN
const AP_PSK_MIN = 8;              // 와이파이 규칙

let status = null;
let wifi = null;

const sleep = (ms) => new Promise((r) => { setTimeout(r, ms); });
const show = (id, on, text) => {
  $(id).hidden = !on;
  if (text !== undefined) $(id).textContent = text;
};

async function load() {
  status = await api("GET", "/api/setup");
}

function go(step) {
  document.querySelectorAll(".setup-step").forEach((s) => { s.hidden = Number(s.dataset.step) !== step; });
  document.querySelectorAll("#setup-dots li").forEach((d, i) => d.classList.toggle("on", i < step));
  const enter = { 1: enterPassword, 2: enterScreen, 3: enterWifi, 4: enterSony, 5: enterDone }[step];
  enter();
  window.scrollTo(0, 0);
}

// --- 1. 비밀번호 ---
function enterPassword() {
  const mustLogin = status.password_set && !status.allowed;
  show("pw-new", !mustLogin);
  show("pw-login", mustLogin);
  $("pw-label").textContent = status.password_set ? "새 비밀번호 (바꿀 때만, 4자 이상)" : "비밀번호 (4자 이상)";
}

async function onPassword() {
  if (status.password_set && !status.allowed) {
    await api("POST", "/api/login", { password: $("pw-old").value });
  } else {
    const [pw, again] = [$("pw").value, $("pw2").value];
    if (pw || !status.password_set) {
      if (pw.length < PW_MIN) { toast(`비밀번호는 ${PW_MIN}자 이상으로 정해 주세요`); return; }
      if (pw !== again) { toast("두 번 넣은 비밀번호가 다릅니다"); return; }
      await api("POST", "/api/setup/password", { password: pw });
    }
  }
  await load();
  go(2);
}

// --- 2. 파이 화면 ---
function enterScreen() {
  const want = status.screen_on ? "pi" : "phone";
  document.querySelectorAll('input[name="screen"]').forEach((r) => { r.checked = r.value === want; });
  show("screen-wait", false);
  show("screen-error", !!status.screen.error, status.screen.error);
}

async function onScreen() {
  const on = document.querySelector('input[name="screen"]:checked')?.value === "pi";
  if (on !== status.screen_on) {
    show("screen-error", false);
    await api("POST", "/api/setup/screen", { on });
    show("screen-wait", true);
    do {
      await sleep(POLL_MS);
      await load();
    } while (status.screen.busy);
    show("screen-wait", false);
    if (status.screen.error) {
      show("screen-error", true, status.screen.error);
      return;
    }
  }
  go(3);
}

// --- 3. 자체 와이파이 ---
const WIFI_NOW = { client: (w) => `"${w.active.ssid}"에 붙어 있음`, ap: (w) => `자체 와이파이 "${w.ap_ssid}" 쏘는 중` };

async function enterWifi() {
  show("wifi-error", false);
  try {
    wifi = await api("GET", "/api/wifi");
  } catch (e) {
    wifi = null;
    $("wifi-now").textContent = "모름";
    show("wifi-error", true, e.message);
    return;
  }
  $("wifi-now").textContent = WIFI_NOW[wifi.active.kind]?.(wifi) ?? "랜선 또는 안 붙어 있음";
  $("ap-ssid").value = wifi.ap_ssid || "LapsePilot";
  $("ap-psk").value = "";
  $("ap-psk-label").textContent = wifi.ap_ssid ? "비밀번호 (바꿀 때만, 8자 이상)" : "비밀번호 (8자 이상)";
}

async function onWifi() {
  const ssid = $("ap-ssid").value.trim();
  const psk = $("ap-psk").value;
  if (!ssid) { toast("이름을 넣어 주세요"); return; }
  const unchanged = wifi?.ap_ssid === ssid && !psk;
  if (!unchanged) {
    if (!(wifi?.ap_ssid && !psk) && psk.length < AP_PSK_MIN) { toast(`비밀번호는 ${AP_PSK_MIN}자 이상입니다`); return; }
    await api("POST", "/api/wifi/ap", { ssid, psk });
  }
  go(4);
}

// --- 4. 소니 SDK ---
function enterSony() {
  show("sony-off", !status.sony_daemon);
  show("sony-on", status.sony_daemon);
  show("sony-have", status.crsdk);
  // 소니 사이트에는 칩마다 따로 있다 (ARMv7은 32비트, ARMv8은 64비트). 이 기기에 맞는 이름만 알려 준다
  const bits = status.arch === "aarch64" ? "64비트 ARM" : status.arch;
  $("sony-os").textContent = `${status.os} · ${bits}`;
  $("sony-pick").textContent = status.sdk_package ? `${status.sdk_package} (다른 것은 안 됩니다)` : "이 기기에 맞는 소니 SDK가 없습니다";
  $("sony-package").textContent = status.sdk_package || "이 기기용";
  $("btn-sony-next").textContent = status.crsdk ? "다음" : "소니가 아니면 건너뛰기";
  show("sony-error", false);
  show("sony-wait", false);
}

// fetch는 올리는 진행을 못 본다 — XMLHttpRequest로 보낸다
function upload(file) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("PUT", "/api/setup/crsdk");
    xhr.setRequestHeader("Content-Type", "application/zip");
    xhr.upload.onprogress = (e) => { if (e.lengthComputable) $("sony-progress").value = e.loaded / e.total; };
    xhr.onload = () => resolve(xhr);
    xhr.onerror = () => reject(new Error("올리다 끊겼습니다"));
    xhr.send(file);
  });
}

async function onSony() {
  const file = $("sony-zip").files[0];
  if (!file) { toast("소니 사이트에서 받은 zip을 골라 주세요"); return; }
  show("sony-error", false);
  try {
    // 서버가 다 받기 전에 거절하면(비밀번호·촬영 중) 브라우저는 사유 대신 "끊김"만 본다 — 먼저 확인한다
    await load();
    if (!status.allowed) await login();
    const state = await api("GET", "/api/state");
    if (state.running) throw new Error("먼저 촬영을 멈추세요 — 소니 SDK를 넣으면 서버가 다시 켜집니다");
    show("sony-progress", true);
    show("sony-wait", true, "올리는 중…");
    const xhr = await upload(file);
    if (xhr.status !== 200) {
      const data = JSON.parse(xhr.responseText || "{}");
      throw new Error(data.error || `서버 오류 ${xhr.status}`);
    }
    show("sony-wait", true, "소니 SDK로 바꾸려고 서버를 다시 켜는 중… (1분쯤)");
    await waitRestart();
    show("sony-have", true);
    go(5);
  } catch (e) {
    show("sony-error", true, e.message);
  } finally {
    show("sony-progress", false);
    show("sony-wait", false);
  }
}

async function waitRestart() {
  const until = Date.now() + RESTART_WAIT_MS;
  await sleep(POLL_MS * 2);   // 내려가기 전에 물으면 옛 서버가 답한다
  while (Date.now() < until) {
    try {
      await load();
      if (status.crsdk) return;
    } catch { /* 다시 켜지는 중 */ }
    await sleep(POLL_MS);
  }
  throw new Error("서버가 다시 켜지지 않습니다. 파이 전원을 껐다 켜 보세요");
}

// --- 5. 끝 ---
function enterDone() {
  const addrs = [...new Set([location.origin, status.address].filter(Boolean))];
  $("done-addr").replaceChildren(...addrs.map((a) => el("li", {}, a)));
}

async function start() {
  try {
    await load();
  } catch (e) {
    toast(e.message);
    return;
  }
  go(1);
}

$("btn-pw").addEventListener("click", (e) => busy(e.currentTarget, onPassword));
$("btn-screen").addEventListener("click", (e) => busy(e.currentTarget, onScreen));
$("btn-wifi").addEventListener("click", (e) => busy(e.currentTarget, onWifi));
$("btn-wifi-skip").addEventListener("click", () => go(4));
$("btn-sony").addEventListener("click", (e) => busy(e.currentTarget, onSony));
$("btn-sony-next").addEventListener("click", () => go(5));
start();
