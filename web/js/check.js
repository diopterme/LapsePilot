// 점검 화면 + 촬영 시작 창 (웹화면 계획 5장, 기준 계획서 8.1장 · 7장 "촬영 시작 전 정리").
import { api, imageUrl } from "./api.js";
import { $, EV_MAX, EV_STEP, busy, el, hhmmss, openPhoto, signedEv, toast } from "./dom.js";

const ORDER = { bad: 0, unknown: 1, note: 2, ok: 3 };    // 빨강을 맨 위로 — 15개 목록에서 문제를 찾아 내리지 않게
// 어디서 받은 시각인가. 폰 > 카메라 > 사진 순으로 믿는다 (timesync.py와 같은 이름)
const TIME_SOURCE = { phone: "폰에서 받음", camera: "카메라 시계에서 받음", photo: "사진에 적힌 시각에서 받음" };

let app;
let lastCheck = null;
let proposal = null;
let cameraExposure = false;
let watching = false;
let testPhotoSrc = "";

export function init(context) {
  app = context;
  $("btn-check").addEventListener("click", (e) => busy(e.currentTarget, runCheck));
  $("btn-capture").addEventListener("click", (e) => busy(e.currentTarget, async () => {
    await api("POST", "/api/capture");
    toast("셔터를 눌렀습니다", "ok");
  }));
  // 카메라가 안 붙었을 때는 안내 글 바로 밑에도 같은 버튼이 뜬다
  ["btn-reconnect", "btn-reconnect-offline"].forEach((id) => $(id).addEventListener("click", (e) => busy(e.currentTarget, async () => {
    toast("다시 연결하는 중… (최대 45초)", "ok");
    await api("POST", "/api/reconnect");
    toast("다시 연결했습니다", "ok");
  })));
  $("btn-camera-time").addEventListener("click", async (e) => {
    if (await busy(e.currentTarget, () => api("POST", "/api/camera_time", {}))) toast("카메라 시계를 맞췄습니다");
  });
  $("test-photo-open").addEventListener("click", () => openPhoto(testPhotoSrc));
  $("btn-start").addEventListener("click", (e) => busy(e.currentTarget, openStart));
  $("btn-start-go").addEventListener("click", startShooting);
  $("btn-start-cancel").addEventListener("click", () => $("start-dialog").close());
}

export const checked = () => lastCheck !== null;

// 참고 항목은 틀려도 촬영은 된다 — "고쳐야 함"에 안 센다
function checkState(item) {
  if (item.ok === true) return "ok";
  if (item.ok == null) return "unknown";
  return item.advisory ? "note" : "bad";
}

export function failureCount() {
  return lastCheck ? lastCheck.items.filter((i) => checkState(i) === "bad").length : 0;
}

export function render(s) {
  cameraExposure = s.exposure_by === "camera";
  watching = cameraExposure && s.trigger !== "usb";
  $("start-buttons").hidden = !!s.running;
  $("btn-start").textContent = watching ? "지켜보기 시작" : "촬영 시작";
  $("start-running").hidden = !s.running;
  $("start-running").textContent = watching ? "지켜보는 중 — 모니터에서 끝낼 수 있습니다"
                                            : "촬영 중 — 모니터에서 멈출 수 있습니다";
  renderTestPhoto(s);
  const sync = s.time_sync || {};
  $("check-time-source").textContent = sync.synced ? (TIME_SOURCE[sync.source] || "맞춤") : "아직 못 맞춤";
  $("check-time-source").className = sync.synced ? "ok-t" : "warn-t";
}

// 시험 사진은 마지막 사진이다 — 점검 화면에서 바로 밝기를 말로 본다
function renderTestPhoto(s) {
  const image = s.last_image;
  if (!image) {
    testPhotoSrc = "";
    $("test-photo").hidden = true;
    $("test-words").textContent = "시험 촬영을 누르면 여기에 나옵니다";
    $("test-meta").textContent = "";
    return;
  }
  const src = imageUrl(image.name, image.t);
  if (src !== testPhotoSrc && !$("check").hidden) {
    testPhotoSrc = src;
    $("test-photo").src = imageUrl(image.name, image.t, true);
    $("test-photo").hidden = false;
  }
  const target = s.config?.target_ev ?? 0;
  const deviation = image.brightness == null ? null : image.brightness - target;
  // 카메라가 노출을 쥐면 컨트롤러의 목표 밝기는 뜻이 없다 — 재어 본 값만
  $("test-words").textContent = deviation == null ? "밝기를 못 쟀습니다"
    : cameraExposure ? `밝기 ${image.brightness.toFixed(2)} EV` : describeDeviation(deviation);
  $("test-meta").textContent = `${hhmmss(image.t)}`
    + (deviation == null || cameraExposure ? "" : ` · 표준과 ${signedEv(deviation)} EV`);
}

async function runCheck() {
  $("check-summary").textContent = "점검 중…";
  try {
    lastCheck = await api("POST", "/api/check");
  } catch (e) {
    $("check-summary").textContent = e.message;
    throw e;
  }
  renderItems(lastCheck.items);
  $("check-note").textContent = [lastCheck.note, lastCheck.usb_warning].filter(Boolean).join(" ");
}

function checkRow(item) {
  const state = checkState(item);
  const row = el("li", { class: state });
  row.append(el("span", { class: "mark" }, { ok: "✓", bad: "✕", unknown: "?", note: "!" }[state]),
    el("span", { class: "name" }, item.label),
    el("span", { class: "detail" }, item.detail || (state === "unknown" ? "모름" : "")));
  return row;
}

function renderItems(items) {
  const sorted = [...items].sort((a, b) => ORDER[checkState(a)] - ORDER[checkState(b)]);
  const count = (state) => items.filter((i) => checkState(i) === state).length;
  const [bad, unknown, notes, good] = [count("bad"), count("unknown"), count("note"), count("ok")];
  const counts = `${items.length}개 중 ${good}개 정상` + (bad ? ` · ${bad}개 고쳐야 함` : "")
    + (notes ? ` · ${notes}개 참고` : "") + (unknown ? ` · ${unknown}개 모름` : "");
  // 카메라가 안 붙으면 카메라에서 읽는 항목이 전부 "모름"이 된다 — 숫자만 보여주면 고장으로 오해한다
  const offline = items.find((i) => i.key === "connection")?.ok === false;
  const summary = $("check-summary");
  summary.textContent = offline
    ? `카메라가 안 붙었습니다 — 카메라를 켜고 USB를 꽂은 뒤 [다시 연결]을 누르세요 (${counts})`
    : counts;
  summary.className = `summary ${bad ? "bad-t" : "ok-t"}`;
  $("btn-reconnect-offline").hidden = !offline;
  // 고칠 것·모르는 것만 펼쳐 두고 정상은 한 줄로 접는다
  $("checks").replaceChildren(...sorted.filter((i) => i.ok !== true).map(checkRow));
  $("checks-ok").replaceChildren(...sorted.filter((i) => i.ok === true).map(checkRow));
  $("checks-ok-sum").textContent = `정상 ${good}개`;
  $("checks-ok-wrap").hidden = !good;
}

// --- 촬영 시작 ---
// 묻는 건 "어떤 밝기로 갈까" 하나뿐이다. 셔터로 고칠지 조리개로 고칠지는 안 묻는다 —
// 낮 쪽 끝 정리가 ISO·조리개를 끝까지 밀어 고정해서 어느 길로 가도 결과가 같기 때문이다.

const BRIGHTNESS_CHOICES = [
  ["standard", "표준 밝기로 맞춘다", "보통 이걸로"],
  ["darker", "조금 어둡게", "해 지는 느낌을 살린다"],
  ["brighter", "조금 밝게", "눈밭처럼 흰 게 많을 때"],
  ["none", "지금 이 밝기 그대로", "시험 사진 밝기를 밤새 유지"],
  ["custom", "직접 정한다", "원하는 밝기를 넣는다"],
];
let customEv = 0;

const fmt3 = (v) => `${v.shutter_speed} · ${v.f_number} · ${v.iso}`;
const fmtEv = (ev) => `EV ${Math.abs(ev) < 0.05 ? "0" : `${ev > 0 ? "+" : "−"}${Math.abs(ev).toFixed(1)}`}`;
const RESIDUAL_SHOW_EV = 0.25;   // 반올림으로 남는 1/6스톱(0.17)보다 커야 진짜 한도에 막힌 것이다

function chosenBrightness() {
  return document.querySelector('input[name="brightness"]:checked')?.value || "standard";
}

const keepShutter = () => !!$("keep-shutter")?.checked;

// EV 숫자만 보여주면 처음 보는 사람이 무슨 뜻인지 모른다 — 말로 먼저 쓴다
function describeDeviation(ev) {
  const stops = Math.abs(ev);
  if (stops < 1 / 3) return "지금 밝기가 표준과 거의 같습니다";
  const much = stops >= 1.5 ? "많이 " : stops >= 0.75 ? "한 스톱쯤 " : "조금 ";
  return `지금 사진은 표준보다 ${much}${ev > 0 ? "밝습니다" : "어둡습니다"}`;
}

async function openStart() {
  customEv = 0;
  proposal = await api("POST", "/api/start/proposal", { custom_ev: customEv });
  if (proposal.camera_exposure) renderWatching(); else renderProposal();
  const failures = failureCount();
  // 시험 사진이 지금 카메라 상태와 안 맞으면 시작 노출이 몇 스톱 틀어진다 — 점검 결과보다 먼저 알린다
  $("start-warn").textContent = proposal.stale
    || (!lastCheck ? "아직 점검을 안 했습니다" : failures ? `고쳐야 할 항목 ${failures}개가 남았습니다` : "");
  $("start-msg").textContent = "";
  $("start-dialog").showModal();
}

function renderWatching() {
  const what = watching
    ? "카메라(또는 릴리즈)가 찍는 사진을 받아 보기만 합니다. 컨트롤러는 아무것도 안 건드립니다."
    : "컨트롤러가 셔터만 누릅니다. 노출은 카메라가 컷마다 정합니다.";
  $("start-body").replaceChildren(
    el("p", { class: "start-verdict" }, watching ? "지켜보기를 시작합니다" : "인터벌 촬영을 시작합니다"),
    el("p", { class: "sub" }, what),
    el("p", { class: "sub" }, "카메라 자동노출은 컷마다 따로 정해져 영상이 깜빡입니다 — 후보정(디플리커)을 전제로 쓰세요."));
  $("btn-start-go").textContent = watching ? "지켜보기 시작" : "시작";
}

function renderProposal() {
  $("btn-start-go").textContent = "시작";
  const p = proposal;
  const head = el("div", { class: "start-head" });
  const name = p.image.name;
  const words = el("div");
  words.append(el("p", { class: "start-verdict" }, describeDeviation(p.deviation)),
    el("p", { class: "sub" }, `시험 사진 ${hhmmss(p.image.t)} · 밝기 ${signedEv(p.deviation)} EV`));
  head.append(el("img", { class: "start-photo", src: imageUrl(name, p.image.t), alt: "시험 사진" }), words);

  const keep = el("label", { class: "choice" });
  const box = el("input", { type: "checkbox", id: "keep-shutter" });
  box.addEventListener("change", renderOptions);
  keep.append(box, el("span", {}, "셔터 길이를 지금 그대로 둔다 (조리개로만 맞춤)"));

  $("start-body").replaceChildren(head,
    el("p", { class: "start-ask" }, "어떤 밝기로 갈까요?"),
    el("div", { id: "start-options" }),
    el("p", { class: "sub" }, "여기서 정한 밝기를 밤새 그대로 유지합니다."),
    keep,
    el("p", { class: "sub", id: "keep-note" }, ""));
  renderOptions();
}

function renderOptions() {
  const chosen = chosenBrightness();
  const way = keepShutter() ? "keep" : "prep";
  const base = proposal.options.find((o) => o.kind === "standard").target_ev;
  $("start-options").replaceChildren(...BRIGHTNESS_CHOICES.map(([kind, title, hint]) => {
    const option = proposal.options.find((o) => o.kind === kind);
    const plan = option[way];
    // 표준을 0으로 둔 밝기 — "그대로"는 시험 사진이 표준에서 벗어난 만큼
    const ev = option.target_ev === null ? proposal.deviation : option.target_ev - base;
    const row = el("label", { class: "choice start-choice" });
    const radio = el("input", { type: "radio", name: "brightness", value: kind });
    radio.checked = kind === chosen;
    radio.addEventListener("change", renderOptions);
    const lines = el("div");
    lines.append(el("span", { class: "name" }, title), el("span", { class: "sub" }, hint),
      el("span", { class: "start-final" }, `${fmtEv(ev)} · ${fmt3(plan.final)}`));
    // 칸이 1/3스톱이라 반올림으로 최대 1/6스톱이 늘 남는다 — 그건 알릴 게 아니다
    if (Math.abs(plan.residual_ev) > RESIDUAL_SHOW_EV) {
      lines.append(el("span", { class: "warn-t" }, `한도에 막혀 ${Math.abs(plan.residual_ev).toFixed(1)} EV 못 맞춤`));
    }
    // 고른 뒤에만 보인다 — 안 고른 칸에 입력칸이 떠 있으면 어수선하다
    if (kind === "custom" && kind === chosen) lines.append(customControl());
    row.append(radio, lines);
    return row;
  }));
  // 정리해도 밝기는 같다 — 셔터에서 잃고 ISO·조리개에서 얻는다. 얻는 건 화질이다
  $("keep-note").textContent = keepShutter()
    ? "셔터는 그대로 두고 조리개로 맞춥니다. 모자라면 ISO를 올려 노이즈가 더 낄 수 있습니다."
    : "ISO를 최저로 내리고 조리개를 조인 뒤 셔터로 맞춥니다. 노이즈가 가장 적습니다.";
}

// 0.3 버튼으로 한 칸씩, 또는 숫자로 더 잘게 넣는다
function customControl() {
  const box = el("div", { class: "nudge" });
  const input = el("input", { type: "number", step: "0.1", min: `-${EV_MAX}`, max: `${EV_MAX}`, inputmode: "decimal", id: "custom-ev" });
  input.value = customEv.toFixed(1);
  input.addEventListener("change", () => setCustomEv(+input.value));
  box.append(stepButton(-EV_STEP), input, stepButton(+EV_STEP), el("span", { class: "sub" }, "EV"));
  return box;
}

function stepButton(step) {
  const b = el("button", { class: "btn", type: "button" }, `${step > 0 ? "+" : "−"}${Math.abs(step)}`);
  b.addEventListener("click", () => setCustomEv(customEv + step));
  return b;
}

async function setCustomEv(ev) {
  if (!Number.isFinite(ev)) ev = 0;
  customEv = Math.round(Math.min(Math.max(ev, -EV_MAX), EV_MAX) * 100) / 100;
  proposal = await api("POST", "/api/start/proposal", { custom_ev: customEv });
  document.querySelector('input[name="brightness"][value="custom"]').checked = true;
  renderOptions();
}

async function startShooting() {
  $("start-msg").textContent = "카메라에 보내는 중…";
  $("btn-start-go").disabled = true;
  try {
    await api("POST", "/api/start", { brightness: chosenBrightness(), keep_shutter: keepShutter(), custom_ev: customEv });
    $("start-dialog").close();
    app.show("monitor");
  } catch (e) {
    $("start-msg").textContent = e.message;
  } finally {
    $("btn-start-go").disabled = false;
  }
  app.refresh();
}
