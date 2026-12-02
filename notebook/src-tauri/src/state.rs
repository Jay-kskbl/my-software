//! 进程级共享状态：DB actor 句柄、提醒队列、主窗口待跳转路由、锁状态快照。

use crate::engine;
use crate::error::{CmdError, CmdResult};
use crate::platform;
use chrono::NaiveDate;
use diary_core::actor::DbHandle;
use diary_core::service::Core;
use diary_core::time::{Slot, SystemClock};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

/// 提醒窗口要展示的一张卡。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReminderPayload {
    /// 昨日漏记提醒（§3.4）
    Diary { day: NaiveDate, slot: Slot },
    /// 待办到点（§3.10.6），错过的已合并
    Todo { ids: Vec<String> },
}

pub struct AppState {
    pub db: DbHandle<Core>,
    pub data_dir: PathBuf,
    /// 待弹出的提醒卡（日记补记卡优先，§3.10.6）
    pub reminders: Mutex<VecDeque<ReminderPayload>>,
    /// 主窗口新建后要跳转到的页面（由前端在加载后取走）
    pub main_route: Mutex<Option<String>>,
    /// 上一次通知前端时的锁状态，用于检测变化
    pub last_unlocked: AtomicBool,
    /// 最近收到过系统唤醒事件（心跳据此区分「休眠唤醒」与「时钟前跳」）
    pub resume_seen: AtomicBool,
}

impl AppState {
    /// 在 DB actor 上执行（不阻塞 Tauri 的异步运行时），并分发产生的效果。
    pub async fn call<R, F>(&self, app: &AppHandle, f: F) -> CmdResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut Core) -> diary_core::Result<R> + Send + 'static,
    {
        let db = self.db.clone();
        let joined = tauri::async_runtime::spawn_blocking(move || {
            db.call(move |core| {
                let r = f(core);
                Ok((r, core.take_effects(), core.access().is_unlocked()))
            })
        })
        .await
        .map_err(|e| CmdError::internal(e.to_string()))?;
        let (r, fx, unlocked) = joined?;
        engine::after_call(app, fx, unlocked);
        Ok(r?)
    }

    /// 同步版本：给托盘、热键、心跳、系统事件这些非异步上下文用。
    pub fn call_blocking<R, F>(&self, app: &AppHandle, f: F) -> CmdResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut Core) -> diary_core::Result<R> + Send + 'static,
    {
        let (r, fx, unlocked) = self.db.call(move |core| {
            let r = f(core);
            Ok((r, core.take_effects(), core.access().is_unlocked()))
        })?;
        engine::after_call(app, fx, unlocked);
        Ok(r?)
    }
}

/// 打开数据目录与数据库，启动 DB actor。数据目录：`%LOCALAPPDATA%\MyDiary\`（§4.7）。
pub fn init(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = app.path().local_data_dir()?.join("MyDiary");
    std::fs::create_dir_all(&data_dir)?;
    let core = Core::open(&data_dir.join("diary.sqlite"), Arc::new(SystemClock), platform::protector())?;
    let db = DbHandle::spawn("diary-db", core)?;
    app.manage(AppState {
        db,
        data_dir,
        reminders: Mutex::new(VecDeque::new()),
        main_route: Mutex::new(None),
        last_unlocked: AtomicBool::new(false),
        resume_seen: AtomicBool::new(false),
    });
    Ok(())
}
