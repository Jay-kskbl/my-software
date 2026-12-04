//! 应用状态、首次设置、恢复访问、开放日信息与引擎设置。

use super::channel;
use crate::engine;
use crate::error::{CmdError, CmdResult};
use crate::state::AppState;
use crate::windows;
use chrono::NaiveDate;
use diary_core::backup::Secret;
use diary_core::config::EngineConfig;
use diary_core::reconcile::Effect;
use diary_core::service::{CoreStatus, OpenDayInfo};
use serde::Serialize;
use tauri::{AppHandle, State, WebviewWindow};
use zeroize::Zeroize;

#[derive(Debug, Serialize)]
pub struct AppStatus {
    pub status: CoreStatus,
    /// 口令提示语（选填；界面默认折叠显示）
    pub hint: Option<String>,
    /// 本机是否有 DPAPI（没有时每次启动都要输入口令恢复访问）
    pub has_protector: bool,
    pub data_dir: String,
}

#[tauri::command]
pub async fn app_status(app: AppHandle, state: State<'_, AppState>) -> CmdResult<AppStatus> {
    let data_dir = state.data_dir.display().to_string();
    state
        .call(&app, move |c| {
            Ok(AppStatus {
                status: c.status(),
                hint: c.password_hint()?,
                has_protector: cfg!(windows),
                data_dir,
            })
        })
        .await
}

/// 首次引导第 ③ 步「给往日一把锁」（§3.3.1）。成功后默认开启开机自启（§3.9）。
#[tauri::command]
pub async fn setup_complete(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    password: String,
    hint: Option<String>,
) -> CmdResult<()> {
    if channel(&window)? != diary_core::guard::Channel::Main {
        return Err(CmdError::forbidden());
    }
    let mut pw = password;
    state
        .call(&app, move |c| {
            let r = c.setup(&pw, hint);
            pw.zeroize();
            r
        })
        .await?;
    {
        use tauri_plugin_autostart::ManagerExt;
        let _ = app.autolaunch().enable();
    }
    Ok(())
}

/// 「需要口令来恢复数据访问」：`kind` 为 `password` 或 `recovery`（§6.5）。
#[tauri::command]
pub async fn recover_access(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    kind: String,
    secret: String,
) -> CmdResult<()> {
    if channel(&window)? != diary_core::guard::Channel::Main {
        return Err(CmdError::forbidden());
    }
    let mut s = secret;
    state
        .call(&app, move |c| {
            let r = match kind.as_str() {
                "recovery" => c.recover(Secret::RecoveryCode(&s)),
                _ => c.recover(Secret::Password(&s)),
            };
            s.zeroize();
            r
        })
        .await?;
    let handle = app.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        engine::run_reconcile(&handle, diary_core::reconcile::Trigger::Startup)
    })
    .await;
    Ok(())
}

#[tauri::command]
pub async fn open_day_info(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<OpenDayInfo> {
    channel(&window)?;
    state.call(&app, |c| c.open_day_info()).await
}

/// 「时间没问题，继续」（§3.1.3 第 5 条）。
#[tauri::command]
pub async fn confirm_clock(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Vec<Effect>> {
    channel(&window)?;
    let fx = state.call(&app, |c| c.confirm_clock()).await?;
    engine::dispatch(&app, fx.clone());
    Ok(fx)
}

/// 「改记到新的一天」（§3.1.3 第 3 条）。
#[tauri::command]
pub async fn force_advance(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Vec<Effect>> {
    // 【审查修改 2026-12-04】原为 `channel(&window)?;`，任何已知窗口都能调用。
    // 原因：核心层 `Core::force_advance` 不带 Channel 参数、自己不做通道校验，
    // 而本次更新又把 `allow-force-advance` 开给了悬浮条。提醒窗口是受限通道（guard.rs：
    // 不含任何改变日记状态的入口），不应能「提前封存今天」。这里在命令层只放行
    // 主窗口（今日页按钮）和悬浮条（SL-04「改记到次日」），即使将来权限文件误配也拦得住。
    let ch = channel(&window)?;
    if !matches!(
        ch,
        diary_core::guard::Channel::Main | diary_core::guard::Channel::Quick
    ) {
        return Err(CmdError::forbidden());
    }
    let fx = state.call(&app, |c| c.force_advance()).await?;
    engine::dispatch(&app, fx.clone());
    Ok(fx)
}

#[tauri::command]
pub async fn resume_reminders(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.resume_reminders(ch)).await
}

/// 【审查修改 2026-12-04】原来不接收 `window`、不做任何通道校验。
/// 原因：本次更新把 `allow-settings-get` 开给了提醒窗口（待办卡「明早」时间要跟随设置），
/// 命令本身却对调用方毫无约束。现在至少要求调用方是已知的三个窗口之一（与其他命令一致），
/// 未知 label 的窗口一律拒绝。返回内容只有时间、开关等引擎设置，不含日记正文或密钥，
/// 所以三个通道都放行；若以后 `EngineConfig` 加入敏感字段，应改为给提醒窗口单独返回所需字段。
#[tauri::command]
pub async fn settings_get(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<EngineConfig> {
    channel(&window)?;
    state.call(&app, |c| Ok(c.settings())).await
}

#[tauri::command]
pub async fn settings_set(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    config: EngineConfig,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    let protect = config.content_protected;
    state
        .call(&app, move |c| c.update_settings(ch, config))
        .await?;
    windows::apply_content_protection(&app, protect);
    Ok(())
}

/// 「设置 → 高级 → 重置日期基准」（需解锁）。
#[tauri::command]
pub async fn rebase_open_day(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    day: NaiveDate,
) -> CmdResult<()> {
    let ch = channel(&window)?;
    state.call(&app, move |c| c.rebase_open_day(ch, day)).await
}
