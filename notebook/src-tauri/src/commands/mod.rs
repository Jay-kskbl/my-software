//! Tauri 命令。每个命令都先由窗口 label 得到通道，再交给 `Core` 按 plan §4.6 校验；
//! capabilities/*.json 在 IPC 层按窗口再限制一次（纵深防御）。
//! 参数名在前端按 camelCase 传（Tauri 默认转换），如 `clearDraft`、`parentId`、`untilMs`。

pub mod app;
pub mod reminder;
pub mod security;
pub mod today;
pub mod todo;
pub mod window;

use crate::error::{CmdError, CmdResult};
use diary_core::guard::Channel;
use tauri::WebviewWindow;

pub(crate) fn channel(w: &WebviewWindow) -> CmdResult<Channel> {
    Channel::from_label(w.label()).ok_or_else(CmdError::forbidden)
}
