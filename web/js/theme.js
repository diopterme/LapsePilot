// 화면 색 — 다크 · 라이트 · 폰 따라. 기기마다 고르는 보기 방식이라 컨트롤러 설정에 넣지 않는다.
// 첫 화면은 index.html 머리의 짧은 스크립트가 같은 규칙으로 먼저 칠한다 (번쩍임 막기).
const KEY = "lapsepilot-theme";
const LIGHT = matchMedia("(prefers-color-scheme: light)");

let pref = read();

function read() {
  try {
    const v = localStorage.getItem(KEY);
    return v === "dark" || v === "light" ? v : "auto";
  } catch { return "auto"; }
}

export const themePref = () => pref;

export function setThemePref(value) {
  pref = value;
  try { localStorage.setItem(KEY, value); } catch { /* 저장 못 해도 지금 화면은 바뀐다 */ }
  applyTheme();
}

export function applyTheme() {
  document.documentElement.dataset.theme = pref === "auto" ? (LIGHT.matches ? "light" : "dark") : pref;
  syncThemeColor();
}

// 폰 위 상태 줄 색 — 지금 바탕색 그대로 (밤 모드면 검정)
export function syncThemeColor() {
  const bg = getComputedStyle(document.documentElement).getPropertyValue("--bg").trim();
  document.querySelector('meta[name="theme-color"]').content = bg;
}

LIGHT.addEventListener("change", applyTheme);
