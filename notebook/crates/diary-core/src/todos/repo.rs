//! 待办的 SQLite 读写与加解密（plan §3.10、§4.3 `todos`）。
//!
//! 待办文字（含子任务）用 `K` 加密，AAD = `todo|id|start_date|enc_ver`；其余列为明文，
//! 使排序、提醒与分组无需逐条解密。本模块不做权限判断：私密守卫由 [`crate::service`] 负责，
//! 这里只通过 `reveal_private` 参数决定是否解密私密项的文字。

use super::model::{Due, NewTodo, Priority, RepeatRule, TodoItem, TodoMeta, TodoPatch};
use super::repeat::next_due_day;
use crate::config::EngineConfig;
use crate::crypto::{aad_todo, new_id, open_string, seal, DataKey, ENC_VER};
use crate::error::{CoreError, Result};
use crate::time::{fmt_day, logical_date, parse_day, Moment, MS_PER_MINUTE};
use chrono::NaiveDateTime;
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::HashMap;

pub const MAX_TODO_CHARS: usize = 200;
pub const MAX_SUBTASKS: i64 = 20;
pub const MAX_SNOOZE: i64 = 3;

const COLS: &str = "id, parent_id, series_id, start_date, created_at, updated_at, done_at, due_date, due_at, \
                    remind_offset, remind_at, reminded_at, snooze_count, repeat_rule, priority, is_private, \
                    position, deleted_at, enc_ver, nonce, ciphertext";

struct RawTodo {
    id: String,
    parent_id: Option<String>,
    series_id: Option<String>,
    start_date: String,
    created_at: i64,
    updated_at: i64,
    done_at: Option<i64>,
    due_date: Option<String>,
    due_at: Option<i64>,
    remind_offset: Option<i64>,
    remind_at: Option<i64>,
    reminded_at: Option<i64>,
    snooze_count: i64,
    repeat_rule: Option<String>,
    priority: i64,
    is_private: i64,
    position: i64,
    deleted_at: Option<i64>,
    enc_ver: i64,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
}

fn map_raw(r: &Row<'_>) -> rusqlite::Result<RawTodo> {
    Ok(RawTodo {
        id: r.get(0)?,
        parent_id: r.get(1)?,
        series_id: r.get(2)?,
        start_date: r.get(3)?,
        created_at: r.get(4)?,
        updated_at: r.get(5)?,
        done_at: r.get(6)?,
        due_date: r.get(7)?,
        due_at: r.get(8)?,
        remind_offset: r.get(9)?,
        remind_at: r.get(10)?,
        reminded_at: r.get(11)?,
        snooze_count: r.get(12)?,
        repeat_rule: r.get(13)?,
        priority: r.get(14)?,
        is_private: r.get(15)?,
        position: r.get(16)?,
        deleted_at: r.get(17)?,
        enc_ver: r.get(18)?,
        nonce: r.get(19)?,
        ciphertext: r.get(20)?,
    })
}

impl RawTodo {
    fn meta(&self) -> Result<TodoMeta> {
        let start_date = parse_day(&self.start_date)
            .ok_or_else(|| CoreError::Format(format!("开始日期格式错误：{}", self.start_date)))?;
        let due = match (&self.due_date, self.due_at) {
            (Some(d), None) => Some(Due::Date {
                date: parse_day(d)
                    .ok_or_else(|| CoreError::Format(format!("到期日期格式错误：{d}")))?,
            }),
            (None, Some(at_ms)) => Some(Due::At { at_ms }),
            (None, None) => None,
            (Some(_), Some(_)) => {
                return Err(CoreError::Format("到期日期与时刻不应同时存在".into()))
            }
        };
        let repeat = match &self.repeat_rule {
            None => None,
            Some(s) => Some(
                RepeatRule::parse(s)
                    .ok_or_else(|| CoreError::Format(format!("重复规则无法识别：{s}")))?,
            ),
        };
        Ok(TodoMeta {
            id: self.id.clone(),
            parent_id: self.parent_id.clone(),
            series_id: self.series_id.clone(),
            start_date,
            created_at: self.created_at,
            updated_at: self.updated_at,
            done_at: self.done_at,
            due,
            remind_offset: self.remind_offset,
            remind_at: self.remind_at,
            reminded_at: self.reminded_at,
            snooze_count: self.snooze_count,
            repeat,
            priority: Priority::from_i64(self.priority),
            is_private: self.is_private != 0,
            position: self.position,
            deleted_at: self.deleted_at,
        })
    }

    fn text(&self, key: &DataKey) -> Result<String> {
        open_string(
            key,
            &self.nonce,
            &self.ciphertext,
            &aad_todo(&self.id, &self.start_date, self.enc_ver),
        )
    }
}

fn query_raw(conn: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<Vec<RawTodo>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt
        .query_map(params, map_raw)?
        .collect::<rusqlite::Result<Vec<RawTodo>>>()?;
    Ok(rows)
}

fn load_raw(conn: &Connection, id: &str) -> Result<Option<RawTodo>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLS} FROM todos WHERE id = ?1"),
            [id],
            map_raw,
        )
        .optional()?)
}

fn split_due(due: Option<Due>) -> (Option<String>, Option<i64>) {
    match due {
        None => (None, None),
        Some(Due::Date { date }) => (Some(fmt_day(date)), None),
        Some(Due::At { at_ms }) => (None, Some(at_ms)),
    }
}

/// 单行、≤ 200 字（§3.10.2）。换行折成空格。
pub fn normalize_todo_text(text: &str) -> Result<String> {
    let t: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let t = t.trim();
    if t.is_empty() {
        return Err(CoreError::Invalid("待办内容是空的".into()));
    }
    if t.chars().count() > MAX_TODO_CHARS {
        return Err(CoreError::Invalid(format!(
            "一条待办不能超过 {MAX_TODO_CHARS} 字"
        )));
    }
    Ok(t.to_string())
}

/// 下一次提醒时刻：含时间型 = 到期 − 偏移；仅日期型 = 当天的默认提醒时间（§3.10.6）。
pub fn compute_remind_at(
    due: Option<Due>,
    remind_offset: Option<i64>,
    now: Moment,
    cfg: &EngineConfig,
) -> Option<i64> {
    let off = remind_offset?;
    match due? {
        Due::At { at_ms } => Some(at_ms - off * MS_PER_MINUTE),
        Due::Date { date } => {
            Some(now.epoch_of(NaiveDateTime::new(date, cfg.todo_default_remind_time)))
        }
    }
}

/// 创建 / 改期时，已经过去 1 分钟以上的提醒视为已提醒，不补弹。
fn past_reminder_mark(remind_at: Option<i64>, now: Moment) -> Option<i64> {
    remind_at
        .filter(|r| *r < now.epoch_ms - MS_PER_MINUTE)
        .map(|_| now.epoch_ms)
}

fn validate_schedule(
    due: Option<Due>,
    remind_offset: Option<i64>,
    repeat: &Option<RepeatRule>,
) -> Result<()> {
    if let Some(r) = repeat {
        r.validate()?;
        if due.is_none() {
            return Err(CoreError::Invalid("重复待办需要设置到期".into()));
        }
    }
    if let Some(off) = remind_offset {
        if due.is_none() {
            return Err(CoreError::Invalid("提醒需要先设置到期".into()));
        }
        if off < 0 {
            return Err(CoreError::Invalid("提醒偏移不能为负".into()));
        }
    }
    Ok(())
}

fn next_position(conn: &Connection, parent_id: Option<&str>) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM todos WHERE parent_id IS ?1",
        [parent_id],
        |r| r.get(0),
    )?)
}

fn insert_meta(conn: &Connection, key: &DataKey, m: &TodoMeta, text: &str) -> Result<()> {
    let sd = fmt_day(m.start_date);
    let sealed = seal(key, text.as_bytes(), &aad_todo(&m.id, &sd, ENC_VER))?;
    let (due_date, due_at) = split_due(m.due);
    conn.execute(
        "INSERT INTO todos (id, parent_id, series_id, start_date, created_at, updated_at, done_at, due_date, due_at,
                            remind_offset, remind_at, reminded_at, snooze_count, repeat_rule, priority, is_private,
                            position, deleted_at, enc_ver, nonce, ciphertext)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
        params![
            m.id,
            m.parent_id,
            m.series_id,
            sd,
            m.created_at,
            m.updated_at,
            m.done_at,
            due_date,
            due_at,
            m.remind_offset,
            m.remind_at,
            m.reminded_at,
            m.snooze_count,
            m.repeat.as_ref().map(|r| r.to_db()),
            m.priority.to_i64(),
            i64::from(m.is_private),
            m.position,
            m.deleted_at,
            ENC_VER,
            sealed.nonce,
            sealed.ciphertext,
        ],
    )?;
    Ok(())
}

/// 新增顶层待办。设置「重复」却没有到期时，默认今天（§3.10.2）。
pub fn create(
    conn: &Connection,
    key: &DataKey,
    new: NewTodo,
    now: Moment,
    cfg: &EngineConfig,
) -> Result<TodoMeta> {
    let text = normalize_todo_text(&new.text)?;
    let today = logical_date(now.local, cfg.day_rollover_hour);
    let due = match (new.due, &new.repeat) {
        (None, Some(_)) => Some(Due::Date { date: today }),
        (d, _) => d,
    };
    validate_schedule(due, new.remind_offset, &new.repeat)?;
    let id = new_id();
    let remind_at = compute_remind_at(due, new.remind_offset, now, cfg);
    let m = TodoMeta {
        series_id: new.repeat.as_ref().map(|_| id.clone()),
        id,
        parent_id: None,
        start_date: today,
        created_at: now.epoch_ms,
        updated_at: now.epoch_ms,
        done_at: None,
        due,
        remind_offset: new.remind_offset,
        remind_at,
        reminded_at: past_reminder_mark(remind_at, now),
        snooze_count: 0,
        repeat: new.repeat,
        priority: new.priority,
        is_private: new.is_private,
        position: next_position(conn, None)?,
        deleted_at: None,
    };
    insert_meta(conn, key, &m, &text)?;
    Ok(m)
}

/// 新增子任务（仅一层，单个父项最多 20 个；私密随父项，§3.10.10）。
pub fn add_subtask(
    conn: &Connection,
    key: &DataKey,
    parent_id: &str,
    text: &str,
    now: Moment,
    cfg: &EngineConfig,
) -> Result<TodoMeta> {
    let text = normalize_todo_text(text)?;
    let parent = get_meta(conn, parent_id)?.ok_or(CoreError::NotFound)?;
    if parent.deleted_at.is_some() {
        return Err(CoreError::NotFound);
    }
    if parent.parent_id.is_some() {
        return Err(CoreError::Invalid("子任务下不能再加子任务".into()));
    }
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM todos WHERE parent_id = ?1 AND deleted_at IS NULL",
        [parent_id],
        |r| r.get(0),
    )?;
    if n >= MAX_SUBTASKS {
        return Err(CoreError::Invalid(format!(
            "一条待办最多 {MAX_SUBTASKS} 个子任务"
        )));
    }
    let m = TodoMeta {
        id: new_id(),
        parent_id: Some(parent.id.clone()),
        series_id: None,
        start_date: logical_date(now.local, cfg.day_rollover_hour),
        created_at: now.epoch_ms,
        updated_at: now.epoch_ms,
        done_at: None,
        due: None,
        remind_offset: None,
        remind_at: None,
        reminded_at: None,
        snooze_count: 0,
        repeat: None,
        priority: Priority::Normal,
        is_private: parent.is_private,
        position: next_position(conn, Some(parent_id))?,
        deleted_at: None,
    };
    insert_meta(conn, key, &m, &text)?;
    Ok(m)
}

pub fn get_meta(conn: &Connection, id: &str) -> Result<Option<TodoMeta>> {
    load_raw(conn, id)?.map(|r| r.meta()).transpose()
}

pub fn get_text(conn: &Connection, key: &DataKey, id: &str) -> Result<String> {
    load_raw(conn, id)?.ok_or(CoreError::NotFound)?.text(key)
}

/// 子任务进度：父 id → (总数, 已完成)。
fn subtask_counts(conn: &Connection) -> Result<HashMap<String, (i64, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT parent_id, COUNT(*), COALESCE(SUM(done_at IS NOT NULL), 0) FROM todos
         WHERE parent_id IS NOT NULL AND deleted_at IS NULL GROUP BY parent_id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().map(|(p, t, d)| (p, (t, d))).collect())
}

fn to_items(
    raws: Vec<RawTodo>,
    key: &DataKey,
    reveal_private: bool,
    counts: &HashMap<String, (i64, i64)>,
) -> Result<Vec<TodoItem>> {
    raws.into_iter()
        .map(|r| {
            let meta = r.meta()?;
            let (text, decrypt_failed) = if meta.is_private && !reveal_private {
                (None, false)
            } else {
                match r.text(key) {
                    Ok(t) => (Some(t), false),
                    Err(CoreError::Decrypt) => (None, true),
                    Err(e) => return Err(e),
                }
            };
            let (subtasks_total, subtasks_done) = counts.get(&meta.id).copied().unwrap_or((0, 0));
            Ok(TodoItem {
                meta,
                text,
                decrypt_failed,
                subtasks_total,
                subtasks_done,
            })
        })
        .collect()
}

/// 未完成的顶层待办（按 `position`；分组排序交给 [`super::arrange`]）。
pub fn list_open(conn: &Connection, key: &DataKey, reveal_private: bool) -> Result<Vec<TodoItem>> {
    let raws = query_raw(
        conn,
        &format!(
            "SELECT {COLS} FROM todos
             WHERE parent_id IS NULL AND done_at IS NULL AND deleted_at IS NULL
             ORDER BY position, created_at"
        ),
        [],
    )?;
    to_items(raws, key, reveal_private, &subtask_counts(conn)?)
}

/// 只读未完成顶层待办的明文列（不解密）：角标计数、提醒卡排序用。
pub fn list_open_meta(conn: &Connection) -> Result<Vec<TodoMeta>> {
    let raws = query_raw(
        conn,
        &format!("SELECT {COLS} FROM todos WHERE parent_id IS NULL AND done_at IS NULL AND deleted_at IS NULL"),
        [],
    )?;
    raws.iter().map(|r| r.meta()).collect()
}

pub fn list_subtasks(
    conn: &Connection,
    key: &DataKey,
    parent_id: &str,
    reveal_private: bool,
) -> Result<Vec<TodoItem>> {
    let raws = query_raw(
        conn,
        &format!(
            "SELECT {COLS} FROM todos WHERE parent_id = ?1 AND deleted_at IS NULL ORDER BY position, created_at"
        ),
        [parent_id],
    )?;
    to_items(raws, key, reveal_private, &HashMap::new())
}

/// 在 `[from_ms, to_ms)` 内完成的顶层待办，按完成时间倒序（已完成区按月分页、往日「当天完成」）。
pub fn list_done_between(
    conn: &Connection,
    key: &DataKey,
    from_ms: i64,
    to_ms: i64,
    reveal_private: bool,
) -> Result<Vec<TodoItem>> {
    let raws = query_raw(
        conn,
        &format!(
            "SELECT {COLS} FROM todos
             WHERE parent_id IS NULL AND deleted_at IS NULL AND done_at IS NOT NULL
               AND done_at >= ?1 AND done_at < ?2
             ORDER BY done_at DESC"
        ),
        params![from_ms, to_ms],
    )?;
    to_items(raws, key, reveal_private, &subtask_counts(conn)?)
}

/// 回收站里的顶层待办。
pub fn list_trash(conn: &Connection, key: &DataKey, reveal_private: bool) -> Result<Vec<TodoItem>> {
    let raws = query_raw(
        conn,
        &format!(
            "SELECT {COLS} FROM todos WHERE parent_id IS NULL AND deleted_at IS NOT NULL ORDER BY deleted_at DESC"
        ),
        [],
    )?;
    to_items(raws, key, reveal_private, &HashMap::new())
}

/// 按 id 取若干条（提醒卡用）；不存在或已删除的跳过。
pub fn get_items(
    conn: &Connection,
    key: &DataKey,
    ids: &[String],
    reveal_private: bool,
) -> Result<Vec<TodoItem>> {
    let mut raws = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(r) = load_raw(conn, id)? {
            if r.deleted_at.is_none() {
                raws.push(r);
            }
        }
    }
    to_items(raws, key, reveal_private, &subtask_counts(conn)?)
}

/// 改字：同一 AAD（id、开始日期不变），新 nonce 重新加密。
pub fn update_text(
    conn: &Connection,
    key: &DataKey,
    id: &str,
    text: &str,
    now_ms: i64,
) -> Result<()> {
    let text = normalize_todo_text(text)?;
    let raw = load_raw(conn, id)?.ok_or(CoreError::NotFound)?;
    if raw.deleted_at.is_some() {
        return Err(CoreError::NotFound);
    }
    let sealed = seal(
        key,
        text.as_bytes(),
        &aad_todo(&raw.id, &raw.start_date, ENC_VER),
    )?;
    conn.execute(
        "UPDATE todos SET nonce = ?1, ciphertext = ?2, enc_ver = ?3, updated_at = ?4 WHERE id = ?5",
        params![sealed.nonce, sealed.ciphertext, ENC_VER, now_ms, raw.id],
    )?;
    Ok(())
}

/// 改优先级 / 到期 / 提醒 / 重复（只适用于顶层待办）。
pub fn update_fields(
    conn: &Connection,
    id: &str,
    patch: &TodoPatch,
    now: Moment,
    cfg: &EngineConfig,
) -> Result<TodoMeta> {
    let mut m = get_meta(conn, id)?.ok_or(CoreError::NotFound)?;
    if m.deleted_at.is_some() {
        return Err(CoreError::NotFound);
    }
    let touches_schedule =
        patch.due.is_some() || patch.remind_offset.is_some() || patch.repeat.is_some();
    if m.parent_id.is_some() && (touches_schedule || patch.priority.is_some()) {
        return Err(CoreError::Invalid("子任务只有文字与勾选".into()));
    }
    if let Some(p) = patch.priority {
        m.priority = p;
    }
    if let Some(d) = patch.due {
        m.due = d;
    }
    if let Some(r) = patch.remind_offset {
        m.remind_offset = r;
    }
    if let Some(r) = &patch.repeat {
        m.repeat = r.clone();
    }
    if m.repeat.is_some() && m.due.is_none() {
        m.due = Some(Due::Date {
            date: logical_date(now.local, cfg.day_rollover_hour),
        });
    }
    validate_schedule(m.due, m.remind_offset, &m.repeat)?;
    if m.repeat.is_some() && m.series_id.is_none() {
        m.series_id = Some(m.id.clone());
    }
    if touches_schedule {
        m.remind_at = if m.done_at.is_none() {
            compute_remind_at(m.due, m.remind_offset, now, cfg)
        } else {
            None
        };
        m.reminded_at = past_reminder_mark(m.remind_at, now);
        m.snooze_count = 0;
    }
    m.updated_at = now.epoch_ms;
    let (due_date, due_at) = split_due(m.due);
    conn.execute(
        "UPDATE todos SET priority = ?1, due_date = ?2, due_at = ?3, remind_offset = ?4, remind_at = ?5,
                          reminded_at = ?6, snooze_count = ?7, repeat_rule = ?8, series_id = ?9, updated_at = ?10
         WHERE id = ?11",
        params![
            m.priority.to_i64(),
            due_date,
            due_at,
            m.remind_offset,
            m.remind_at,
            m.reminded_at,
            m.snooze_count,
            m.repeat.as_ref().map(|r| r.to_db()),
            m.series_id,
            m.updated_at,
            m.id,
        ],
    )?;
    Ok(m)
}

/// 设为 / 取消私密（只对顶层；子任务随父项）。权限由调用方检查：取消私密须已解锁（D11）。
pub fn set_private(conn: &Connection, id: &str, private: bool, now_ms: i64) -> Result<()> {
    let m = get_meta(conn, id)?.ok_or(CoreError::NotFound)?;
    if m.parent_id.is_some() {
        return Err(CoreError::Invalid("私密只能设在顶层待办上".into()));
    }
    conn.execute(
        "UPDATE todos SET is_private = ?1, updated_at = ?2 WHERE id = ?3 OR parent_id = ?3",
        params![i64::from(private), now_ms, id],
    )?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CompleteOutcome {
    pub done_at: i64,
    /// 重复待办同事务生成的下一条。
    pub spawned: Option<String>,
}

/// 勾选完成（§3.10.5、§3.10.10）：其余未完成子任务一并完成；重复待办同事务生成下一条。
pub fn complete(
    conn: &Connection,
    key: &DataKey,
    id: &str,
    now: Moment,
    cfg: &EngineConfig,
) -> Result<CompleteOutcome> {
    let raw = load_raw(conn, id)?.ok_or(CoreError::NotFound)?;
    let m = raw.meta()?;
    if m.deleted_at.is_some() {
        return Err(CoreError::NotFound);
    }
    if let Some(done_at) = m.done_at {
        return Ok(CompleteOutcome {
            done_at,
            spawned: None,
        });
    }
    let done_at = now.epoch_ms;
    conn.execute(
        "UPDATE todos SET done_at = ?1, remind_at = NULL, updated_at = ?1 WHERE id = ?2",
        params![done_at, m.id],
    )?;
    if m.parent_id.is_none() {
        conn.execute(
            "UPDATE todos SET done_at = ?1, updated_at = ?1 WHERE parent_id = ?2 AND done_at IS NULL AND deleted_at IS NULL",
            params![done_at, m.id],
        )?;
    }
    let spawned = match (&m.repeat, m.due, m.parent_id.is_none()) {
        (Some(rule), Some(due), true) => {
            Some(spawn_next(conn, key, &raw, &m, rule, due, now, cfg)?)
        }
        _ => None,
    };
    Ok(CompleteOutcome { done_at, spawned })
}

#[allow(clippy::too_many_arguments)]
fn spawn_next(
    conn: &Connection,
    key: &DataKey,
    raw: &RawTodo,
    m: &TodoMeta,
    rule: &RepeatRule,
    due: Due,
    now: Moment,
    cfg: &EngineConfig,
) -> Result<String> {
    let rollover = cfg.day_rollover_hour;
    let completed_day = logical_date(now.local, rollover);
    let next_due = match due {
        Due::Date { date } => Due::Date {
            date: next_due_day(rule, completed_day, date),
        },
        Due::At { at_ms } => {
            let local = now.local_of(at_ms);
            let nd = next_due_day(rule, completed_day, local.date());
            Due::At {
                at_ms: now.epoch_of(NaiveDateTime::new(nd, local.time())),
            }
        }
    };
    let series = m.series_id.clone().unwrap_or_else(|| m.id.clone());
    if m.series_id.is_none() {
        conn.execute("UPDATE todos SET series_id = ?1 WHERE id = ?1", [&m.id])?;
    }
    let text = raw.text(key)?;
    let remind_at = compute_remind_at(Some(next_due), m.remind_offset, now, cfg);
    let next = TodoMeta {
        id: new_id(),
        parent_id: None,
        series_id: Some(series),
        start_date: completed_day,
        // created_at = 上一条的 done_at：取消勾选时据此找回「由它生成的下一条」
        created_at: now.epoch_ms,
        updated_at: now.epoch_ms,
        done_at: None,
        due: Some(next_due),
        remind_offset: m.remind_offset,
        remind_at,
        reminded_at: past_reminder_mark(remind_at, now),
        snooze_count: 0,
        repeat: Some(rule.clone()),
        priority: m.priority,
        is_private: m.is_private,
        position: m.position,
        deleted_at: None,
    };
    insert_meta(conn, key, &next, &text)?;
    // 子任务复制并取消勾选
    let subs = query_raw(
        conn,
        &format!("SELECT {COLS} FROM todos WHERE parent_id = ?1 AND deleted_at IS NULL ORDER BY position"),
        [&m.id],
    )?;
    for s in subs {
        let sm = s.meta()?;
        let copy = TodoMeta {
            id: new_id(),
            parent_id: Some(next.id.clone()),
            series_id: None,
            start_date: completed_day,
            created_at: now.epoch_ms,
            updated_at: now.epoch_ms,
            done_at: None,
            due: None,
            remind_offset: None,
            remind_at: None,
            reminded_at: None,
            snooze_count: 0,
            repeat: None,
            priority: Priority::Normal,
            is_private: next.is_private,
            position: sm.position,
            deleted_at: None,
        };
        insert_meta(conn, key, &copy, &s.text(key)?)?;
    }
    Ok(next.id)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct UncompleteOutcome {
    /// 一并收回的「下一条」。
    pub retracted: Option<String>,
    /// 已有后续一条（被改动或已完成），未收回；界面提示一次（§3.10.5）。
    pub kept_successor: bool,
}

/// 取消勾选，重新打开。
///
/// - `cascade_subtasks = false`：普通的取消勾选，不影响子任务（§3.10.10）；
/// - `cascade_subtasks = true`：6 秒内「撤销」勾选，连同这次一并完成的子任务一起恢复。
pub fn uncomplete(
    conn: &Connection,
    id: &str,
    now: Moment,
    cfg: &EngineConfig,
    cascade_subtasks: bool,
) -> Result<UncompleteOutcome> {
    let m = get_meta(conn, id)?.ok_or(CoreError::NotFound)?;
    if m.deleted_at.is_some() {
        return Err(CoreError::NotFound);
    }
    let Some(done_at) = m.done_at else {
        return Ok(UncompleteOutcome {
            retracted: None,
            kept_successor: false,
        });
    };
    let mut out = UncompleteOutcome {
        retracted: None,
        kept_successor: false,
    };
    if let (Some(series), None) = (&m.series_id, &m.parent_id) {
        let succ: Option<(String, i64, i64, Option<i64>)> = conn
            .query_row(
                "SELECT id, created_at, updated_at, done_at FROM todos
                 WHERE series_id = ?1 AND id <> ?2 AND parent_id IS NULL AND deleted_at IS NULL AND created_at = ?3
                 ORDER BY created_at LIMIT 1",
                params![series, m.id, done_at],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        if let Some((sid, created, updated, sdone)) = succ {
            let sub_touched: i64 = conn.query_row(
                "SELECT COUNT(*) FROM todos WHERE parent_id = ?1 AND (done_at IS NOT NULL OR updated_at <> created_at)",
                [&sid],
                |r| r.get(0),
            )?;
            if sdone.is_none() && updated == created && sub_touched == 0 {
                // 它是刚才自动生成、从未被动过的一条：直接删除（不进回收站，免得恢复后系列里多出重复项）
                conn.execute("DELETE FROM todos WHERE parent_id = ?1", [&sid])?;
                conn.execute("DELETE FROM todos WHERE id = ?1", [&sid])?;
                out.retracted = Some(sid);
            } else {
                out.kept_successor = true;
            }
        }
    }
    let remind_at = compute_remind_at(m.due, m.remind_offset, now, cfg);
    conn.execute(
        "UPDATE todos SET done_at = NULL, remind_at = ?1, reminded_at = ?2, updated_at = ?3 WHERE id = ?4",
        params![remind_at, past_reminder_mark(remind_at, now), now.epoch_ms, m.id],
    )?;
    if cascade_subtasks && m.parent_id.is_none() {
        conn.execute(
            "UPDATE todos SET done_at = NULL, updated_at = ?1 WHERE parent_id = ?2 AND done_at = ?3",
            params![now.epoch_ms, m.id, done_at],
        )?;
    }
    Ok(out)
}

/// 软删除（连同子任务）。删除重复待办即终止该系列：下一条只在勾选时生成。
pub fn soft_delete(conn: &Connection, id: &str, now_ms: i64) -> Result<()> {
    let n = conn.execute(
        "UPDATE todos SET deleted_at = ?1, remind_at = NULL WHERE (id = ?2 OR parent_id = ?2) AND deleted_at IS NULL",
        params![now_ms, id],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound);
    }
    Ok(())
}

/// 恢复（连同当时一并删除的子任务）。提醒按到期与偏移重算。
pub fn restore(conn: &Connection, id: &str, now: Moment, cfg: &EngineConfig) -> Result<()> {
    let m = get_meta(conn, id)?.ok_or(CoreError::NotFound)?;
    let Some(deleted_at) = m.deleted_at else {
        return Err(CoreError::NotFound);
    };
    conn.execute(
        "UPDATE todos SET deleted_at = NULL WHERE (id = ?1 OR parent_id = ?1) AND deleted_at = ?2",
        params![m.id, deleted_at],
    )?;
    if m.done_at.is_none() && m.parent_id.is_none() {
        let remind_at = compute_remind_at(m.due, m.remind_offset, now, cfg);
        conn.execute(
            "UPDATE todos SET remind_at = ?1, reminded_at = ?2 WHERE id = ?3",
            params![remind_at, past_reminder_mark(remind_at, now), m.id],
        )?;
    }
    Ok(())
}

/// 永久删除一条已在回收站的待办（连同子任务）。
pub fn purge(conn: &Connection, id: &str) -> Result<()> {
    let m = get_meta(conn, id)?.ok_or(CoreError::NotFound)?;
    if m.deleted_at.is_none() {
        return Err(CoreError::NotFound);
    }
    conn.execute("DELETE FROM todos WHERE parent_id = ?1", [id])?;
    conn.execute("DELETE FROM todos WHERE id = ?1", [id])?;
    Ok(())
}

/// 回收站到期清理：先删子任务再删父项（外键）。
pub fn purge_deleted_before(conn: &Connection, cutoff_ms: i64) -> Result<usize> {
    let a = conn.execute(
        "DELETE FROM todos WHERE parent_id IN
            (SELECT id FROM todos WHERE deleted_at IS NOT NULL AND deleted_at < ?1)",
        [cutoff_ms],
    )?;
    let b = conn.execute(
        "DELETE FROM todos WHERE deleted_at IS NOT NULL AND deleted_at < ?1",
        [cutoff_ms],
    )?;
    Ok(a + b)
}

/// 手动排序：`ids` 为一组并列项的新顺序；沿用它们原有的 position 值重新分配（§3.10.3）。
pub fn reorder(conn: &Connection, ids: &[String], now_ms: i64) -> Result<()> {
    let mut positions = Vec::with_capacity(ids.len());
    for id in ids {
        let p: Option<i64> = conn
            .query_row(
                "SELECT position FROM todos WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        positions.push(p.ok_or(CoreError::NotFound)?);
    }
    positions.sort_unstable();
    for i in 1..positions.len() {
        if positions[i] <= positions[i - 1] {
            positions[i] = positions[i - 1] + 1;
        }
    }
    for (id, pos) in ids.iter().zip(positions) {
        conn.execute(
            "UPDATE todos SET position = ?1, updated_at = ?2 WHERE id = ?3",
            params![pos, now_ms, id],
        )?;
    }
    Ok(())
}

/// 到点且尚未提醒的顶层待办 id（reconcile 步骤 3）。
pub fn reminders_due(conn: &Connection, now_ms: i64) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM todos
         WHERE parent_id IS NULL AND remind_at IS NOT NULL AND remind_at <= ?1
           AND (reminded_at IS NULL OR reminded_at < remind_at)
           AND done_at IS NULL AND deleted_at IS NULL
         ORDER BY remind_at, position",
    )?;
    let ids = stmt
        .query_map([now_ms], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

/// 写 `reminded_at`（不改 `updated_at`：它用来判断「下一条」是否被改动过）。
pub fn mark_reminded(conn: &Connection, ids: &[String], now_ms: i64) -> Result<()> {
    for id in ids {
        conn.execute(
            "UPDATE todos SET reminded_at = ?1 WHERE id = ?2",
            params![now_ms, id],
        )?;
    }
    Ok(())
}

/// 「稍后」：同一条最多 3 次，之后只在列表里标「已逾期」（§3.10.6）。返回剩余次数。
pub fn snooze(conn: &Connection, id: &str, until_ms: i64) -> Result<i64> {
    let m = get_meta(conn, id)?.ok_or(CoreError::NotFound)?;
    if m.deleted_at.is_some() || m.done_at.is_some() {
        return Err(CoreError::NotFound);
    }
    if m.snooze_count >= MAX_SNOOZE {
        return Err(CoreError::Invalid(format!(
            "同一条最多稍后 {MAX_SNOOZE} 次"
        )));
    }
    conn.execute(
        "UPDATE todos SET remind_at = ?1, snooze_count = snooze_count + 1 WHERE id = ?2",
        params![until_ms, id],
    )?;
    Ok(MAX_SNOOZE - m.snooze_count - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::testutil::{day, dt};

    fn setup() -> (Store, DataKey, EngineConfig) {
        (
            Store::open_in_memory().unwrap(),
            DataKey::generate(),
            EngineConfig::default(),
        )
    }

    fn new(text: &str) -> NewTodo {
        NewTodo {
            text: text.into(),
            ..Default::default()
        }
    }

    fn mo(s: &str) -> Moment {
        Moment::at_local(dt(s))
    }

    #[test]
    fn create_list_and_private_hiding() {
        let (s, k, cfg) = setup();
        let c = s.conn();
        let now = mo("2026-11-28 10:00");
        create(c, &k, new("买牛奶"), now, &cfg).unwrap();
        create(
            c,
            &k,
            NewTodo {
                is_private: true,
                ..new("看医生")
            },
            now,
            &cfg,
        )
        .unwrap();
        let hidden = list_open(c, &k, false).unwrap();
        assert_eq!(hidden.len(), 2);
        assert_eq!(hidden[0].text.as_deref(), Some("买牛奶"));
        assert_eq!(hidden[1].text, None);
        let shown = list_open(c, &k, true).unwrap();
        assert_eq!(shown[1].text.as_deref(), Some("看医生"));
        assert_eq!(shown[0].meta.start_date, day("2026-11-28"));
    }

    #[test]
    fn text_is_single_line_and_bounded() {
        assert_eq!(normalize_todo_text(" 一\n二 ").unwrap(), "一 二");
        assert!(normalize_todo_text("   ").is_err());
        assert!(normalize_todo_text(&"字".repeat(201)).is_err());
    }

    #[test]
    fn crossing_midnight_changes_nothing() {
        // AC-27：过日界线不产生副本、不改写任何字段
        let (s, k, cfg) = setup();
        let c = s.conn();
        let m = create(c, &k, new("写周报"), mo("2026-11-28 10:00"), &cfg).unwrap();
        let before = get_meta(c, &m.id).unwrap().unwrap();
        crate::reconcile::EngineState::init(c, mo("2026-11-28 10:00"), &cfg).unwrap();
        crate::reconcile::reconcile(
            c,
            mo("2026-12-02 09:00"),
            crate::reconcile::Trigger::Resume,
            &cfg,
        )
        .unwrap();
        assert_eq!(get_meta(c, &m.id).unwrap().unwrap(), before);
        assert_eq!(list_open(c, &k, false).unwrap().len(), 1);
    }

    #[test]
    fn repeat_completion_spawns_next_once() {
        // AC-30：每周一、三；本次到期周一 11-30，周四 12-03 补做 → 下周一 12-07
        let (s, k, cfg) = setup();
        let c = s.conn();
        let m = create(
            c,
            &k,
            NewTodo {
                due: Some(Due::Date {
                    date: day("2026-11-30"),
                }),
                repeat: Some(RepeatRule::Weekly { days: vec![1, 3] }),
                ..new("倒垃圾")
            },
            mo("2026-11-29 10:00"),
            &cfg,
        )
        .unwrap();
        let out = complete(c, &k, &m.id, mo("2026-12-03 19:00"), &cfg).unwrap();
        let next_id = out.spawned.unwrap();
        let next = get_meta(c, &next_id).unwrap().unwrap();
        assert_eq!(
            next.due,
            Some(Due::Date {
                date: day("2026-12-07")
            })
        );
        assert_eq!(next.series_id.as_deref(), Some(m.id.as_str()));
        assert_eq!(get_text(c, &k, &next_id).unwrap(), "倒垃圾");
        assert_eq!(list_open(c, &k, false).unwrap().len(), 1);
        // 再勾一次同一条不会重复生成
        assert_eq!(
            complete(c, &k, &m.id, mo("2026-12-03 19:01"), &cfg)
                .unwrap()
                .spawned,
            None
        );
    }

    #[test]
    fn early_completion_moves_to_next_matching_day() {
        let (s, k, cfg) = setup();
        let c = s.conn();
        let m = create(
            c,
            &k,
            NewTodo {
                due: Some(Due::Date {
                    date: day("2026-11-30"),
                }),
                repeat: Some(RepeatRule::Weekly { days: vec![1, 3] }),
                ..new("浇花")
            },
            mo("2026-11-28 10:00"),
            &cfg,
        )
        .unwrap();
        // 周日提前勾选 → 周三
        let out = complete(c, &k, &m.id, mo("2026-11-29 20:00"), &cfg).unwrap();
        let next = get_meta(c, &out.spawned.unwrap()).unwrap().unwrap();
        assert_eq!(
            next.due,
            Some(Due::Date {
                date: day("2026-12-02")
            })
        );
    }

    #[test]
    fn uncomplete_retracts_untouched_successor() {
        let (s, k, cfg) = setup();
        let c = s.conn();
        let m = create(
            c,
            &k,
            NewTodo {
                repeat: Some(RepeatRule::Daily),
                ..new("跑步")
            },
            mo("2026-12-01 07:00"),
            &cfg,
        )
        .unwrap();
        let out = complete(c, &k, &m.id, mo("2026-12-01 08:00"), &cfg).unwrap();
        let next = out.spawned.unwrap();
        let u = uncomplete(c, &m.id, mo("2026-12-01 08:01"), &cfg, false).unwrap();
        assert_eq!(u.retracted.as_deref(), Some(next.as_str()));
        assert_eq!(list_open(c, &k, false).unwrap().len(), 1);

        // 下一条被改动过：不收回，只提示
        let out = complete(c, &k, &m.id, mo("2026-12-01 09:00"), &cfg).unwrap();
        let next = out.spawned.unwrap();
        update_text(c, &k, &next, "跑步 5 公里", mo("2026-12-01 09:05").epoch_ms).unwrap();
        let u = uncomplete(c, &m.id, mo("2026-12-01 09:06"), &cfg, false).unwrap();
        assert!(u.kept_successor);
        assert_eq!(list_open(c, &k, false).unwrap().len(), 2);
    }

    #[test]
    fn subtasks_cascade_on_complete_undo_and_delete() {
        // AC-33
        let (s, k, cfg) = setup();
        let c = s.conn();
        let now = mo("2026-12-01 10:00");
        let p = create(c, &k, new("搬家"), now, &cfg).unwrap();
        let a = add_subtask(c, &k, &p.id, "打包", now, &cfg).unwrap();
        add_subtask(c, &k, &p.id, "叫车", now, &cfg).unwrap();
        complete(c, &k, &a.id, mo("2026-12-01 10:10"), &cfg).unwrap();
        let item = &list_open(c, &k, false).unwrap()[0];
        assert_eq!((item.subtasks_total, item.subtasks_done), (2, 1));

        // 勾父项：其余子任务一并完成；撤销：只恢复这次一并完成的
        complete(c, &k, &p.id, mo("2026-12-01 11:00"), &cfg).unwrap();
        let subs = list_subtasks(c, &k, &p.id, false).unwrap();
        assert!(subs.iter().all(|t| t.meta.done_at.is_some()));
        uncomplete(c, &p.id, mo("2026-12-01 11:00:03"), &cfg, true).unwrap();
        let subs = list_subtasks(c, &k, &p.id, false).unwrap();
        assert_eq!(subs.iter().filter(|t| t.meta.done_at.is_some()).count(), 1);

        // 删除父项连带子任务，恢复时一并恢复
        soft_delete(c, &p.id, 5000).unwrap();
        assert!(list_subtasks(c, &k, &p.id, false).unwrap().is_empty());
        restore(c, &p.id, now, &cfg).unwrap();
        assert_eq!(list_subtasks(c, &k, &p.id, false).unwrap().len(), 2);

        // 回收站到期清理连同子任务
        soft_delete(c, &p.id, 5000).unwrap();
        assert_eq!(purge_deleted_before(c, 5001).unwrap(), 3);
    }

    #[test]
    fn snooze_is_capped_at_three() {
        let (s, k, cfg) = setup();
        let c = s.conn();
        let m = create(
            c,
            &k,
            NewTodo {
                due: Some(Due::At {
                    at_ms: mo("2026-12-01 10:00").epoch_ms,
                }),
                remind_offset: Some(0),
                ..new("开会")
            },
            mo("2026-12-01 09:00"),
            &cfg,
        )
        .unwrap();
        assert_eq!(
            reminders_due(c, mo("2026-12-01 10:00").epoch_ms).unwrap(),
            vec![m.id.clone()]
        );
        mark_reminded(
            c,
            std::slice::from_ref(&m.id),
            mo("2026-12-01 10:00").epoch_ms,
        )
        .unwrap();
        assert!(reminders_due(c, mo("2026-12-01 10:01").epoch_ms)
            .unwrap()
            .is_empty());
        for i in 0..3 {
            assert_eq!(
                snooze(c, &m.id, mo("2026-12-01 10:10").epoch_ms).unwrap(),
                2 - i
            );
        }
        assert!(snooze(c, &m.id, mo("2026-12-01 10:10").epoch_ms).is_err());
        assert_eq!(
            reminders_due(c, mo("2026-12-01 10:10").epoch_ms)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn tampered_start_date_fails_to_decrypt() {
        // AC-34（前半）
        let (s, k, cfg) = setup();
        let c = s.conn();
        let m = create(c, &k, new("秘密计划"), mo("2026-12-01 10:00"), &cfg).unwrap();
        c.execute(
            "UPDATE todos SET start_date = '2026-11-01' WHERE id = ?1",
            [&m.id],
        )
        .unwrap();
        assert!(matches!(get_text(c, &k, &m.id), Err(CoreError::Decrypt)));
    }

    #[test]
    fn list_open_isolates_tampered_row() {
        // AC-34：两条待办里篡改一条的 start_date，正常项仍可读，损坏行单独标记 decrypt_failed
        let (s, k, cfg) = setup();
        let c = s.conn();
        let now = mo("2026-12-01 10:00");
        let good = create(c, &k, new("买菜"), now, &cfg).unwrap();
        let bad = create(c, &k, new("秘密计划"), now, &cfg).unwrap();
        c.execute(
            "UPDATE todos SET start_date = '2026-11-01' WHERE id = ?1",
            [&bad.id],
        )
        .unwrap();
        let items = list_open(c, &k, false).unwrap();
        assert_eq!(items.len(), 2);
        let g = items.iter().find(|i| i.meta.id == good.id).unwrap();
        assert!(!g.decrypt_failed);
        assert_eq!(g.text.as_deref(), Some("买菜"));
        let b = items.iter().find(|i| i.meta.id == bad.id).unwrap();
        assert!(b.decrypt_failed);
        assert!(b.text.is_none());
    }

    #[test]
    fn reorder_reassigns_positions() {
        let (s, k, cfg) = setup();
        let c = s.conn();
        let now = mo("2026-12-01 10:00");
        let a = create(c, &k, new("a"), now, &cfg).unwrap();
        let b = create(c, &k, new("b"), now, &cfg).unwrap();
        let d = create(c, &k, new("c"), now, &cfg).unwrap();
        reorder(c, &[d.id.clone(), a.id.clone(), b.id.clone()], 1).unwrap();
        let order: Vec<String> = list_open(c, &k, false)
            .unwrap()
            .into_iter()
            .filter_map(|t| t.text)
            .collect();
        assert_eq!(order, vec!["c", "a", "b"]);
    }
}
