//! 引擎：启动 / 心跳 / 系统事件 → `reconcile`；把效果分发给窗口（plan §3.1.3、§4.4）。
//!
//! - 心跳每 30 秒一次；墙钟间隔超过 36 小时时先等 10 秒，让系统唤醒事件有机会先到，
//!   避免把「休眠唤醒」误判成「时钟前跳」。
//! - 唤醒、会话解锁直接以对应 Trigger 调用 reconcile；系统锁屏（Win+L）落锁往日。
//! - 补记 / 待办到点卡排队，勿扰或全屏时延后，下一次心跳再试（§3.4.2）。

use crate::platform::{self, SystemEvent};
use crate::state::{AppState, ReminderPayload};
use crate::windows;
use diary_core::reconcile::{Effect, Trigger};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager};

const HEARTBEAT: Duration = Duration::from_secs(30);
const LONG_GAP: Duration = Duration::from_secs(36 * 3600);
const RESUME_GRACE: Duration = Duration::from_secs(10);

/// 每个效果原样广播给所有窗口（前端据此播放「草化星」、刷新今日页等）。
pub const EV_EFFECT: &str = "engine-effect";
/// 锁状态变化（payload：是否已解锁）。
pub const EV_ACCESS: &str = "access-changed";

pub fn start(app: &AppHandle) {
    run_reconcile(app, Trigger::Startup);
    let hb = app.clone();
    let _ = thread::Builder::new()
        .name("diary-heartbeat".into())
        .spawn(move || heartbeat_loop(hb));
    platform::start_system_events(app.clone());
}

fn heartbeat_loop(app: AppHandle) {
    let mut last_wall = SystemTime::now();
    loop {
        thread::sleep(HEARTBEAT);
        let now = SystemTime::now();
        let gap = now.duration_since(last_wall).unwrap_or_default();
        last_wall = now;
        if gap > LONG_GAP {
            thread::sleep(RESUME_GRACE);
        }
        let resumed = app
            .state::<AppState>()
            .resume_seen
            .swap(false, Ordering::SeqCst);
        run_reconcile_inner(
            &app,
            if resumed {
                Trigger::Resume
            } else {
                Trigger::Heartbeat
            },
            false,
        );
        windows::pump_reminders(&app);
    }
}

pub fn run_reconcile(app: &AppHandle, why: Trigger) {
    run_reconcile_inner(app, why, true);
}

fn run_reconcile_inner(app: &AppHandle, why: Trigger, spawn_pump: bool) {
    let state = app.state::<AppState>();
    match state.call_blocking(app, move |core| core.reconcile(why)) {
        Ok(fx) => dispatch_inner(app, fx, spawn_pump),
        Err(e) => eprintln!("[engine] reconcile 失败：{}", e.code),
    }
}

/// 系统事件回调（在平台事件线程上被调用；耗时操作另起线程，不阻塞消息循环）。
pub fn on_system_event(app: &AppHandle, ev: SystemEvent) {
    let app = app.clone();
    let _ = thread::Builder::new()
        .name("diary-sysevent".into())
        .spawn(move || match ev {
            SystemEvent::Resume => {
                app.state::<AppState>()
                    .resume_seen
                    .store(true, Ordering::SeqCst);
                run_reconcile_inner(&app, Trigger::Resume, false);
                windows::pump_reminders(&app);
            }
            SystemEvent::SessionLock => lock_history(&app),
            SystemEvent::SessionUnlock => {
                run_reconcile_inner(&app, Trigger::SessionUnlock, false);
                windows::pump_reminders(&app);
            }
        });
}

/// 落锁往日（关闭主窗口、Win+L、托盘「锁定往日」）。
pub fn lock_history(app: &AppHandle) {
    let state = app.state::<AppState>();
    let _ = state.call_blocking(app, |core| {
        core.lock();
        Ok(())
    });
}

/// 每次调用 Core 之后：通知锁状态变化、分发累积的效果。
pub fn after_call(app: &AppHandle, fx: Vec<Effect>, unlocked: bool) {
    let state = app.state::<AppState>();
    if state.last_unlocked.swap(unlocked, Ordering::SeqCst) != unlocked {
        let _ = app.emit(EV_ACCESS, unlocked);
    }
    dispatch(app, fx);
}

/// 广播效果；提醒类效果入队，再（在另一个线程里）尝试弹出提醒卡。
pub fn dispatch(app: &AppHandle, fx: Vec<Effect>) {
    dispatch_inner(app, fx, true);
}

fn dispatch_inner(app: &AppHandle, fx: Vec<Effect>, spawn_pump: bool) {
    if fx.is_empty() {
        return;
    }
    let state = app.state::<AppState>();
    let mut queued = false;
    for e in fx {
        let _ = app.emit(EV_EFFECT, &e);
        match e {
            Effect::DaySealed { open_day, .. } => {
                // 「昨天」变了：针对更早日期的补记卡作废（后端也会拒绝过期卡的操作）
                let y = diary_core::time::prev_day(open_day);
                let mut q = state.reminders.lock().unwrap_or_else(|e| e.into_inner());
                q.retain(|p| !matches!(p, ReminderPayload::Diary { day, .. } if *day != y));
                queued = true;
            }
            Effect::Remind { day, slot } => {
                enqueue(&state, ReminderPayload::Diary { day, slot });
                queued = true;
            }
            Effect::TodoRemind { ids } => {
                enqueue(&state, ReminderPayload::Todo { ids });
                queued = true;
            }
            _ => {}
        }
    }
    if queued && spawn_pump {
        // 不在 DB 调用栈里直接建窗口，避免与正在等待的命令互相阻塞
        let app = app.clone();
        let _ = thread::Builder::new()
            .name("diary-reminder".into())
            .spawn(move || windows::pump_reminders(&app));
    }
}

/// 入队：同一天的日记提醒只保留最新时段（窗口期结束后由下一时段接管）并排在最前；
/// 待办卡合并为一张（§3.10.6）。
fn enqueue(state: &AppState, p: ReminderPayload) {
    let mut q = state.reminders.lock().unwrap_or_else(|e| e.into_inner());
    match p {
        ReminderPayload::Diary { day, slot } => {
            q.retain(|x| !matches!(x, ReminderPayload::Diary { day: d, .. } if *d == day));
            q.push_front(ReminderPayload::Diary { day, slot });
        }
        ReminderPayload::Todo { ids } => {
            let existing = q.iter_mut().find_map(|x| match x {
                ReminderPayload::Todo { ids } => Some(ids),
                _ => None,
            });
            match existing {
                Some(list) => {
                    for id in ids {
                        if !list.contains(&id) {
                            list.push(id);
                        }
                    }
                }
                None => q.push_back(ReminderPayload::Todo { ids }),
            }
        }
    }
}
