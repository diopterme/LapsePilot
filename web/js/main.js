// 1초마다 /api/state를 물어 네 화면에 나눠 준다 (기준 계획서 8.2 "화면 갱신 방법").
import { api, DEMO } from "./api.js";
import { $, el } from "./dom.js";
import * as check from "./check.js";
import * as monitor from "./monitor.js";
import * as controller from "./controller.js";
import * as settings from "./settings.js";
import * as wifi from "./wifi.js";
import { applyTheme, syncThemeColor } from "./theme.js";

// 촬영 전에는 점검·설정을 만지는 중이라 바로바로. 촬영 중에는 폰 데이터를 아끼려고 3초 — 남은 초는 모니터가 혼자 센다
const POLL_IDLE_MS = 1000;
const POLL_RUNNING_MS = 3000;
const FAIL_LIMIT = 3;       // 3번 연속 실패하면 "연결 끊김" — 옛 "정상"을 계속 보여주면 제일 위험하다
const NIGHT_KEY = "lapsepilot-night";
const TABS = ["monitor", "check", "settings", "controller", "wifi", "about"];

let currentTab = null;
let failures = 0;
let lastOkAt = null;
let lastState = null;
// 마지막으로 받은 그래프·기록과 그 판 번호. 같은 판이면 서버가 둘을 빼고 보낸다 (폰 데이터)
let kept = null;
let pollTimer = null;
let stopped = false;     // 프로그램을 끈 뒤 — 더 묻지 않는다

// 기기 화면(컨트롤러 · 와이파이)은 메뉴판 안에 있다 — 거기 있을 땐 ☰가 켜진다
const DEVICE_TABS = ["controller", "wifi", "about"];

function setDrawer(open) {
  $("drawer").classList.toggle("open", open);
  $("drawer-shade").hidden = !open;
  $("nav-menu").setAttribute("aria-expanded", String(open));
}

function show(tab) {
  if (!TABS.includes(tab)) return;
  currentTab = tab;
  setDrawer(false);
  document.querySelectorAll("#tabs button[data-tab], .d-item.device").forEach((b) => b.classList.toggle("on", b.dataset.tab === tab));
  $("nav-menu").classList.toggle("on", DEVICE_TABS.includes(tab));
  document.querySelectorAll("main > section").forEach((s) => { s.hidden = s.id !== tab; });
  history.replaceState(null, "", `${location.search}#${tab}`);   // 새로고침해도 보던 메뉴 그대로
  if (tab === "settings") settings.open();
  if (tab === "wifi") wifi.open();
  renderDots(lastState);
  window.scrollTo(0, 0);
}

function isNight() {
  return document.documentElement.hasAttribute("data-night");
}

function setNight(on) {
  document.documentElement.toggleAttribute("data-night", on);
  syncThemeColor();
  try { localStorage.setItem(NIGHT_KEY, on ? "1" : "0"); } catch { /* 저장 못 해도 지금 화면은 바뀐다 */ }
  $("nav-night").setAttribute("aria-pressed", String(on));
}

function stop() {
  stopped = true;
  clearTimeout(pollTimer);
}

const app = { show, stop, refresh: poll, state: () => lastState, checkFailures: check.failureCount, checked: check.checked };

function worst(reasons) {
  if (reasons.some((r) => r.level === "bad")) return "bad";
  return reasons.length ? "warn" : null;
}

// 내 컴퓨터는 와이파이를 사람이 직접 잡는다 — 메뉴판에 와이파이 대신 "이 프로그램" 칸
function renderDrawer(s) {
  document.querySelector('.d-item[data-tab="wifi"]').hidden = !!s.desktop;
  $("d-app").hidden = !s.desktop;
  $("d-app-url").replaceChildren(...(s.lan_ip
    ? [el("span", {}, `http://${s.lan_ip}`), el("span", {}, location.port ? `:${location.port}` : "")]
    : ["네트워크에 연결되지 않음"]));
}

function renderDots(state) {
  const reasons = monitor.visibleReasons(state);
  const dots = {
    monitor: worst(reasons.filter((r) => r.where !== "controller")),
    check: check.failureCount() ? "bad" : null,
    controller: worst(reasons.filter((r) => r.where === "controller")),
  };
  const put = (b, dot) => { if (dot) b.dataset.dot = dot; else delete b.dataset.dot; };
  document.querySelectorAll("#tabs button[data-tab], .d-item.device").forEach((b) => {
    put(b, b.dataset.tab === currentTab ? null : dots[b.dataset.tab]);
  });
  // 기기 문제는 메뉴판 안에 있어 안 보인다 — ☰ 위에 점을 띄운다
  put($("nav-menu"), DEVICE_TABS.includes(currentTab) ? null : worst(reasons.filter((r) => r.where === "controller")));
}

function withHistory(s) {
  if ("graph" in s) {
    kept = s.history ? { tag: s.history, graph: s.graph, log: s.log, warnings: s.warnings } : null;
    return s;
  }
  return { ...s, graph: kept.graph, log: kept.log, warnings: kept.warnings };
}

let polling = false;

// 화면이 안 보이면(다른 앱·화면 꺼짐·다른 탭) 묻지 않는다. 다시 보이면 바로 묻는다
function schedule() {
  clearTimeout(pollTimer);
  if (stopped || document.hidden) return;
  pollTimer = setTimeout(poll, lastState?.running ? POLL_RUNNING_MS : POLL_IDLE_MS);
}

async function poll() {
  if (polling || stopped) return;      // 앞 요청이 아직 안 끝났다 — 겹쳐 보내면 늦게 온 옛 답이 새 화면을 덮는다
  polling = true;
  try {
    await pollOnce();
  } finally {
    polling = false;
    schedule();
  }
}

async function pollOnce() {
  let state;
  try {
    state = await api("GET", kept ? `/api/state?h=${encodeURIComponent(kept.tag)}` : "/api/state");
  } catch {
    failures += 1;
    if (failures >= FAIL_LIMIT) monitor.renderOffline(lastOkAt);
    return;
  }
  if (stopped) return;
  failures = 0;
  lastOkAt = Date.now() / 1000;
  state = withHistory(state);
  lastState = state;
  // 주소에 메뉴가 없으면 늘 모니터 — 촬영 전이면 모니터가 점검으로 안내한다 (화면 재구성 계획서 5장)
  if (currentTab === null) show(TABS.includes(location.hash.slice(1)) ? location.hash.slice(1) : "monitor");
  monitor.render(state);
  check.render(state);
  settings.render(state);
  controller.render(state);
  renderDrawer(state);
  renderDots(state);
}

document.querySelectorAll("[data-tab]").forEach((b) => b.addEventListener("click", () => show(b.dataset.tab)));
$("nav-night").addEventListener("click", () => setNight(!isNight()));
$("nav-menu").addEventListener("click", () => setDrawer(!$("drawer").classList.contains("open")));
$("drawer-shade").addEventListener("click", () => setDrawer(false));
document.addEventListener("keydown", (e) => { if (e.key === "Escape") setDrawer(false); });
[monitor, check, settings, controller, wifi].forEach((view) => view.init(app));
applyTheme();
setNight(isNight());

// 파이에 처음 깔고 열면 처음 설정부터. ☰ → 처음 설정으로 다시 들어간다
if (!DEMO) {
  api("GET", "/api/setup").then((s) => {
    if (s.pi && !s.password_set) location.replace("/setup");
    $("d-setup").hidden = !s.pi;
    $("about-version").textContent = s.version;
  }).catch(() => {});
}
$("d-setup").addEventListener("click", () => { location.href = "/setup"; });
// 모니터 모드(파이 안 크로미움, localhost)는 뒤로 가기가 없다 — 바깥 링크를 열면 못 돌아온다. 주소 글만 남긴다
if (location.hostname === "localhost") document.querySelectorAll("#about a").forEach((a) => a.removeAttribute("href"));

// 시각만 맞춰도 컨트롤러 시간대가 다르면 예약·랩핑이 몇 시간 어긋난다 — 시간대도 같이 보낸다
if (!DEMO) api("POST", "/api/time", { epoch_ms: Date.now(), tz_offset_min: -new Date().getTimezoneOffset() }).catch(() => {});
document.addEventListener("visibilitychange", () => { if (document.hidden) clearTimeout(pollTimer); else poll(); });
poll();
