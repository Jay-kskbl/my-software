// 与 Rust 侧 DTO 一一对应（crates/diary-core/src/service.rs 等）。字段名保持 snake_case（serde 默认）。

export type CoreStatus = "needs_setup" | "needs_recovery" | "ready";

export interface AppStatus {
  status: CoreStatus;
  hint: string | null;
  has_protector: boolean;
  data_dir: string;
}

export interface OpenDayInfo {
  open_day: string;
  logical_today: string;
  seal_at_ms: number;
  rollover_hour: number;
  deferred: boolean;
  clock_check_pending: boolean;
  clock_behind_days: number;
  rollover_waiting: boolean;
  reminder_level: number;
  today_count: number;
  today_chars: number;
  unlocked: boolean;
  lock_at_ms: number | null;
}

export type Source = "quick" | "main" | "makeup" | "import";

export interface Entry {
  id: string;
  entry_date: string;
  created_at: number;
  updated_at: number;
  source: Source;
  char_count: number;
  text: string;
  deleted_at: number | null;
  decrypt_failed?: boolean;
}

export interface Draft {
  slot: "quick" | "main" | "makeup";
  text: string;
  started_at: number;
  updated_at: number;
}

export type UnlockOutcome =
  | { result: "unlocked"; recent_failures: number[] }
  | { result: "wrong"; remaining: number }
  | { result: "wait"; until_ms: number };

export type Priority = "low" | "normal" | "high";
export type Due = { kind: "date"; date: string } | { kind: "at"; at_ms: number };
export type RepeatRule = { kind: "daily" } | { kind: "weekdays" } | { kind: "weekly"; days: number[] };
export type Group = "overdue" | "today" | "later";

export interface TodoDto {
  id: string;
  parent_id: string | null;
  /** 私密且未解锁：除 id / 分组 / 位置外一律为空 */
  locked: boolean;
  /** 单行密文或 AAD 校验失败（只影响本条，AC-34） */
  decrypt_failed?: boolean;
  is_private: boolean;
  group: Group | null;
  position: number;
  text: string | null;
  start_date: string | null;
  days_since_start: number | null;
  priority: Priority | null;
  due: Due | null;
  overdue_days: number | null;
  remind_at: number | null;
  repeat: RepeatRule | null;
  series_id: string | null;
  done_at: number | null;
  subtasks_total: number;
  subtasks_done: number;
}

export interface TodoOverview {
  overdue: TodoDto[];
  today: TodoDto[];
  later: TodoDto[];
  overdue_count: number;
  unlocked: boolean;
}

export interface TodoFocus {
  item: TodoDto;
  index: number;
  total: number;
}

export interface ToggleResult {
  done: boolean;
  done_at: number | null;
  spawned: string | null;
  retracted: string | null;
  kept_successor: boolean;
}

export interface NewTodo {
  text: string;
  priority?: Priority;
  due?: Due | null;
  remind_offset?: number | null;
  repeat?: RepeatRule | null;
  is_private?: boolean;
}

export interface MakeupReceipt {
  token: string;
  day: string;
  entry_id: string;
  editable_until_ms: number;
}

export type Slot = "noon" | "evening";

export type ReminderPayload =
  | { kind: "diary"; day: string; slot: Slot }
  | { kind: "todo"; ids: string[] };

export interface EngineConfig {
  day_rollover_hour: number;
  reminders_on: boolean;
  noon_time: string;
  evening_time: string;
  todo_reminders_on: boolean;
  todo_default_remind_time: string;
  trash_retention_days: number;
  auto_lock_minutes: number;
  content_protected: boolean;
}

export type Effect =
  | { type: "day_sealed"; open_day: string; previous: string; sealed_entries: number }
  | { type: "seal_deferred"; open_day: string; until_ms: number }
  | { type: "clock_behind"; open_day: string; days: number }
  | { type: "clock_jump" }
  | { type: "remind"; day: string; slot: Slot }
  | { type: "todo_remind"; ids: string[] }
  | { type: "trash_purged"; entries: number; todos: number }
  | { type: "reminder_level_changed"; level: number };
