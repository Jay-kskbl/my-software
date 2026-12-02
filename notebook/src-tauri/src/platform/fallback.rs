//! 非 Windows 的占位实现（仅供开发机编译运行，不是产品目标平台）。

use diary_core::envelope::KeyProtector;
use std::sync::Arc;
use tauri::AppHandle;

pub fn protector() -> Option<Arc<dyn KeyProtector>> {
    None
}

pub fn start_system_events(_app: AppHandle) {}

pub fn busy() -> bool {
    false
}
