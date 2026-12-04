//! 后端权限守卫（plan §4.6）。Tauri capabilities 在 IPC 层按窗口再限制一次（纵深防御），
//! 这里是不依赖前端、不依赖 IPC 配置的最后一道校验。

use crate::error::{CoreError, Result};
use crate::unlock::Access;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// 发起调用的窗口。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// 主窗口：全部命令（历史类由锁状态再校验）
    Main,
    /// 悬浮输入条：今日、草稿、一条待办
    Quick,
    /// 补记提醒卡 / 待办到点卡：不含任何读取历史的命令
    Reminder,
}

impl Channel {
    /// 由 Tauri 窗口 label 得到通道；未知窗口一律拒绝。
    pub fn from_label(label: &str) -> Option<Channel> {
        match label {
            "main" => Some(Channel::Main),
            "quick" => Some(Channel::Quick),
            "reminder" => Some(Channel::Reminder),
            _ => None,
        }
    }
}

pub fn require_channel(ch: Channel, allowed: &[Channel]) -> Result<()> {
    if allowed.contains(&ch) {
        Ok(())
    } else {
        Err(CoreError::Forbidden)
    }
}

pub fn require_unlocked(access: &Access) -> Result<()> {
    if access.is_unlocked() {
        Ok(())
    } else {
        Err(CoreError::Locked)
    }
}

/// 免口令命令只能触及开放日的记录。
pub fn require_open_day(day: NaiveDate, open_day: NaiveDate) -> Result<()> {
    if day == open_day {
        Ok(())
    } else {
        Err(CoreError::Sealed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::day;

    #[test]
    fn channels_and_open_day() {
        assert_eq!(Channel::from_label("quick"), Some(Channel::Quick));
        assert_eq!(Channel::from_label("devtools"), None);
        assert!(require_channel(Channel::Reminder, &[Channel::Main, Channel::Quick]).is_err());
        assert!(require_open_day(day("2026-12-01"), day("2026-12-01")).is_ok());
        assert!(matches!(
            require_open_day(day("2026-11-30"), day("2026-12-01")),
            Err(CoreError::Sealed)
        ));
        assert!(matches!(
            require_unlocked(&Access::Locked),
            Err(CoreError::Locked)
        ));
    }
}
