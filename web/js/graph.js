// 모니터 밝기 그래프 — 측정·평균·기준 세 선과 노출 바꾼 때 금.
import { $, el, hhmm } from "./dom.js";

const SVG_NS = "http://www.w3.org/2000/svg";

export function renderGraph(points, log) {
  const svg = $("graph");
  svg.replaceChildren();
  svg.hidden = points.length < 2;
  $("graph-empty").hidden = !svg.hidden;
  ["graph-hi", "graph-lo", "graph-now", "graph-t0", "graph-t1"].forEach((id) => { $(id).textContent = ""; });
  if (svg.hidden) return;
  const values = points.flatMap((p) => [p.brightness, p.smoothed, p.reference]).filter((v) => v != null);
  let lo = Math.min(...values), hi = Math.max(...values);
  if (hi - lo < 1) { const mid = (hi + lo) / 2; lo = mid - 0.5; hi = mid + 0.5; }
  // 선만으로는 얼마나 어두워졌는지 모른다 — 위아래 눈금과 지금 값을 숫자로 쓴다
  $("graph-hi").textContent = hi.toFixed(2);
  $("graph-lo").textContent = lo.toFixed(2);
  const last = points.at(-1);
  $("graph-now").replaceChildren(...[["측정", last.brightness], ["평균", last.smoothed], ["기준", last.reference]]
    .filter(([, v]) => v != null)
    .map(([name, v]) => el("span", {}, `${name} ${v.toFixed(2)}`)));
  // 가로는 시각 — 간격 랩핑으로 컷 사이가 늘어도 노출 바꾼 때 금이 제자리에 온다
  const t0 = points[0].t, t1 = last.t;
  const byTime = t0 != null && t1 > t0;
  const xt = (t) => ((t - t0) / (t1 - t0)) * 600;
  const x = (i) => (byTime ? xt(points[i].t) : (i / (points.length - 1)) * 600);
  const y = (v) => 152 - ((v - lo) / (hi - lo)) * 144;
  if (byTime) {
    $("graph-t0").textContent = hhmm(t0);
    $("graph-t1").textContent = hhmm(t1);
    log.filter((e) => e.kind === "change" && e.t >= t0 && e.t <= t1).forEach((e) => {
      const mark = document.createElementNS(SVG_NS, "line");
      Object.entries({ x1: xt(e.t), x2: xt(e.t), y1: 0, y2: 160, class: "chg", "vector-effect": "non-scaling-stroke" })
        .forEach(([k, v]) => mark.setAttribute(k, v));
      svg.append(mark);
    });
  }
  [["reference", "ref"], ["brightness", "raw"], ["smoothed", "avg"]].forEach(([key, cls]) => {
    const line = document.createElementNS(SVG_NS, "polyline");
    line.setAttribute("points", points.map((p, i) => (p[key] == null ? null : `${x(i).toFixed(1)},${y(p[key]).toFixed(1)}`))
      .filter(Boolean).join(" "));
    line.setAttribute("class", cls);
    line.setAttribute("vector-effect", "non-scaling-stroke");
    svg.append(line);
  });
}
