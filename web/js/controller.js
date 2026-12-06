// 컨트롤러 화면 (웹화면 계획 7장). 지금 값만. 맥에서는 온도·느려짐·전원이 "—" — 고장이 아니다.
import { api } from "./api.js";
import { $, ask, busy, bytes, duration, el, toast } from "./dom.js";

const TEMP_WARN_C = 70;    // system.py와 같은 값
const TEMP_BAD_C = 80;
const DISK_WARN_BYTES = 1e9;
const DISK_BAD_BYTES = 2e8;
const PERCENT_WARN = 90;

let running = false;
let app = null;

export function init(appApi) {
  app = appApi;
  $("btn-quit").addEventListener("click", (e) => quit(e.currentTarget));
  $("btn-shutdown").addEventListener("click", (e) => power(e.currentTarget, "shutdown"));
  $("btn-reboot").addEventListener("click", (e) => power(e.currentTarget, "reboot"));
}

function flagText(now, past, nowText, pastText) {
  if (now == null) return ["—", ""];
  if (now) return [nowText, "bad-t"];
  if (past) return [`지금 정상 · ${pastText}`, "warn-t"];
  return ["지금 정상 · 켜진 뒤 없음", "ok-t"];
}

function meter(label, value, ratio, level) {
  const box = el("div");
  const row = el("div", { class: "kv" });
  row.append(el("span", {}, label), el("span", {}, value));
  box.append(row);
  if (ratio != null) {
    const bar = el("div", { class: `meter ${level}` });
    const fill = el("i");
    fill.style.width = `${Math.min(100, Math.max(0, ratio * 100))}%`;
    bar.append(fill);
    box.append(bar);
  }
  return box;
}

const percentLevel = (p) => (p != null && p >= PERCENT_WARN ? "warn" : "");

export function render(s) {
  running = !!s.running;
  const sys = s.system || {};

  $("controller-power-card").hidden = !sys.raspberry_pi;

  const temp = sys.temp_c;
  const tempLevel = temp == null ? "" : temp >= TEMP_BAD_C ? "bad-t" : temp >= TEMP_WARN_C ? "warn-t" : "ok-t";
  $("controller-temp").textContent = temp == null ? "—" : `${temp.toFixed(0)}°C`;
  $("controller-temp").className = `temp ${tempLevel}`;
  $("controller-temp-text").textContent = temp == null ? "이 기기에서는 온도를 못 읽습니다"
    : temp >= TEMP_BAD_C ? "너무 뜨겁습니다 — 컨트롤러가 스스로 느려집니다"
      : temp >= TEMP_WARN_C ? "뜨거워지고 있습니다" : "온도 정상";

  const [throttle, throttleCls] = flagText(sys.throttled_now, sys.throttled_past, "지금 느려지는 중", "켜진 뒤 느려진 적 있음");
  $("controller-throttle").textContent = throttle;
  $("controller-throttle").className = throttleCls;
  const [power, powerCls] = flagText(sys.under_voltage_now, sys.under_voltage_past, "지금 모자람", "켜진 뒤 모자란 적 있음");
  $("controller-power").textContent = power;
  $("controller-power").className = powerCls;

  // 노트북만 배터리가 있다. 밤새 찍다가 꺼지면 촬영도 멈춘다
  const hasBattery = sys.battery_percent != null;
  $("controller-battery-row").hidden = !hasBattery;
  if (hasBattery) {
    $("controller-battery").textContent = `${sys.battery_percent.toFixed(0)}% · ${sys.battery_plugged ? "전원 연결됨" : "배터리로 도는 중"}`;
    $("controller-battery").className = sys.battery_plugged ? "ok-t" : "warn-t";
  }

  const free = sys.disk_free_bytes, total = sys.disk_total_bytes;
  const diskLevel = free == null ? "" : free < DISK_BAD_BYTES ? "bad" : free < DISK_WARN_BYTES ? "warn" : "";
  $("controller-meters").replaceChildren(
    meter("저장공간", free == null ? "—" : `${bytes(free)} 남음`, total ? 1 - free / total : null, diskLevel),
    meter("CPU", sys.cpu_percent == null ? "—" : `${sys.cpu_percent.toFixed(0)}%`,
      sys.cpu_percent == null ? null : sys.cpu_percent / 100, percentLevel(sys.cpu_percent)),
    meter("메모리", sys.mem_percent == null ? "—" : `${sys.mem_percent.toFixed(0)}%`,
      sys.mem_percent == null ? null : sys.mem_percent / 100, percentLevel(sys.mem_percent)),
    meter("켜진 지", sys.uptime_s == null ? "—" : duration(sys.uptime_s), null, ""),
  );
}

async function power(button, action) {
  if (running) {
    toast("먼저 촬영을 멈추세요");
    return;
  }
  const shutdown = action === "shutdown";
  const ok = await ask(shutdown ? "컨트롤러를 끌까요?" : "컨트롤러를 다시 켤까요?", {
    ok: shutdown ? "끄기" : "다시 켜기",
    danger: true,
    detail: shutdown ? "다시 켜려면 전원을 뺐다 꽂아야 합니다." : "1~2분 동안 화면이 끊깁니다.",
  });
  if (!ok) return;
  const done = await busy(button, () => api("POST", `/api/system/${action}`));
  if (!done) return;
  // ponytail: "초록 불" 문구는 실제 컨트롤러로 확인하고 고친다 (웹화면 계획 14장)
  $("controller-power-msg").textContent = shutdown
    ? "컨트롤러가 꺼지는 중입니다. 초록 불이 깜빡임을 멈추면 전원을 뽑으세요."
    : "컨트롤러를 다시 켜는 중입니다. 잠시 뒤 이 화면이 다시 이어집니다.";
}

async function quit(button) {
  if (running) {
    toast("먼저 촬영을 멈추세요");
    return;
  }
  const ok = await ask("프로그램을 끌까요?", {
    ok: "끄기",
    danger: true,
    detail: "폰에서도 더는 못 들어옵니다. 다시 쓰려면 아이콘을 누르세요.",
  });
  if (!ok) return;
  const done = await busy(button, () => api("POST", "/api/app/quit"));
  if (!done) return;
  app.stop();
  document.body.replaceChildren(el("div", { class: "quit-done" }, "꺼졌습니다. 다시 쓰려면 아이콘을 누르세요."));
}
