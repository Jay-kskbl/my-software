//! 时间模型（plan §3.1.1、§4.4）。
//!
//! - [`Moment`]：一个时刻 = 本地墙钟时间（做「逻辑日 / 时段」判断）+ UTC 毫秒（存库）。
//! - [`Clock`]：可注入的时钟；测试用 [`FixedClock`] 做「时间旅行」。
//! - [`logical_date`]：`date(now − day_rollover_hour 小时)`。
//!
//! 本地时间与 UTC 毫秒之间的换算使用「当前时刻的时区偏移」（[`Moment::offset_ms`]）。
//! 跨夏令时切换的毫秒级误差对日记业务没有影响（中国大陆无夏令时），这是有意的简化。

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// 日期在库里的文本格式：`YYYY-MM-DD`。
pub const DAY_FMT: &str = "%Y-%m-%d";

pub const MS_PER_MINUTE: i64 = 60_000;
pub const MS_PER_HOUR: i64 = 3_600_000;
pub const MS_PER_DAY: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// 本地墙钟时间（无时区）。
    pub local: NaiveDateTime,
    /// UTC 毫秒时间戳。
    pub epoch_ms: i64,
}

impl Moment {
    pub fn new(local: NaiveDateTime, epoch_ms: i64) -> Self {
        Moment { local, epoch_ms }
    }

    /// 测试与工具用：把本地时间当作 UTC（偏移为 0）。
    pub fn at_local(local: NaiveDateTime) -> Self {
        Moment {
            local,
            epoch_ms: local.and_utc().timestamp_millis(),
        }
    }

    /// 本地时间相对 UTC 的偏移（毫秒），东八区为 +28_800_000。
    pub fn offset_ms(&self) -> i64 {
        self.local.and_utc().timestamp_millis() - self.epoch_ms
    }

    /// 把一个 UTC 毫秒时间戳换算成本地墙钟时间（按当前偏移）。
    pub fn local_of(&self, epoch_ms: i64) -> NaiveDateTime {
        DateTime::<Utc>::from_timestamp_millis(epoch_ms + self.offset_ms())
            .map(|d| d.naive_utc())
            .unwrap_or(self.local)
    }

    /// 把一个本地墙钟时间换算成 UTC 毫秒（按当前偏移）。
    pub fn epoch_of(&self, local: NaiveDateTime) -> i64 {
        local.and_utc().timestamp_millis() - self.offset_ms()
    }

    /// 向后推移若干毫秒（本地与 UTC 同步推移）。
    pub fn plus_ms(&self, ms: i64) -> Moment {
        Moment {
            local: self.local + Duration::milliseconds(ms),
            epoch_ms: self.epoch_ms + ms,
        }
    }
}

/// 时钟抽象。生产用 [`SystemClock`]，测试用 [`FixedClock`]。
pub trait Clock: Send + Sync {
    fn now(&self) -> Moment;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Moment {
        let n = Local::now();
        Moment {
            local: n.naive_local(),
            epoch_ms: n.timestamp_millis(),
        }
    }
}

/// 可手动设置与推进的时钟（测试里的「时间旅行」）。
#[derive(Debug)]
pub struct FixedClock(Mutex<Moment>);

impl FixedClock {
    pub fn new(m: Moment) -> Self {
        FixedClock(Mutex::new(m))
    }

    /// 以「本地时间 = UTC」创建。
    pub fn at(local: NaiveDateTime) -> Self {
        FixedClock::new(Moment::at_local(local))
    }

    pub fn set(&self, m: Moment) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = m;
    }

    pub fn set_local(&self, local: NaiveDateTime) {
        self.set(Moment::at_local(local));
    }

    pub fn advance_ms(&self, ms: i64) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *g = g.plus_ms(ms);
    }
}

impl Clock for FixedClock {
    fn now(&self) -> Moment {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 逻辑日：`date(now − day_rollover_hour 小时)`（§3.1.1）。
pub fn logical_date(local: NaiveDateTime, rollover_hour: u8) -> NaiveDate {
    (local - Duration::hours(i64::from(rollover_hour))).date()
}

/// 某个逻辑日开始的本地时刻：`day` 的 `rollover_hour:00:00`。
pub fn day_start_local(day: NaiveDate, rollover_hour: u8) -> NaiveDateTime {
    day.and_time(
        NaiveTime::from_hms_opt(u32::from(rollover_hour.min(23)), 0, 0).unwrap_or_else(midnight),
    )
}

pub fn next_day(d: NaiveDate) -> NaiveDate {
    d.succ_opt().unwrap_or(d)
}

pub fn prev_day(d: NaiveDate) -> NaiveDate {
    d.pred_opt().unwrap_or(d)
}

/// 00:00:00。
pub fn midnight() -> NaiveTime {
    NaiveTime::from_hms_opt(0, 0, 0).expect("00:00:00 是合法时间")
}

pub fn fmt_day(d: NaiveDate) -> String {
    d.format(DAY_FMT).to_string()
}

pub fn parse_day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, DAY_FMT).ok()
}

/// 解析 `HH:MM`。
pub fn parse_hm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s, "%H:%M").ok()
}

pub fn fmt_hm(t: NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

/// 昨日漏记提醒的两个时段（§3.4.1）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Noon,
    Evening,
}

impl Slot {
    pub const ALL: [Slot; 2] = [Slot::Noon, Slot::Evening];

    pub fn as_str(self) -> &'static str {
        match self {
            Slot::Noon => "noon",
            Slot::Evening => "evening",
        }
    }

    pub fn parse(s: &str) -> Option<Slot> {
        match s {
            "noon" => Some(Slot::Noon),
            "evening" => Some(Slot::Evening),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::dt;

    #[test]
    fn logical_date_respects_rollover() {
        assert_eq!(
            logical_date(dt("2026-12-02 00:30"), 0),
            parse_day("2026-12-02").unwrap()
        );
        assert_eq!(
            logical_date(dt("2026-12-02 03:59"), 4),
            parse_day("2026-12-01").unwrap()
        );
        assert_eq!(
            logical_date(dt("2026-12-02 04:00"), 4),
            parse_day("2026-12-02").unwrap()
        );
    }

    #[test]
    fn moment_offset_roundtrip() {
        // 东八区：本地 08:00 = UTC 00:00
        let local = dt("2026-12-02 08:00");
        let utc_ms = dt("2026-12-02 00:00").and_utc().timestamp_millis();
        let m = Moment::new(local, utc_ms);
        assert_eq!(m.offset_ms(), 8 * MS_PER_HOUR);
        assert_eq!(m.local_of(utc_ms + MS_PER_HOUR), dt("2026-12-02 09:00"));
        assert_eq!(m.epoch_of(dt("2026-12-02 09:00")), utc_ms + MS_PER_HOUR);
    }
}
