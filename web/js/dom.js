// 작은 도우미. 서버가 준 글은 전부 textContent로 넣는다 (innerHTML 금지).

import { two } from "./time.js";

export const $ = (id) => document.getElementById(id);

export const PARAMS = ["shutter_speed", "f_number", "iso"];
// 기준 밝기를 사람이 옮기는 단위와 한도 (모니터 [기준 밝기] 창, 촬영 시작 "직접 정한다")
export const EV_STEP = 0.3;        // 카메라 칸이 1/3스톱이라 한 칸과 맞다
export const EV_MAX = 3;           // 서버도 같은 한도로 막는다
export const LABEL = { shutter_speed: "셔터", f_number: "조리개", iso: "ISO" };
export const NATURAL = { shutter_speed: "seconds_shown", f_number: "f", iso: "iso" };

export function el(tag, attrs = {}, text) {
  const node = document.createElement(tag);
  Object.entries(attrs).forEach(([k, v]) => {
    if (v !== undefined && v !== null && v !== false) node.setAttribute(k, v === true ? "" : v);
  });
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}


export function hhmmss(t) {
  const d = new Date(t * 1000);
  return `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}

export function hhmm(t) {
  const d = new Date(t * 1000);
  return `${two(d.getHours())}:${two(d.getMinutes())}`;
}

export function duration(s) {
  if (s == null || s < 0) return "-";
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60);
  return h ? `${h}시간 ${m}분` : `${m}분`;
}

export function bytes(n) {
  if (n == null) return "—";
  return n >= 1e9 ? `${(n / 1e9).toFixed(1)}GB` : `${Math.round(n / 1e6)}MB`;
}

export function toast(text, kind = "bad") {
  const box = $("toast");
  box.textContent = text;
  box.className = `toast show ${kind}`;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { box.className = "toast"; }, 4000);
}

// 브라우저 기본 confirm()은 흰 창이라 빨간 밤 모드에서 눈이 부시다. 직접 만든 창으로 묻는다.
export function ask(text, { ok = "확인", danger = false, detail = "" } = {}) {
  const dialog = $("ask");
  $("ask-text").textContent = text;
  $("ask-detail").textContent = detail;
  $("ask-detail").hidden = !detail;
  const okButton = $("ask-ok");
  okButton.textContent = ok;
  okButton.className = danger ? "btn danger" : "btn primary";
  dialog.returnValue = "";      // 지난번 "확인"이 남아 있으면 Esc로 닫아도 확인한 것이 된다
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "ok"), { once: true });
  });
}

// 버튼을 누르는 동안 한 번 더 못 누르게 막고, 실패하면 알린다.
export async function busy(button, fn) {
  button.disabled = true;
  try {
    return await fn();
  } catch (e) {
    toast(e.message);
    return undefined;
  } finally {
    button.disabled = false;
  }
}

// 밝기 차이 "+0.25" / "-0.40"
export const signedEv = (v) => `${v >= 0 ? "+" : ""}${v.toFixed(2)}`;

export function openPhoto(src) {
  if (!src) return;
  $("photo-big-img").src = src;
  $("photo-big").showModal();
}

// "셔터 컨트롤러 · 노출 카메라" — 누가 누르고 누가 노출을 쥐나
const WHO = { usb: "컨트롤러", external: "릴리즈", controller: "컨트롤러", camera: "카메라" };
export const modeName = (trigger, exposureBy) => `셔터 ${WHO[trigger] || "—"} · 노출 ${WHO[exposureBy] || "—"}`;
