//! 平台能力：本机密钥保护（DPAPI）、电源 / 会话事件、勿扰检测。
//!
//! 只有 Windows 是目标平台（plan §1）；其他系统上的实现只为能在开发机上编译运行：
//! 没有本机密钥保护（每次启动需输入口令恢复）、没有系统事件、从不视为勿扰。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemEvent {
    /// 从睡眠 / 休眠唤醒
    Resume,
    /// 系统锁屏（Win+L）
    SessionLock,
    /// 解除锁屏
    SessionUnlock,
}

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{busy, protector, start_system_events};

#[cfg(not(windows))]
mod fallback;
#[cfg(not(windows))]
pub use fallback::{busy, protector, start_system_events};
