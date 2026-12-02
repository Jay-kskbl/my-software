//! 核心错误类型。文案按 plan §5.3.5 的语气写，前端可直接展示；`code()` 供前端分支判断。

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("数据库错误：{0}")]
    Db(#[from] rusqlite::Error),
    #[error("文件读写失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("加密操作失败：{0}")]
    Crypto(String),
    #[error("解密失败（密钥不符或数据被改动）")]
    Decrypt,
    #[error("口令不对，再想想？")]
    BadPassword,
    #[error("口令至少 8 位")]
    WeakPassword,
    #[error("PIN 需为 4–8 位数字")]
    BadPin,
    #[error("恢复码不对")]
    BadRecoveryCode,
    #[error("往日已入夜，需要先解锁")]
    Locked,
    #[error("这条记录已封存，今日区不能修改")]
    Sealed,
    #[error("当前窗口无权执行该操作")]
    Forbidden,
    #[error("尚未完成首次设置")]
    NotInitialized,
    #[error("已经完成过首次设置")]
    AlreadyInitialized,
    #[error("需要口令来恢复数据访问")]
    NeedsRecovery,
    #[error("本机密钥保护不可用：{0}")]
    Protector(String),
    #[error("数据库版本 {found} 高于本程序支持的 {supported}，请升级程序后再打开")]
    NewerSchema { found: i64, supported: i64 },
    #[error("找不到这一条")]
    NotFound,
    #[error("输入无效：{0}")]
    Invalid(String),
    #[error("请稍后再试（还需等待 {wait_secs} 秒）")]
    Throttled { wait_secs: i64 },
    #[error("存在晚于新基准日期的记录（{0} 条），请先处理")]
    RebaseConflict(i64),
    #[error("补记的编辑时限已过，需要解锁往日后再改")]
    TokenExpired,
    #[error("备份不可用：{0}")]
    BadBackup(String),
    #[error("数据库线程已停止")]
    ActorGone,
    #[error("数据格式错误：{0}")]
    Format(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;

impl CoreError {
    /// 稳定的机器可读错误码，前端据此决定交互（如 `locked` 弹出夜幕解锁卡）。
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::Db(_) => "db",
            CoreError::Io(_) => "io",
            CoreError::Crypto(_) => "crypto",
            CoreError::Decrypt => "decrypt",
            CoreError::BadPassword => "bad_password",
            CoreError::WeakPassword => "weak_password",
            CoreError::BadPin => "bad_pin",
            CoreError::BadRecoveryCode => "bad_recovery_code",
            CoreError::Locked => "locked",
            CoreError::Sealed => "sealed",
            CoreError::Forbidden => "forbidden",
            CoreError::NotInitialized => "not_initialized",
            CoreError::AlreadyInitialized => "already_initialized",
            CoreError::NeedsRecovery => "needs_recovery",
            CoreError::Protector(_) => "protector",
            CoreError::NewerSchema { .. } => "newer_schema",
            CoreError::NotFound => "not_found",
            CoreError::Invalid(_) => "invalid",
            CoreError::Throttled { .. } => "throttled",
            CoreError::RebaseConflict(_) => "rebase_conflict",
            CoreError::TokenExpired => "token_expired",
            CoreError::BadBackup(_) => "bad_backup",
            CoreError::ActorGone => "actor_gone",
            CoreError::Format(_) => "format",
        }
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::Format(e.to_string())
    }
}
