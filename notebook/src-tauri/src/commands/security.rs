//! 解锁、落锁与口令管理（plan §3.3）；往日读取（需解锁）。

use super::channel;
use crate::error::CmdResult;
use crate::state::AppState;
use chrono::NaiveDate;
use diary_core::entries::Entry;
use diary_core::service::UnlockOutcome;
use tauri::{AppHandle, State, WebviewWindow};
use zeroize::Zeroize;

#[tauri::command]
pub async fn unlock_password(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    password: String,
) -> CmdResult<UnlockOutcome> {
    let ch = channel(&window)?;
    let mut pw = password;
    state
        .call(&app, move |c| {
            let r = c.unlock_password(ch, &pw);
            pw.zeroize();
            r
        })
        .await
}

#[tauri::command]
pub async fn unlock_pin(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    pin: String,
) -> CmdResult<UnlockOutcome> {
    let ch = channel(&window)?;
    let mut p = pin;
    state
        .call(&app, move |c| {
            let r = c.unlock_pin(ch, &p);
            p.zeroize();
            r
        })
        .await
}

/// 「锁定往日」。
#[tauri::command]
pub async fn lock_history(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    channel(&window)?;
    state
        .call(&app, |c| {
            c.lock();
            Ok(())
        })
        .await
}

#[tauri::command]
pub async fn password_hint(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<Option<String>> {
    state.call(&app, |c| c.password_hint()).await
}

#[tauri::command]
pub async fn change_password(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    old: String,
    new: String,
    hint: Option<String>,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    let (mut o, mut n) = (old, new);
    state
        .call(&app, move |c| {
            let r = c.change_password(ch, &o, &n, hint);
            o.zeroize();
            n.zeroize();
            r
        })
        .await
}

/// 生成恢复码（只显示这一次，§3.3.1）。
#[tauri::command]
pub async fn enable_recovery_code(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<String> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.enable_recovery_code(ch)).await
}

#[tauri::command]
pub async fn set_pin(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    pin: Option<String>,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    let mut p = pin;
    state
        .call(&app, move |c| {
            let r = c.set_pin(ch, p.as_deref());
            if let Some(s) = p.as_mut() {
                s.zeroize();
            }
            r
        })
        .await
}

/// 往日某一天（需解锁）。
#[tauri::command]
pub async fn history_day(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    day: NaiveDate,
) -> CmdResult<Vec<Entry>> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.history_day(ch, day)).await
}
