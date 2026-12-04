//! 命令错误：序列化为 `{ code, message }` 交给前端。`message` 不含任何正文。

use diary_core::CoreError;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct CmdError {
    pub code: String,
    pub message: String,
}

pub type CmdResult<T> = Result<T, CmdError>;

impl CmdError {
    pub fn forbidden() -> CmdError {
        CmdError::from(CoreError::Forbidden)
    }

    pub fn internal(message: impl Into<String>) -> CmdError {
        CmdError {
            code: "internal".into(),
            message: message.into(),
        }
    }
}

impl From<CoreError> for CmdError {
    fn from(e: CoreError) -> Self {
        CmdError {
            code: e.code().into(),
            message: e.to_string(),
        }
    }
}

impl From<tauri::Error> for CmdError {
    fn from(e: tauri::Error) -> Self {
        CmdError {
            code: "window".into(),
            message: e.to_string(),
        }
    }
}
