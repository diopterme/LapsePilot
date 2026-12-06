// 모니터 밤 시간표 — 해 막대 위에 실제로 찍은 구간과 그동안 돈 랩핑·고정만 얹는다.
import { api } from "./api.js";
import { lanesFrom, skyBar } from "./daybar.js";
import { $, el, hhmm } from "./dom.js";
import { planOf, secondsFor } from "./plan.js";
import { DAY_MIN, hmOf, minutesOf } from "./time.js";

const SUN_REFRESH_S = 600;       // 해·달 시각은 하루에 한 번 바뀐다 — 10분마다면 넉넉하다

let sun = null;
let sunAt = 0;
let sunLoading = false;

// 밤 시간표의 촬영 선 — 실제로 시작한 시각부터 예상 끝까지. 촬영 전에는 없다
// (설정의 시작 시각은 걸리는 시간을 재는 값이지 실제 시작이 아니다)
function shootSpan(s) {
  const c = s.config || {};
  if (!s.running || !s.started_at || !c.planned_shots) return null;
  const now = new Date(s.now * 1000);
  const left = secondsFor(planOf(c, `${now.getHours()}:${now.getMinutes()}`), Math.max(0, c.planned_shots - (s.cut ?? 0)));
  return { start: hhmm(s.started_at), end: hhmm(s.now + left) };
}

// 설정한 창에서 촬영 구간과 겹친 부분만 — 실제로 랩핑·고정이 돈 시각. 자정을 넘어도 된다
function clip(window, shoot) {
  const s0 = minutesOf(shoot.start);
  const length = (minutesOf(shoot.end) - s0 + DAY_MIN) % DAY_MIN;
  const from = (minutesOf(window.start) - s0 + DAY_MIN) % DAY_MIN;
  const span = (minutesOf(window.end) - minutesOf(window.start) + DAY_MIN) % DAY_MIN;
  // 창이 촬영 시작보다 먼저 열렸으면 하루 앞당겨 본다
  for (const a of [from, from - DAY_MIN]) {
    const lo = Math.max(a, 0), hi = Math.min(a + span, length);
    if (hi > lo) return { start: hmOf(s0 + lo), end: hmOf(s0 + hi) };
  }
  return null;
}

// 좌표는 서버 설정 값을 쓴다 — 물을 때 넘기지 않는다
async function loadSun(now) {
  if (sunLoading || (sun && now - sunAt < SUN_REFRESH_S)) return;
  sunLoading = true;
  try {
    sun = await api("GET", "/api/sun");
    sunAt = now;
  } catch {
    sunAt = now;        // 실패해도 10분 뒤에 다시 — 1초마다 두드리지 않는다
  } finally {
    sunLoading = false;
  }
}

// 해 막대는 늘. 켠 것만 얹는다. 촬영 전에는 저장된 설정으로 그린다.
// 카메라가 노출을 쥐면 기준밝기 랩핑·야간 고정은 안 돈다
export function renderTimetable(s) {
  const now = s.now ?? Date.now() / 1000;     // 촬영 전 상태에는 now가 없다 — 폰 시계로 긋는다
  loadSun(now);
  if (!s.running) {           // 촬영 전엔 찍은 게 없다 — 해·달만
    $("monitor-daybar").replaceChildren(skyBar({ sun, lanes: [], now }));
    $("timetable-lines").replaceChildren();
    return;
  }
  const camera = s.exposure_by === "camera";
  const night = {
    reference_ramp: camera ? null : s.reference_ramp,
    interval_ramp: s.trigger === "usb" ? s.interval_ramp : null,
    night_lock: camera ? null : s.night_lock,
  };
  const shoot = shootSpan(s);
  const lanes = lanesFrom(night)
    .map((lane) => ({ ...lane, windows: shoot ? lane.windows.map((w) => clip(w, shoot)).filter(Boolean) : [] }))
    .filter((lane) => lane.windows.length);
  const dawn = (r) => (r.dawn ? ` · 새벽 ${r.dawn_start}~${r.dawn_end} 되돌림` : "");
  const sign = (v) => `${v > 0 ? "+" : ""}${v}`;
  const ref = night.reference_ramp, iv = night.interval_ramp, lock = night.night_lock;
  const lines = [
    ref?.on && `기준밝기 랩핑 ${ref.start}~${ref.end} · 지금 ${sign((ref.offset_ev || 0).toFixed(2))} EV (끝까지 ${sign(ref.ev)})${dawn(ref)}`,
    iv?.on && `간격 랩핑 ${iv.start}~${iv.end} · 지금 ${s.interval_s}초 (${iv.from_s} → ${iv.to_s}초)${dawn(iv)}`,
    lock?.scheduled && `야간 고정 ${lock.start}~${lock.end} ${lock.released ? "· 풀어 둠 (이번 밤만)" : lock.active && !lock.manual ? "· 지금 고정 중" : "예약"}`,
  ].filter(Boolean);
  $("monitor-daybar").replaceChildren(skyBar({ sun, lanes, now, shoot }));
  $("timetable-lines").replaceChildren(...lines.map((t) => el("div", { class: "sub" }, t)));
}
