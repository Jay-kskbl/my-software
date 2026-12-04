//! 今日开放区与草稿（plan §3.2、§4.6「免口令」）：后端强制 `entry_date == open_day`。

use super::channel;
use crate::error::CmdResult;
use crate::state::AppState;
use diary_core::drafts::Draft;
use diary_core::entries::Entry;
use tauri::{AppHandle, State, WebviewWindow};

#[tauri::command]
pub async fn today_list(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Vec<Entry>> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.today_list(ch)).await
}

/// 记下一条；`clearDraft` 为真时同一事务清掉本窗口的草稿。
#[tauri::command]
pub async fn today_create(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    text: String,
    clear_draft: Option<bool>,
) -> CmdResult<Entry> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| {
            c.today_create(ch, &text, clear_draft.unwrap_or(true))
        })
        .await
}

#[tauri::command]
pub async fn today_update(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> CmdResult<Entry> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.today_update(ch, &id, &text))
        .await
}

#[tauri::command]
pub async fn today_delete(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.today_delete(ch, &id)).await
}

#[tauri::command]
pub async fn today_restore(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.today_restore(ch, &id)).await
}

#[tauri::command]
pub async fn today_trash(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Vec<Entry>> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.today_trash(ch)).await
}

#[tauri::command]
pub async fn today_purge(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.today_purge(ch, &id)).await
}

/// 草稿（400 ms 防抖后由前端调用）；每个窗口只能碰自己的草稿槽。
#[tauri::command]
pub async fn draft_save(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    text: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.draft_save(ch, &text)).await
}

#[tauri::command]
pub async fn draft_load(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Option<Draft>> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.draft_load(ch)).await
}

#[tauri::command]
pub async fn draft_clear(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.draft_clear(ch)).await
}
