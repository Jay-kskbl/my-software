// 为每个应用命令生成 allow-<命令> / deny-<命令> 权限，再在 capabilities/*.json 里按窗口最小授权（plan §4.2）。
// 新增命令时必须同时加到这里、lib.rs 的 generate_handler! 与对应窗口的 capability 文件。
const COMMANDS: &[&str] = &[
    // 应用与时间引擎
    "app_status",
    "setup_complete",
    "recover_access",
    "open_day_info",
    "confirm_clock",
    "force_advance",
    "resume_reminders",
    "settings_get",
    "settings_set",
    "rebase_open_day",
    // 今日开放区
    "today_list",
    "today_create",
    "today_update",
    "today_delete",
    "today_restore",
    "today_trash",
    "today_purge",
    // 草稿
    "draft_save",
    "draft_load",
    "draft_clear",
    // 解锁与安全
    "unlock_password",
    "unlock_pin",
    "lock_history",
    "password_hint",
    "change_password",
    "enable_recovery_code",
    "set_pin",
    "history_day",
    // 补记提醒卡
    "makeup_submit",
    "makeup_update",
    "makeup_undo",
    "mark_rest",
    "mute_today_reminder",
    "reminder_later",
    "reminder_pending",
    // 待办
    "todo_overview",
    "todo_badge",
    "todo_create",
    "todo_update_text",
    "todo_update_fields",
    "todo_set_private",
    "todo_toggle",
    "todo_undo_complete",
    "todo_delete",
    "todo_restore",
    "todo_purge",
    "todo_reorder",
    "todo_add_subtask",
    "todo_subtasks",
    "todo_done_month",
    "todo_done_on",
    "todo_trash",
    "todo_focus",
    "todo_remind_items",
    "todo_snooze",
    // 窗口
    "quick_hide",
    "quick_resize",
    "open_main",
    "main_take_route",
    "reminder_close",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri-build 失败");
}
