// 모니터 화면 (웹화면 계획 4장). 판정·"다음에 할 일"은 서버가 만든 글을 그대로 띄운다.
import { api, imageUrl } from "./api.js";
import { configNight, describeLanes, lanesFrom } from "./daybar.js";
import { $, LABEL, PARAMS, ask, busy, duration, el, hhmm, hhmmss, modeName, openPhoto, signedEv } from "./dom.js";
import { planOf, secondsFor } from "./plan.js";
import * as exposure from "./exposure.js";
import { renderGraph } from "./graph.js";
import * as nudge from "./nudge.js";
import { renderTimetable } from "./timetable.js";

const LEVEL_TEXT = { ok: "정상", warn: "주의", bad: "문제", idle: "촬영 전", done: "확인함" };
const CONNECTION_TEXT = {
  connected: "연결됨", disconnected: "끊김", reconnecting: "다시 연결 중", daemon_down: "데몬 멈춤", unknown: "확인 중",
};
// 밤으로 갈 때 가는 쪽 끝 — 거기 가까우면 노랑. 사다리는 셔터 빠름→느림, 조리개 열림→조임, ISO 낮음→높음 순
const NIGHT_END_HIGH = { shutter_speed: true, f_number: false, iso: true };
const NEAR_END = 0.1;
const BAD_LOG_KINDS = new Set(["exposure_change_failed", "disconnected", "camera_error"]);
let app;
let reasons = [];
// 확인 누른 경고 — 그 경고가 없어졌다 다시 생기면 또 뜬다
const dismissed = new Set();
let showAllLog = false;
let logSignature = "";
let photoSrc = "";
export function init(context) {
  app = context;
  $("verdict").addEventListener("click", () => {
    if (!reasons.length) return;
    const list = $("verdict-list");
    list.hidden = !list.hidden;
    $("verdict").setAttribute("aria-expanded", String(!list.hidden));
  });
  $("verdict-dismiss").addEventListener("click", () => {
    reasons.forEach((r) => dismissed.add(r.text));
    if (app.state()) renderVerdict(app.state());    // 다음 새로고침을 기다리지 않고 바로 접힌다
    app.refresh();
  });
  $("photo-open").addEventListener("click", () => openPhoto(photoSrc));
  $("photo").addEventListener("error", () => { $("photo").hidden = true; $("photo-empty").hidden = false; });
  $("photo").addEventListener("load", () => { $("photo").hidden = false; $("photo-empty").hidden = true; });
  $("log-toggle").addEventListener("click", () => {
    showAllLog = !showAllLog;
    logSignature = "";
    renderLog(app.state() || {});
  });
  $("btn-night").addEventListener("click", onNightLock);
  nudge.init(context);
  exposure.init(context);
  $("btn-stop").addEventListener("click", onStop);
  $("ready-card").querySelectorAll("[data-go]").forEach((b) => b.addEventListener("click", () => app.show(b.dataset.go)));
}

function go(where) {
  if (where === "controller" || where === "check") { app.show(where); return; }
  const target = where === "exposure" ? $("exposure-card") : $("camera-card");
  target.scrollIntoView({ behavior: "smooth", block: "center" });
}

// 촬영 전에는 준비 안내만. 진행 막대·다음에 할 일·그래프·버튼은 촬영 중에만 (계획서 4장). 하늘 막대는 늘
export function render(s) {
  const running = !!s.running;
  ["progress-card", "graph-card", "actions-card"].forEach((id) => { $(id).hidden = !running; });
  $("ready-card").hidden = running;
  renderVerdict(s);
  renderNotices(s);
  renderPhoto(s);
  renderExposure(s);
  renderNext(s);
  renderCamera(s);
  renderLog(s);
  renderTimetable(s);
  if (!running) { renderReady(s); return; }
  renderProgress(s);
  renderGraph(s.graph || [], s.log || []);
  renderActions(s);
}

function renderReady(s) {
  const c = s.config || {};
  const shots = c.planned_shots;
  $("ready-line").textContent = [c.trigger && modeName(c.trigger, c.exposure_by), c.interval_s && `${c.interval_s}초`,
    shots && `${shots}컷 (${duration(secondsFor(planOf(c), shots))})`].filter(Boolean).join(" · ");
  $("ready-night").textContent = describeLanes(lanesFrom(configNight(c)));
  const failures = app.checkFailures();
  const [checkMark, checkText] = !app.checked() ? ["", "아직 안 함"]
    : failures ? ["bad", `고칠 것 ${failures}개`] : ["ok", "고칠 것 없음"];
  setStep("mk-check", checkMark, "2");
  $("step-check").textContent = checkText;
  // 시험 사진은 마지막 사진이다 (점검 화면과 같다)
  setStep("mk-photo", s.last_image ? "ok" : "", "3");
  $("step-photo").textContent = s.last_image ? `${hhmmss(s.last_image.t)}에 찍음` : "아직 안 찍음";
}

function setStep(id, mark, number) {
  $(id).className = `mk ${mark}`;
  $(id).textContent = mark === "ok" ? "✓" : mark === "bad" ? String(app.checkFailures()) : number;
}

// 끝나는 시각은 설정 화면과 같은 셈 — 지금 시각부터 남은 컷을 밟아 간다 (간격 랩핑이면 시각마다 간격이 다르다)
function renderProgress(s) {
  const total = s.planned_shots;
  const cut = s.cut ?? 0;
  const now = new Date(s.now * 1000);
  const left = s.config ? secondsFor(planOf(s.config, `${now.getHours()}:${now.getMinutes()}`), Math.max(0, total - cut)) : 0;
  const pct = total ? Math.min(100, (100 * cut) / total) : 0;
  $("prog-count").textContent = total ? `${cut.toLocaleString()} / ${total.toLocaleString()}컷 · ${Math.floor(pct)}%` : `${cut.toLocaleString()}컷`;
  const end = total && left ? s.now + left : null;
  $("prog-time").textContent = `${duration(s.now - s.started_at)} 지남` + (end ? ` · ${hhmm(end)}쯤 끝남` : "");
  $("prog-fill").style.width = `${pct}%`;
  $("prog-fill").parentElement.hidden = !total;
}

export function renderOffline(lastOkAt) {
  reasons = [];
  $("verdict-list").hidden = true;
  setVerdict("bad", "컨트롤러와 연결이 끊김", lastOkAt ? `마지막 응답 ${hhmmss(lastOkAt)}` : "");
}

function setVerdict(level, text, more) {
  const bar = $("verdict");
  bar.className = `verdict ${level}`;
  bar.querySelector(".v-level").textContent = LEVEL_TEXT[level];
  bar.querySelector(".v-text").textContent = text ? `· ${text}` : "";
  bar.querySelector(".v-more").textContent = more;
}

function renderVerdict(s) {
  const v = s.verdict || { level: "idle", reasons: [] };
  const all = v.reasons || [];
  reasons = visibleReasons(s);
  $("verdict-dismiss").hidden = !reasons.length;
  if (reasons.length) {
    const level = reasons.some((r) => r.level === "bad") ? "bad" : "warn";
    setVerdict(level, reasons[0].text, reasons.length > 1 ? `외 ${reasons.length - 1}건 ▾` : "");
  } else if (all.length) {
    // 확인했다고 사라진 건 아니다 — 초록(정상)으로 바꾸지 않고 회색으로 건수만 남긴다
    setVerdict("done", `경고 ${all.length}건`, "▾");
  } else if (v.level === "ok") {
    setVerdict("ok", `${s.cut ?? 0}${s.planned_shots ? ` / ${s.planned_shots}` : ""}컷 · ${duration(s.now - s.started_at)}`, "");
  } else {
    setVerdict(v.level, s.running || s.next_action === "촬영 전" ? "" : s.next_action, "");
  }
  const list = $("verdict-list");
  if (!all.length) list.hidden = true;
  // 확인한 경고도 목록에는 흐리게 남는다 — 눌러서 어디가 문제인지 볼 수 있다
  list.replaceChildren(...all.map((r) => {
    const button = el("button", { class: r.level }, r.text);
    button.addEventListener("click", () => go(r.where));
    const item = el("li", { class: dismissed.has(r.text) ? "done" : "" });
    item.append(button);
    return item;
  }));
}

/** 아직 확인 안 한 경고. 없어진 경고는 잊어서 다시 생기면 또 뜬다. */
export function visibleReasons(state) {
  const all = state?.verdict?.reasons || [];
  const now = new Set(all.map((r) => r.text));
  [...dismissed].filter((text) => !now.has(text)).forEach((text) => dismissed.delete(text));
  return all.filter((r) => !dismissed.has(r.text));
}

// 멈추기를 안 누르고 전원을 뽑았다면 다음에 켤 때 지난 촬영이 되살아난다 — 그걸 모르면 밤새 어제 기준으로 찍는다
function renderNotices(s) {
  const items = (s.notices || []).slice(-3).map((n) => el("div", { class: "notice" }, n));
  if (s.resumed) {
    items.unshift(el("div", { class: "notice" },
      "지난 촬영을 이어 찍는 중입니다 — 새로 시작하려면 아래 [촬영 멈추기]를 누르세요"));
  }
  $("notices").replaceChildren(...items);
}

function renderPhoto(s) {
  const image = s.last_image;
  if (!image) {
    photoSrc = "";
    $("photo").hidden = true;
    $("photo-empty").hidden = false;
    $("photo-when").hidden = $("photo-bright").hidden = true;
    return;
  }
  const name = image.name;
  const src = imageUrl(name, image.t);
  // 다른 메뉴를 보는 동안은 새 사진을 안 받는다 — 모니터로 돌아오면 다음 새로고침에 받는다
  if (src !== photoSrc && !$("monitor").hidden) {
    photoSrc = src;
    $("photo").src = imageUrl(name, image.t, true);
  }
  $("photo-when").hidden = false;
  $("photo-when").textContent = `${hhmmss(image.t)} · ${s.cut ?? "-"}번째`;
  $("photo-bright").hidden = image.brightness == null;
  $("photo-bright").textContent = image.brightness == null ? "" : `밝기 ${image.brightness.toFixed(2)} EV`;
}

function renderExposure(s) {
  const camera = s.exposure_by === "camera";
  const blocked = new Set(s.limits?.blocked || []);
  $("big3").replaceChildren(...PARAMS.map((p) => {
    const pos = s.exposure?.[p];
    const box = el("div");
    box.append(el("div", { class: "label" }, LABEL[p] + (!camera && s.order && !s.order.includes(p) ? " (고정)" : "")));
    box.append(el("div", { class: "value" }, pos ? pos.display : "—"));
    if (!pos || pos.count == null) return box;   // 카메라가 노출을 쥐면 사다리 막대가 없다
    const ratio = pos.count > 1 ? (pos.index - 1) / (pos.count - 1) : 0.5;
    const toNight = NIGHT_END_HIGH[p] ? 1 - ratio : ratio;
    const bar = el("div", { class: `ladder${blocked.has(p) || toNight <= NEAR_END ? " near" : ""}` });
    const dot = el("i");
    dot.style.left = `${ratio * 100}%`;
    bar.append(dot);
    const ends = el("div", { class: "ladder-ends" });
    ends.append(el("span", {}, pos.min), el("span", {}, pos.max));
    box.append(bar, ends);
    return box;
  }));
}

// 남은 초는 3초마다 오는 상태 사이에도 1초씩 줄어 보이게 폰이 센다
let nextFrom = null;     // { s, at } — 마지막으로 받은 상태와 받은 때
const NEXT_TICK_MS = 1000;
setInterval(() => {
  if (!nextFrom || document.hidden || $("card-next").hidden) return;
  const passed = (performance.now() - nextFrom.at) / 1000;
  const s = nextFrom.s;
  drawNext(s.next_cut_in_s == null ? s : { ...s, next_cut_in_s: s.next_cut_in_s - passed });
}, NEXT_TICK_MS);

function renderNext(s) {
  nextFrom = { s, at: performance.now() };
  drawNext(s);
}

function drawNext(s) {
  $("card-next").hidden = !s.running || s.exposure_by === "camera";
  const next = $("next");
  next.textContent = s.next_action || "—";
  next.className = `next${s.limits?.all ? " limit" : ""}`;
  const parts = [];
  if (s.next_cut_in_s != null) {
    const left = Math.round(s.next_cut_in_s);
    parts.push(`다음 ${(s.cut ?? 0) + 1}번째 컷 ${left <= 0 ? "곧" : `${left}초 뒤`}`);
  }
  if (s.deviation != null) parts.push(`편차 ${signedEv(s.deviation)} EV · 역치 ${s.threshold}`);
  if (s.measured_interval_s != null) parts.push(`컷 간격 ${s.measured_interval_s.toFixed(1)}초 (설정 ${s.interval_s}초)`);
  $("next-sub").textContent = parts.join(" · ");
}

function cell(key, value, cls = "") {
  const box = el("div", { class: "cell" });
  box.append(el("div", { class: "k" }, key), el("div", { class: `v ${cls}` }, value));
  return box;
}

const CARD_SLOTS = ["media_slot1_remaining_number", "media_slot2_remaining_number"];
const HEAT_TEXT = { NORMAL: ["정상", "ok-t"], PRE: ["뜨거워지는 중", "warn-t"], OVERHEATING: ["과열", "bad-t"] };

// PC 우선·EXIF 판정은 평소엔 늘 정상이라 칸으로 두면 눈만 어지럽다. 틀어졌을 때 맨 위 판정으로 뜬다
function renderCamera(s) {
  const cam = s.camera || {};
  const connection = cam.connection || "unknown";
  const cutSeconds = s.last_cut_s;
  // 슬롯 둘이면 카메라가 남은 쪽으로 넘어간다 — 판정(verdict)처럼 많은 쪽을 보인다
  const cardCounts = CARD_SLOTS.filter((name) => cam[name] != null).map((name) => Number(cam[name]));
  const cardLeft = cardCounts.length ? Math.max(...cardCounts) : null;
  const [heatText, heatClass] = HEAT_TEXT[cam.overheating_state] || ["—", ""];
  $("camera-cells").replaceChildren(
    cell("연결", CONNECTION_TEXT[connection] || connection, connection === "connected" ? "ok-t" : "bad-t"),
    cell("배터리", cam.battery_remain ? `${cam.battery_remain}%` : "—"),
    cell("카메라 열", heatText, heatClass),
    cell("카드", cardLeft != null ? `${cardLeft.toLocaleString()}장` : "—", cardLeft === 0 ? "bad-t" : ""),
    cell("컷 하나에", `${cutSeconds != null ? cutSeconds.toFixed(1) : "—"} / ${s.interval_s ?? "—"}초`,
      cutSeconds != null && s.interval_s != null && cutSeconds > s.interval_s ? "bad-t" : ""),
  );
  $("usb-warning").textContent = s.trigger === "usb" ? s.usb_warning || "" : "";
}

function renderActions(s) {
  const camera = s.exposure_by === "camera";
  const night = s.night_lock || {};
  const button = $("btn-night");
  // 손으로 켰든 예약으로 걸렸든 지금 고정 중이면 풀기. 예약을 풀어 둔 밤엔 다시 켜기
  button.textContent = night.active ? "야간 고정 풀기" : night.released ? "야간 고정 다시 켜기" : "야간 고정 켜기";
  button.classList.toggle("on", !!night.active);
  // 카메라가 노출을 쥐면 컨트롤러가 기준을 안 쓴다
  $("btn-night").hidden = $("btn-nudge").hidden = camera;
  $("btn-stop").textContent = camera && s.trigger !== "usb" ? "지켜보기 끝" : "촬영 멈추기";
  // 지금 기준을 버튼에 보인다 — 창을 열지 않아도 알 수 있게
  const { target } = nudge.nudgeParts(s);
  $("btn-nudge").textContent = target == null ? "기준 밝기" : `기준 밝기 ${nudge.evText(target)}`;
  $("btn-exposure").hidden = camera;
  ["btn-night", "btn-nudge", "btn-exposure", "btn-stop"].forEach((id) => { $(id).disabled = !s.running; });
  $("btn-nudge").disabled ||= target == null;   // "그대로"로 시작하면 첫 컷이 들어와야 기준이 생긴다
}

function logItem(entry, cls) {
  const item = el("li", { class: cls });
  // 같은 경고가 이어지면 서버가 한 줄로 합쳐 보낸다 — 몇 번인지는 보여줘야 한다
  const times = entry.count > 1 ? ` ×${entry.count}` : "";
  const text = entry.status ? `${entry.text}  ${entry.status}` : entry.text;
  item.append(el("time", {}, hhmmss(entry.t)), el("span", {}, text + times));
  return item;
}

function renderLog(s) {
  const warnings = s.warnings || [];
  const entries = showAllLog ? s.log || [] : warnings;
  const signature = `${showAllLog}|${entries.length}|${entries.at(-1)?.t}|${entries.at(-1)?.status}`;
  $("log-title").textContent = showAllLog ? "기록 전체" : warnings.length ? `경고 ${warnings.length}건` : "경고";
  $("log-toggle").textContent = showAllLog ? "경고만 보기" : "전체 보기";
  if (signature === logSignature) return;
  logSignature = signature;
  const warningKeys = new Set(warnings.map((w) => `${w.t}|${w.text}`));
  const items = [...entries].reverse().map((e) => {
    const isWarning = warningKeys.has(`${e.t}|${e.text}`);
    return logItem(e, isWarning ? (BAD_LOG_KINDS.has(e.kind) ? "b" : "w") : "");
  });
  if (!items.length) items.push(el("li", { class: "empty" }, showAllLog ? "기록 없음" : s.running ? "밤사이 경고 없음" : "경고 없음"));
  $("log").replaceChildren(...items);
}

async function onNightLock(event) {
  const button = event.currentTarget;
  const night = app.state()?.night_lock || {};
  const on = !night.active;
  const scheduledNow = !night.manual && night.active;
  const ok = await ask(on ? "야간 고정을 켤까요?" : "야간 고정을 풀까요?",
    { ok: on ? "켜기" : "풀기",
      detail: on ? "켜면 노출을 더 안 움직이고 밝기만 잽니다."
        : scheduledNow ? `풀면 다시 노출을 따라 움직입니다. 오늘 밤 예약(~${night.end})만 풀리고 다음 예약은 다시 걸립니다.`
          : "풀면 다시 노출을 따라 움직입니다." });
  if (ok) await busy(button, () => api("POST", "/api/night_lock", { on }));
  app.refresh();
}

async function onStop(event) {
  const button = event.currentTarget;
  const state = app.state() || {};
  const cut = state.cut ?? 0;
  // 지켜보기만은 컨트롤러가 셔터를 안 누른다 — 멈춰도 카메라는 계속 찍는다
  const watching = state.exposure_by === "camera" && state.trigger !== "usb";
  const ok = await ask(watching ? "지켜보기를 끝낼까요?" : "정말 촬영을 멈출까요?",
    { ok: watching ? "끝내기" : "멈추기", danger: true,
      detail: `${cut}컷 ${watching ? "봤습니다. 카메라는 계속 찍습니다." : "찍었습니다. 노출 조정이 멈춥니다."}` });
  if (ok) await busy(button, () => api("POST", "/api/stop"));
  app.refresh();
}
