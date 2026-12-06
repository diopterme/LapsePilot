// 하늘 막대 — 낮 12시부터 다음 날 낮 12시까지. 해 막대(실제 일몰·암흑·일출 색)는 늘 그리고,
// 켠 랩핑·야간 고정을 얹는다. 모양 둘: "over"(막대 하나에 위 선·아래 선·점선 테두리) / "lanes"(밑에 줄로).
// 밤하늘 표시(높이 곡선·별 무늬·달밤·은하수)는 기기마다 켜고 끈다.
// 설정(고치는 값)과 모니터(지금 도는 값 + 지금 금)가 같은 그림을 쓴다.
import { el } from "./dom.js";
import { skyCurve } from "./skycurve.js";
import { DAY_MIN as DAY, hmOf, minutesOf as minutes } from "./time.js";

const AXIS_START = 720;      // 밤이 가운데 오도록 낮 12시에서 시작한다
const TICKS = [12, 18, 0, 6, 12];
const GLOW = 3;              // 일몰·일출 앞뒤로 노을 색이 번지는 폭 (%)
const DARK_FALLBACK = 5;     // 암흑 시각이 없는 날(백야) 노을이 끝나는 폭 (%)
const STYLE_KEY = "lapsepilot-sky-style";
const SHOW_KEY = "lapsepilot-sky-show";
// 설정에서 켜고 끄는 밤하늘 표시. 기본은 다 켬
export const SKY_PARTS = ["curve", "stars", "moonlit", "milky"];
const ALL_ON = Object.fromEntries(SKY_PARTS.map((part) => [part, true]));
const MOONLIT_FULL = 0.1;    // 보름달 밤에 덧칠하는 진하기. 달이 덜 차면 그만큼 옅다
const MOONLIT_BASE = 0.3;    // 초승달이어도 이 비율만큼은 칠한다

const pos = (m) => ((m - AXIS_START + DAY) % DAY) / DAY;
const pct = (hhmm) => pos(minutes(hhmm)) * 100;

// 모양은 기기마다 고른다 — 폰은 좁아 줄로, 노트북은 겹쳐서 볼 수도 있다
export function skyStyle() {
  try { return localStorage.getItem(STYLE_KEY) === "lanes" ? "lanes" : "over"; } catch { return "over"; }
}
export function setSkyStyle(style) {
  try { localStorage.setItem(STYLE_KEY, style); } catch { /* 저장 못 해도 지금 화면은 바뀐다 */ }
}

export function skyShow() {
  try { return { ...ALL_ON, ...JSON.parse(localStorage.getItem(SHOW_KEY) || "{}") }; } catch { return ALL_ON; }
}
export function setSkyShow(part, on) {
  try { localStorage.setItem(SHOW_KEY, JSON.stringify({ ...skyShow(), [part]: on })); } catch { /* 저장 못 하면 다 켠 채로 둔다 */ }
}

// 흩어진 별: 타일 하나에 점을 뿌려 가로로 되풀이한다. 씨앗이 같아 늘 같은 모양이고, 색은 화면 색(--sky-star)을 따른다
function starTile(count, width, seed, mixed) {
  let s = seed;
  const random = () => {      // mulberry32
    s = (s + 0x6D2B79F5) | 0;
    let v = Math.imul(s ^ (s >>> 15), 1 | s);
    v = (v + Math.imul(v ^ (v >>> 7), 61 | v)) ^ v;
    return ((v ^ (v >>> 14)) >>> 0) / 4294967296;
  };
  return Array.from({ length: count }, () => {
    const r = 0.35 + random() * 0.55, alpha = (0.45 + random() * 0.55).toFixed(2);
    const color = mixed && random() < 0.35 ? "--sky-star-2" : "--sky-star";
    return `radial-gradient(circle at ${(random() * width).toFixed(1)}px ${(2 + random() * 28).toFixed(1)}px,`
      + `rgba(var(${color}),${alpha}) 0 ${r.toFixed(2)}px,transparent ${(r + 0.45).toFixed(2)}px)`;
  }).join(",");
}
document.head.append(Object.assign(document.createElement("style"), {
  textContent: `.sky-stars{background-image:${starTile(44, 160, 7)};background-size:160px 32px}`
    + `.sky-milky{background-image:${starTile(70, 90, 11, true)};background-size:90px 32px}`,
}));

// s는 /api/state 모양: reference_ramp·interval_ramp·night_lock. 켠 것만 줄이 된다
export function lanesFrom({ reference_ramp: ref, interval_ramp: iv, night_lock: lock }) {
  const ramp = (r) => [{ start: r.start, end: r.end }, ...(r.dawn ? [{ start: r.dawn_start, end: r.dawn_end }] : [])];
  return [
    ref?.on && { key: "ref", name: "밝기", windows: ramp(ref) },
    iv?.on && { key: "iv", name: "간격", windows: ramp(iv) },
    lock?.scheduled && { key: "lock", name: "고정", windows: [{ start: lock.start, end: lock.end }], crossesMidnight: true },
  ].filter(Boolean);
}

// 랩핑 창은 자정을 못 넘고, 새벽 창은 저녁 창 시작 전에 끝나야 한다 (Config 검사와 같다)
function spans(lane) {
  const list = lane.windows.map((w) => {
    const a = minutes(w.start), b = minutes(w.end);
    const bad = a == null || b == null || a === b || (!lane.crossesMidnight && a > b);
    return { a, b, bad, label: `${w.start}~${w.end}` };
  });
  const [dusk, dawn] = list;
  if (dawn && dawn.b > dusk.a) { dusk.bad = true; dawn.bad = true; }
  return list;
}

// 낮 12시를 넘는 창은 둘로 나눠 그린다
function pieces(a, b) {
  const x = pos(a) * 100, y = pos(b) * 100;
  return x < y ? [[x, y]] : [[x, 100], [0, y]];
}

const box = (cls, l, r, title) => el("i", {
  class: cls, title, style: `left:${l.toFixed(2)}%;width:${Math.max(r - l, 0.4).toFixed(2)}%`,
});

// 선 양 끝에 시작·끝 시각. 선 바깥에 붙여 짧은 선에서도 둘이 안 겹친다. 막대 끝에 가까우면 안쪽으로 접는다
const EDGE = 12;
function timeTags(lane) {
  return spans(lane).flatMap(({ a, b, bad }) => (a == null || b == null || bad ? [] : (() => {
    const x = pos(a) * 100, y = pos(b) * 100;
    const start = el("span", { class: x < EDGE ? "in-l" : "out-l", style: `left:${x.toFixed(2)}%` }, hmOf(a));
    const end = el("span", { class: y > 100 - EDGE ? "in-r" : "out-r", style: `left:${y.toFixed(2)}%` }, hmOf(b));
    return [start, end];
  })()));
}
const tagRow = (lane) => {
  const row = el("div", { class: "sky-tags" });
  if (lane) row.append(...timeTags(lane));
  return row;
};

// 야간 고정은 해 막대 안 가운데에 "고정 19:40~04:52" — 막대 아래 암흑 시각과 겹치지 않게
function lockTag(lock) {
  return spans(lock).flatMap(({ a, b, bad }) => {
    if (a == null || b == null || bad) return [];
    const x = pos(a) * 100;
    let y = pos(b) * 100;
    if (y < x) y += 100;
    const mid = ((x + y) / 2) % 100;
    return [el("span", { class: "sky-lock-tag", style: `left:${mid.toFixed(2)}%` }, `고정 ${hmOf(a)}~${hmOf(b)}`)];
  });
}

function laneMarks(lane, cls) {
  return spans(lane).flatMap(({ a, b, bad, label }) => (a == null || b == null ? []
    : pieces(a, b).map(([l, r]) => box(bad ? `${cls} bad` : cls, l, r, label))));
}

// moon.up = 막대(낮 12시~다음 날 낮 12시) 안에서 달이 떠 있는 때들. 서버가 자정을 넘겨 이어 준다
function moonMarks(moon, cls) {
  const lit = `달 ${Math.round((moon?.illumination || 0) * 100)}%`;
  return (moon?.up || []).flatMap(({ start, end }) => {
    const a = minutes(start), b = minutes(end);
    return a == null || b == null ? [] : pieces(a, b).map(([l, r]) => box(cls, l, r, `${lit} · ${start}~${end}`));
  });
}

// 막대 안 밤하늘: 달 떠 있는 암흑은 살짝 밝게, 달 없는 암흑은 별 무늬, 은하수가 뜬 동안은 보랏빛에 촘촘한 별
function nightMarks(sun, show) {
  const dark = sun?.dark && sun?.dark_end ? [pos(minutes(sun.dark)), pos(minutes(sun.dark_end))] : null;
  if (!dark) return [];
  const alpha = (MOONLIT_FULL * (MOONLIT_BASE + (1 - MOONLIT_BASE) * (sun.moon?.illumination || 0))).toFixed(3);
  // 막대 오른쪽 끝에서 잘린 달("…~12:00")은 끝까지 떠 있는 것이다
  const moonlit = show.moonlit ? (sun.moon?.up || []).map(({ start, end }) => {
    const a = Math.max(pos(minutes(start)), dark[0]), b = Math.min(pos(minutes(end)) || 1, dark[1]);
    return b > a && el("i", { class: "sky-moonlit", style: `left:${(a * 100).toFixed(2)}%;width:${((b - a) * 100).toFixed(2)}%;--a:${alpha}` });
  }).filter(Boolean) : [];
  const span = (cls, w) => (w ? pieces(minutes(w.start), minutes(w.end)).map(([l, r]) => box(cls, l, r, `${w.start}~${w.end}`)) : []);
  return [...moonlit, ...(show.stars ? span("sky-stars", sun.moonless) : []), ...(show.milky ? span("sky-milky", sun.milky) : [])];
}

// 해 막대 색. 해 시각을 모르면(좌표·시계 없음) 민 막대
function skyGradient(sun) {
  if (!sun?.sunset || !sun?.sunrise) return "";
  const ss = pct(sun.sunset), sr = pct(sun.sunrise);
  const dk = sun.dark ? pct(sun.dark) : ss + DARK_FALLBACK;
  const de = sun.dark_end ? pct(sun.dark_end) : sr - DARK_FALLBACK;
  const mid = (a, b) => ((a + b) / 2).toFixed(2);
  return `background:linear-gradient(90deg,var(--sky-day) 0 ${ss - GLOW}%,var(--sky-glow) ${ss}%,`
    + `var(--sky-dusk) ${mid(ss, dk)}%,var(--sky-night) ${dk}% ${de}%,var(--sky-dusk) ${mid(de, sr)}%,`
    + `var(--sky-glow) ${sr}%,var(--sky-day) ${sr + GLOW}% 100%)`;
}

// 일몰·일출은 막대 위, 암흑 시작·끝은 아래 — 한 줄에 넣으면 폰에서 글자가 겹친다
const EVENTS = { up: [["sunset", "일몰"], ["sunrise", "일출"]], down: [["dark", "암흑"], ["dark_end", "암흑 끝"]] };

function eventRow(sun, which) {
  const row = el("div", { class: `sky-ev ${which}` });
  EVENTS[which].forEach(([key, name]) => {
    if (!sun?.[key]) return;
    const tag = el("span", { style: `left:${pct(sun[key]).toFixed(2)}%` });
    tag.append(`${name} `, el("b", {}, sun[key]));
    row.append(tag);
  });
  return row;
}

// 해 시각마다 점선. 줄 모양에서 줄들을 꿰뚫어 "일몰에 시작해 암흑에 끝남"이 보이게 한다
const guides = (sun) => ["sunset", "dark", "dark_end", "sunrise"]
  .filter((k) => sun?.[k]).map((k) => el("i", { class: "sky-guide", style: `left:${pct(sun[k]).toFixed(2)}%` }));

// 지금 금 자리 (%). 설정 화면처럼 지금이 없으면 null
function nowPct(now) {
  if (now == null) return null;
  const d = new Date(now * 1000);
  return pos(d.getHours() * 60 + d.getMinutes()) * 100;
}
const nowMark = (now) => (now == null ? [] : [el("b", { class: "sky-now", style: `left:${nowPct(now).toFixed(2)}%` })]);
const curveOf = (sun, now, show) => (show.curve ? skyCurve(sun, { pct, now: nowPct(now), milky: show.milky }) : null);
const moonName = (moon) => `${moon?.phase_name ? `${moon.phase_name} ` : ""}${Math.round((moon?.illumination || 0) * 100)}%`;

function axis() {
  const row = el("div", { class: "sky-axis" });
  row.append(...TICKS.map((h, i) => el("span", { style: `left:${(i / (TICKS.length - 1)) * 100}%` }, String(h))));
  return row;
}

function sunBar(sun, extra = []) {
  const bar = el("div", { class: "sky-bar", style: skyGradient(sun) });
  bar.append(...extra);
  return bar;
}

const byKey = (lanes, key) => lanes.find((l) => l.key === key);

// 촬영 구간 { start, end } — 밤을 넘기는 게 보통이라 자정을 넘어도 된다
const shootMarks = (shoot) => (shoot ? laneMarks({ windows: [shoot], crossesMidnight: true }, "sky-seg shoot") : []);

// 막대 하나: 맨 위 선 = 촬영, 위 선 = 밝기 랩핑, 아래 선 = 간격 랩핑, 점선 테두리 = 야간 고정 (별 무늬를 안 가린다).
// 높이 곡선을 끄면 달은 예전처럼 막대 밑단 얇은 띠로 그린다
function overStyle(sun, lanes, now, shoot, show) {
  const ref = byKey(lanes, "ref"), iv = byKey(lanes, "iv"), lock = byKey(lanes, "lock");
  const curve = curveOf(sun, now, show);
  const shootLine = el("div", { class: "sky-line" });
  shootLine.append(...shootMarks(shoot));
  const top = el("div", { class: "sky-line" });
  if (ref) top.append(...laneMarks(ref, "sky-seg ref"));
  const bottom = el("div", { class: "sky-line" });
  if (iv) bottom.append(...laneMarks(iv, "sky-seg iv"));
  const body = el("div", { class: "sky-body" });
  const shootLane = shoot && { windows: [shoot], crossesMidnight: true };
  body.append(...(shoot ? [tagRow(shootLane), shootLine] : []), ...(ref ? [tagRow(ref)] : []), top,
    sunBar(sun, [...nightMarks(sun, show), ...(lock ? [...laneMarks(lock, "sky-lockbox"), ...lockTag(lock)] : []),
      ...(curve ? [] : moonMarks(sun?.moon, "sky-moon"))]),
    bottom, ...(iv ? [tagRow(iv)] : []), ...nowMark(now));
  const legend = el("div", { class: "sky-legend" });
  const free = sun?.moonless;
  [[shoot, "shoot", `맨 위 선: 촬영 ${shoot?.start}~${shoot?.end}`], [ref, "ref", "위 선: 밝기 랩핑"], [iv, "iv", "아래 선: 간격 랩핑"], [lock, "lock", "점선 테두리: 야간 고정"],
    [show.stars && sun?.dark, "stars", free ? `별 무늬: 달 없는 암흑 ${free.start}~${free.end}` : "별 무늬 없음: 암흑 내내 달이 떠 있음"],
    [show.milky && sun?.milky, "milky", `보랏빛: 은하수 ${sun?.milky?.start}~${sun?.milky?.end}`],
    [curve, "moon-line", `달 높이 · ${moonName(sun?.moon)}`], [curve && show.milky, "milky-line", "은하수 높이"],
    [!curve && sun?.moon?.up?.length, "moon", `얇은 띠: 달 ${Math.round((sun?.moon?.illumination || 0) * 100)}%`]]
    .filter(([on]) => on)
    .forEach(([, cls, text]) => { const item = el("span"); item.append(el("i", { class: cls }), text); legend.append(item); });
  return [...(curve ? [curve] : []), eventRow(sun, "up"), body, eventRow(sun, "down"), axis(), legend];
}

// 줄: 해 막대 밑에 켠 것마다 한 줄. 이름이 줄마다 붙는다. 달은 맨 위 높이 곡선으로, 곡선을 끄면 예전처럼 달 줄로
function lanesStyle(sun, lanes, now, shoot, show) {
  const row = (name, track) => {
    const r = el("div", { class: "sky-row" });
    r.append(el("span", { class: "sky-name" }, name), track);
    return r;
  };
  const track = (marks, lane) => {
    const t = el("div", { class: "sky-track" });
    t.append(...marks, ...guides(sun), ...(lane ? timeTags(lane).map((tag) => { tag.classList.add("on-track"); return tag; }) : []),
      ...nowMark(now));
    return t;
  };
  const curve = curveOf(sun, now, show);
  const moon = curve ? [] : moonMarks(sun?.moon, "sky-seg moon");
  const bar = el("div", { class: "sky-track sky-track-sun" });
  bar.append(sunBar(sun, nightMarks(sun, show)), ...nowMark(now));
  return [
    ...(curve ? [row(`달 ${Math.round((sun?.moon?.illumination || 0) * 100)}%`, curve)] : []),
    row("", eventRow(sun, "up")),
    row("해", bar),
    row("", eventRow(sun, "down")),
    ...(shoot ? [row("촬영", track(shootMarks(shoot), { windows: [shoot], crossesMidnight: true }))] : []),
    ...(moon.length ? [row(`달 ${Math.round((sun.moon.illumination || 0) * 100)}%`, track(moon))] : []),
    ...lanes.map((lane) => row(lane.name, track(laneMarks(lane, `sky-seg ${lane.key}`), lane))),
    row("", axis()),
  ];
}

export function skyBar({ sun = null, lanes = [], now = null, shoot = null } = {}) {
  const style = skyStyle(), show = skyShow();
  const wrap = el("div", { class: `sky sky-${style}` });
  wrap.append(...(style === "lanes" ? lanesStyle : overStyle)(sun, lanes, now, shoot, show));
  return wrap;
}

const LANE_NAME = { ref: "기준밝기 랩핑", iv: "간격 랩핑", lock: "야간 고정" };

// 접힌 설정 묶음·촬영 전 안내에 쓰는 한 줄: "기준밝기 랩핑 18:30~20:00 · 야간 고정 23:00~03:30"
export const describeLanes = (lanes) => lanes.map((l) => `${LANE_NAME[l.key]} ${l.windows[0].start}~${l.windows[0].end}`).join(" · ");

// 저장된 설정(/api/config 모양)을 lanesFrom이 받는 모양으로. 카메라가 노출을 쥐면 간격 랩핑만 돈다
export function configNight(c) {
  const ramp = (name) => ({
    on: c[name], start: c[`${name}_start`], end: c[`${name}_end`],
    dawn: c[`${name}_dawn`], dawn_start: c[`${name}_dawn_start`], dawn_end: c[`${name}_dawn_end`],
  });
  const camera = c.exposure_by === "camera";
  return {
    reference_ramp: camera ? null : ramp("reference_ramp"),
    interval_ramp: ramp("interval_ramp"),
    night_lock: camera ? null : { scheduled: c.night_lock_scheduled, start: c.night_lock_start, end: c.night_lock_end },
  };
}
