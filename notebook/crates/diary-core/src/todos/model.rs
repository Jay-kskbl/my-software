//! 待办的字段与取值（plan §3.10.2、§4.3 `todos`）。

use chrono::NaiveDate;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

impl Priority {
    pub fn to_i64(self) -> i64 {
        match self {
            Priority::Low => 0,
            Priority::Normal => 1,
            Priority::High => 2,
        }
    }

    pub fn from_i64(v: i64) -> Priority {
        match v {
            0 => Priority::Low,
            2 => Priority::High,
            _ => Priority::Normal,
        }
    }
}

/// 任务型重复规则（D12）：每天 / 每个工作日 / 每周（可多选星期，周一 = 1 … 周日 = 7）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RepeatRule {
    Daily,
    Weekdays,
    Weekly { days: Vec<u8> },
}

/// 到期：仅日期（按逻辑日解释）或含时间（UTC 毫秒），二者互斥。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Due {
    Date { date: NaiveDate },
    At { at_ms: i64 },
}

/// 一条待办的明文列（不含文字）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TodoMeta {
    pub id: String,
    pub parent_id: Option<String>,
    pub series_id: Option<String>,
    /// 开始日期 = 创建时的逻辑日；不可手改，参与 AAD。
    pub start_date: NaiveDate,
    pub created_at: i64,
    pub updated_at: i64,
    pub done_at: Option<i64>,
    pub due: Option<Due>,
    /// 提醒偏移（分钟，0 = 到点时）；仅日期型只作开关，改用设置里的默认提醒时间。
    pub remind_offset: Option<i64>,
    pub remind_at: Option<i64>,
    pub reminded_at: Option<i64>,
    pub snooze_count: i64,
    pub repeat: Option<RepeatRule>,
    pub priority: Priority,
    pub is_private: bool,
    pub position: i64,
    pub deleted_at: Option<i64>,
}

impl AsRef<TodoMeta> for TodoMeta {
    fn as_ref(&self) -> &TodoMeta {
        self
    }
}

/// 新增待办的输入。
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct NewTodo {
    pub text: String,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default)]
    pub due: Option<Due>,
    #[serde(default)]
    pub remind_offset: Option<i64>,
    #[serde(default)]
    pub repeat: Option<RepeatRule>,
    #[serde(default)]
    pub is_private: bool,
}

/// 修改待办属性：字段缺省 = 不改；显式 `null` = 清除。
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct TodoPatch {
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default, deserialize_with = "double_option")]
    pub due: Option<Option<Due>>,
    #[serde(default, deserialize_with = "double_option")]
    pub remind_offset: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat: Option<Option<RepeatRule>>,
}

fn double_option<'de, T, D>(de: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(de).map(Some)
}

/// 读出的一条待办：明文列 + 文字（私密且未解锁时为 `None`）+ 子任务进度。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TodoItem {
    pub meta: TodoMeta,
    pub text: Option<String>,
    /// 单行密文或 AAD 校验失败（只影响本条，不拖垮整个列表，AC-34）。
    #[serde(default)]
    pub decrypt_failed: bool,
    pub subtasks_total: i64,
    pub subtasks_done: i64,
}

impl AsRef<TodoMeta> for TodoItem {
    fn as_ref(&self) -> &TodoMeta {
        &self.meta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_distinguishes_missing_and_null() {
        let p: TodoPatch = serde_json::from_str(r#"{"due": null}"#).unwrap();
        assert_eq!(p.due, Some(None));
        assert_eq!(p.repeat, None);
        let p: TodoPatch =
            serde_json::from_str(r#"{"repeat": {"kind": "weekly", "days": [1, 3]}}"#).unwrap();
        assert_eq!(
            p.repeat,
            Some(Some(RepeatRule::Weekly { days: vec![1, 3] }))
        );
    }
}
