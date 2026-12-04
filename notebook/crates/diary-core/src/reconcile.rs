//! `reconcile(now)`：所有「到点逻辑」的唯一入口（plan §3.1.3、§3.4、§4.4）。
//!
//! 触发源：进程启动 · 系统唤醒 · 会话解锁 · 30 秒心跳 · 每次写入前后。
//! 幂等，可任意重复调用；不依赖任何长 sleep 定时器。调用方负责把它放进一个事务里
//! （见 [`crate::service::Core::reconcile`]），保证状态推进与日志写入原子完成。
//!
//! 步骤：
//! 0. 前向跳变保护（运行中两次心跳间隔 > 36 h 且不是唤醒 / 会话解锁）；
//! 1. 开放日单调推进（含跨零点草稿的延后封存、回拨保护）；
//! 2. 昨日漏记提醒（只取最近一个已到点的时段，三级降频）；
//! 3. 待办到点提醒（错过的合并为一个 Effect）；
//! 4. 回收站到期清理（低频）。

use crate::config::EngineConfig;
use crate::drafts::{self, DraftSlot};
use crate::entries;
use crate::error::{CoreError, Result};
use crate::marks::{self, DayResponse};
use crate::store::{state_del, state_get, state_get_i64, state_set, state_set_opt_i64};
use crate::time::{
    day_start_local, fmt_day, logical_date, next_day, parse_day, prev_day, Moment, Slot,
    MS_PER_DAY, MS_PER_HOUR, MS_PER_MINUTE,
};
use crate::todos::repo as todo_repo;
use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::Connection;
use serde::Serialize;

/// 运行中相邻两次心跳的墙钟间隔超过它，视为时钟前跳（§3.1.3 第 5 条）。
pub const JUMP_THRESHOLD_MS: i64 = 36 * MS_PER_HOUR;
/// 跨零点草稿：最近这么久内有输入才延后封存。
pub const DEFER_IDLE_MS: i64 = 10 * MS_PER_MINUTE;
/// 跨零点草稿：距日界线最多延后这么久。
pub const DEFER_MAX_MS: i64 = 2 * MS_PER_HOUR;
/// 回收站清理的最小间隔。
pub const PURGE_INTERVAL_MS: i64 = 6 * MS_PER_HOUR;
/// 日界线过渡期内，墙钟比上一次心跳倒退超过这个量就视为真实的时钟回拨（审查修改 2026-12-04）。
/// 留 2 分钟余量，容忍 NTP 校时等小幅回调。
pub const HOLD_BACKWARD_TOLERANCE_MS: i64 = 2 * MS_PER_MINUTE;
/// 连续被忽略的天数达到这两个阈值时降到级别 1 / 2（§3.4.3）。
pub const STREAK_LEVEL1: u32 = 3;
pub const STREAK_LEVEL2: u32 = 6;

const K_OPEN_DAY: &str = "open_day";
const K_FIRST_RUN: &str = "first_run_date";
const K_LAST_TICK: &str = "last_tick";
const K_CLOCK_PENDING: &str = "clock_check_pending";
const K_LEVEL: &str = "reminder_level";
const K_STREAK: &str = "reminder_streak";
const K_LAST_PURGE: &str = "last_purge";
/// 用户把日界线改到晚于当前时刻时记录的开放日：用于区分「刚调了日界线」与「系统时钟回拨」。
const K_ROLLOVER_HOLD: &str = "rollover_hold_day";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Startup,
    Resume,
    SessionUnlock,
    Heartbeat,
    Write,
    /// 用户在「系统时间发生跳变」提示里点了「时间没问题，继续」
    UserConfirm,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    /// 开放日推进：`previous` 及以前的内容进入封存区。
    DaySealed {
        open_day: NaiveDate,
        previous: NaiveDate,
        sealed_entries: i64,
    },
    /// 跨零点仍在写，封存延后到 `until_ms`（或草稿提交）。
    SealDeferred { open_day: NaiveDate, until_ms: i64 },
    /// 系统时间早于开放日（回拨）；`days` 为落后的天数。
    ClockBehind { open_day: NaiveDate, days: i64 },
    /// 运行中检测到时钟前跳，进入待确认。
    ClockJump,
    /// 昨日漏记提醒。
    Remind { day: NaiveDate, slot: Slot },
    /// 待办到点（错过的合并为一张卡）。
    TodoRemind { ids: Vec<String> },
    /// 回收站到期清理。
    TrashPurged { entries: usize, todos: usize },
    /// 提醒降频级别变化。
    ReminderLevelChanged { level: u8 },
}

/// 持久化在 `app_state` 中的引擎状态。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EngineState {
    pub open_day: NaiveDate,
    pub first_run_date: NaiveDate,
    pub last_tick_ms: Option<i64>,
    pub clock_check_pending: Option<i64>,
    pub reminder_level: u8,
    pub reminder_streak: u32,
    pub last_purge_ms: Option<i64>,
    pub rollover_hold_day: Option<NaiveDate>,
}

impl EngineState {
    /// 读取；尚未首次设置时返回 `None`。
    pub fn load(conn: &Connection) -> Result<Option<EngineState>> {
        let open_day = match state_get(conn, K_OPEN_DAY)? {
            Some(s) => {
                parse_day(&s).ok_or_else(|| CoreError::Format(format!("open_day 格式错误：{s}")))?
            }
            None => return Ok(None),
        };
        let first_run_date = state_get(conn, K_FIRST_RUN)?
            .and_then(|s| parse_day(&s))
            .unwrap_or(open_day);
        Ok(Some(EngineState {
            open_day,
            first_run_date,
            last_tick_ms: state_get_i64(conn, K_LAST_TICK)?,
            clock_check_pending: state_get_i64(conn, K_CLOCK_PENDING)?,
            reminder_level: state_get_i64(conn, K_LEVEL)?
                .map(|v| v.clamp(0, 2) as u8)
                .unwrap_or(0),
            reminder_streak: state_get_i64(conn, K_STREAK)?
                .map(|v| v.max(0) as u32)
                .unwrap_or(0),
            last_purge_ms: state_get_i64(conn, K_LAST_PURGE)?,
            rollover_hold_day: state_get(conn, K_ROLLOVER_HOLD)?.and_then(|s| parse_day(&s)),
        }))
    }

    pub fn save(&self, conn: &Connection) -> Result<()> {
        state_set(conn, K_OPEN_DAY, &fmt_day(self.open_day))?;
        state_set(conn, K_FIRST_RUN, &fmt_day(self.first_run_date))?;
        state_set_opt_i64(conn, K_LAST_TICK, self.last_tick_ms)?;
        state_set_opt_i64(conn, K_CLOCK_PENDING, self.clock_check_pending)?;
        state_set(conn, K_LEVEL, &self.reminder_level.to_string())?;
        state_set(conn, K_STREAK, &self.reminder_streak.to_string())?;
        state_set_opt_i64(conn, K_LAST_PURGE, self.last_purge_ms)?;
        match self.rollover_hold_day {
            Some(d) => state_set(conn, K_ROLLOVER_HOLD, &fmt_day(d))?,
            None => state_del(conn, K_ROLLOVER_HOLD)?,
        }
        Ok(())
    }

    /// 首次设置完成时初始化：开放日 = 首次启动日 = 当前逻辑日。
    pub fn init(conn: &Connection, now: Moment, cfg: &EngineConfig) -> Result<EngineState> {
        let today = logical_date(now.local, cfg.day_rollover_hour);
        let st = EngineState {
            open_day: today,
            first_run_date: today,
            last_tick_ms: Some(now.epoch_ms),
            clock_check_pending: None,
            reminder_level: 0,
            reminder_streak: 0,
            last_purge_ms: Some(now.epoch_ms),
            rollover_hold_day: None,
        };
        st.save(conn)?;
        Ok(st)
    }

    /// 当前是否正处于「刚调晚了日界线、等待新日界线到来」的过渡期（而非时钟回拨）。
    pub fn is_rollover_waiting(&self, now: Moment, cfg: &EngineConfig) -> bool {
        let logical = logical_date(now.local, cfg.day_rollover_hour);
        logical < self.open_day
            && self.rollover_hold_day == Some(self.open_day)
            && now.local.date() == self.open_day
    }
}

/// 下一次封存（开放日结束）的时刻：`open_day + 1` 的日界线。
pub fn seal_boundary_ms(open_day: NaiveDate, now: Moment, cfg: &EngineConfig) -> i64 {
    now.epoch_of(day_start_local(next_day(open_day), cfg.day_rollover_hour))
}

pub fn reconcile(
    conn: &Connection,
    now: Moment,
    why: Trigger,
    cfg: &EngineConfig,
) -> Result<Vec<Effect>> {
    let mut st = EngineState::load(conn)?.ok_or(CoreError::NotInitialized)?;
    let mut fx = Vec::new();

    // 0) 前向跳变保护：只在「运行中心跳」时判断；启动 / 唤醒 / 会话解锁时的大跨度属正常。
    if why == Trigger::Heartbeat {
        if let Some(last) = st.last_tick_ms {
            if now.epoch_ms - last > JUMP_THRESHOLD_MS && st.clock_check_pending.is_none() {
                st.clock_check_pending = Some(now.epoch_ms);
                fx.push(Effect::ClockJump);
            }
        }
    }
    if why == Trigger::UserConfirm {
        st.clock_check_pending = None;
    }
    // 【审查修改 2026-12-04】覆盖 last_tick 之前先判断这次时刻是否比上次倒退了。
    // 原因：日界线过渡期（rollover_hold_day）内 `logical < open_day` 被当作正常而不报回拨；
    // 若用户恰在这段时间里把系统时钟往回拨（同一自然日内），原逻辑会把它也当成过渡而漏报。
    // 过渡期里时间只应往前走，所以「比上一次心跳明显倒退」就足以判定为真实回拨。
    let ticked_backwards = st
        .last_tick_ms
        .is_some_and(|last| now.epoch_ms + HOLD_BACKWARD_TOLERANCE_MS < last);
    st.last_tick_ms = Some(now.epoch_ms);

    // 1) 开放日推进
    let logical = logical_date(now.local, cfg.day_rollover_hour);
    if st.clock_check_pending.is_some() {
        if logical <= next_day(st.open_day) {
            // 时间已回到正常范围，自动解除
            st.clock_check_pending = None;
        } else {
            // 仍待确认：不推进、不提醒
            st.save(conn)?;
            return Ok(fx);
        }
    }
    if logical >= st.open_day {
        st.rollover_hold_day = None;
    }
    if logical > st.open_day {
        match deferral_until(conn, &st, now, cfg)? {
            Some(until_ms) => fx.push(Effect::SealDeferred {
                open_day: st.open_day,
                until_ms,
            }),
            None => advance(conn, &mut st, logical, &mut fx)?,
        }
    } else if logical < st.open_day && (ticked_backwards || !st.is_rollover_waiting(now, cfg)) {
        // 过渡期内若检测到时钟倒退（见上方 ticked_backwards），同样清掉过渡标记并报回拨
        st.rollover_hold_day = None;
        fx.push(Effect::ClockBehind {
            open_day: st.open_day,
            days: (st.open_day - logical).num_days(),
        });
    }

    // 2) 昨日漏记提醒：只在逻辑日 == 开放日时判断（回拨、延后、待确认期间都不弹）
    if cfg.reminders_on && logical == st.open_day {
        let y = prev_day(st.open_day);
        if y >= st.first_run_date {
            if let Some(slot) = latest_due_slot(&st, now.local, cfg) {
                let fired = marks::fired_slots(conn, y)?;
                if !fired.contains(&slot)
                    && !entries::has_entry(conn, y)?
                    && !marks::has_rest_mark(conn, y)?
                {
                    marks::record_fired(conn, y, slot, now.epoch_ms)?;
                    fx.push(Effect::Remind { day: y, slot });
                }
            }
        }
    }

    // 3) 待办到点：取 remind_at ≤ now 且尚未提醒的全部顶层待办，合并为一个 Effect
    if cfg.todo_reminders_on {
        let due = todo_repo::reminders_due(conn, now.epoch_ms)?;
        if !due.is_empty() {
            todo_repo::mark_reminded(conn, &due, now.epoch_ms)?;
            fx.push(Effect::TodoRemind { ids: due });
        }
    }

    // 4) 回收站到期清理（低频；时钟回拨时也补做一次）
    let purge_due = match st.last_purge_ms {
        None => true,
        Some(t) => now.epoch_ms - t >= PURGE_INTERVAL_MS || now.epoch_ms < t,
    };
    if purge_due {
        let cutoff = now.epoch_ms - i64::from(cfg.trash_retention_days) * MS_PER_DAY;
        let e = entries::purge_deleted_before(conn, cutoff)?;
        let t = todo_repo::purge_deleted_before(conn, cutoff)?;
        st.last_purge_ms = Some(now.epoch_ms);
        if e + t > 0 {
            fx.push(Effect::TrashPurged {
                entries: e,
                todos: t,
            });
        }
    }

    st.save(conn)?;
    Ok(fx)
}

/// 「改记到新的一天」：用户在延后封存提示里主动选择，立即推进（§3.1.3 第 3 条）。
pub fn force_advance(conn: &Connection, now: Moment, cfg: &EngineConfig) -> Result<Vec<Effect>> {
    let mut st = EngineState::load(conn)?.ok_or(CoreError::NotInitialized)?;
    let mut fx = Vec::new();
    let logical = logical_date(now.local, cfg.day_rollover_hour);
    if st.clock_check_pending.is_none() && logical > st.open_day {
        advance(conn, &mut st, logical, &mut fx)?;
        st.save(conn)?;
    }
    Ok(fx)
}

/// 「重置日期基准」（§3.1.3 第 6 条）：只允许往回调到不晚于当前逻辑日，且不存在晚于新基准的记录。
pub fn rebase_open_day(
    conn: &Connection,
    new_day: NaiveDate,
    now: Moment,
    cfg: &EngineConfig,
) -> Result<()> {
    let mut st = EngineState::load(conn)?.ok_or(CoreError::NotInitialized)?;
    let logical = logical_date(now.local, cfg.day_rollover_hour);
    if new_day > logical {
        return Err(CoreError::Invalid("新的日期基准不能晚于今天".into()));
    }
    let later = entries::count_after(conn, new_day)?;
    if later > 0 {
        return Err(CoreError::RebaseConflict(later));
    }
    st.open_day = new_day;
    st.clock_check_pending = None;
    st.rollover_hold_day = None;
    st.last_tick_ms = Some(now.epoch_ms);
    if st.first_run_date > new_day {
        st.first_run_date = new_day;
    }
    st.save(conn)
}

/// 修改日界线后调用：若调晚日界线导致当前时刻暂时落回逻辑前一天，标记过渡状态避免误报时钟回拨。
pub fn mark_rollover_hold(conn: &Connection, now: Moment, cfg: &EngineConfig) -> Result<()> {
    let Some(mut st) = EngineState::load(conn)? else {
        return Ok(());
    };
    let logical = logical_date(now.local, cfg.day_rollover_hour);
    if logical < st.open_day && now.local.date() == st.open_day {
        st.rollover_hold_day = Some(st.open_day);
    } else if logical >= st.open_day {
        st.rollover_hold_day = None;
    }
    st.save(conn)
}

/// 手动恢复提醒（设置页或今日页的「恢复」），或任意一次补记后回到级别 0。
pub fn reset_reminder_level(conn: &Connection) -> Result<bool> {
    let mut st = EngineState::load(conn)?.ok_or(CoreError::NotInitialized)?;
    let changed = st.reminder_level != 0 || st.reminder_streak != 0;
    st.reminder_level = 0;
    st.reminder_streak = 0;
    st.save(conn)?;
    Ok(changed)
}

fn advance(
    conn: &Connection,
    st: &mut EngineState,
    to: NaiveDate,
    fx: &mut Vec<Effect>,
) -> Result<()> {
    let previous = st.open_day;
    // 被推出提醒窗口的那个「昨天」= previous − 1；据它的结局更新降频（§3.4.3）。
    update_streak(conn, st, prev_day(previous), fx)?;
    let (sealed_entries, _) = entries::day_stats(conn, previous)?;
    st.open_day = to;
    fx.push(Effect::DaySealed {
        open_day: to,
        previous,
        sealed_entries,
    });
    Ok(())
}

fn level_for_streak(streak: u32) -> u8 {
    if streak >= STREAK_LEVEL2 {
        2
    } else if streak >= STREAK_LEVEL1 {
        1
    } else {
        0
    }
}

fn update_streak(
    conn: &Connection,
    st: &mut EngineState,
    day: NaiveDate,
    fx: &mut Vec<Effect>,
) -> Result<()> {
    let before = st.reminder_level;
    match marks::day_response(conn, day)? {
        DayResponse::NotReminded => return Ok(()),
        DayResponse::Responded => {
            st.reminder_streak = 0;
            st.reminder_level = 0;
        }
        DayResponse::Ignored => {
            st.reminder_streak = st.reminder_streak.saturating_add(1);
            st.reminder_level = level_for_streak(st.reminder_streak).max(st.reminder_level);
        }
    }
    if st.reminder_level != before {
        fx.push(Effect::ReminderLevelChanged {
            level: st.reminder_level,
        });
    }
    Ok(())
}

fn level_allows(level: u8, slot: Slot) -> bool {
    match level {
        0 => true,
        1 => slot == Slot::Evening,
        _ => false,
    }
}

/// 开放日当天、当前级别允许的时段里，最近一个已经到点的时段。
fn latest_due_slot(st: &EngineState, now_local: NaiveDateTime, cfg: &EngineConfig) -> Option<Slot> {
    Slot::ALL
        .into_iter()
        .filter(|s| level_allows(st.reminder_level, *s))
        .rfind(|s| now_local >= st.open_day.and_time(cfg.time_of(*s)))
}

/// 若存在「跨越日界线且最近 10 分钟内有输入」的草稿，返回延后到的时刻（§3.1.3 第 3 条）。
fn deferral_until(
    conn: &Connection,
    st: &EngineState,
    now: Moment,
    cfg: &EngineConfig,
) -> Result<Option<i64>> {
    let boundary_ms = seal_boundary_ms(st.open_day, now, cfg);
    let hard_until = boundary_ms + DEFER_MAX_MS;
    if now.epoch_ms >= hard_until {
        return Ok(None);
    }
    let mut until: Option<i64> = None;
    for d in drafts::activity(conn)? {
        // 补记卡的草稿属于「昨天」，与今天的封存无关
        if d.slot == DraftSlot::Makeup {
            continue;
        }
        let crossed = d.started_at < boundary_ms;
        let active = now.epoch_ms - d.updated_at < DEFER_IDLE_MS;
        if crossed && active {
            let u = (d.updated_at + DEFER_IDLE_MS).min(hard_until);
            until = Some(until.map_or(u, |x| x.max(u)));
        }
    }
    Ok(until)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::DataKey;
    use crate::drafts;
    use crate::entries::{self, Source};
    use crate::marks::Outcome;
    use crate::store::Store;
    use crate::testutil::{day, dt};
    use crate::todos::model::{Due, NewTodo, Priority};
    use crate::todos::repo;

    struct Env {
        store: Store,
        cfg: EngineConfig,
        key: DataKey,
    }

    fn env(first: &str) -> Env {
        let store = Store::open_in_memory().unwrap();
        let cfg = EngineConfig::default();
        EngineState::init(store.conn(), Moment::at_local(dt(first)), &cfg).unwrap();
        Env {
            store,
            cfg,
            key: DataKey::generate(),
        }
    }

    impl Env {
        fn run(&self, at: &str, why: Trigger) -> Vec<Effect> {
            reconcile(self.store.conn(), Moment::at_local(dt(at)), why, &self.cfg).unwrap()
        }
        fn st(&self) -> EngineState {
            EngineState::load(self.store.conn()).unwrap().unwrap()
        }
        fn write(&self, d: &str, at: &str) {
            entries::insert(
                self.store.conn(),
                &self.key,
                day(d),
                "一句话",
                Source::Main,
                Moment::at_local(dt(at)).epoch_ms,
            )
            .unwrap();
        }
        fn reminds(fx: &[Effect]) -> Vec<(NaiveDate, Slot)> {
            fx.iter()
                .filter_map(|e| match e {
                    Effect::Remind { day, slot } => Some((*day, *slot)),
                    _ => None,
                })
                .collect()
        }
        /// 在 `today` 这一天：12:00 弹、20:00 弹（都不理会），然后过到第二天。
        fn ignore_whole_day(&self, today: &str) {
            assert!(
                Self::reminds(&self.run(&format!("{today} 12:01"), Trigger::Heartbeat)).len() <= 1
            );
            self.run(&format!("{today} 20:01"), Trigger::Heartbeat);
            self.run(&format!("{today} 23:59"), Trigger::Heartbeat);
        }
    }

    #[test]
    fn advances_across_midnight() {
        // AC-03
        let e = env("2026-12-01 09:00");
        e.write("2026-12-01", "2026-12-01 09:10");
        e.run("2026-12-01 23:59", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-01"));
        let fx = e.run("2026-12-02 00:00", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-02"));
        assert!(fx.contains(&Effect::DaySealed {
            open_day: day("2026-12-02"),
            previous: day("2026-12-01"),
            sealed_entries: 1
        }));
    }

    #[test]
    fn rollover_hour_four() {
        let mut e = env("2026-12-01 09:00");
        e.cfg.day_rollover_hour = 4;
        e.run("2026-12-02 03:59", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-01"));
        e.run("2026-12-02 04:00", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-02"));
    }

    #[test]
    fn writing_across_midnight_defers_seal() {
        // AC-07：23:59:30 开始写、00:00:10 提交，默认记到 12月1日
        let e = env("2026-12-01 09:00");
        let c = e.store.conn();
        let t0 = Moment::at_local(dt("2026-12-01 23:59:30"));
        drafts::save(c, &e.key, DraftSlot::Quick, "子夜还在写", t0.epoch_ms).unwrap();
        let t1 = Moment::at_local(dt("2026-12-02 00:00:05"));
        drafts::save(c, &e.key, DraftSlot::Quick, "子夜还在写……", t1.epoch_ms).unwrap();
        let fx = e.run("2026-12-02 00:00:10", Trigger::Write);
        assert!(fx.iter().any(|f| matches!(f, Effect::SealDeferred { .. })));
        assert_eq!(e.st().open_day, day("2026-12-01"));
        // 提交：写入仍归 12月1日，草稿清除后下一次 reconcile 推进
        e.write("2026-12-01", "2026-12-02 00:00:10");
        drafts::clear(c, DraftSlot::Quick).unwrap();
        e.run("2026-12-02 00:00:11", Trigger::Write);
        assert_eq!(e.st().open_day, day("2026-12-02"));
    }

    #[test]
    fn deferral_ends_after_idle_or_two_hours() {
        let e = env("2026-12-01 09:00");
        let c = e.store.conn();
        drafts::save(
            c,
            &e.key,
            DraftSlot::Main,
            "写",
            Moment::at_local(dt("2026-12-01 23:50")).epoch_ms,
        )
        .unwrap();
        drafts::save(
            c,
            &e.key,
            DraftSlot::Main,
            "写写",
            Moment::at_local(dt("2026-12-02 00:05")).epoch_ms,
        )
        .unwrap();
        e.run("2026-12-02 00:10", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-01"));
        // 空闲满 10 分钟
        e.run("2026-12-02 00:15", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-02"));

        let e = env("2026-12-01 09:00");
        let c = e.store.conn();
        drafts::save(
            c,
            &e.key,
            DraftSlot::Main,
            "写",
            Moment::at_local(dt("2026-12-01 23:50")).epoch_ms,
        )
        .unwrap();
        // 一直在输入，但距日界线满 2 小时
        drafts::save(
            c,
            &e.key,
            DraftSlot::Main,
            "写写",
            Moment::at_local(dt("2026-12-02 01:59")).epoch_ms,
        )
        .unwrap();
        e.run("2026-12-02 01:59:30", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-01"));
        e.run("2026-12-02 02:00", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-02"));
    }

    #[test]
    fn clock_set_back_keeps_open_day() {
        // AC-08
        let e = env("2026-12-01 09:00");
        e.run("2026-12-02 09:00", Trigger::Heartbeat);
        let fx = e.run("2026-12-01 10:00", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-02"));
        assert!(fx.contains(&Effect::ClockBehind {
            open_day: day("2026-12-02"),
            days: 1
        }));
    }

    #[test]
    fn forward_jump_while_running_needs_confirmation() {
        // AC-09
        let e = env("2026-12-01 09:00");
        e.run("2026-12-01 09:00:30", Trigger::Heartbeat);
        let fx = e.run("2026-12-04 09:01", Trigger::Heartbeat);
        assert!(fx.contains(&Effect::ClockJump));
        assert_eq!(e.st().open_day, day("2026-12-01"));
        // 仍跳着：不推进
        e.run("2026-12-04 09:02", Trigger::Heartbeat);
        assert_eq!(e.st().open_day, day("2026-12-01"));
        // 时间回到正常范围：自动解除
        e.run("2026-12-01 09:05", Trigger::Heartbeat);
        assert_eq!(e.st().clock_check_pending, None);

        // 用户确认
        e.run("2026-12-04 09:10", Trigger::Heartbeat);
        assert!(e.st().clock_check_pending.is_some());
        e.run("2026-12-04 09:11", Trigger::UserConfirm);
        assert_eq!(e.st().open_day, day("2026-12-04"));
        assert_eq!(e.st().clock_check_pending, None);
    }

    #[test]
    fn resume_after_long_sleep_is_not_a_jump() {
        // AC-10：休眠 3 天后 12:05 唤醒，只弹一次针对「昨天」的提醒
        let e = env("2026-12-01 09:00");
        e.run("2026-12-01 22:00", Trigger::Heartbeat);
        let fx = e.run("2026-12-04 12:05", Trigger::Resume);
        assert!(!fx.contains(&Effect::ClockJump));
        assert_eq!(e.st().open_day, day("2026-12-04"));
        assert_eq!(Env::reminds(&fx), vec![(day("2026-12-03"), Slot::Noon)]);
        assert!(Env::reminds(&e.run("2026-12-04 12:06", Trigger::Heartbeat)).is_empty());
    }

    #[test]
    fn noon_makeup_silences_evening() {
        // AC-04（中午补写）
        let e = env("2026-11-30 09:00");
        e.run("2026-12-01 09:00", Trigger::Startup);
        let fx = e.run("2026-12-02 12:00", Trigger::Heartbeat);
        assert_eq!(Env::reminds(&fx), vec![(day("2026-12-01"), Slot::Noon)]);
        e.write("2026-12-01", "2026-12-02 12:03");
        assert!(Env::reminds(&e.run("2026-12-02 20:00", Trigger::Heartbeat)).is_empty());
    }

    #[test]
    fn ignored_noon_reminds_again_at_evening() {
        // AC-04（未补写）
        let e = env("2026-11-30 09:00");
        e.run("2026-12-02 11:59", Trigger::Startup);
        assert_eq!(
            Env::reminds(&e.run("2026-12-02 12:00", Trigger::Heartbeat)).len(),
            1
        );
        assert!(Env::reminds(&e.run("2026-12-02 15:00", Trigger::Heartbeat)).is_empty());
        assert_eq!(
            Env::reminds(&e.run("2026-12-02 20:00", Trigger::Heartbeat)),
            vec![(day("2026-12-01"), Slot::Evening)]
        );
        assert!(Env::reminds(&e.run("2026-12-02 21:00", Trigger::Heartbeat)).is_empty());
    }

    #[test]
    fn boot_in_evening_only_shows_evening_once() {
        let e = env("2026-11-30 09:00");
        let fx = e.run("2026-12-02 20:30", Trigger::Startup);
        assert_eq!(Env::reminds(&fx), vec![(day("2026-12-01"), Slot::Evening)]);
        assert_eq!(
            marks::fired_slots(e.store.conn(), day("2026-12-01"))
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn first_day_has_no_reminder_for_yesterday() {
        let e = env("2026-12-02 08:00");
        assert!(Env::reminds(&e.run("2026-12-02 12:00", Trigger::Heartbeat)).is_empty());
    }

    #[test]
    fn rest_mark_and_mute_silence() {
        let e = env("2026-11-29 09:00");
        e.run("2026-12-02 12:00", Trigger::Startup);
        marks::set_rest_mark(e.store.conn(), day("2026-12-01"), 0).unwrap();
        assert!(Env::reminds(&e.run("2026-12-02 20:00", Trigger::Heartbeat)).is_empty());

        e.run("2026-12-03 12:00", Trigger::Heartbeat);
        marks::mute_day(e.store.conn(), day("2026-12-02"), 0).unwrap();
        assert!(Env::reminds(&e.run("2026-12-03 20:00", Trigger::Heartbeat)).is_empty());
    }

    #[test]
    fn three_level_backoff() {
        // AC-11：连续 3 天忽略 → 仅晚间；再 3 天 → 暂停；补记回到 0
        let e = env("2026-11-25 09:00");
        e.run("2026-11-26 09:00", Trigger::Startup);
        for d in ["2026-11-27", "2026-11-28", "2026-11-29"] {
            e.ignore_whole_day(d);
        }
        e.run("2026-11-30 00:00", Trigger::Heartbeat);
        assert_eq!(e.st().reminder_level, 1);
        assert!(Env::reminds(&e.run("2026-11-30 12:00", Trigger::Heartbeat)).is_empty());
        assert_eq!(
            Env::reminds(&e.run("2026-11-30 20:00", Trigger::Heartbeat)).len(),
            1
        );
        e.run("2026-11-30 23:59", Trigger::Heartbeat);
        for d in ["2026-12-01", "2026-12-02"] {
            e.ignore_whole_day(d);
        }
        e.run("2026-12-03 00:00", Trigger::Heartbeat);
        assert_eq!(e.st().reminder_level, 2);
        assert!(Env::reminds(&e.run("2026-12-03 20:00", Trigger::Heartbeat)).is_empty());
        reset_reminder_level(e.store.conn()).unwrap();
        assert_eq!(e.st().reminder_level, 0);
    }

    #[test]
    fn made_up_resets_streak() {
        let e = env("2026-11-25 09:00");
        e.run("2026-11-26 09:00", Trigger::Startup);
        e.ignore_whole_day("2026-11-27");
        e.ignore_whole_day("2026-11-28");
        // 11-29：中午补记
        e.run("2026-11-29 12:00", Trigger::Heartbeat);
        e.write("2026-11-28", "2026-11-29 12:01");
        marks::resolve_shown(e.store.conn(), day("2026-11-28"), Outcome::MadeUp).unwrap();
        e.run("2026-11-30 00:00", Trigger::Heartbeat);
        assert_eq!(e.st().reminder_streak, 0);
        assert_eq!(e.st().reminder_level, 0);
    }

    #[test]
    fn todo_reminders_fire_once_and_merge() {
        // AC-31（核心部分）：错过的合并为一个 Effect，幂等
        let e = env("2026-12-01 09:00");
        let c = e.store.conn();
        let now = Moment::at_local(dt("2026-12-01 09:00"));
        for (t, at) in [
            ("交水费", "2026-12-01 10:00"),
            ("取快递", "2026-12-01 11:00"),
        ] {
            repo::create(
                c,
                &e.key,
                NewTodo {
                    text: t.into(),
                    priority: Priority::Normal,
                    due: Some(Due::At {
                        at_ms: Moment::at_local(dt(at)).epoch_ms,
                    }),
                    remind_offset: Some(0),
                    repeat: None,
                    is_private: false,
                },
                now,
                &e.cfg,
            )
            .unwrap();
        }
        // 休眠到 12:00 才醒
        let fx = e.run("2026-12-01 12:00", Trigger::Resume);
        let ids: Vec<_> = fx
            .iter()
            .filter_map(|f| match f {
                Effect::TodoRemind { ids } => Some(ids.len()),
                _ => None,
            })
            .collect();
        assert_eq!(ids, vec![2]);
        assert!(!e
            .run("2026-12-01 12:01", Trigger::Heartbeat)
            .iter()
            .any(|f| matches!(f, Effect::TodoRemind { .. })));
    }

    #[test]
    fn rebase_rejects_later_entries() {
        let e = env("2026-12-01 09:00");
        e.run("2026-12-05 09:00", Trigger::Startup);
        e.write("2026-12-05", "2026-12-05 09:01");
        let now = Moment::at_local(dt("2026-12-05 09:02"));
        assert!(matches!(
            rebase_open_day(e.store.conn(), day("2026-12-03"), now, &e.cfg),
            Err(CoreError::RebaseConflict(1))
        ));
        assert!(rebase_open_day(e.store.conn(), day("2026-12-06"), now, &e.cfg).is_err());
    }
}
