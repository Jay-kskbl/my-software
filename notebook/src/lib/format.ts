// 日期与文案格式化（plan §5.3.5 文案语气）。纯函数，不依赖 React。
import type { Due, TodoDto } from "./types";

const WEEKDAYS = ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"];

/** "2026-12-01" → Date（本地零点）。 */
export function parseDay(day: string): Date {
  const [y, m, d] = day.split("-").map(Number);
  return new Date(y, m - 1, d);
}

/** "2026-12-01" → "12月1日" */
export function monthDay(day: string): string {
  const d = parseDay(day);
  return `${d.getMonth() + 1}月${d.getDate()}日`;
}

export function weekday(day: string): string {
  return WEEKDAYS[parseDay(day).getDay()];
}

export function hhmm(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** 距某个时刻还有多久："3 小时 12 分" / "8 分钟" */
export function countdown(targetMs: number, nowMs = Date.now()): string {
  const mins = Math.max(0, Math.round((targetMs - nowMs) / 60000));
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return h > 0 ? `${h} 小时 ${m} 分` : `${m} 分钟`;
}

/** 待办开始日期标注：「今天起」/「11月28日起 · 已 4 天」（§3.10.1） */
export function startLabel(t: Pick<TodoDto, "start_date" | "days_since_start">): string {
  if (!t.start_date || t.days_since_start === null) return "";
  return t.days_since_start === 0 ? "今天起" : `${monthDay(t.start_date)}起 · 已 ${t.days_since_start} 天`;
}

export function dueLabel(due: Due | null): string {
  if (!due) return "";
  if (due.kind === "date") return `${monthDay(due.date)}到期`;
  const d = new Date(due.at_ms);
  return `${d.getMonth() + 1}月${d.getDate()}日 ${hhmm(due.at_ms)}`;
}

export function priorityMark(t: Pick<TodoDto, "priority">): string {
  return t.priority === "high" ? "高" : t.priority === "low" ? "低" : "";
}

/** YYYY-MM-DD（本地） */
export function isoDay(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
