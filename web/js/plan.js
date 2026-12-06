// 찍는 시간 ↔ 컷 수. 간격 랩핑이면 시각마다 간격이 달라 컷을 하나씩 밟아 간다
// (controller.current_interval · ramping.ramp_progress와 같은 셈).
// p = { start: "19:00", interval: 20, ramp: null | { start, end, dawnStart, dawnEnd, to } }

import { DAY_MIN, minutesOf } from "./time.js";

// 0(낮) -> 1(밤) -> 0(낮). 새벽 창이 없으면 자정에 0으로 돌아간다
function rampProgress(now, r) {
  const ds = minutesOf(r.dawnStart), de = minutesOf(r.dawnEnd);
  if (ds != null && de != null) {
    if (now <= ds) return 1;
    if (now < de) return 1 - (now - ds) / (de - ds);
  }
  const first = minutesOf(r.start), last = minutesOf(r.end);
  if (now <= first) return 0;
  if (now >= last) return 1;
  return (now - first) / (last - first);
}

function intervalAt(p, elapsed, startMin) {
  if (!p.ramp || startMin == null) return p.interval;
  const now = Math.floor(startMin + elapsed / 60) % DAY_MIN;
  return Math.round((p.interval + rampProgress(now, p.ramp) * (p.ramp.to - p.interval)) * 10) / 10;
}

export function secondsFor(p, shots) {
  if (!(p.interval > 0) || !(shots > 0)) return 0;
  const startMin = minutesOf(p.start);
  let t = 0;
  for (let i = 0; i < shots; i += 1) t += intervalAt(p, t, startMin);
  return t;
}

// /api/config 모양에서. 간격 랩핑은 컨트롤러가 셔터를 누를 때만 돈다 (Config가 막는다)
export const planOf = (c, start = c.planned_start) => ({
  start,
  interval: +c.interval_s,
  ramp: c.interval_ramp && c.trigger === "usb" ? {
    start: c.interval_ramp_start, end: c.interval_ramp_end,
    dawnStart: c.interval_ramp_dawn ? c.interval_ramp_dawn_start : null,
    dawnEnd: c.interval_ramp_dawn ? c.interval_ramp_dawn_end : null,
    to: +c.interval_ramp_to_s,
  } : null,
});

// 시간에 가장 가까운 컷 수
export function shotsFor(p, seconds) {
  if (!(p.interval > 0) || !(seconds > 0)) return 0;
  const startMin = minutesOf(p.start);
  let t = 0, n = 0;
  while (t < seconds) {
    const step = intervalAt(p, t, startMin);
    if (seconds - t < step / 2) break;
    t += step;
    n += 1;
  }
  return Math.max(1, n);
}
