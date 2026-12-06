// 모니터 [노출 바꾸기] 창. 셔터·조리개·ISO를 같이 고르고 다음 사진이 들어온 직후 한 번에 바꾼다.
// 고를 수 있는 값은 서버가 준다 (한계값 안 + 인터벌 안에 끝나는 셔터까지).
import { api } from "./api.js";
import { $, LABEL, PARAMS, busy, el, toast } from "./dom.js";

let app;
let choices = null;     // { param: { values, evs, current } }
let picked = {};        // param -> 사다리 칸

export function init(context) {
  app = context;
  $("btn-exposure").addEventListener("click", open);
  $("btn-exposure-reset").addEventListener("click", () => { reset(); draw(); });
  $("btn-exposure-cancel").addEventListener("click", () => $("exposure-dialog").close());
  $("btn-exposure-ok").addEventListener("click", apply);
}

function reset() {
  picked = Object.fromEntries(PARAMS.map((p) => [p, choices[p].current]));
}

async function open(event) {
  const got = await busy(event.currentTarget, () => api("GET", "/api/exposure"));
  if (!got) return;       // busy가 이미 알렸다
  choices = got;
  reset();
  draw();
  $("exposure-dialog").showModal();
}

// 사진이 밝아지는 쪽이 + — 1/3스톱 단위로 읽는다
function evText(d) {
  const thirds = Math.round(d * 3);
  if (thirds === 0) return "그대로";
  const whole = Math.trunc(Math.abs(thirds) / 3), part = Math.abs(thirds) % 3;
  const amount = (whole ? String(whole) : "") + (part ? `${whole ? " " : ""}${part}/3` : "");
  return `${thirds > 0 ? "+" : "−"}${amount}스톱 ${thirds > 0 ? "밝게" : "어둡게"}`;
}

function draw() {
  let total = 0;
  $("exposure-rows").replaceChildren(...PARAMS.map((p) => {
    const c = choices[p], i = picked[p];
    total += c.evs[i] - c.evs[c.current];
    const step = (d) => {
      const b = el("button", { class: "btn", "aria-label": `${LABEL[p]} ${d < 0 ? "앞" : "뒤"} 칸` }, d < 0 ? "‹" : "›");
      b.disabled = i + d < 0 || i + d >= c.values.length;
      b.addEventListener("click", () => { picked[p] = i + d; draw(); });
      return b;
    };
    const value = el("div", { class: `exp-val${i === c.current ? "" : " changed"}` });
    value.append(el("div", { class: "v" }, c.values[i]), el("div", { class: "was" }, i === c.current ? "지금 값" : `지금 ${c.values[c.current]}`));
    const stepper = el("div", { class: "exp-step" });
    stepper.append(step(-1), value, step(+1));
    const row = el("div", { class: "exp-row" });
    row.append(el("div", { class: "k" }, LABEL[p]), stepper);
    return row;
  }));
  $("exposure-total").textContent = evText(total);
  $("btn-exposure-ok").disabled = PARAMS.every((p) => picked[p] === choices[p].current);
}

async function apply(event) {
  const body = Object.fromEntries(PARAMS.filter((p) => picked[p] !== choices[p].current).map((p) => [p, picked[p]]));
  if (!await busy(event.currentTarget, () => api("POST", "/api/exposure", body))) return;
  $("exposure-dialog").close();
  toast("다음 사진이 들어오면 바꿉니다", "ok");
  app.refresh();
}
