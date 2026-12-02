//! 窗口相关命令。窗口创建必须在异步命令里做（同步命令跑在主线程上，在 Windows 上创建窗口会死锁）。

use crate::error::CmdResult;
use crate::state::AppState;
use crate::windows;
use tauri::{AppHandle, State, WebviewWindow};

/// 悬浮条 `Esc`：前端先 flush 草稿，再调用它隐藏（绝不清空文字，§3.2.2）。
#[tauri::command]
pub async fn quick_hide(window: WebviewWindow) -> CmdResult<()> {
    window.hide()?;
    Ok(())
}

/// 悬浮条内容变化（待办条、抽屉、输入区增高）时调整窗口高度，保持底边不动、向上生长（§3.2.1）。
/// `height` 为逻辑像素（含四周 8 px 阴影边距）。
#[tauri::command]
pub async fn quick_resize(window: WebviewWindow, height: f64) -> CmdResult<()> {
    const WIDTH: f64 = 428.0;
    let height = height.clamp(72.0, 560.0);
    let scale = window.scale_factor()?;
    let pos = window.outer_position()?;
    let size = window.outer_size()?;
    let new_h = (height * scale).round() as i32;
    let dy = size.height as i32 - new_h;
    window.set_position(tauri::PhysicalPosition::new(pos.x, pos.y + dy))?;
    window.set_size(tauri::LogicalSize::new(WIDTH, height))?;
    Ok(())
}

/// 打开主窗口（悬浮条双击徽标、点待办文字、提醒卡「去看看」）。
#[tauri::command]
pub async fn open_main(app: AppHandle, route: Option<String>) -> CmdResult<()> {
    windows::show_main(&app, route)?;
    Ok(())
}

/// 主窗口加载后取走待跳转的页面。
#[tauri::command]
pub fn main_take_route(state: State<'_, AppState>) -> Option<String> {
    state.main_route.lock().ok().and_then(|mut r| r.take())
}
