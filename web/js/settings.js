// 설정 화면 (웹화면 계획 6장). 접히는 묶음 넷 — 화면 재구성 계획서 2장.
import { api } from "./api.js";
import { configNight, describeLanes, lanesFrom, setSkyShow, setSkyStyle, skyBar, skyShow, skyStyle } from "./daybar.js";
import { fillFromSun, updateIntervalRampLine, updateRampLine } from "./settings-night.js";
import { $, LABEL, NATURAL, PARAMS, ask, el, modeName, toast } from "./dom.js";
import { buildLimitBars, renderLimitBars } from "./limit-bars.js";
import { planOf, secondsFor, shotsFor } from "./plan.js";
import { setThemePref, themePref } from "./theme.js";
import { DAY_MIN, hmOf, minutesOf } from "./time.js";

const LIMIT_FIELDS = { shutter_speed: ["shutter_min", "shutter_max"], f_number: ["f_min", "f_max"], iso: ["iso_min", "iso_max"] };
// 한계값은 select라 fillSelects가 채운다 — 아래 일괄 채우기에서 뺀다
const LIMITS_FLAT = Object.fromEntries(Object.values(LIMIT_FIELDS).flat().map((n) => [n, true]));
const INT_FIELDS = ["interval_s", "interval_ramp_to_s", "jpg_keep", "planned_shots", "fps"];
const FLOAT_FIELDS = ["overhead_s", "target_ev", "reference_ramp_ev", "latitude", "longitude", "shutter_min", "shutter_max", "f_min", "f_max", "iso_min", "iso_max"];
const TEXT_FIELDS = ["sensitivity", "planned_start", "night_lock_start", "night_lock_end", "reference_ramp_start", "reference_ramp_end",
                     "interval_ramp_start", "interval_ramp_end",
                     "reference_ramp_dawn_start", "reference_ramp_dawn_end",
                     "interval_ramp_dawn_start", "interval_ramp_dawn_end"];
const SWITCH_FIELDS = ["night_lock_scheduled", "reference_ramp", "interval_ramp",
                       "reference_ramp_dawn", "interval_ramp_dawn", "stop_on_missed"];

let app;
let running = false;
let order = [];
let saved = "";          // 마지막으로 불러오거나 저장한 값 — 이것과 다르면 [저장]이 켜진다
let sun = null;          // 고치는 좌표의 해·달 시각 (하늘 막대)
let sunKey = "";
let sunTimer = null;
const SUN_DEBOUNCE_MS = 600;
let hasCaps = false;
let cameraConnected = false;

const form = () => $("settings-form");
const field = (name) => form().elements.namedItem(name);

export function init(context) {
  app = context;
  // 분을 고치면 컷 수가, 컷 수를 고치면 분이 따라온다. 저장은 컷 수만 한다.
  // 그 밖의 칸(간격·랩핑·시작 시각)을 고치면 찍는 시간을 지키고 컷 수를 다시 센다 — 밤 길이는 정해져 있다
  const onInput = (e) => {
    if (e.target === field("planned_shots")) minutesFromShots();
    else shotsFromMinutes();
    onChange();
  };
  form().addEventListener("input", onInput);
  form().addEventListener("change", onInput);
  form().addEventListener("submit", onSave);
  // 마지막 저장 값을 다시 불러온다 — 저장 전이라 잃을 게 적어 묻지 않는다
  $("btn-revert").addEventListener("click", () => { saved = ""; open(); });
  $("btn-defaults").addEventListener("click", fillDefaults);
  form().querySelectorAll("[data-fill]").forEach((b) => b.addEventListener("click", () => fillFromSun(field, b, () => { shotsFromMinutes(); onChange(); })));
  // 막대 모양은 설정 값이 아니라 이 기기의 보기 방식 — 저장 대상이 아니다
  form().querySelectorAll('input[name="sky_style"]').forEach((r) => {
    r.checked = r.value === skyStyle();
    r.addEventListener("change", () => { setSkyStyle(r.value); updateDayBar(); });
  });
  form().querySelectorAll('input[name="sky_show"]').forEach((box) => {
    box.checked = skyShow()[box.value];
    box.addEventListener("change", () => { setSkyShow(box.value, box.checked); updateDayBar(); });
  });
  form().querySelectorAll('input[name="theme"]').forEach((r) => {
    r.checked = r.value === themePref();
    r.addEventListener("change", () => setThemePref(r.value));
  });
  ["latitude", "longitude"].forEach((name) => field(name).addEventListener("input", () => {
    clearTimeout(sunTimer);
    sunTimer = setTimeout(loadSun, SUN_DEBOUNCE_MS);
  }));
  // 접힌 묶음 안의 틀린 칸은 브라우저가 못 짚는다 — 펼쳐 준다
  form().addEventListener("invalid", (e) => { const g = e.target.closest("details"); if (g) g.open = true; }, true);
  // 접힌 채로는 값 띠 폭이 0이라 고른 값으로 못 민다 — 펼칠 때 다시 맞춘다
  $("g-exposure").addEventListener("toggle", updateLimitBars);
  const wide = matchMedia("(min-width: 900px)").matches;
  groups().forEach((g) => { g.open = wide || g.id === "g-basic"; });
}

const groups = () => [...form().querySelectorAll("details.group")];

// 촬영 중에는 방식만 잠근다. 나머지는 저장하면 다음 컷부터 (계획서 2장 "촬영 중")
export function render(s) {
  running = !!s.running;
  $("settings-running").hidden = !running;
  $("mode-lock").hidden = !running;
  form().querySelectorAll('input[name="trigger"], input[name="exposure_by"]').forEach((r) => { r.disabled = running; });
  cameraConnected = s.camera?.connection === "connected";
  renderCapsNote();
  updateIntervalLine();
}

// 값 목록은 카메라를 뽑아도 남는다 — 안 알리면 지금 붙은 카메라 값으로 보인다
function renderCapsNote() {
  $("caps-note").textContent = !hasCaps ? "카메라가 연결되면 카메라가 가진 값 목록에서 고를 수 있습니다"
    : cameraConnected ? "" : "마지막으로 연결됐던 카메라의 값입니다";
}

export async function open() {
  if (isDirty()) return;      // 고치던 값을 폴링이 덮어쓰지 않게
  try {
    const [config, caps] = await Promise.all([api("GET", "/api/config"), api("GET", "/api/capabilities")]);
    fill(config, caps);
  } catch (e) {
    $("save-msg").textContent = e.message;
  }
  loadSun();
}

// 칸만 기본값으로 채운다. saved를 그대로 둬야 "바뀐 것 N개"와 [되돌리기]가 산다
async function fillDefaults() {
  try {
    const [defaults, caps] = await Promise.all([api("GET", "/api/config/defaults"), api("GET", "/api/capabilities")]);
    // 촬영 중에는 방식 칸이 잠겨 있다 — 지금 방식은 그대로 둔다
    const [trigger, exposureBy] = mode().split("|");
    const next = running ? { ...defaults, trigger, exposure_by: exposureBy } : defaults;
    const before = saved;
    fill(next, caps);
    saved = before;
    onChange();
    loadSun();
  } catch (e) {
    $("save-msg").textContent = e.message;
    $("save-msg").className = "bad-t";
  }
}

// 좌표가 바뀔 때만 다시 묻는다. 못 받으면 해 색 없는 민 막대로 그린다
async function loadSun() {
  const lat = +field("latitude").value, lon = +field("longitude").value;
  if (!Number.isFinite(lat) || !Number.isFinite(lon) || Math.abs(lat) > 90 || Math.abs(lon) > 180) return;
  const key = `${lat},${lon}`;
  if (key === sunKey && sun) return;
  try {
    sun = await api("GET", `/api/sun?lat=${lat}&lon=${lon}`);
    sunKey = key;
  } catch {
    sun = null;
  }
  updateDayBar();
}

function shown(param, value) {
  if (param === "shutter_speed") return value < 1 ? `1/${Math.round(1 / value)}` : `${value}"`;
  return param === "f_number" ? `f/${value}` : `ISO ${value}`;
}

function fillSelects(caps, config) {
  PARAMS.forEach((param) => {
    const key = NATURAL[param];
    const values = (caps[param] || [])
      .filter((v) => !v.is_bulb && !v.is_auto && v.is_valid !== false && v[key] > 0)
      .sort((a, b) => a[key] - b[key]);
    LIMIT_FIELDS[param].forEach((name) => {
      const current = config[name];
      const options = values.length ? values : [{ display: shown(param, current), [key]: current }];
      const select = field(name);
      select.replaceChildren(...options.map((v) => el("option", { value: String(v[key]) }, v.display)));
      selectNearest(select, current);
    });
  });
  buildLimitBars($("limit-bars"), PARAMS.map((param) => [LABEL[param], ...LIMIT_FIELDS[param].map(field)]),
                 () => onChange());
  hasCaps = Object.keys(caps).length > 0;
  renderCapsNote();
}

function selectNearest(select, target) {
  let best = 0;
  [...select.options].forEach((o, i) => {
    if (Math.abs(Math.log(+o.value / target)) < Math.abs(Math.log(+select.options[best].value / target))) best = i;
  });
  select.selectedIndex = best;
}

function fill(config, caps) {
  fillSelects(caps, config);
  form().querySelectorAll('input[name="trigger"]').forEach((r) => { r.checked = r.value === config.trigger; });
  form().querySelectorAll('input[name="exposure_by"]').forEach((r) => { r.checked = r.value === config.exposure_by; });
  SWITCH_FIELDS.forEach((name) => { field(name).checked = !!config[name]; });
  [...INT_FIELDS, ...TEXT_FIELDS, ...FLOAT_FIELDS.filter((n) => !(n in LIMITS_FLAT))].forEach((name) => {
    field(name).value = String(config[name]);
  });
  order = [...config.order];
  renderOrder();
  minutesFromShots();
  saved = JSON.stringify(collect());
  onChange();
}

// "누가 누르나"와 "누가 노출을 쥐나"를 따로 고른다. 아래 표와 판단은 둘을 붙인 값으로 한다
const picked = (name, fallback) => form().querySelector(`input[name="${name}"]:checked`)?.value || fallback;
const mode = () => `${picked("trigger", "external")}|${picked("exposure_by", "controller")}`;
const cameraExposure = () => mode().endsWith("|camera");
const pressedByController = () => mode().startsWith("usb|");

function collect() {
  const changes = { order: [...order] };
  [changes.trigger, changes.exposure_by] = mode().split("|");
  SWITCH_FIELDS.forEach((name) => { changes[name] = field(name).checked; });
  // 간격 랩핑 칸은 릴리즈면 숨는다 — 숨은 칸이 켜진 채 남아 저장이 거절되지 않게 끈다
  if (!pressedByController()) changes.interval_ramp = false;
  INT_FIELDS.forEach((name) => { changes[name] = parseInt(field(name).value, 10); });
  FLOAT_FIELDS.forEach((name) => { changes[name] = parseFloat(field(name).value); });
  TEXT_FIELDS.forEach((name) => { changes[name] = field(name).value; });
  return changes;
}

function isDirty() {
  return saved !== "" && JSON.stringify(collect()) !== saved;
}

// 간격 랩핑이면 시각마다 간격이 달라 시작 시각부터 컷을 밟아 센다
const plan = () => planOf(collect());
const plannedSeconds = () => secondsFor(plan(), +field("planned_shots").value);

function minutesFromShots() {
  const seconds = plannedSeconds();
  if (seconds > 0) $("planned-minutes").value = String(Math.round(seconds / 60));
}

function shotsFromMinutes() {
  const shots = shotsFor(plan(), +$("planned-minutes").value * 60);
  if (shots > 0) field("planned_shots").value = String(shots);
}

const hhmm = (s) => `${Math.floor(s / 3600)}시간 ${Math.round((s % 3600) / 60)}분`;

function updatePlanLine() {
  const shots = +field("planned_shots").value;
  const interval = +field("interval_s").value;
  const fps = +field("fps").value;
  const line = $("plan-line");
  if (!(shots > 0 && interval > 0)) { line.textContent = ""; return; }
  const seconds = plannedSeconds();
  const ramp = seconds / shots;
  const video = fps > 0 ? ` · 영상 ${(shots / fps).toFixed(1)}초 (${fps}장/초)` : "";
  const how = field("interval_ramp").checked ? `${shots}컷 x 평균 ${ramp.toFixed(1)}초 (랩핑)` : `${shots}컷 x ${interval}초`;
  line.textContent = `${how} = ${hhmm(seconds)}${video}`;
}

// 카메라에 노출을 맡기면 컨트롤러는 노출에 손을 안 댄다 — 관련 칸을 통째로 접는다 (촬영방식 검토 6-3장)
// ③ 밤 시간표의 좌표·하늘 막대는 어느 방식이든 남긴다 — 해 지는 때는 늘 알아야 한다
const CAMERA_HIDDEN = ["g-exposure", "card-ramp", "card-night-lock"];
const MODE_NOTE = {
  "external|controller": "릴리즈가 셔터를 누르고 컨트롤러가 노출을 맞춥니다. 인터벌은 릴리즈에 적어 둔 값을 그대로 넣으세요.",
  "usb|controller": "컨트롤러가 셔터를 누르고 노출도 맞춥니다.",
  "usb|camera": "컨트롤러는 셔터만 누릅니다. 노출·셔터 길이 제한은 카메라에서 설정하세요.",
  "external|camera": "사진만 받아 봅니다. 인터벌은 카메라·릴리즈에 적어 둔 값을 넣으세요 — 사진이 끊겼는지 이 값으로 봅니다.",
};

function updateModeCards() {
  const camera = cameraExposure();
  CAMERA_HIDDEN.forEach((id) => { $(id).hidden = camera; });
  // 릴리즈가 누르면 간격을 못 바꾼다 — 칸째 숨긴다
  $("card-interval-ramp").hidden = !pressedByController();
  $("stop-on-missed").hidden = !pressedByController();   // 릴리즈는 끊겨도 카메라가 계속 찍는다
  $("interval-line").hidden = camera;          // 컨트롤러 셔터 한도로 따지는 줄이라 뜻이 없다
  $("interval-bar").hidden = camera;
  $("mode-line").textContent = MODE_NOTE[mode()] || "";
  // 끈 기능은 스위치 한 줄만. "새벽에 되돌리기"도 같다
  form().querySelectorAll(".sw-body").forEach((body) => {
    body.hidden = !body.previousElementSibling.querySelector("input").checked;
  });
  ["reference_ramp", "interval_ramp"].forEach((name) => {
    field(name + "_dawn_start").closest(".times").hidden = !field(name + "_dawn").checked;
  });
}

function onChange() {
  updateModeCards();
  updateLimitBars();
  updatePlanLine();
  updateIntervalLine();
  updateIntervalRampLine(field, pressedByController());
  updateIntervalRampLink();
  updateRampLine(field);
  updateDayBar();
  updateSummaries();
  const dirty = isDirty();
  const changed = changedKeys();
  markGroups(changed);
  $("btn-save").disabled = !dirty || order.length === 0;
  $("btn-revert").hidden = !dirty;
  $("save-bar").classList.toggle("dirty", dirty);
  $("save-msg").textContent = dirty ? `바뀐 것 ${changed.length}개` : "바뀐 것 없음";
  $("save-msg").className = "sub";
}

function changedKeys() {
  if (saved === "") return [];
  const before = JSON.parse(saved);
  const now = collect();
  return Object.keys(now).filter((k) => JSON.stringify(now[k]) !== JSON.stringify(before[k]));
}

// 저장 안 한 값이 있는 묶음은 머리에 점. 빨간 글이 있는 묶음은 펼쳐 둔다
function markGroups(keys) {
  const where = (key) => (key === "order" ? $("order") : key === "trigger" || key === "exposure_by" ? $("modes") : field(key));
  const changed = new Set(keys.map((k) => where(k)?.closest("details")));
  groups().forEach((g) => {
    g.classList.toggle("dirty", changed.has(g));
    if ([...g.querySelectorAll(".bad-t")].some((x) => x.textContent && !x.closest("[hidden]"))) g.open = true;
  });
}

const selected = (name) => field(name).selectedOptions[0]?.textContent || "";
const bare = (name) => selected(name).replace(/^ISO\s*/, "");      // 앞에 "ISO"를 이미 붙인다

const nightLanes = () => lanesFrom(configNight(collect()));

// 시작 + 찍는 시간(컷 수 x 평균 간격, 촬영 기본 묶음의 셈과 같다) = 끝나는 시각
function shootSpan() {
  const start = field("planned_start").value;
  const seconds = plannedSeconds();
  if (!start || !(seconds > 0)) return null;
  const endMin = minutesOf(start) + Math.round(seconds / 60);
  return { start, end: hmOf(endMin), nextDay: endMin >= DAY_MIN, seconds };
}

function updateDayBar() {
  const shoot = shootSpan();
  $("shoot-line").textContent = shoot
    ? `${shoot.start} 시작 → ${shoot.nextDay ? "다음 날 " : ""}${shoot.end} 끝 (${hhmm(shoot.seconds)})` : "";
  $("settings-daybar").replaceChildren(skyBar({ sun, lanes: nightLanes(), shoot }));
}

function updateSummaries() {
  const shots = +field("planned_shots").value;
  $("sum-basic").textContent = `${modeName(...mode().split("|"))} · ${field("interval_s").value}초 · ${shots}컷 (${hhmm(plannedSeconds())})`;
  const turns = order.length ? `어두워지면 ${order.map((p) => LABEL[p]).join("→")} 차례로` : "순서 없음";
  $("sum-exposure").textContent = `${turns} · 셔터 ${selected("shutter_min")}~${selected("shutter_max")}`
    + ` · 조리개 ${selected("f_min")}~${selected("f_max")} · ISO ${bare("iso_min")}~${bare("iso_max")}`;
  $("sum-night").textContent = describeLanes(nightLanes()) || "안 씀";
  $("sum-etc").textContent = `밝기 목표 ${field("target_ev").value} EV · JPG ${field("jpg_keep").value}장`;
}

// ≡를 잡고 위아래로 끌어 순서를 바꾼다. 줄의 나머지는 손을 안 대 폰에서 스크롤이 된다
function renderOrder() {
  const all = [...order, ...PARAMS.filter((p) => !order.includes(p))];
  $("order").replaceChildren(...all.map((p) => {
    const on = order.includes(p);
    const row = el("li", { class: on ? "" : "off", "data-p": p });
    const handle = el("span", { class: "handle", "aria-hidden": "true" }, "≡");
    const toggle = el("input", { type: "checkbox", class: "tog", "aria-label": `${LABEL[p]} 쓰기` });
    toggle.checked = on;
    toggle.addEventListener("change", () => setOrder(toggle.checked ? [...order, p] : order.filter((x) => x !== p)));
    row.append(handle, el("span", { class: "badge" }, on ? String(order.indexOf(p) + 1) : ""),
               el("span", { class: "name" }, on ? LABEL[p] : `${LABEL[p]} (안 씀)`), toggle);
    if (on) handle.addEventListener("pointerdown", (ev) => dragRow(ev, row));
    return row;
  }));
  renderOrderHelp();
}

function setOrder(next) {
  order = next;
  renderOrder();
  onChange();
}

function dragRow(ev, row) {
  ev.preventDefault();
  const list = $("order");
  row.classList.add("dragging");
  const onRows = () => [...list.children].filter((x) => !x.classList.contains("off"));
  const move = (e) => {
    const rows = onRows();
    const target = rows.find((r) => { const b = r.getBoundingClientRect(); return e.clientY >= b.top && e.clientY < b.bottom; });
    if (!target || target === row) return;
    list.insertBefore(row, rows.indexOf(target) > rows.indexOf(row) ? target.nextSibling : target);
    onRows().forEach((r, i) => { r.querySelector(".badge").textContent = String(i + 1); });
  };
  // 줄을 옮기면 손잡이도 DOM에서 빠졌다 들어가 포인터 붙잡기가 풀린다 — 문서 전체에서 듣는다
  const up = () => {
    document.removeEventListener("pointermove", move);
    document.removeEventListener("pointerup", up);
    document.removeEventListener("pointercancel", up);
    setOrder(onRows().map((r) => r.dataset.p));
  };
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", up);
  document.addEventListener("pointercancel", up);
}

// 순서가 실제로 뭘 하는지 — 앞 것이 한계값 끝에 닿아야 다음 것을 바꾼다 (ramping.choose_move)
function renderOrderHelp() {
  const names = order.map((p) => LABEL[p]);
  const lines = names.length === 0 ? ["하나 이상 켜야 합니다"]
    : names.length === 1 ? [`어두워지거나 밝아지면 ${names[0]}만 바꿉니다.`]
    : [`어두워지면 ${names[0]}부터 바꾸고, 한계값 끝에 닿으면 ${names.slice(1).join(", 그다음 ")}로 넘어갑니다.`,
       `밝아지면 거꾸로 ${names[names.length - 1]}부터 되돌립니다.`];
  $("order-help").replaceChildren(...lines.map((t) => el("p", {}, t)));
  $("order-help").className = names.length ? "sub" : "bad-t";
}

const trueExposure = (s) => 2 ** (Math.round(Math.log2(s) * 3) / 3);

// 글 속 "셔터 최대"·"오버헤드"를 누르면 ② 노출 따라가기의 그 칸으로 간다
function goTo(name) {
  // 한계값 select는 숨어 있다 — 막대 손잡이로 간다
  const target = form().querySelector(`.knob[data-for="${name}"]`) || field(name);
  const group = target.closest("details");
  if (group) group.open = true;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
  target.focus({ preventScroll: true });
}

const jump = (text, name) => {
  const link = el("button", { type: "button", class: "link inline" }, text);
  link.addEventListener("click", () => goTo(name));
  return link;
};

// 파랑 = 쓸 수 있는 셔터, 주황 = 오버헤드, 칸 전체 = 인터벌
function drawIntervalBar(shutter, overhead, interval) {
  const pct = (v) => `${(Math.min(v, interval) / interval * 100).toFixed(2)}%`;
  const piece = (cls, from, to) => el("i", { class: cls, style: `left:${pct(from)};width:${pct(to - from)}` });
  $("interval-bar").replaceChildren(
    el("i", { class: "room", style: "width:100%" }),
    piece("shutter", 0, shutter), piece("overhead", shutter, shutter + overhead),
  );
}

// 카메라에 뜨는 셔터 값(1/3스톱) — 카메라 없이도 추천할 수 있게 둔다. 소니는 기종마다 같다
const SHUTTER_STEPS = [30, 25, 20, 15, 13, 10, 8, 6, 5, 4, 3.2, 2.5, 2, 1.6, 1.3, 1, 0.8, 0.6, 0.5, 0.4, 0.3];
// 실제 노출(30"는 약 32초) + 오버헤드가 간격 안에 드는 가장 긴 값
const longestShutter = (room) => SHUTTER_STEPS.find((s) => trueExposure(s) <= room);
const shutterText = (room) => { const s = longestShutter(room); return s ? `${s}"` : `${room.toFixed(1)}초`; };

// 인터벌보다 긴 셔터는 컨트롤러가 알아서 자른다 (간격 랩핑이면 간격 따라 같이 늘어난다).
// 정상 동작이라 경고가 아니라 안내다. 사람이 정할 것은 한계값의 셔터 최대뿐이다
function updateIntervalLine() {
  const max = +field("shutter_max").value;
  const overhead = +field("overhead_s").value;
  const interval = +field("interval_s").value;
  const line = $("interval-line");
  line.className = "sub";
  if (!(interval > 0) || !overhead) { line.textContent = ""; $("interval-bar").replaceChildren(); return; }
  const room = (i) => Math.max(i - overhead, 0);
  const fits = (i) => trueExposure(longestShutter(room(i)) || room(i));
  drawIntervalBar(Math.min(trueExposure(max), fits(interval)), overhead, interval);
  const ramp = field("interval_ramp").checked && pressedByController();
  const to = +field("interval_ramp_to_s").value;
  const longest = ramp ? Math.max(interval, to) : interval;
  const text = ramp
    ? `셔터는 ${shutterText(room(interval))}까지 → 간격 랩핑 끝 ${to}초에는 ${shutterText(room(to))}까지 (`
    : `인터벌 ${interval}초면 셔터는 ${shutterText(room(interval))}까지 (`;
  // 카메라가 없으면 셔터 최대를 고른 적이 없다 — 지금 값과 견주지 않고 추천만 한다
  const best = longestShutter(room(longest));
  const stop = cameraConnected && best && max < best ? [" · 지금 ", jump(`한계값 ${selected("shutter_max")}`, "shutter_max"), "에서 멈춤"] : [];
  line.replaceChildren(text, jump(`오버헤드 ${overhead}초`, "overhead_s"), ")",
    ...(best ? [` — 셔터 한계값 ${best}" 추천`] : []), ...stop);
}

// 셔터 막대의 빗금 — 인터벌 안에 못 끝나는 셔터 (overhead.shutter_cap).
// 간격 랩핑이면 가장 긴 간격에서 셔터가 가장 길어진다 — 그 기준으로 가린다
function updateLimitBars() {
  const from = +field("interval_s").value;
  const interval = field("interval_ramp").checked && pressedByController()
    ? Math.max(from, +field("interval_ramp_to_s").value) : from;
  const overhead = +field("overhead_s").value;
  const room = interval - overhead;
  const judge = interval > 0 && overhead > 0 && !cameraExposure();
  renderLimitBars((option) => judge && trueExposure(+option.value) > room,
                  `가장 긴 간격 ${interval}초에서 셔터는 ${room.toFixed(1)}초까지 (빗금은 못 씀)`);
}

// 간격 랩핑은 ③에 있다 — 인터벌 밑에서도 켜진 걸 알게 한 줄 남긴다
function updateIntervalRampLink() {
  const box = $("interval-ramp-link");
  box.hidden = !field("interval_ramp").checked || !pressedByController();
  if (box.hidden) return;
  const from = +field("interval_s").value;
  const to = +field("interval_ramp_to_s").value;
  box.replaceChildren(jump(`밤에는 ${to}초까지 ${to >= from ? "늘어남" : "줄어듦"} — 간격 랩핑`, "interval_ramp"));
}

async function onSave(event) {
  event.preventDefault();
  if (running) {
    const ok = await ask("촬영 중입니다. 바로 적용할까요?", { ok: "저장", detail: "다음 컷부터 새 설정으로 움직입니다." });
    if (!ok) return;
  }
  const button = $("btn-save");
  button.disabled = true;
  try {
    const config = await api("PUT", "/api/config", collect());
    saved = "";
    fill(config, await api("GET", "/api/capabilities"));
    toast("저장했습니다", "ok");
  } catch (e) {
    $("save-msg").textContent = e.message;
    $("save-msg").className = "bad-t";
    button.disabled = false;
  }
  app.refresh();
}
