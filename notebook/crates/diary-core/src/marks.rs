//! 「昨天无事可记」标记与提醒日志（plan §3.4、§4.3 `day_marks` / `reminder_log`）。

use crate::entries;
use crate::error::Result;
use crate::time::{fmt_day, Slot};
use chrono::NaiveDate;
use rusqlite::{params, Connection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// 已弹出
    Shown,
    /// 更早的时段在「只取最近一个已到点时段」时被跳过
    Missed,
    /// 已就地补记
    MadeUp,
    /// 「稍后」/ 关闭
    Dismissed,
    /// 「昨天无事可记」
    Rest,
    /// 「今天不再提醒」
    Muted,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Shown => "shown",
            Outcome::Missed => "missed",
            Outcome::MadeUp => "made_up",
            Outcome::Dismissed => "dismissed",
            Outcome::Rest => "rest",
            Outcome::Muted => "muted",
        }
    }
}

/// 某个「昨天」在提醒窗口结束时的状态，用于三级降频（§3.4.3）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayResponse {
    /// 没有弹过提醒（当天写了，或提醒关着）
    NotReminded,
    /// 被提醒后补记了或标记了无事可记
    Responded,
    /// 被提醒了，但既未补记也未标记
    Ignored,
}

pub fn has_rest_mark(conn: &Connection, day: NaiveDate) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM day_marks WHERE entry_date = ?1 AND kind = 'rest'",
        [fmt_day(day)],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn set_rest_mark(conn: &Connection, day: NaiveDate, now_ms: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO day_marks (entry_date, kind, created_at) VALUES (?1, 'rest', ?2)
         ON CONFLICT(entry_date) DO NOTHING",
        params![fmt_day(day), now_ms],
    )?;
    Ok(())
}

pub fn clear_rest_mark(conn: &Connection, day: NaiveDate) -> Result<()> {
    conn.execute(
        "DELETE FROM day_marks WHERE entry_date = ?1",
        [fmt_day(day)],
    )?;
    Ok(())
}

/// 某天已记录过（弹出 / 错过 / 静音……）的时段。
pub fn fired_slots(conn: &Connection, day: NaiveDate) -> Result<Vec<Slot>> {
    let mut stmt = conn.prepare("SELECT slot FROM reminder_log WHERE day = ?1")?;
    let rows = stmt
        .query_map([fmt_day(day)], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.iter().filter_map(|s| Slot::parse(s)).collect())
}

/// 写入或覆盖一条提醒日志。
pub fn log(
    conn: &Connection,
    day: NaiveDate,
    slot: Slot,
    at_ms: i64,
    outcome: Outcome,
) -> Result<()> {
    conn.execute(
        "INSERT INTO reminder_log (day, slot, fired_at, outcome) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(day, slot) DO UPDATE SET outcome = excluded.outcome",
        params![fmt_day(day), slot.as_str(), at_ms, outcome.as_str()],
    )?;
    Ok(())
}

/// 触发 `slot`：该时段记为 shown，更早且未记录的时段记为 missed（§3.4.1 第 4 条）。
pub fn record_fired(conn: &Connection, day: NaiveDate, slot: Slot, at_ms: i64) -> Result<()> {
    let fired = fired_slots(conn, day)?;
    for s in Slot::ALL {
        if s < slot && !fired.contains(&s) {
            log(conn, day, s, at_ms, Outcome::Missed)?;
        }
    }
    log(conn, day, slot, at_ms, Outcome::Shown)
}

/// 「今天不再提醒」：本次 `day` 剩余的时段全部静音。
pub fn mute_day(conn: &Connection, day: NaiveDate, at_ms: i64) -> Result<()> {
    let fired = fired_slots(conn, day)?;
    for s in Slot::ALL {
        if !fired.contains(&s) {
            log(conn, day, s, at_ms, Outcome::Muted)?;
        }
    }
    // 已弹出的那张卡本身也记为 muted，便于降频统计。
    conn.execute(
        "UPDATE reminder_log SET outcome = 'muted' WHERE day = ?1 AND outcome = 'shown'",
        [fmt_day(day)],
    )?;
    Ok(())
}

/// 把某天已弹出（shown）的记录改为指定结果（补记 / 无事可记 / 稍后）。
pub fn resolve_shown(conn: &Connection, day: NaiveDate, outcome: Outcome) -> Result<()> {
    conn.execute(
        "UPDATE reminder_log SET outcome = ?1 WHERE day = ?2 AND outcome IN ('shown','dismissed')",
        params![outcome.as_str(), fmt_day(day)],
    )?;
    Ok(())
}

pub fn day_response(conn: &Connection, day: NaiveDate) -> Result<DayResponse> {
    let mut stmt = conn.prepare("SELECT outcome FROM reminder_log WHERE day = ?1")?;
    let outcomes = stmt
        .query_map([fmt_day(day)], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let reminded = outcomes.iter().any(|o| {
        matches!(
            o.as_str(),
            "shown" | "dismissed" | "muted" | "made_up" | "rest"
        )
    });
    if !reminded {
        return Ok(DayResponse::NotReminded);
    }
    let responded = outcomes
        .iter()
        .any(|o| matches!(o.as_str(), "made_up" | "rest"))
        || entries::has_entry(conn, day)?
        || has_rest_mark(conn, day)?;
    Ok(if responded {
        DayResponse::Responded
    } else {
        DayResponse::Ignored
    })
}
