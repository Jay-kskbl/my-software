//! 补记提醒卡专用命令（plan §3.4.4、§4.6「提醒窗专用」）：不返回任何已有历史。
//! 每个操作都带上卡片显示的 `day`，后端核对它仍是「昨天」，过期的卡被拒绝。

use super::channel;
use crate::error::CmdResult;
use crate::state::{AppState, ReminderPayload};
use crate::windows;
use chrono::NaiveDate;
use diary_core::service::MakeupReceipt;
use diary_core::time::Slot;
use tauri::{AppHandle, State, WebviewWindow};

#[tauri::command]
pub async fn makeup_submit(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    day: NaiveDate,
    text: String,
) -> CmdResult<MakeupReceipt> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.makeup_submit(ch, day, &text))
        .await
}

#[tauri::command]
pub async fn makeup_update(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    token: String,
    text: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.makeup_update(ch, &token, &text))
        .await
}

#[tauri::command]
pub async fn makeup_undo(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.makeup_undo(ch, &token)).await
}

/// 「昨天无事可记」。
#[tauri::command]
pub async fn mark_rest(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    day: NaiveDate,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.mark_rest(ch, day)).await
}

/// 「今天不再提醒」。
#[tauri::command]
pub async fn mute_today_reminder(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    day: NaiveDate,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.mute_today_reminder(ch, day))
        .await
}

/// 「稍后」：午间卡等 20:00；晚间卡改为不再提醒。
#[tauri::command]
pub async fn reminder_later(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    day: NaiveDate,
    slot: Slot,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.reminder_later(ch, day, slot))
        .await
}

/// 提醒窗口加载后取当前要显示的卡（日记补记卡优先）。
#[tauri::command]
pub fn reminder_pending(app: AppHandle) -> Option<ReminderPayload> {
    windows::current_reminder(&app)
}

/// 一张卡处理完（`kind`：`diary` / `todo`）：出队，没有剩余就关闭提醒窗口。
#[tauri::command]
pub async fn reminder_close(app: AppHandle, kind: String) -> CmdResult<()> {
    windows::reminder_done(&app, &kind);
    Ok(())
}
