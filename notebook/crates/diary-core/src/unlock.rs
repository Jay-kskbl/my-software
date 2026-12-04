//! 往日解锁：失败退避（plan §3.3.2）与进程级锁状态（`HistoryLocked` / `HistoryUnlocked`）。
//!
//! 连续输错 3 次等待 30 秒；之后每再错 3 次等待时间翻倍（上限 15 分钟）；解锁成功后清零，
//! 并提示「有人在 14:03 试过解锁 3 次」（读 `unlock_log`）。

use crate::error::Result;
use crate::store::{state_get_i64, state_set, state_set_opt_i64};
use crate::time::{MS_PER_DAY, MS_PER_MINUTE};
use rusqlite::{params, Connection};
use serde::Serialize;

pub const FREE_ATTEMPTS: u32 = 3;
pub const BASE_WAIT_MS: i64 = 30_000;
pub const MAX_WAIT_MS: i64 = 15 * MS_PER_MINUTE;
/// unlock_log 只保留这么久（够「上次以来的失败记录」使用）。
const LOG_KEEP_MS: i64 = 90 * MS_PER_DAY;

const K_FAILS: &str = "unlock_fail_count";
const K_UNTIL: &str = "unlock_locked_until";

/// 第 `fail_count` 次失败之后需要等待多久（毫秒）；不需要等待时为 `None`。
pub fn wait_after(fail_count: u32) -> Option<i64> {
    if fail_count < FREE_ATTEMPTS || fail_count % FREE_ATTEMPTS != 0 {
        return None;
    }
    let doublings = (fail_count / FREE_ATTEMPTS - 1).min(10);
    Some((BASE_WAIT_MS << doublings).min(MAX_WAIT_MS))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "gate", rename_all = "snake_case")]
pub enum Gate {
    /// 可以尝试；`remaining` 为进入等待前还可尝试的次数。
    Open { remaining: u32 },
    /// 需要等到 `until_ms`。
    Wait { until_ms: i64 },
}

fn fails(conn: &Connection) -> Result<u32> {
    Ok(state_get_i64(conn, K_FAILS)?.unwrap_or(0).max(0) as u32)
}

pub fn gate(conn: &Connection, now_ms: i64) -> Result<Gate> {
    if let Some(until) = state_get_i64(conn, K_UNTIL)? {
        if now_ms < until {
            return Ok(Gate::Wait { until_ms: until });
        }
    }
    let n = fails(conn)?;
    Ok(Gate::Open {
        remaining: FREE_ATTEMPTS - n % FREE_ATTEMPTS,
    })
}

pub fn record_failure(conn: &Connection, now_ms: i64) -> Result<Gate> {
    conn.execute("INSERT INTO unlock_log (ts, ok) VALUES (?1, 0)", [now_ms])?;
    let n = fails(conn)? + 1;
    state_set(conn, K_FAILS, &n.to_string())?;
    match wait_after(n) {
        Some(w) => {
            let until = now_ms + w;
            state_set_opt_i64(conn, K_UNTIL, Some(until))?;
            Ok(Gate::Wait { until_ms: until })
        }
        None => Ok(Gate::Open {
            remaining: FREE_ATTEMPTS - n % FREE_ATTEMPTS,
        }),
    }
}

/// 解锁成功：清零退避，返回自上次成功以来的失败时刻（用于「有人试过解锁」提示）。
pub fn record_success(conn: &Connection, now_ms: i64) -> Result<Vec<i64>> {
    let last_ok: Option<i64> =
        conn.query_row("SELECT MAX(ts) FROM unlock_log WHERE ok = 1", [], |r| {
            r.get(0)
        })?;
    let mut stmt =
        conn.prepare("SELECT ts FROM unlock_log WHERE ok = 0 AND ts > ?1 ORDER BY ts")?;
    let failures = stmt
        .query_map([last_ok.unwrap_or(i64::MIN)], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    conn.execute("INSERT INTO unlock_log (ts, ok) VALUES (?1, 1)", [now_ms])?;
    conn.execute(
        "DELETE FROM unlock_log WHERE ts < ?1",
        params![now_ms - LOG_KEEP_MS],
    )?;
    state_set(conn, K_FAILS, "0")?;
    state_set_opt_i64(conn, K_UNTIL, None)?;
    Ok(failures)
}

/// 进程级锁状态，所有窗口共享；私密待办与往日共用这一把锁（§3.3.2、D11）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Access {
    #[default]
    Locked,
    Unlocked {
        since_ms: i64,
        last_active_ms: i64,
    },
}

impl Access {
    pub fn unlocked_at(now_ms: i64) -> Access {
        Access::Unlocked {
            since_ms: now_ms,
            last_active_ms: now_ms,
        }
    }

    pub fn is_unlocked(&self) -> bool {
        matches!(self, Access::Unlocked { .. })
    }

    /// 有操作时续期闲置计时。
    pub fn touch(&mut self, now_ms: i64) {
        if let Access::Unlocked { last_active_ms, .. } = self {
            *last_active_ms = now_ms;
        }
    }

    /// 闲置超时即应落锁。
    pub fn idle_expired(&self, now_ms: i64, minutes: u32) -> bool {
        match self {
            Access::Locked => false,
            Access::Unlocked { last_active_ms, .. } => {
                now_ms - *last_active_ms >= i64::from(minutes) * MS_PER_MINUTE
            }
        }
    }

    /// 自动落锁的时刻（界面上的倒计时）。
    pub fn lock_at(&self, minutes: u32) -> Option<i64> {
        match self {
            Access::Locked => None,
            Access::Unlocked { last_active_ms, .. } => {
                Some(*last_active_ms + i64::from(minutes) * MS_PER_MINUTE)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn backoff_schedule() {
        assert_eq!(wait_after(1), None);
        assert_eq!(wait_after(2), None);
        assert_eq!(wait_after(3), Some(30_000));
        assert_eq!(wait_after(4), None);
        assert_eq!(wait_after(6), Some(60_000));
        assert_eq!(wait_after(9), Some(120_000));
        assert_eq!(wait_after(30), Some(MAX_WAIT_MS));
    }

    #[test]
    fn failures_then_success() {
        // AC-25
        let s = Store::open_in_memory().unwrap();
        let c = s.conn();
        assert_eq!(gate(c, 0).unwrap(), Gate::Open { remaining: 3 });
        assert_eq!(
            record_failure(c, 1000).unwrap(),
            Gate::Open { remaining: 2 }
        );
        record_failure(c, 2000).unwrap();
        assert_eq!(
            record_failure(c, 3000).unwrap(),
            Gate::Wait { until_ms: 33_000 }
        );
        assert_eq!(gate(c, 10_000).unwrap(), Gate::Wait { until_ms: 33_000 });
        assert_eq!(gate(c, 33_000).unwrap(), Gate::Open { remaining: 3 });
        let fails = record_success(c, 40_000).unwrap();
        assert_eq!(fails, vec![1000, 2000, 3000]);
        assert_eq!(record_success(c, 50_000).unwrap(), Vec::<i64>::new());
    }

    #[test]
    fn idle_lock() {
        let mut a = Access::unlocked_at(0);
        assert!(!a.idle_expired(14 * MS_PER_MINUTE, 15));
        a.touch(10 * MS_PER_MINUTE);
        assert!(!a.idle_expired(20 * MS_PER_MINUTE, 15));
        assert!(a.idle_expired(25 * MS_PER_MINUTE, 15));
        assert!(!Access::Locked.idle_expired(i64::MAX, 15));
    }
}
