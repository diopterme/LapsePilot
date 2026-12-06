// 하늘 막대 위 높이 곡선 — 달과 은하수 중심이 얼마나 높이 떠 있나. 달 모양은 지금 달이 있는 자리에 둔다.
// 가로는 하늘 막대와 같은 축이라 시각을 %로 바꾸는 pct를 daybar가 넘겨준다.
import { el } from "./dom.js";
import { DAY_MIN } from "./time.js";

const SVG = "http://www.w3.org/2000/svg";
const WIDTH = 1000;          // 그림 안 가로 눈금 (화면 폭에 맞춰 늘어난다)
const HEIGHT = 64;           // style.css .sky-curve 높이와 같다
const TOP_PAD = 8;
const BOTTOM_PAD = 2;
const ZENITH = 90;
const GRID = [30, 60];
const MOON_SIZE = 16;
const RISE_EARLY = (60 / DAY_MIN) * 100;   // 일몰 한 시간 전부터 뜨는 달만 뜨는 시각을 적는다 (%)
const LABEL_FLIP = 70;                  // 이보다 오른쪽에서 시작하는 글자는 왼쪽으로 뻗는다 (%)

const y = (elevation) => HEIGHT - BOTTOM_PAD - (Math.max(elevation, 0) / ZENITH) * (HEIGHT - TOP_PAD - BOTTOM_PAD);

function svg(tag, attrs) {
  const node = document.createElementNS(SVG, tag);
  Object.entries(attrs).forEach(([k, v]) => node.setAttribute(k, v));
  return node;
}

// 이어진 칸끼리 묶는다: [[i, i+1, ...], ...]
function runs(count, keep) {
  const list = [];
  for (let i = 0; i < count; i += 1) {
    if (!keep(i)) continue;
    if (i > 0 && keep(i - 1)) list[list.length - 1].push(i);
    else list.push([i]);
  }
  return list.filter((run) => run.length > 1);
}

// 달 모양: 밝은 쪽 반원 + 명암 경계(타원). 북반구에서 차는 달은 오른쪽이 밝다
export function moonShape(moon) {
  const size = MOON_SIZE;
  const fraction = (moon.phase || 0) / 28;
  const c = size / 2, r = c - 1;
  const rx = (Math.abs(Math.cos(2 * Math.PI * fraction)) * r).toFixed(2);
  const gibbous = (moon.illumination || 0) > 0.5 ? 1 : 0;
  const root = svg("svg", { width: size, height: size, viewBox: `0 0 ${size} ${size}`, "aria-hidden": "true" });
  root.append(
    svg("circle", { class: "sky-moon-disc", cx: c, cy: c, r }),
    svg("path", {
      class: "sky-moon-lit", d: `M${c} ${c - r}A${r} ${r} 0 0 1 ${c} ${c + r}A${rx} ${r} 0 0 ${gibbous} ${c} ${c - r}Z`,
      ...(fraction > 0.5 ? { transform: `translate(${size} 0) scale(-1 1)` } : {}),
    }),
  );
  return root;
}

const label = (cls, left, top, ...content) => {
  const tag = el("span", { class: cls, style: `left:${left.toFixed(2)}%;top:${top.toFixed(1)}px` });
  tag.append(...content);
  return tag;
};

function hitsMoon(tag, box) {
  const a = tag.getBoundingClientRect();
  return [...box.querySelectorAll(".sky-curve-pin, .sky-curve-alt")].some((node) => {
    const b = node.getBoundingClientRect();
    return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
  });
}

// now = 지금 금 자리(%) 또는 null(설정 화면). milky = 은하수도 그리나
export function skyCurve(sun, { pct, now = null, milky = true }) {
  const track = sun?.track;
  const count = track?.moon?.length || 0;
  if (count < 2) return null;
  const x = (i) => (i / (count - 1)) * 100;
  const points = (run, values) => run.map((i) => `${((i / (count - 1)) * WIDTH).toFixed(1)},${y(values[i]).toFixed(1)}`).join(" ");
  const line = (cls, run, values) => svg("polyline", { class: cls, points: points(run, values) });
  const between = (a, b) => (a && b ? (i) => x(i) >= pct(a) && x(i) <= pct(b) : () => false);

  const chart = svg("svg", { viewBox: `0 0 ${WIDTH} ${HEIGHT}`, preserveAspectRatio: "none" });
  const box = el("div", { class: "sky-curve" });
  GRID.forEach((deg) => box.append(
    el("i", { class: "sky-curve-grid", style: `top:${y(deg)}px` }),
    el("span", { class: "sky-curve-deg", style: `top:${y(deg)}px` }, `${deg}°`)));
  box.append(chart);

  // 은하수: 떠 있는 동안은 점선, 암흑이라 실제로 보이는 동안은 굵은 선
  const core = milky && sun.milky ? sun.milky : null;
  if (milky && track.milky?.length === count) {
    const seen = between(core?.start, core?.end);
    chart.append(...runs(count, (i) => track.milky[i] > 0).map((run) => line("sky-curve-milky faint", run, track.milky)),
      ...runs(count, (i) => track.milky[i] > 0 && seen(i)).map((run) => line("sky-curve-milky", run, track.milky)));
  }
  // 달: 낮에 떠 있는 동안은 흐리게
  const night = between(sun.civil_dusk || sun.sunset, sun.civil_dawn || sun.sunrise);
  chart.append(...runs(count, (i) => track.moon[i] > 0).map((run) => line("sky-curve-moon faint", run, track.moon)),
    ...runs(count, (i) => track.moon[i] > 0 && night(i)).map((run) => line("sky-curve-moon", run, track.moon)));

  let milkyTag = null;
  if (core) {
    const left = pct(core.start), flip = left > LABEL_FLIP;
    const start = track.milky[Math.round((left / 100) * (count - 1))];
    milkyTag = label(`sky-curve-milky-tag${flip ? " flip" : ""}`, flip ? pct(core.end) : left, Math.max(y(start) - 17, 0),
      "은하수 ", el("b", {}, `${core.start}~${core.end}`));
    box.append(milkyTag);
  }

  // 달이 밤에 뜨면 뜨는 시각을 적고, 달 모양은 지금 있는 자리(아직 안 떴으면 뜨는 자리)에 둔다.
  // 지금이 없는 설정 화면에서는 달이 밤에 처음 보이는 자리에 둔다
  const moon = sun.moon || {};
  const riseText = (moon.up || []).map((w) => w.start).find((t) => t !== "12:00");
  const rise = riseText && sun.sunset && sun.sunrise && pct(riseText) >= pct(sun.sunset) - RISE_EARLY
    && pct(riseText) <= pct(sun.sunrise) ? pct(riseText) : null;
  const here = now == null ? null : Math.round((now / 100) * (count - 1));
  const up = here != null && track.moon[here] > 0;
  const waiting = rise != null && !up && (now == null || now < rise);
  if (rise != null) box.append(label(`sky-curve-rise${waiting ? " by-moon" : ""}`, rise, HEIGHT - 16, "↑", el("b", {}, riseText)));
  if (up) {
    box.append(label("sky-curve-pin", x(here), y(track.moon[here]), moonShape(moon)),
      label("sky-curve-alt", x(here), Math.max(y(track.moon[here]) - 23, -4), `${Math.round(track.moon[here])}°`));
  } else if (waiting && now != null) {
    box.append(label("sky-curve-pin", rise, y(0) - MOON_SIZE / 2 + 1, moonShape(moon)));
  } else if (now == null) {
    const first = track.moon.findIndex((elevation, i) => elevation > 0 && night(i));
    if (first >= 0) box.append(label("sky-curve-pin", x(first), Math.min(y(track.moon[first]), y(0) - MOON_SIZE / 2 + 1), moonShape(moon)));
  }
  if (now != null) box.append(el("i", { class: "sky-curve-now", style: `left:${now.toFixed(2)}%` }));
  // 글자 폭은 화면에 붙어야 안다. 달과 겹치면 은하수 글자를 숨긴다 — 같은 시각이 막대 아래 설명에도 있다
  if (milkyTag) requestAnimationFrame(() => { milkyTag.style.visibility = hitsMoon(milkyTag, box) ? "hidden" : ""; });
  return box;
}
