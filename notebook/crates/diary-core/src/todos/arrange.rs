//! 分组与排序（plan §3.10.4）——待办页与悬浮条待办条共用同一个纯函数。
//!
//! 分组：
//! 1. 已逾期：含时间的 `due_at ≤ 现在`；或仅日期的 `due_date` 早于今天（逻辑日）。
//! 2. 今天：到期在今天的（日期型，或尚未到点的含时间项），以及所有没有到期的未完成项。
//! 3. 之后：到期日晚于今天。
//!
//! 组内顺序：优先级（高 → 普通 → 低）→ 到期时刻（早 → 晚；无到期靠后）→ 手动顺序 `position`。
//! 仅日期型到期按「当天结束」参与比较，所以同一天里含具体时刻的项排在它前面。

use super::model::{Due, TodoMeta};
use crate::time::{day_start_local, logical_date, next_day, Moment};
use chrono::NaiveDate;
use serde::Serialize;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Overdue,
    Today,
    Later,
}

pub fn classify(m: &TodoMeta, now: Moment, rollover: u8) -> Group {
    let today = logical_date(now.local, rollover);
    match m.due {
        None => Group::Today,
        Some(Due::Date { date }) => {
            if date < today {
                Group::Overdue
            } else if date == today {
                Group::Today
            } else {
                Group::Later
            }
        }
        Some(Due::At { at_ms }) => {
            if at_ms <= now.epoch_ms {
                Group::Overdue
            } else if logical_date(now.local_of(at_ms), rollover) <= today {
                Group::Today
            } else {
                Group::Later
            }
        }
    }
}

/// 到期的比较值（UTC 毫秒）；无到期为 `i64::MAX`（靠后）。
pub fn due_rank(m: &TodoMeta, now: Moment, rollover: u8) -> i64 {
    match m.due {
        None => i64::MAX,
        Some(Due::At { at_ms }) => at_ms,
        Some(Due::Date { date }) => now.epoch_of(day_start_local(next_day(date), rollover)) - 1,
    }
}

/// 「已逾期 N 天」：仅对已逾期项有意义；按逻辑日计。
pub fn overdue_days(m: &TodoMeta, now: Moment, rollover: u8) -> i64 {
    let today = logical_date(now.local, rollover);
    let due_day: Option<NaiveDate> = match m.due {
        None => None,
        Some(Due::Date { date }) => Some(date),
        Some(Due::At { at_ms }) => Some(logical_date(now.local_of(at_ms), rollover)),
    };
    due_day.map(|d| (today - d).num_days().max(0)).unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Arranged<T> {
    pub overdue: Vec<T>,
    pub today: Vec<T>,
    pub later: Vec<T>,
}

impl<T> Arranged<T> {
    pub fn len(&self) -> usize {
        self.overdue.len() + self.today.len() + self.later.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 对未完成的顶层待办分组并排序。调用方负责只传入未完成、未删除的顶层项。
pub fn arrange<T: AsRef<TodoMeta>>(items: Vec<T>, now: Moment, rollover: u8) -> Arranged<T> {
    let mut out = Arranged {
        overdue: Vec::new(),
        today: Vec::new(),
        later: Vec::new(),
    };
    for it in items {
        let m: &TodoMeta = it.as_ref();
        match classify(m, now, rollover) {
            Group::Overdue => out.overdue.push(it),
            Group::Today => out.today.push(it),
            Group::Later => out.later.push(it),
        }
    }
    let key = |t: &T| {
        let m: &TodoMeta = t.as_ref();
        (
            Reverse(m.priority),
            due_rank(m, now, rollover),
            m.position,
            m.created_at,
            m.id.clone(),
        )
    };
    out.overdue.sort_by_key(key);
    out.today.sort_by_key(key);
    out.later.sort_by_key(key);
    out
}

/// 「下一件事」的候选（§3.10.4）：已逾期与今天两组里的未完成、非私密、顶层待办，按顺序。
/// 悬浮条显示第一条，「›」在本次呼出期间依次轮换。
pub fn focus_candidates<T: AsRef<TodoMeta>>(a: &Arranged<T>) -> Vec<&T> {
    a.overdue
        .iter()
        .chain(a.today.iter())
        .filter(|t| {
            let m: &TodoMeta = (**t).as_ref();
            !m.is_private && m.parent_id.is_none() && m.done_at.is_none()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{day, dt};
    use crate::todos::model::Priority;

    fn meta(id: &str, prio: Priority, due: Option<Due>, pos: i64) -> TodoMeta {
        TodoMeta {
            id: id.into(),
            parent_id: None,
            series_id: None,
            start_date: day("2026-11-28"),
            created_at: 0,
            updated_at: 0,
            done_at: None,
            due,
            remind_offset: None,
            remind_at: None,
            reminded_at: None,
            snooze_count: 0,
            repeat: None,
            priority: prio,
            is_private: false,
            position: pos,
            deleted_at: None,
        }
    }

    fn at(s: &str) -> Option<Due> {
        Some(Due::At {
            at_ms: Moment::at_local(dt(s)).epoch_ms,
        })
    }

    fn on(s: &str) -> Option<Due> {
        Some(Due::Date { date: day(s) })
    }

    #[test]
    fn groups_and_order() {
        let now = Moment::at_local(dt("2026-12-02 15:00"));
        let items = vec![
            meta("no-due", Priority::Normal, None, 1),
            meta("high-no-due", Priority::High, None, 2),
            meta("today-date", Priority::Normal, on("2026-12-02"), 3),
            meta("today-17", Priority::Normal, at("2026-12-02 17:00"), 4),
            meta("past-14", Priority::Normal, at("2026-12-02 14:00"), 5),
            meta("yesterday", Priority::Low, on("2026-12-01"), 6),
            meta("tomorrow", Priority::Normal, on("2026-12-03"), 7),
        ];
        let a = arrange(items, now, 0);
        let ids = |v: &Vec<TodoMeta>| v.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&a.overdue), vec!["past-14", "yesterday"]);
        assert_eq!(
            ids(&a.today),
            vec!["high-no-due", "today-17", "today-date", "no-due"]
        );
        assert_eq!(ids(&a.later), vec!["tomorrow"]);
    }

    #[test]
    fn rollover_four_keeps_late_night_in_yesterday() {
        // 日界线 04:00：12月3日 02:00 仍属 12月2日
        let now = Moment::at_local(dt("2026-12-03 02:00"));
        let a = arrange(
            vec![
                meta("due-dec2", Priority::Normal, on("2026-12-02"), 1),
                meta("due-dec1", Priority::Normal, on("2026-12-01"), 2),
                meta("due-dec3", Priority::Normal, on("2026-12-03"), 3),
            ],
            now,
            4,
        );
        assert_eq!(a.today.len(), 1);
        assert_eq!(a.today[0].id, "due-dec2");
        assert_eq!(a.overdue[0].id, "due-dec1");
        assert_eq!(a.later[0].id, "due-dec3");
        assert_eq!(overdue_days(&a.overdue[0], now, 4), 1);
    }

    #[test]
    fn focus_skips_private_and_later() {
        let now = Moment::at_local(dt("2026-12-02 09:00"));
        let mut secret = meta("secret", Priority::High, None, 1);
        secret.is_private = true;
        let a = arrange(
            vec![
                secret,
                meta("plain", Priority::Normal, None, 2),
                meta("later", Priority::High, on("2026-12-09"), 3),
            ],
            now,
            0,
        );
        let f = focus_candidates(&a);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].id, "plain");

        let only_later = arrange(
            vec![meta("later", Priority::High, on("2026-12-09"), 1)],
            now,
            0,
        );
        assert!(focus_candidates(&only_later).is_empty());
    }
}
