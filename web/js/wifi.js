// 와이파이 화면 (와이파이 질문지 1·2차). 붙을 와이파이 목록(순서 = 우선순위) · 방식 · 주변 찾기.
// 바꾸기는 컨트롤러가 뒤에서 한다 — 폰은 거기서 끊긴다. 규칙은 lapsepilot/wifi.py 머리글.
import { api } from "./api.js";
import { $, ask, busy, el, toast } from "./dom.js";

const BUSY_POLL_MS = 3000;     // 바꾸는 중이면 끝날 때까지 몇 초마다 다시 본다
const BARS = ["▂", "▂▄", "▂▄▆", "▂▄▆█"];

let app;
let status = null;
let pollTimer = null;

export function init(context) {
  app = context;
  $("btn-wifi-scan").addEventListener("click", (e) => busy(e.currentTarget, onScan));
  $("btn-wifi-save").addEventListener("click", (e) => busy(e.currentTarget, onSave));
  $("btn-wifi-retry").addEventListener("click", (e) => busy(e.currentTarget, onRetry));
  $("btn-ap-save").addEventListener("click", (e) => busy(e.currentTarget, onApSave));
  document.querySelectorAll('input[name="wifi_mode"]').forEach((r) => r.addEventListener("change", onMode));
}

export async function open() {
  clearTimeout(pollTimer);
  try {
    status = await api("GET", "/api/wifi");
  } catch (e) {
    status = null;
    $("wifi-now").textContent = e.message;
    $("wifi-addr").textContent = "";
    return;
  }
  render();
  if (status.busy) pollTimer = setTimeout(open, BUSY_POLL_MS);
}

function nowText(s) {
  if (s.busy) return s.busy === "retry" ? "목록 와이파이를 다시 찾는 중…" : "와이파이를 바꾸는 중…";
  if (s.active.kind === "client") return `"${s.active.ssid}"에 붙어 있음`;
  if (s.active.kind === "ap") return `자체 와이파이 "${s.ap_ssid}" 쏘는 중`;
  return "와이파이에 안 붙어 있음";
}

function render() {
  const s = status;
  $("wifi-now").textContent = nowText(s);
  $("wifi-addr").textContent = s.active.kind === "ap" ? `주소 ${s.ap_address}` : s.active.kind === "client" ? `주소 ${s.host}` : "";
  $("wifi-wait").hidden = !(s.active.kind == null && s.fallback_at);
  $("wifi-wait").textContent = s.fallback_at
    ? `${Math.max(1, Math.ceil((s.fallback_at - Date.now() / 1000) / 60))}분 안에 목록 와이파이에 못 붙으면 자체 와이파이로 넘어갑니다` : "";
  $("wifi-error").hidden = !s.last_error;
  $("wifi-error").textContent = s.last_error;
  $("wifi-no-ap").hidden = !!s.ap_ssid;
  if (document.activeElement !== $("ap-ssid")) $("ap-ssid").value = s.ap_ssid;
  $("ap-psk-label").textContent = s.ap_ssid ? "비밀번호 (바꿀 때만, 8자 이상)" : "비밀번호 (8자 이상)";
  $("btn-wifi-retry").hidden = !(s.active.kind === "ap" && s.mode === "list" && s.saved.length && !s.busy);
  document.querySelectorAll('input[name="wifi_mode"]').forEach((r) => { r.checked = r.value === s.mode; });
  renderList(s);
}

function renderList(s) {
  const current = s.active.kind === "client" ? s.active.ssid : null;
  const rows = s.saved.map((item, i) => {
    const row = el("li");
    const name = el("span", { class: "w-name" }, item.ssid);
    if (item.ssid === current) name.append(el("small", { class: "ok-t" }, " 지금"));
    const up = el("button", { class: "icon-btn", "aria-label": "위로", disabled: i === 0 }, "▲");
    const down = el("button", { class: "icon-btn", "aria-label": "아래로", disabled: i === s.saved.length - 1 }, "▼");
    const go = el("button", { class: "btn", disabled: item.ssid === current || !!s.busy }, "붙기");
    const del = el("button", { class: "icon-btn", "aria-label": "지우기" }, "✕");
    up.addEventListener("click", () => busy(up, () => move(i, -1)));
    down.addEventListener("click", () => busy(down, () => move(i, +1)));
    go.addEventListener("click", () => busy(go, () => connectTo(item)));
    del.addEventListener("click", () => busy(del, () => remove(item)));
    row.append(el("span", { class: "w-rank" }, String(i + 1)), name, up, down, go, del);
    return row;
  });
  if (!rows.length) rows.push(el("li", { class: "empty sub" }, "목록이 비었습니다 — 켜면 자체 와이파이를 씁니다"));
  $("wifi-list").replaceChildren(...rows);
}

async function move(i, step) {
  const uuids = status.saved.map((x) => x.uuid);
  [uuids[i], uuids[i + step]] = [uuids[i + step], uuids[i]];
  await api("POST", "/api/wifi/order", { uuids });
  await open();
}

async function remove(item) {
  if (!await ask(`"${item.ssid}"를 목록에서 지울까요?`, { ok: "지우기", danger: true })) return;
  await api("POST", "/api/wifi/remove", { uuid: item.uuid });
  await open();
}

async function connectTo(item) {
  const detail = [`폰이 한 번 끊깁니다. 폰도 "${item.ssid}"에 붙이고 ${status.host} 를 여세요.`,
    "5분 안에 안 열리면 자체 와이파이로 돌아옵니다.",
    app.state()?.running && "촬영은 그대로 계속됩니다."].filter(Boolean).join(" ");
  if (!await ask(`"${item.ssid}"로 바꿀까요?`, { ok: "바꾸기", detail })) return;
  await api("POST", "/api/wifi/connect", { uuid: item.uuid });
  await open();
}

async function onRetry() {
  const detail = "폰이 한 번 끊깁니다. 목록 와이파이에 붙으면 폰도 그 와이파이로 옮기세요. 하나도 못 붙으면 자체 와이파이로 돌아옵니다.";
  if (!await ask("목록 와이파이를 다시 찾을까요?", { ok: "다시 찾기", detail })) return;
  await api("POST", "/api/wifi/retry");
  await open();
}

async function onMode(event) {
  try {
    await api("POST", "/api/wifi/mode", { mode: event.target.value });
    toast("다음에 켤 때부터 적용됩니다", "ok");
  } catch (e) {
    toast(e.message);
  }
  await open();
}

async function onScan() {
  const { found } = await api("POST", "/api/wifi/scan");
  const rows = found.map((w) => {
    const b = el("button", { class: "w-found" });
    b.append(el("span", {}, w.ssid), el("span", { class: "sub" }, `${w.secure ? "🔒 " : ""}${BARS[Math.min(3, Math.floor(w.signal / 25))]}`));
    b.addEventListener("click", () => { $("wifi-ssid").value = w.ssid; $("wifi-psk").focus(); });
    const li = el("li");
    li.append(b);
    return li;
  });
  if (!rows.length) rows.push(el("li", { class: "sub" }, "주변에 와이파이가 안 보입니다"));
  $("wifi-found").replaceChildren(...rows);
}

async function onSave() {
  const ssid = $("wifi-ssid").value.trim();
  if (!ssid) { toast("이름을 넣어 주세요"); return; }
  await api("POST", "/api/wifi/save", { ssid, psk: $("wifi-psk").value });
  $("wifi-ssid").value = $("wifi-psk").value = "";
  toast(`"${ssid}"를 목록에 넣었습니다`, "ok");
  await open();
}

async function onApSave() {
  const ssid = $("ap-ssid").value.trim();
  const psk = $("ap-psk").value;
  if (!ssid) { toast("이름을 넣어 주세요"); return; }
  if (!status?.ap_ssid && !psk) { toast("처음 만들 때는 비밀번호가 있어야 합니다"); return; }
  const detail = "지금 켜진 자체 와이파이는 그대로입니다. 컨트롤러를 다시 켜면 새 이름·비밀번호로 바뀝니다. 그때 폰도 새 이름에 붙이세요.";
  if (!await ask(`자체 와이파이를 "${ssid}"로 저장할까요?`, { ok: "저장", detail })) return;
  const { created } = await api("POST", "/api/wifi/ap", { ssid, psk });
  $("ap-psk").value = "";
  toast(created ? "자체 와이파이를 만들었습니다 — 컨트롤러를 다시 켜면 씁니다" : "저장했습니다", "ok");
  await open();
}
