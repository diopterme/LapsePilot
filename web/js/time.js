// "HH:MM" ↔ 하루 안의 분. 화면 여러 곳이 같은 셈을 쓴다
export const DAY_MIN = 1440;
export const two = (n) => String(n).padStart(2, "0");

// "23:00" -> 1380. 못 읽으면 null
export const minutesOf = (hhmm) => {
  const [h, m] = String(hhmm || "").split(":").map(Number);
  return Number.isFinite(h) && Number.isFinite(m) ? h * 60 + m : null;
};

// 1380 -> "23:00". 하루를 넘거나 모자라면 돌아간다
export const hmOf = (min) => {
  const t = ((min % DAY_MIN) + DAY_MIN) % DAY_MIN;
  return `${two(Math.floor(t / 60))}:${two(t % 60)}`;
};
