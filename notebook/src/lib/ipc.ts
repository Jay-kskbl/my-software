// 类型化的 IPC 封装。每个窗口只能调用自己 capability 里允许的命令（src-tauri/capabilities/*.json），
// 后端再按窗口通道与锁状态校验一次（plan §4.6）。参数名用 camelCase（Tauri 默认转换为 Rust 的 snake_case）。
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppStatus,
  Draft,
  Effect,
  EngineConfig,
  Entry,
  MakeupReceipt,
  NewTodo,
  OpenDayInfo,
  ReminderPayload,
  Slot,
  TodoDto,
  TodoFocus,
  TodoOverview,
  ToggleResult,
  UnlockOutcome,
} from "./types";

export interface CmdError {
  code: string;
  message: string;
}

export function isCmdError(e: unknown): e is CmdError {
  return typeof e === "object" && e !== null && "code" in e && "message" in e;
}

/** 把任意错误转成可展示的一句话（不含正文）。 */
export function errorText(e: unknown): string {
  if (isCmdError(e)) return e.message;
  if (e instanceof Error) return e.message;
  return String(e);
}

export const api = {
  // 应用与时间引擎
  appStatus: () => invoke<AppStatus>("app_status"),
  setupComplete: (password: string, hint: string | null) => invoke<void>("setup_complete", { password, hint }),
  recoverAccess: (kind: "password" | "recovery", secret: string) => invoke<void>("recover_access", { kind, secret }),
  openDayInfo: () => invoke<OpenDayInfo>("open_day_info"),
  confirmClock: () => invoke<Effect[]>("confirm_clock"),
  forceAdvance: () => invoke<Effect[]>("force_advance"),
  resumeReminders: () => invoke<void>("resume_reminders"),
  settingsGet: () => invoke<EngineConfig>("settings_get"),
  settingsSet: (config: EngineConfig) => invoke<void>("settings_set", { config }),

  // 今日开放区与草稿
  todayList: () => invoke<Entry[]>("today_list"),
  todayCreate: (text: string, clearDraft = true) => invoke<Entry>("today_create", { text, clearDraft }),
  todayUpdate: (id: string, text: string) => invoke<Entry>("today_update", { id, text }),
  todayDelete: (id: string) => invoke<void>("today_delete", { id }),
  todayRestore: (id: string) => invoke<void>("today_restore", { id }),
  todayTrash: () => invoke<Entry[]>("today_trash"),
  draftSave: (text: string) => invoke<void>("draft_save", { text }),
  draftLoad: () => invoke<Draft | null>("draft_load"),
  draftClear: () => invoke<void>("draft_clear"),

  // 解锁
  unlockPassword: (password: string) => invoke<UnlockOutcome>("unlock_password", { password }),
  lockHistory: () => invoke<void>("lock_history"),
  passwordHint: () => invoke<string | null>("password_hint"),
  historyDay: (day: string) => invoke<Entry[]>("history_day", { day }),

  // 补记提醒卡
  makeupSubmit: (day: string, text: string) => invoke<MakeupReceipt>("makeup_submit", { day, text }),
  makeupUpdate: (token: string, text: string) => invoke<void>("makeup_update", { token, text }),
  makeupUndo: (token: string) => invoke<void>("makeup_undo", { token }),
  markRest: (day: string) => invoke<void>("mark_rest", { day }),
  muteTodayReminder: (day: string) => invoke<void>("mute_today_reminder", { day }),
  reminderLater: (day: string, slot: Slot) => invoke<void>("reminder_later", { day, slot }),
  reminderPending: () => invoke<ReminderPayload | null>("reminder_pending"),
  reminderClose: (kind: "diary" | "todo") => invoke<void>("reminder_close", { kind }),

  // 待办
  todoOverview: () => invoke<TodoOverview>("todo_overview"),
  todoBadge: () => invoke<number>("todo_badge"),
  todoCreate: (input: NewTodo) => invoke<TodoDto>("todo_create", { input }),
  todoUpdateText: (id: string, text: string) => invoke<void>("todo_update_text", { id, text }),
  todoSetPrivate: (id: string, priv: boolean) => invoke<void>("todo_set_private", { id, private: priv }),
  todoToggle: (id: string, done: boolean) => invoke<ToggleResult>("todo_toggle", { id, done }),
  todoUndoComplete: (id: string) => invoke<ToggleResult>("todo_undo_complete", { id }),
  todoDelete: (id: string) => invoke<void>("todo_delete", { id }),
  todoRestore: (id: string) => invoke<void>("todo_restore", { id }),
  todoDoneMonth: (year: number, month: number) => invoke<TodoDto[]>("todo_done_month", { year, month }),
  todoFocus: (skip = 0) => invoke<TodoFocus | null>("todo_focus", { skip }),
  todoRemindItems: (ids: string[]) => invoke<TodoDto[]>("todo_remind_items", { ids }),
  todoSnooze: (id: string, untilMs: number) => invoke<number>("todo_snooze", { id, untilMs }),

  // 窗口
  quickHide: () => invoke<void>("quick_hide"),
  quickResize: (height: number) => invoke<void>("quick_resize", { height }),
  openMain: (route: string | null = null) => invoke<void>("open_main", { route }),
  mainTakeRoute: () => invoke<string | null>("main_take_route"),
};

export const EV_EFFECT = "engine-effect";
export const EV_ACCESS = "access-changed";
export const EV_NAVIGATE = "navigate";
export const EV_REMINDER = "reminder-updated";
export const EV_QUICK_SHOWN = "quick-shown";

export function onEffect(cb: (e: Effect) => void): Promise<UnlistenFn> {
  return listen<Effect>(EV_EFFECT, (ev) => cb(ev.payload));
}

export function onAccess(cb: (unlocked: boolean) => void): Promise<UnlistenFn> {
  return listen<boolean>(EV_ACCESS, (ev) => cb(ev.payload));
}

export function onEvent(name: string, cb: () => void): Promise<UnlistenFn> {
  return listen(name, () => cb());
}

export function onNavigate(cb: (route: string) => void): Promise<UnlistenFn> {
  return listen<string>(EV_NAVIGATE, (ev) => cb(ev.payload));
}
