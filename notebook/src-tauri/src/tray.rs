//! 托盘（plan §5.2）：记一条 / 打开日记 / 锁定往日 / 暂停提醒一天 / 退出。
//! 托盘提示与菜单永不含正文（§3.3.5）。左键单击托盘图标 = 呼出悬浮输入条。

use crate::engine;
use crate::state::AppState;
use crate::windows;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

#[allow(deprecated)] // menu_on_left_click 在较新的 2.x 中改名为 show_menu_on_left_click
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let quick = MenuItem::with_id(app, "quick", "记一条", true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "打开日记", true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", "锁定往日", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", "暂停提醒一天", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&quick, &open, &lock, &pause, &sep, &quit])?;

    let mut builder = TrayIconBuilder::with_id("my-diary-tray")
        .tooltip("My Diary")
        .menu(&menu)
        .menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "quick" => {
                let _ = windows::toggle_quick(app);
            }
            "open" => {
                let _ = windows::show_main(app, None);
            }
            "lock" => engine::lock_history(app),
            "pause" => {
                let _ = app
                    .state::<AppState>()
                    .call_blocking(app, |c| c.pause_reminders_today());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = windows::toggle_quick(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}
