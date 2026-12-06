// 서버 부르기. 주소 뒤에 ?demo=ok|warn|bad|idle|ramp 을 붙이면 서버 대신 static/demo/*.json을 그린다.
// "문제" 화면을 보려고 카메라를 고장 내거나 컨트롤러를 80°C로 만들 수는 없다 (웹화면 계획 12장).
import { el } from "./dom.js";

export const DEMO = new URLSearchParams(location.search).get("demo");

// 읽기는 금방 끝난다. 와이파이가 끊기면 fetch는 몇 분씩 안 돌아온다 — 끊어야 "연결 끊김"이 뜬다.
// 보내기(다시 연결 45초 등)는 오래 걸릴 수 있어 그냥 둔다.
const GET_TIMEOUT_MS = 10000;

export async function api(method, path, body) {
  if (DEMO) return demo(method, path);
  const sends = method !== "GET";
  const res = await fetch(path, {
    signal: sends ? undefined : AbortSignal.timeout(GET_TIMEOUT_MS),
    method,
    // 서버는 바꾸는 요청을 JSON으로만 받는다 (다른 사이트의 몰래 요청 막기)
    headers: sends ? { "Content-Type": "application/json" } : {},
    body: sends ? JSON.stringify(body ?? {}) : undefined,
    cache: "no-store",
  });
  // 설정 비밀번호를 정해 두었고 이 기기는 아직 안 넣었다 — 묻고 같은 요청을 다시 보낸다
  if (res.status === 401) {
    await login();
    return api(method, path, body);
  }
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `서버 오류 ${res.status}`);
  return data;
}

let asking = null;     // 여러 요청이 한꺼번에 막혀도 창은 하나

// 설정 비밀번호 창. 맞으면 서버가 표(쿠키)를 준다. 취소하면 실패로 끝난다
export function login() {
  asking ??= askPassword().finally(() => { asking = null; });
  return asking;
}

function askPassword() {
  const dialog = loginDialog();
  const [input, error] = [dialog.querySelector("input"), dialog.querySelector(".bad-t")];
  input.value = "";
  error.hidden = true;
  dialog.showModal();
  return new Promise((resolve, reject) => {
    dialog.onsubmit = async (e) => {
      e.preventDefault();
      if (e.submitter?.value === "cancel") {
        dialog.close();
        reject(new Error("설정 비밀번호를 넣어야 바꿀 수 있습니다"));
        return;
      }
      try {
        await api("POST", "/api/login", { password: input.value });
        dialog.close();
        resolve();
      } catch (exc) {
        error.textContent = exc.message;
        error.hidden = false;
        input.select();
      }
    };
  });
}

function loginDialog() {
  let dialog = document.getElementById("login-dialog");
  if (dialog) return dialog;
  dialog = el("dialog", { id: "login-dialog" });
  const form = el("form");
  const field = el("label", { class: "field" });
  field.append(el("span", {}, "비밀번호"), el("input", { type: "password", autocomplete: "current-password", maxlength: 128 }));
  const actions = el("div", { class: "actions two" });
  actions.append(el("button", { class: "btn", value: "cancel" }, "취소"), el("button", { class: "btn primary", value: "ok" }, "확인"));
  form.append(el("h3", {}, "설정 비밀번호"), el("p", { class: "sub" }, "설정을 바꾸려면 넣어 주세요"), field,
    el("p", { class: "bad-t", hidden: true }), actions);
  dialog.append(form);
  // Esc로 닫아도 취소와 같게
  dialog.addEventListener("cancel", (e) => { e.preventDefault(); form.requestSubmit(actions.firstChild); });
  document.body.append(dialog);
  return dialog;
}

// small: 화면 칸용으로 줄인 사진 (폰 데이터). 눌러 크게 볼 때만 원본
export function imageUrl(name, cut, small = false) {
  if (DEMO) return "/static/demo/photo.jpg";
  return `/api/images/${encodeURIComponent(name)}?c=${cut ?? ""}${small ? "&small=true" : ""}`;
}

const DEMO_WIFI = {
  mode: "list", active: { kind: "ap", ssid: "LapsePilot" }, ap_ssid: "LapsePilot", ap_address: "http://lapsepilot",
  host: "http://LapsePilot.local", pending_until: null, fallback_at: null, busy: "", last_error: "",
  saved: [{ uuid: "11111111-1111-1111-1111-111111111111", ssid: "집_5G" }, { uuid: "22222222-2222-2222-2222-222222222222", ssid: "Office" }],
};
const DEMO_WIFI_FOUND = [{ ssid: "집_5G", signal: 82, secure: true }, { ssid: "Cafe_Free", signal: 41, secure: false }];

// [노출 바꾸기] 창 — 25" · f/2.8 · ISO 4000, 인터벌 35초라 30"까지
const thirds = (n, from = 0) => Array.from({ length: n }, (_, i) => from + i / 3);
const DEMO_EXPOSURE = {
  shutter_speed: { values: ['8"', '10"', '13"', '15"', '20"', '25"', '30"'], evs: thirds(7, 3), current: 5 },
  f_number: { values: ["f/2.8", "f/3.2", "f/3.5", "f/4", "f/4.5", "f/5", "f/5.6"], evs: thirds(7).map((v) => -v), current: 0 },
  iso: { values: ["800", "1000", "1250", "1600", "2000", "2500", "3200", "4000", "5000", "6400"].map((v) => `ISO ${v}`),
    evs: thirds(10), current: 7 },
};

async function demo(method, path) {
  if (method === "GET" && path === "/api/state") {
    const res = await fetch(`/static/demo/${encodeURIComponent(DEMO)}.json`, { cache: "no-store" });
    if (!res.ok) throw new Error(`데모 파일 없음: ${DEMO}`);
    return res.json();
  }
  if (method === "GET" && path === "/api/config") return (await demo("GET", "/api/state")).config;
  if (method === "GET" && path === "/api/capabilities") return {};
  if (method === "GET" && path === "/api/exposure") return DEMO_EXPOSURE;
  // 옥천 2026-09-22 — 하늘 막대를 연습 화면에서도 그리려고 (서버가 주는 모양 그대로 떠 둔 파일)
  if (method === "GET" && path.startsWith("/api/sun")) return (await fetch("/static/demo/sun.json")).json();
  if (method === "GET" && path === "/api/wifi") return DEMO_WIFI;
  if (method === "POST" && path === "/api/wifi/scan") return { found: DEMO_WIFI_FOUND };
  throw new Error("데모 화면입니다 — 실제로 보내지 않았습니다");
}
