// 설정 ③ 밤 시간표의 글 줄과 칸마다 [시간 알아서 채우기]. settings.js가 칸 읽기(field)를 넘겨준다.
import { api } from "./api.js";
import { $ } from "./dom.js";
import { hmOf, minutesOf } from "./time.js";

// 새벽 창을 끄면 자정에 값이 낮 쪽으로 툭 되돌아간다 — 자정 넘겨 찍으면 반드시 켜야 한다
function dawnNote(field, name) {
  if (!field(name + "_dawn").checked) return " · 새벽 창 꺼짐 — 자정 넘겨 찍으면 값이 튑니다";
  const a = field(name + "_dawn_start").value;
  const b = field(name + "_dawn_end").value;
  if (!(a && b && a < b)) return " · 새벽 창의 시작이 끝보다 빨라야 합니다";
  return ` · ${a}~${b}에 원래대로 돌아옵니다`;
}

export function updateIntervalRampLine(field, pressedByController) {
  const line = $("interval-ramp-line");
  const from = +field("interval_s").value;
  const to = +field("interval_ramp_to_s").value;
  const start = field("interval_ramp_start").value;
  const end = field("interval_ramp_end").value;
  if (!field("interval_ramp").checked) { line.textContent = ""; line.className = "sub"; return; }
  if (!pressedByController) {
    line.textContent = "컨트롤러가 셔터를 누르는 방식으로 바꿔야 합니다 — 외부 릴리즈는 컨트롤러가 간격을 못 정합니다";
    line.className = "bad-t";
    return;
  }
  if (!(start && end && start < end)) {
    line.textContent = "시작이 끝보다 빨라야 합니다 (자정을 넘을 수 없습니다)";
    line.className = "bad-t";
    return;
  }
  line.textContent = `${start}에 ${from}초로 시작해 ${end}까지 ${to}초로 ${to > from ? "늘어납니다" : "줄어듭니다"}`
    + dawnNote(field, "interval_ramp");
  line.className = "sub";
}

export function updateRampLine(field) {
  const line = $("ramp-line");
  const start = field("reference_ramp_start").value;
  const end = field("reference_ramp_end").value;
  const ev = +field("reference_ramp_ev").value;
  if (!field("reference_ramp").checked) { line.textContent = ""; line.className = "sub"; return; }
  if (!(start && end && start < end)) {
    line.textContent = "시작이 끝보다 빨라야 합니다 (자정을 넘을 수 없습니다)";
    line.className = "bad-t";
    return;
  }
  line.textContent = `${start}에 시작해 ${end}까지 ${Math.abs(ev)}스톱 ${ev < 0 ? "어두워집니다" : "밝아집니다"}`
    + dawnNote(field, "reference_ramp");
  line.className = "sub";
}

// 밤 밝기를 실제로 바꾸는 건 달이다. 보름달이 떠 있으면 랩핑이 기대한 어둠이 안 온다
function moonLine(moon) {
  if (!moon) return "";
  const when = (moon.up || []).map((w) => `${w.start}~${w.end}`).join(", ");
  const lit = `${Math.round(moon.illumination * 100)}%`;
  return `\n달: ${moon.phase_name} ${lit}${when ? " · " + when + " 떠 있음" : ""}`;
}

// "HH:MM"을 분만큼 옮긴다 (하루를 넘으면 돌아간다)
const shift = (hhmm, minutes) => hmOf(minutesOf(hhmm) + minutes);
// 간격 랩핑은 야간 고정(암흑 전체)보다 이만큼 일찍 끝나고 늦게 시작한다.
// 랩핑이 끝나야 셔터 상한이 풀리고, 고정 전에 맞바꾸기로 그 칸을 쓸 컷이 있어야 한다 (2026-10-05 사용자)
const LOCK_GAP_MIN = 5;

// 칸마다 채우는 법. 못 채우면 까닭을 돌려준다. gap = 암흑 쪽 끝을 안쪽으로 당기는 분
const rampFill = (name, gap = 0) => (field, s) => {
  if (!s.sunset || !s.dark) return "이 좌표·날짜에는 완전한 암흑이 오지 않습니다";
  field(name).checked = true;
  field(name + "_start").value = s.sunset;
  field(name + "_end").value = shift(s.dark, -gap);
  // 새벽은 거울상 — 완전한 암흑이 끝나는 때부터 일출까지 되돌린다
  if (s.dark_end && s.sunrise) {
    field(name + "_dawn").checked = true;
    field(name + "_dawn_start").value = shift(s.dark_end, gap);
    field(name + "_dawn_end").value = s.sunrise;
  }
  return "";
};
const lockFill = (field, start, end) => {
  field("night_lock_start").value = start;
  field("night_lock_end").value = end;
  return "";
};
const FILL = {
  reference_ramp: rampFill("reference_ramp"),
  interval_ramp: rampFill("interval_ramp", LOCK_GAP_MIN),
  night_lock: (field, s) => (s.dark && s.dark_end ? lockFill(field, s.dark, s.dark_end)
    : "이 좌표·날짜에는 완전한 암흑이 오지 않습니다"),
  night_lock_moonless: (field, s) => {
    if (!s.dark) return "이 좌표·날짜에는 완전한 암흑이 오지 않습니다";
    if (!s.moonless) return `오늘 밤은 암흑 내내 달이 떠 있습니다 (${s.moon.phase_name} ${Math.round(s.moon.illumination * 100)}%)`;
    return lockFill(field, s.moonless.start, s.moonless.end);
  },
};

export async function fillFromSun(field, button, onChange) {
  const msg = button.closest(".night-part").querySelector(".fill-msg");
  const line = $("sun-line");
  msg.className = "sub fill-msg";
  msg.textContent = "계산 중...";
  try {
    // 고치던 좌표를 그대로 넘긴다 — 물어보려고 나머지 설정까지 저장해 버리면 안 된다
    const query = `lat=${+field("latitude").value}&lon=${+field("longitude").value}`;
    const s = await api("GET", `/api/sun?${query}`);
    const why = FILL[button.dataset.fill](field, s);
    msg.textContent = why;
    if (why) { msg.className = "bad-t fill-msg"; return; }
    onChange();
    const clock = s.time_synced ? "" : " · 컨트롤러 시계가 아직 안 맞아 날짜가 틀릴 수 있습니다";
    line.textContent = `${s.date} · 일몰 ${s.sunset} · 완전한 암흑 ${s.dark} ~ ${s.dark_end} · 일출 ${s.sunrise}`
      + moonLine(s.moon) + clock;
    line.className = s.time_synced ? "sub" : "warn-t";
  } catch (e) {
    msg.textContent = e.message;
    msg.className = "bad-t fill-msg";
  }
}
