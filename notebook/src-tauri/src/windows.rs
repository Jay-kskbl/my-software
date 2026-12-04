//! 窗口：按需创建与销毁，零窗口启动（plan §4.2）。
//!
//! | label | 用途 | 生命周期 |
//! | --- | --- | --- |
//! | `quick` | 悬浮输入条（含待办条） | 热键创建；之后隐藏 / 显示（挂起还是销毁待 M0 实测后定） |
//! | `main` | 主窗口 | 按需创建；关闭即销毁并落锁 |
//! | `reminder` | 补记提醒卡 / 待办到点卡 | 有卡要弹时创建，不抢焦点；卡处理完即关闭 |

use crate::platform;
use crate::state::{AppState, ReminderPayload};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

/// 串行化提醒窗口的创建与关闭，防止心跳线程与效果分发线程并发创建重复的 `reminder` 窗口
/// 导致旧窗口被覆盖为孤儿窗口并触发 `failed to acquire webview reference`（BUG-008）。
///
/// 【审查补注 2026-12-04】持有这把锁期间会 `build()` / `close()` 窗口，而这些操作要
/// 派发到主（事件循环）线程完成。因此：
/// - **禁止在主线程上调用 `pump_reminders` / `reminder_done`**（包括同步 `#[tauri::command]`、
///   `on_window_event`、`setup` 回调里直接调用），否则主线程等锁、持锁线程等主线程，会死锁；
/// - 目前的调用点都在后台线程或 async 命令里（engine 心跳线程、`diary-reminder` /
///   `diary-sysevent` 线程、async 的 `reminder_close`、`repump_if_pending` 另起线程），是安全的；
/// - 以后新增调用点时，若在主线程上，请像 `repump_if_pending` 那样另起线程。
static REMINDER_LOCK: Mutex<()> = Mutex::new(());

pub const MAIN: &str = "main";
pub const QUICK: &str = "quick";
pub const REMINDER: &str = "reminder";

/// 悬浮窗：412 × 56 气泡 + 四周 8 px 阴影边距（§3.2.1）；有待办条 / 抽屉时由前端自行调高。
const QUICK_W: f64 = 428.0;
const QUICK_H: f64 = 72.0;
/// 提醒卡 316 px 宽 + 边距（§5.4）。
const REMINDER_W: f64 = 332.0;
const REMINDER_H: f64 = 340.0;
/// 工作区右下角留白；任务栏高度先按 48 逻辑像素估计（M0 实测多屏 / DPI 后改为真实工作区）。
const EDGE: f64 = 16.0;
const TASKBAR_ALLOWANCE: f64 = 48.0;

pub const EV_NAVIGATE: &str = "navigate";
pub const EV_REMINDER: &str = "reminder-updated";
pub const EV_QUICK_SHOWN: &str = "quick-shown";

/// 主显示器工作区右下角的位置（逻辑像素）。
fn bottom_right(app: &AppHandle, w: f64, h: f64) -> Option<(f64, f64)> {
    let m = app.primary_monitor().ok().flatten()?;
    let s = m.scale_factor();
    let (mx, my) = (f64::from(m.position().x) / s, f64::from(m.position().y) / s);
    let (mw, mh) = (
        f64::from(m.size().width) / s,
        f64::from(m.size().height) / s,
    );
    Some((mx + mw - w - EDGE, my + mh - h - EDGE - TASKBAR_ALLOWANCE))
}

fn core_ready(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let Some(db) = state.db() else {
        return false;
    };
    db.call(|c| Ok(c.status() == diary_core::service::CoreStatus::Ready))
        .unwrap_or(false)
}

/// 全局快捷键 / 托盘：呼出或隐藏悬浮输入条。
/// 首次设置完成前或待恢复访问时悬浮窗不可用（plan §3.3.1），转而打开主窗口引导。
pub fn toggle_quick(app: &AppHandle) -> tauri::Result<()> {
    if !core_ready(app) {
        if let Some(w) = app.get_webview_window(QUICK) {
            let _ = w.close();
        }
        return show_main(app, None);
    }
    if let Some(w) = app.get_webview_window(QUICK) {
        if w.is_visible()? {
            // 只是隐藏，输入框里的字原样保留；草稿另有 400 ms 防抖落盘
            w.hide()?;
        } else {
            w.show()?;
            w.set_focus()?;
            let _ = app.emit_to(QUICK, EV_QUICK_SHOWN, ());
        }
        return Ok(());
    }
    let protect = content_protection_on(app);
    let mut b = WebviewWindowBuilder::new(
        app,
        QUICK,
        WebviewUrl::App("windows/quick/index.html".into()),
    )
    .title("My Diary · 记一条")
    .inner_size(QUICK_W, QUICK_H)
    .decorations(false)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(true)
    .content_protected(protect);
    if let Some((x, y)) = bottom_right(app, QUICK_W, QUICK_H) {
        b = b.position(x, y);
    }
    #[cfg(not(target_os = "macos"))]
    let b = b.transparent(true);
    b.build()?;
    Ok(())
}

fn content_protection_on(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let Some(db) = state.db() else {
        return true;
    };
    db.call(|c| Ok(c.config().content_protected))
        .unwrap_or(true)
}

/// 把「录屏时隐藏」开关实时应用到当前已打开的所有窗口（main / quick / reminder）。
pub fn apply_content_protection(app: &AppHandle, protect: bool) {
    for label in [MAIN, QUICK, REMINDER] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.set_content_protected(protect);
        }
    }
}

/// 打开（或前置）主窗口；`route` 为要跳转的页面（如 `todos`、`todos/<id>`）。
pub fn show_main(app: &AppHandle, route: Option<String>) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        w.show()?;
        w.set_focus()?;
        if let Some(r) = route {
            app.emit_to(MAIN, EV_NAVIGATE, r)?;
        }
        return Ok(());
    }
    *app.state::<AppState>()
        .main_route
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = route;
    // 录屏 / 截屏时隐藏（尽力而为，不是安全边界，§3.3.5）
    let protect = content_protection_on(app);
    WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("windows/main/index.html".into()))
        .title("My Diary")
        .inner_size(1000.0, 680.0)
        .min_inner_size(880.0, 560.0)
        .theme(Some(tauri::Theme::Dark))
        .content_protected(protect)
        .build()?;
    Ok(())
}

/// 有排队的提醒卡时弹出提醒窗口（勿扰 / 全屏时延后到下一次心跳）。
pub fn pump_reminders(app: &AppHandle) {
    let _guard = REMINDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let empty = app
        .state::<AppState>()
        .reminders
        .lock()
        .map(|q| q.is_empty())
        .unwrap_or(true);
    if let Some(w) = app.get_webview_window(REMINDER) {
        if empty {
            // 队列里的卡都作废了（例如跨过日界线），关掉空着的提醒窗口
            let _ = w.close();
        } else {
            let _ = app.emit_to(REMINDER, EV_REMINDER, ());
        }
        return;
    }
    if empty {
        return;
    }
    if platform::busy() {
        return;
    }
    // 非激活弹出：直接以可见、不获取焦点的方式创建，避免 show() 激活窗口
    let protect = content_protection_on(app);
    let mut b = WebviewWindowBuilder::new(
        app,
        REMINDER,
        WebviewUrl::App("windows/reminder/index.html".into()),
    )
    .title("My Diary · 提醒")
    .inner_size(REMINDER_W, REMINDER_H)
    .decorations(false)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .content_protected(protect);
    if let Some((x, y)) = bottom_right(app, REMINDER_W, REMINDER_H) {
        b = b.position(x, y);
    }
    #[cfg(not(target_os = "macos"))]
    let b = b.transparent(true);
    if let Err(e) = b.build() {
        eprintln!("[windows] 提醒窗口创建失败：{e}");
    }
}

/// 提醒窗口当前应显示的卡：日记补记卡优先，其次待办卡（§3.10.6）。
pub fn current_reminder(app: &AppHandle) -> Option<ReminderPayload> {
    let state = app.state::<AppState>();
    let q = state.reminders.lock().ok()?;
    q.iter()
        .find(|p| matches!(p, ReminderPayload::Diary { .. }))
        .or_else(|| q.front())
        .cloned()
}

/// 一张卡处理完：出队；没有剩余就关闭提醒窗口，否则让它换下一张。
pub fn reminder_done(app: &AppHandle, kind: &str) {
    let _guard = REMINDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let remaining = {
        let state = app.state::<AppState>();
        let mut q = state.reminders.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = q.iter().position(|p| match p {
            ReminderPayload::Diary { .. } => kind == "diary",
            ReminderPayload::Todo { .. } => kind == "todo",
        }) {
            q.remove(i);
        }
        q.len()
    };
    if remaining == 0 {
        if let Some(w) = app.get_webview_window(REMINDER) {
            let _ = w.close();
        }
    } else {
        let _ = app.emit_to(REMINDER, EV_REMINDER, ());
    }
}

/// 提醒窗口彻底销毁后，若期间恰好有新提醒入队，立即在后台线程补弹。
pub fn repump_if_pending(app: &AppHandle) {
    let has_pending = app
        .state::<AppState>()
        .reminders
        .lock()
        .map(|q| !q.is_empty())
        .unwrap_or(false);
    if has_pending {
        let handle = app.clone();
        let _ = std::thread::Builder::new()
            .name("diary-reminder".into())
            .spawn(move || pump_reminders(&handle));
    }
}
