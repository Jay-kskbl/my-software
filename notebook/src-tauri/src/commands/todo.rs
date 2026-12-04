//! 待办命令（plan §3.10、§4.6）。私密守卫在 `Core` 里：未解锁只给占位、修改一律拒绝；
//! quick / reminder 窗口永远拿不到私密项。

use super::channel;
use crate::error::CmdResult;
use crate::state::AppState;
use chrono::NaiveDate;
use diary_core::service::{TodoDto, TodoFocus, TodoOverview, ToggleResult};
use diary_core::todos::model::{NewTodo, TodoPatch};
use tauri::{AppHandle, State, WebviewWindow};

#[tauri::command]
pub async fn todo_overview(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<TodoOverview> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.todo_overview(ch)).await
}

/// 侧栏角标：已逾期的未完成项数（只读明文列，不泄露内容）。
#[tauri::command]
pub async fn todo_badge(app: AppHandle, state: State<'_, AppState>) -> CmdResult<usize> {
    state.call(&app, |c| c.todo_overdue_count()).await
}

#[tauri::command]
pub async fn todo_create(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    input: NewTodo,
) -> CmdResult<TodoDto> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.todo_create(ch, input)).await
}

#[tauri::command]
pub async fn todo_update_text(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_update_text(ch, &id, &text))
        .await
}

#[tauri::command]
pub async fn todo_update_fields(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    patch: TodoPatch,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_update_fields(ch, &id, &patch))
        .await
}

#[tauri::command]
pub async fn todo_set_private(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    private: bool,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_set_private(ch, &id, private))
        .await
}

#[tauri::command]
pub async fn todo_toggle(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    done: bool,
) -> CmdResult<ToggleResult> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_toggle(ch, &id, done))
        .await
}

/// 6 秒内撤销勾选（连同一并完成的子任务、生成的下一条）。
#[tauri::command]
pub async fn todo_undo_complete(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<ToggleResult> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_undo_complete(ch, &id))
        .await
}

#[tauri::command]
pub async fn todo_delete(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.todo_delete(ch, &id)).await
}

#[tauri::command]
pub async fn todo_restore(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.todo_restore(ch, &id)).await
}

#[tauri::command]
pub async fn todo_purge(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.todo_purge(ch, &id)).await
}

#[tauri::command]
pub async fn todo_reorder(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.todo_reorder(ch, &ids)).await
}

#[tauri::command]
pub async fn todo_add_subtask(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    parent_id: String,
    text: String,
) -> CmdResult<TodoDto> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_add_subtask(ch, &parent_id, &text))
        .await
}

#[tauri::command]
pub async fn todo_subtasks(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    parent_id: String,
) -> CmdResult<Vec<TodoDto>> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_subtasks(ch, &parent_id))
        .await
}

#[tauri::command]
pub async fn todo_done_month(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    year: i32,
    month: u32,
) -> CmdResult<Vec<TodoDto>> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_done_month(ch, year, month))
        .await
}

/// 往日日页的「当天完成 N 项」（需解锁）。
#[tauri::command]
pub async fn todo_done_on(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    day: NaiveDate,
) -> CmdResult<Vec<TodoDto>> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.todo_done_on(ch, day)).await
}

#[tauri::command]
pub async fn todo_trash(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Vec<TodoDto>> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.todo_trash(ch)).await
}

/// 悬浮条上的一条待办（第 `skip` 个候选）。
#[tauri::command]
pub async fn todo_focus(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    skip: Option<usize>,
) -> CmdResult<Option<TodoFocus>> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_focus(ch, skip.unwrap_or(0)))
        .await
}

#[tauri::command]
pub async fn todo_remind_items(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> CmdResult<Vec<TodoDto>> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_remind_items(ch, &ids))
        .await
}

/// 「稍后」：返回这条还能再稍后几次。
#[tauri::command]
pub async fn todo_snooze(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    until_ms: i64,
) -> CmdResult<i64> {
    let ch = channel(&window)?;
    state
        .call(&app, move |c| c.todo_snooze(ch, &id, until_ms))
        .await
}
