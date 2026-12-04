//! My Diary 桌面外壳（plan-v1.3 §4.1、§4.2）。
//!
//! 零窗口启动：只有托盘与全局快捷键；悬浮条、主窗口、提醒卡按需创建。
//! 数据与业务规则全部在 `diary-core`，这里只做系统集成与 IPC。

mod commands;
mod engine;
mod error;
mod platform;
mod state;
mod tray;
mod windows;

use tauri::{Manager, RunEvent, WindowEvent};

/// 默认全局快捷键 `Ctrl+Alt+D`（自定义与冲突提示在 M5）。
fn register_hotkey(app: &tauri::AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    use tauri_plugin_global_shortcut::{
        Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
    };
    let quick = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyD);
    let target = quick;
    app.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app, shortcut, event| {
                if shortcut == &target && event.state() == ShortcutState::Pressed {
                    let _ = windows::toggle_quick(app);
                }
            })
            .build(),
    )?;
    if let Err(e) = app.global_shortcut().register(quick) {
        // 被其他程序占用时不阻止启动；托盘仍可呼出悬浮条
        eprintln!("[hotkey] Ctrl+Alt+D 注册失败：{e}");
    }
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        // 单实例：第二次启动时打开主窗口
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            let _ = windows::show_main(app, None);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .setup(|app| {
            let handle = app.handle().clone();
            if state::init(&handle)? {
                tray::create(&handle)?;
                register_hotkey(&handle)?;
                engine::start(&handle);
            } else {
                // 打开数据库失败（如版本过高，BK-05）：不驻留托盘、不启动引擎，直接打开主窗口提示用户
                windows::show_main(&handle, None)?;
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // 关闭主窗口即销毁 WebView 并落锁（§3.3.2）
            if let WindowEvent::Destroyed = event {
                if window.label() == windows::MAIN
                    && window.app_handle().state::<state::AppState>().is_ready()
                {
                    engine::lock_history(window.app_handle());
                } else if window.label() == windows::REMINDER {
                    windows::repump_if_pending(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::app_status,
            commands::app::setup_complete,
            commands::app::recover_access,
            commands::app::open_day_info,
            commands::app::confirm_clock,
            commands::app::force_advance,
            commands::app::resume_reminders,
            commands::app::settings_get,
            commands::app::settings_set,
            commands::app::rebase_open_day,
            commands::today::today_list,
            commands::today::today_create,
            commands::today::today_update,
            commands::today::today_delete,
            commands::today::today_restore,
            commands::today::today_trash,
            commands::today::today_purge,
            commands::today::draft_save,
            commands::today::draft_load,
            commands::today::draft_clear,
            commands::security::unlock_password,
            commands::security::unlock_pin,
            commands::security::lock_history,
            commands::security::password_hint,
            commands::security::change_password,
            commands::security::enable_recovery_code,
            commands::security::set_pin,
            commands::security::history_day,
            commands::reminder::makeup_submit,
            commands::reminder::makeup_update,
            commands::reminder::makeup_undo,
            commands::reminder::mark_rest,
            commands::reminder::mute_today_reminder,
            commands::reminder::reminder_later,
            commands::reminder::reminder_pending,
            commands::reminder::reminder_close,
            commands::todo::todo_overview,
            commands::todo::todo_badge,
            commands::todo::todo_create,
            commands::todo::todo_update_text,
            commands::todo::todo_update_fields,
            commands::todo::todo_set_private,
            commands::todo::todo_toggle,
            commands::todo::todo_undo_complete,
            commands::todo::todo_delete,
            commands::todo::todo_restore,
            commands::todo::todo_purge,
            commands::todo::todo_reorder,
            commands::todo::todo_add_subtask,
            commands::todo::todo_subtasks,
            commands::todo::todo_done_month,
            commands::todo::todo_done_on,
            commands::todo::todo_trash,
            commands::todo::todo_focus,
            commands::todo::todo_remind_items,
            commands::todo::todo_snooze,
            commands::window::quick_hide,
            commands::window::quick_resize,
            commands::window::open_main,
            commands::window::main_take_route,
        ])
        .build(tauri::generate_context!())
        .expect("My Diary 启动失败")
        .run(|app, event| {
            // 托盘常驻：关掉最后一个窗口不退出；启动失败仅展示错误页时，关闭窗口直接退出
            if let RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() && app.state::<state::AppState>().is_ready() {
                    api.prevent_exit();
                }
            }
        });
}
