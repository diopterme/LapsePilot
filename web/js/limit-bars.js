// 한계값 막대 — 최소·최대 두 손잡이. 값은 숨은 select 두 개가 쥐고, 막대는 그걸 보여 주고 고친다.
// 폰은 막대 밑 값 띠로 한 칸씩 맞춘다 (노출따라가기 시안).
import { el } from "./dom.js";

const bars = [];     // { min, max, parts } — fillSelects가 새 목록을 넣을 때마다 다시 만든다

// pairs: [[이름, 최소 select, 최대 select], ...]. onPick은 값이 바뀌면 부른다
export function buildLimitBars(box, pairs, onPick) {
  bars.length = 0;
  box.replaceChildren(...pairs.map(([name, min, max]) => {
    const bar = { min, max };
    bars.push(bar);
    return buildBar(bar, name, onPick);
  }));
}

function buildBar(bar, name, onPick) {
  const labels = [...bar.min.options].map((o) => o.textContent);
  const n = labels.length;
  const pct = (i) => (n > 1 ? (i / (n - 1)) * 100 : 0);
  const val = el("span", { class: "lim-val" });
  const head = el("div", { class: "lim-head" });
  head.append(el("span", { class: "lim-name" }, name), val);
  const box = el("div", { class: "lim" });
  const note = el("div", { class: "lim-note" });
  // 카메라가 안 붙어 값 목록이 없으면 두 select가 제 값 하나씩만 가진다 — 막대 없이 글자만
  if (n < 2 || bar.max.options.length !== n) {
    box.classList.add("no-caps");
    bar.parts = { val, labels: null };
    box.append(head);
    return box;
  }

  const track = el("div", { class: "track" });
  const ticks = el("div", { class: "ticks" });
  labels.forEach((_, i) => ticks.append(el("i", { style: `left:${pct(i)}%` })));
  const blocked = el("div", { class: "blocked" });
  const fill = el("div", { class: "fill" });
  const knobs = [bar.min, bar.max].map((select, side) => {
    const knob = el("div", { class: "knob", tabindex: "0", role: "slider", "data-for": select.name,
                             "aria-label": `${name} ${side ? "최대" : "최소"}` });
    knob.append(el("span", { class: "tip" }));
    return knob;
  });
  track.append(el("div", { class: "rail" }), blocked, ticks, fill, ...knobs);
  const ends = el("div", { class: "ends" });
  ends.append(el("span", {}, labels[0]), el("span", {}, labels[n - 1]));
  const strip = el("div", { class: "lim-strip" });
  const cells = labels.map((label, i) => {
    const cell = el("button", { type: "button" }, label);
    cell.addEventListener("click", () => set(bar, nearest(bar, i), i, onPick));
    strip.append(cell);
    return cell;
  });
  box.append(head, track, ends, strip, note);
  bar.parts = { val, labels, pct, fill, blocked, knobs, note, strip, cells, moved: 1 };

  const indexAt = (x) => {
    const r = track.getBoundingClientRect();
    return Math.round(Math.min(Math.max((x - r.left) / r.width, 0), 1) * (n - 1));
  };
  track.addEventListener("pointerdown", (ev) => {
    ev.preventDefault();
    let side = knobs.indexOf(ev.target.closest(".knob"));
    if (side < 0) side = nearest(bar, indexAt(ev.clientX));
    const knob = knobs[side];
    knob.classList.add("dragging");
    knob.focus({ preventScroll: true });
    try { track.setPointerCapture(ev.pointerId); } catch { /* 오래된 브라우저 */ }
    const move = (e) => set(bar, side, indexAt(e.clientX), onPick);
    move(ev);
    const up = () => {
      knob.classList.remove("dragging");
      track.removeEventListener("pointermove", move);
      track.removeEventListener("pointerup", up);
      track.removeEventListener("pointercancel", up);
    };
    track.addEventListener("pointermove", move);
    track.addEventListener("pointerup", up);
    track.addEventListener("pointercancel", up);
  });
  knobs.forEach((knob, side) => knob.addEventListener("keydown", (ev) => {
    const d = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1 }[ev.key];
    if (!d) return;
    ev.preventDefault();
    const i = at(bar)[side] + d;
    if (i >= 0 && i < n) set(bar, side, i, onPick);
  }));
  return box;
}

const at = (bar) => [bar.min.selectedIndex, bar.max.selectedIndex];

// 누른 자리에 가까운 손잡이. 겹쳐 있으면 누른 쪽 방향
function nearest(bar, i) {
  const [lo, hi] = at(bar);
  if (lo === hi) return i < lo ? 0 : 1;
  return Math.abs(i - lo) < Math.abs(i - hi) ? 0 : 1;
}

function set(bar, side, i, onPick) {
  const [lo, hi] = at(bar);
  // 손잡이끼리 넘지 않는다 — 같은 값까지는 된다 (설정도 최소 = 최대를 받는다)
  const next = side ? Math.max(i, lo) : Math.min(i, hi);
  bar.parts.moved = side;
  const select = side ? bar.max : bar.min;
  if (select.selectedIndex === next) return;
  select.selectedIndex = next;
  onPick();
}

// isBlocked(i): 첫 막대(셔터)에서 인터벌 안에 못 들어가는 칸 — 촬영 중에 자동으로 안 쓴다
export function renderLimitBars(isBlocked, blockedNote) {
  bars.forEach((bar, row) => {
    const p = bar.parts;
    const [lo, hi] = at(bar);
    p.val.textContent = `${bar.min.selectedOptions[0]?.textContent || ""} ~ ${bar.max.selectedOptions[0]?.textContent || ""}`;
    if (!p.labels) return;
    p.fill.style.left = `${p.pct(lo)}%`;
    p.fill.style.width = `${p.pct(hi) - p.pct(lo)}%`;
    [lo, hi].forEach((i, side) => {
      p.knobs[side].style.left = `${p.pct(i)}%`;
      p.knobs[side].firstChild.textContent = p.labels[i];
    });
    const first = row === 0 ? p.labels.findIndex((_, i) => isBlocked(bar.min.options[i])) : -1;
    p.blocked.hidden = first < 0;
    if (first >= 0) {
      p.blocked.style.left = `${p.pct(first)}%`;
      p.blocked.style.width = `${100 - p.pct(first)}%`;
    }
    p.note.textContent = first >= 0 && hi >= first ? blockedNote : "";
    p.cells.forEach((cell, i) => {
      cell.className = i === lo || i === hi ? "end" : (i > lo && i < hi ? "in" : "");
      if (first >= 0 && i >= first) cell.classList.add("no");
    });
    const focus = p.cells[p.moved ? hi : lo];
    if (p.strip.clientWidth) p.strip.scrollLeft = focus.offsetLeft - p.strip.clientWidth / 2 + focus.offsetWidth / 2;
  });
}
