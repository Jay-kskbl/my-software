//! 引擎相关的用户设置（plan §3.9），存于 `settings` 表（非敏感，明文）。
//!
//! 只收录核心逻辑需要的设置项；纯外观类设置（主题、字体、动效等级）由前端读写
//! `settings` 表的其他键，核心不解释其含义。

use crate::error::{CoreError, Result};
use crate::time::{fmt_hm, midnight, parse_hm, Slot};
use chrono::NaiveTime;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const KEY_ROLLOVER: &str = "day_rollover_hour";
pub const KEY_REMINDERS_ON: &str = "reminders_on";
pub const KEY_NOON: &str = "reminder_noon";
pub const KEY_EVENING: &str = "reminder_evening";
pub const KEY_TODO_REMINDERS_ON: &str = "todo_reminders_on";
pub const KEY_TODO_DEFAULT_TIME: &str = "todo_default_remind_time";
pub const KEY_TRASH_DAYS: &str = "trash_retention_days";
pub const KEY_AUTO_LOCK: &str = "auto_lock_minutes";
pub const KEY_CONTENT_PROTECTED: &str = "content_protected";

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineConfig {
    /// 日界线 0–6（§3.1.1，D2 默认 0）。
    pub day_rollover_hour: u8,
    /// 昨日漏记提醒总开关（§3.4）。
    pub reminders_on: bool,
    pub noon_time: NaiveTime,
    pub evening_time: NaiveTime,
    /// 待办到点提醒总开关（§3.10.6）。
    pub todo_reminders_on: bool,
    /// 仅日期型待办的默认提醒时间（§3.9，默认 09:00）。
    pub todo_default_remind_time: NaiveTime,
    /// 回收站保留天数（§3.5，默认 30）。
    pub trash_retention_days: u32,
    /// 闲置自动落锁分钟数（§3.3.2，默认 15）。
    pub auto_lock_minutes: u32,
    /// 录屏 / 截屏时隐藏窗口内容（§3.3.5，默认开）。
    #[serde(default = "default_true")]
    pub content_protected: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            day_rollover_hour: 0,
            reminders_on: true,
            noon_time: NaiveTime::from_hms_opt(12, 0, 0).unwrap_or_else(midnight),
            evening_time: NaiveTime::from_hms_opt(20, 0, 0).unwrap_or_else(midnight),
            todo_reminders_on: true,
            todo_default_remind_time: NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_else(midnight),
            trash_retention_days: 30,
            auto_lock_minutes: 15,
            content_protected: true,
        }
    }
}

impl EngineConfig {
    pub fn time_of(&self, slot: Slot) -> NaiveTime {
        match slot {
            Slot::Noon => self.noon_time,
            Slot::Evening => self.evening_time,
        }
    }

    /// 校验取值范围；越界即报错（不静默纠正，避免用户以为设置生效了）。
    pub fn validate(&self) -> Result<()> {
        if self.day_rollover_hour > 6 {
            return Err(CoreError::Invalid("日界线只能设在 00:00–06:00".into()));
        }
        if self.noon_time >= self.evening_time {
            return Err(CoreError::Invalid("午间提醒须早于晚间提醒".into()));
        }
        let earliest = NaiveTime::from_hms_opt(u32::from(self.day_rollover_hour), 0, 0)
            .unwrap_or_else(midnight);
        if self.noon_time < earliest {
            return Err(CoreError::Invalid("提醒时间不能早于日界线".into()));
        }
        if !(1..=365).contains(&self.trash_retention_days) {
            return Err(CoreError::Invalid("回收站保留期应在 1–365 天".into()));
        }
        if !(1..=24 * 60).contains(&self.auto_lock_minutes) {
            return Err(CoreError::Invalid(
                "自动落锁时长应在 1 分钟到 24 小时".into(),
            ));
        }
        Ok(())
    }

    /// 从 `settings` 表读取；缺失或无法解析的键用默认值。
    pub fn load(conn: &Connection) -> Result<Self> {
        let d = EngineConfig::default();
        let get = |k: &str| -> Result<Option<String>> { setting_get(conn, k) };
        let cfg = EngineConfig {
            day_rollover_hour: get(KEY_ROLLOVER)?
                .and_then(|v| v.parse::<u8>().ok())
                .filter(|h| *h <= 6)
                .unwrap_or(d.day_rollover_hour),
            reminders_on: get(KEY_REMINDERS_ON)?
                .map(|v| v == "1")
                .unwrap_or(d.reminders_on),
            noon_time: get(KEY_NOON)?
                .and_then(|v| parse_hm(&v))
                .unwrap_or(d.noon_time),
            evening_time: get(KEY_EVENING)?
                .and_then(|v| parse_hm(&v))
                .unwrap_or(d.evening_time),
            todo_reminders_on: get(KEY_TODO_REMINDERS_ON)?
                .map(|v| v == "1")
                .unwrap_or(d.todo_reminders_on),
            todo_default_remind_time: get(KEY_TODO_DEFAULT_TIME)?
                .and_then(|v| parse_hm(&v))
                .unwrap_or(d.todo_default_remind_time),
            trash_retention_days: get(KEY_TRASH_DAYS)?
                .and_then(|v| v.parse().ok())
                .unwrap_or(d.trash_retention_days),
            auto_lock_minutes: get(KEY_AUTO_LOCK)?
                .and_then(|v| v.parse().ok())
                .unwrap_or(d.auto_lock_minutes),
            content_protected: get(KEY_CONTENT_PROTECTED)?
                .map(|v| v != "0")
                .unwrap_or(d.content_protected),
        };
        Ok(cfg)
    }

    pub fn save(&self, conn: &Connection) -> Result<()> {
        self.validate()?;
        let b = |v: bool| String::from(if v { "1" } else { "0" });
        let pairs: [(&str, String); 9] = [
            (KEY_ROLLOVER, self.day_rollover_hour.to_string()),
            (KEY_REMINDERS_ON, b(self.reminders_on)),
            (KEY_NOON, fmt_hm(self.noon_time)),
            (KEY_EVENING, fmt_hm(self.evening_time)),
            (KEY_TODO_REMINDERS_ON, b(self.todo_reminders_on)),
            (KEY_TODO_DEFAULT_TIME, fmt_hm(self.todo_default_remind_time)),
            (KEY_TRASH_DAYS, self.trash_retention_days.to_string()),
            (KEY_AUTO_LOCK, self.auto_lock_minutes.to_string()),
            (KEY_CONTENT_PROTECTED, b(self.content_protected)),
        ];
        for (k, v) in pairs.iter() {
            setting_set(conn, k, v)?;
        }
        Ok(())
    }
}

pub fn setting_get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()?)
}

pub fn setting_set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}
