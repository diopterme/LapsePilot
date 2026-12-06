// 모니터 [기준 밝기] 창. 서버는 "시작 기준에서 얼마나 옮겼나"만 받는다.
import { api } from "./api.js";
import { $, EV_MAX, EV_STEP, busy, el } from "./dom.js";

let app;

export function init(context) {
  app = context;
  $("btn-nudge").addEventListener("click", openNudge);
  $("btn-nudge-down").addEventListener("click", () => stepNudge(-EV_STEP));
  $("btn-nudge-up").addEventListener("click", () => stepNudge(+EV_STEP));
  $("btn-nudge-cancel").addEventListener("click", () => $("nudge-dialog").close());
  $("btn-nudge-ok").addEventListener("click", onNudgeOk);
  $("nudge-ev").addEventListener("input", drawNudge);
  $("btn-nudge-avg").addEventListener("click", () => setNudge(nudgeAvg()));
  $("btn-nudge-base").addEventListener("click", () => setNudge(nudgeParts(app.state() || {}).base));
}

// 서버는 "시작 기준에서 얼마나 옮겼나"만 받는다. 사람에게는 실제 밝기(0 EV = 18% 회색)로 보인다
export function nudgeParts(s) {
  const nudge = s.reference_nudge_ev ?? 0;
  if (s.reference == null) return { nudge, target: null, base: null };
  const target = s.reference + (s.reference_ramp?.offset_ev ?? 0);   // offset_ev에 옮긴 양도 들어 있다
  return { nudge, target, base: target - nudge };
}

export const evText = (v) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(2)}`;

const nudgeAvg = () => app.state()?.graph?.at(-1)?.smoothed ?? null;

function openNudge() {
  const s = app.state() || {};
  const { nudge, target, base } = nudgeParts(s);
  if (target == null) return;
  const avg = nudgeAvg();
  $("nudge-note").textContent = (nudge
    ? `시작 때 기준에서 ${evText(nudge)} 옮긴 값입니다.`
    : "시작 때 정한 기준 그대로입니다.")
    + (s.reference_ramp?.on ? " 기준밝기 랩핑이 이 값을 시간에 따라 더 옮깁니다." : "");
  $("nudge-avg").textContent = avg == null ? "—" : evText(avg);
  $("btn-nudge-avg").disabled = avg == null;
  $("nudge-base-v").textContent = evText(base);
  const [lo, hi] = nudgeRange();
  $("nudge-lo").textContent = evText(lo);
  $("nudge-base").textContent = `시작 ${evText(base)}`;
  $("nudge-hi").textContent = evText(hi);
  // 0.1 단위로 보여야 ±0.3을 눌러 0.0 같은 딱 떨어진 값에 닿는다
  $("nudge-ev").value = $("nudge-ev").dataset.opened = target.toFixed(1);
  drawNudge();
  $("nudge-dialog").showModal();
}

function nudgeRange() {
  const { base } = nudgeParts(app.state() || {});
  return [base - EV_MAX, base + EV_MAX];
}

function setNudge(value) {
  if (value == null || !Number.isFinite(value)) return;
  const [lo, hi] = nudgeRange();
  $("nudge-ev").value = Math.min(Math.max(value, lo), hi).toFixed(2).replace(/0$/, "");
  drawNudge();
}

function stepNudge(step) {
  const now = +$("nudge-ev").value;
  const [lo, hi] = nudgeRange();
  setNudge(Number.isFinite(now) ? now + step : (lo + hi) / 2);
}

// 눈금 위 세 표시와 "얼마나 바뀌나" 한 줄
function drawNudge() {
  const { target } = nudgeParts(app.state() || {});
  if (target == null) return;
  const [lo, hi] = nudgeRange();
  const x = (v) => `${(((Math.min(Math.max(v, lo), hi) - lo) / (hi - lo)) * 100).toFixed(1)}%`;
  const wanted = +$("nudge-ev").value;
  const avg = nudgeAvg();
  const scale = $("nudge-scale");
  const mark = (cls, v, label) => {
    const m = el("div", { class: `nmk ${cls}`, style: `left:${x(v)}` });
    m.append(el("i"), ...(label ? [el("span", {}, label)] : []));
    return m;
  };
  scale.replaceChildren(el("div", { class: "track" }), mark("now", target, "지금"),
    ...(avg == null ? [] : [mark("avg", avg, "최근")]),
    ...(Number.isFinite(wanted) ? [mark("new", wanted, "")] : []));
  const d = Math.round((wanted - target) * 100) / 100;
  $("nudge-what").textContent = !Number.isFinite(wanted) ? "숫자를 넣어 주세요"
    : Math.abs(d) < 0.005 ? "지금 기준 그대로"
      : `지금보다 ${Math.abs(d).toFixed(2)} ${d > 0 ? "밝게" : "어둡게"} · 한 컷에 1/3스톱씩 따라갑니다`;
}

async function onNudgeOk(event) {
  const wanted = +$("nudge-ev").value;
  const { base } = nudgeParts(app.state() || {});
  if (!Number.isFinite(wanted) || base == null) return;
  // 반올림해 보인 값을 그대로 적용하면 기준이 0.0몇 EV 틀어진다
  if ($("nudge-ev").value === $("nudge-ev").dataset.opened) { $("nudge-dialog").close(); return; }
  const [lo, hi] = nudgeRange();
  const ev = Math.min(Math.max(wanted, lo), hi) - base;
  await busy(event.currentTarget, () => api("POST", "/api/reference", { ev: Math.round(ev * 100) / 100 }));
  $("nudge-dialog").close();
  app.refresh();
}
