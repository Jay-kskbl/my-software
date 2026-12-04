//! 日记条目（plan §3.1、§3.5、§4.3 `entries`）。
//!
//! 正文用 `K` 加密，AAD = `entry|id|entry_date|enc_ver`；`char_count` 等为明文元数据，
//! 使日历、星图、提醒判定无需解密（§3.1.4）。本模块不做权限判断，守卫在 [`crate::service`]。

use crate::crypto::{aad_entry, new_id, open_string, seal, DataKey, ENC_VER};
use crate::error::{CoreError, Result};
use crate::time::{fmt_day, parse_day};
use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

/// 单条日记的长度上限（字符）。
pub const MAX_ENTRY_CHARS: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Quick,
    Main,
    Makeup,
    Import,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Quick => "quick",
            Source::Main => "main",
            Source::Makeup => "makeup",
            Source::Import => "import",
        }
    }

    pub fn parse(s: &str) -> Option<Source> {
        match s {
            "quick" => Some(Source::Quick),
            "main" => Some(Source::Main),
            "makeup" => Some(Source::Makeup),
            "import" => Some(Source::Import),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub entry_date: NaiveDate,
    pub created_at: i64,
    pub updated_at: i64,
    pub source: Source,
    pub char_count: i64,
    pub text: String,
    pub deleted_at: Option<i64>,
    /// 单行密文或 AAD 校验失败（只影响本条，不拖垮整天，AC-20）。
    #[serde(default)]
    pub decrypt_failed: bool,
}

/// 「字数」：不计空白的字符数。
pub fn count_chars(text: &str) -> i64 {
    text.chars().filter(|c| !c.is_whitespace()).count() as i64
}

/// 规范化输入：去掉首尾空白；空内容与超长内容报错。
pub fn normalize_text(text: &str) -> Result<String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(CoreError::Invalid("内容是空的".into()));
    }
    if t.chars().count() > MAX_ENTRY_CHARS {
        return Err(CoreError::Invalid(format!(
            "单条不能超过 {MAX_ENTRY_CHARS} 字"
        )));
    }
    Ok(t.to_string())
}

const COLS: &str =
    "id, entry_date, created_at, updated_at, source, char_count, enc_ver, nonce, ciphertext, deleted_at";

struct RawEntry {
    id: String,
    entry_date: String,
    created_at: i64,
    updated_at: i64,
    source: String,
    char_count: i64,
    enc_ver: i64,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
    deleted_at: Option<i64>,
}

fn map_raw(r: &Row<'_>) -> rusqlite::Result<RawEntry> {
    Ok(RawEntry {
        id: r.get(0)?,
        entry_date: r.get(1)?,
        created_at: r.get(2)?,
        updated_at: r.get(3)?,
        source: r.get(4)?,
        char_count: r.get(5)?,
        enc_ver: r.get(6)?,
        nonce: r.get(7)?,
        ciphertext: r.get(8)?,
        deleted_at: r.get(9)?,
    })
}

impl RawEntry {
    fn decrypt(self, key: &DataKey) -> Result<Entry> {
        let aad = aad_entry(&self.id, &self.entry_date, self.enc_ver);
        let text = open_string(key, &self.nonce, &self.ciphertext, &aad)?;
        Ok(Entry {
            entry_date: parse_day(&self.entry_date)
                .ok_or_else(|| CoreError::Format(format!("日期格式错误：{}", self.entry_date)))?,
            source: Source::parse(&self.source)
                .ok_or_else(|| CoreError::Format(format!("来源未知：{}", self.source)))?,
            id: self.id,
            created_at: self.created_at,
            updated_at: self.updated_at,
            char_count: self.char_count,
            text,
            deleted_at: self.deleted_at,
            decrypt_failed: false,
        })
    }

    /// 列表查询使用：单行 AAD/密文损坏时只标记该行 `decrypt_failed = true`，不影响同日其他记录（AC-20）。
    fn decrypt_lossy(self, key: &DataKey) -> Result<Entry> {
        let entry_date = parse_day(&self.entry_date)
            .ok_or_else(|| CoreError::Format(format!("日期格式错误：{}", self.entry_date)))?;
        let source = Source::parse(&self.source)
            .ok_or_else(|| CoreError::Format(format!("来源未知：{}", self.source)))?;
        let aad = aad_entry(&self.id, &self.entry_date, self.enc_ver);
        let (text, decrypt_failed) = match open_string(key, &self.nonce, &self.ciphertext, &aad) {
            Ok(t) => (t, false),
            Err(CoreError::Decrypt) => (String::new(), true),
            Err(e) => return Err(e),
        };
        Ok(Entry {
            id: self.id,
            entry_date,
            created_at: self.created_at,
            updated_at: self.updated_at,
            source,
            char_count: self.char_count,
            text,
            deleted_at: self.deleted_at,
            decrypt_failed,
        })
    }
}

fn query_entries(
    conn: &Connection,
    key: &DataKey,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Entry>> {
    let mut stmt = conn.prepare(sql)?;
    let raws = stmt
        .query_map(params, map_raw)?
        .collect::<rusqlite::Result<Vec<RawEntry>>>()?;
    raws.into_iter().map(|r| r.decrypt_lossy(key)).collect()
}

pub fn insert(
    conn: &Connection,
    key: &DataKey,
    day: NaiveDate,
    text: &str,
    source: Source,
    now_ms: i64,
) -> Result<Entry> {
    let text = normalize_text(text)?;
    let id = new_id();
    let ds = fmt_day(day);
    let sealed = seal(key, text.as_bytes(), &aad_entry(&id, &ds, ENC_VER))?;
    let char_count = count_chars(&text);
    conn.execute(
        "INSERT INTO entries (id, entry_date, created_at, updated_at, source, char_count, enc_ver, nonce, ciphertext)
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, ds, now_ms, source.as_str(), char_count, ENC_VER, sealed.nonce, sealed.ciphertext],
    )?;
    Ok(Entry {
        id,
        entry_date: day,
        created_at: now_ms,
        updated_at: now_ms,
        source,
        char_count,
        text,
        deleted_at: None,
        decrypt_failed: false,
    })
}

/// 读取单条（含已删除）。
pub fn get(conn: &Connection, key: &DataKey, id: &str) -> Result<Option<Entry>> {
    let raw = conn
        .query_row(
            &format!("SELECT {COLS} FROM entries WHERE id = ?1"),
            [id],
            map_raw,
        )
        .optional()?;
    raw.map(|r| r.decrypt(key)).transpose()
}

/// 只读明文元数据，不解密：守卫据此判断这一条是否属于开放日。
pub fn date_of(conn: &Connection, id: &str) -> Result<Option<(NaiveDate, Option<i64>)>> {
    let row: Option<(String, Option<i64>)> = conn
        .query_row(
            "SELECT entry_date, deleted_at FROM entries WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some((d, del)) => Ok(Some((
            parse_day(&d).ok_or_else(|| CoreError::Format(format!("日期格式错误：{d}")))?,
            del,
        ))),
    }
}

/// 某一天未删除的全部条目，按创建时间升序。
pub fn list_day(conn: &Connection, key: &DataKey, day: NaiveDate) -> Result<Vec<Entry>> {
    query_entries(
        conn,
        key,
        &format!(
            "SELECT {COLS} FROM entries WHERE entry_date = ?1 AND deleted_at IS NULL
             ORDER BY created_at ASC, id ASC"
        ),
        [fmt_day(day)],
    )
}

/// 某一天回收站里的条目（今日页「最近删除」只列开放日，§3.5）。
pub fn list_trash_day(conn: &Connection, key: &DataKey, day: NaiveDate) -> Result<Vec<Entry>> {
    query_entries(
        conn,
        key,
        &format!(
            "SELECT {COLS} FROM entries WHERE entry_date = ?1 AND deleted_at IS NOT NULL
             ORDER BY deleted_at DESC"
        ),
        [fmt_day(day)],
    )
}

/// 改正文：同一 AAD（id、日期不变），新 nonce 重新加密；不改原始创建时间（§3.7.1）。
pub fn update_text(
    conn: &Connection,
    key: &DataKey,
    id: &str,
    text: &str,
    now_ms: i64,
) -> Result<Entry> {
    let mut e = get(conn, key, id)?.ok_or(CoreError::NotFound)?;
    if e.deleted_at.is_some() {
        return Err(CoreError::NotFound);
    }
    let text = normalize_text(text)?;
    let sealed = seal(
        key,
        text.as_bytes(),
        &aad_entry(&e.id, &fmt_day(e.entry_date), ENC_VER),
    )?;
    let char_count = count_chars(&text);
    conn.execute(
        "UPDATE entries SET nonce = ?1, ciphertext = ?2, char_count = ?3, enc_ver = ?4, updated_at = ?5
         WHERE id = ?6",
        params![sealed.nonce, sealed.ciphertext, char_count, ENC_VER, now_ms, e.id],
    )?;
    e.text = text;
    e.char_count = char_count;
    e.updated_at = now_ms;
    Ok(e)
}

/// 改日期：AAD 随日期变化，必须重新加密（§3.3.3）。
pub fn move_to_date(
    conn: &Connection,
    key: &DataKey,
    id: &str,
    day: NaiveDate,
    now_ms: i64,
) -> Result<Entry> {
    let mut e = get(conn, key, id)?.ok_or(CoreError::NotFound)?;
    let ds = fmt_day(day);
    let sealed = seal(key, e.text.as_bytes(), &aad_entry(&e.id, &ds, ENC_VER))?;
    conn.execute(
        "UPDATE entries SET entry_date = ?1, nonce = ?2, ciphertext = ?3, enc_ver = ?4, updated_at = ?5
         WHERE id = ?6",
        params![ds, sealed.nonce, sealed.ciphertext, ENC_VER, now_ms, e.id],
    )?;
    e.entry_date = day;
    e.updated_at = now_ms;
    Ok(e)
}

pub fn soft_delete(conn: &Connection, id: &str, now_ms: i64) -> Result<()> {
    let n = conn.execute(
        "UPDATE entries SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
        params![now_ms, id],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound);
    }
    Ok(())
}

pub fn restore(conn: &Connection, id: &str) -> Result<()> {
    let n = conn.execute(
        "UPDATE entries SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL",
        [id],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound);
    }
    Ok(())
}

/// 永久删除一条已在回收站的条目（界面负责二次确认）。
pub fn purge(conn: &Connection, id: &str) -> Result<()> {
    let n = conn.execute(
        "DELETE FROM entries WHERE id = ?1 AND deleted_at IS NOT NULL",
        [id],
    )?;
    if n == 0 {
        return Err(CoreError::NotFound);
    }
    Ok(())
}

/// 回收站到期清理（由 reconcile 驱动）。
pub fn purge_deleted_before(conn: &Connection, cutoff_ms: i64) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM entries WHERE deleted_at IS NOT NULL AND deleted_at < ?1",
        [cutoff_ms],
    )?)
}

pub fn has_entry(conn: &Connection, day: NaiveDate) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM entries WHERE entry_date = ?1 AND deleted_at IS NULL",
        [fmt_day(day)],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// 某天的「条数 · 字数」（明文元数据，免解密）。
pub fn day_stats(conn: &Connection, day: NaiveDate) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(char_count), 0) FROM entries
         WHERE entry_date = ?1 AND deleted_at IS NULL",
        [fmt_day(day)],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// 区间内每天的条数与字数（月历 / 星图用，免解密，§3.1.4）。
pub fn range_stats(
    conn: &Connection,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<(NaiveDate, i64, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT entry_date, COUNT(*), COALESCE(SUM(char_count), 0) FROM entries
         WHERE entry_date BETWEEN ?1 AND ?2 AND deleted_at IS NULL
         GROUP BY entry_date ORDER BY entry_date",
    )?;
    let rows = stmt
        .query_map(params![fmt_day(from), fmt_day(to)], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(d, n, c)| {
            parse_day(&d)
                .map(|day| (day, n, c))
                .ok_or_else(|| CoreError::Format(format!("日期格式错误：{d}")))
        })
        .collect()
}

/// 晚于某日期的未删除条目数（「重置日期基准」前检查，§3.1.3 第 6 条）。
pub fn count_after(conn: &Connection, day: NaiveDate) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM entries WHERE entry_date > ?1 AND deleted_at IS NULL",
        [fmt_day(day)],
        |r| r.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::testutil::day;

    #[test]
    fn insert_list_update_delete_restore() {
        let s = Store::open_in_memory().unwrap();
        let c = s.conn();
        let k = DataKey::generate();
        let d = day("2026-12-01");
        let e = insert(c, &k, d, "  今天看见一只猫  ", Source::Quick, 1000).unwrap();
        assert_eq!(e.text, "今天看见一只猫");
        assert_eq!(e.char_count, 7);
        insert(c, &k, d, "第二条", Source::Main, 2000).unwrap();
        assert_eq!(list_day(c, &k, d).unwrap().len(), 2);
        assert_eq!(day_stats(c, d).unwrap(), (2, 10));

        let u = update_text(c, &k, &e.id, "改过的", 3000).unwrap();
        assert_eq!(u.created_at, 1000);
        assert_eq!(get(c, &k, &e.id).unwrap().unwrap().text, "改过的");

        soft_delete(c, &e.id, 4000).unwrap();
        assert_eq!(list_day(c, &k, d).unwrap().len(), 1);
        assert_eq!(list_trash_day(c, &k, d).unwrap().len(), 1);
        assert!(!has_entry(c, day("2026-11-30")).unwrap());
        restore(c, &e.id).unwrap();
        assert_eq!(list_day(c, &k, d).unwrap().len(), 2);

        soft_delete(c, &e.id, 4000).unwrap();
        assert_eq!(purge_deleted_before(c, 4001).unwrap(), 1);
        assert!(get(c, &k, &e.id).unwrap().is_none());
    }

    #[test]
    fn tampered_date_fails_to_decrypt() {
        // AC-20：手改某行 entry_date → 该行解密失败
        let s = Store::open_in_memory().unwrap();
        let c = s.conn();
        let k = DataKey::generate();
        let e = insert(c, &k, day("2026-12-01"), "秘密", Source::Main, 1).unwrap();
        c.execute(
            "UPDATE entries SET entry_date = '2026-11-30' WHERE id = ?1",
            [&e.id],
        )
        .unwrap();
        assert!(matches!(get(c, &k, &e.id), Err(CoreError::Decrypt)));
    }

    #[test]
    fn list_day_isolates_tampered_row() {
        // AC-20：同日两条里篡改一条的 entry_date，另一条仍正常可读，损坏行单独标记 decrypt_failed
        let s = Store::open_in_memory().unwrap();
        let c = s.conn();
        let k = DataKey::generate();
        let good = insert(c, &k, day("2026-11-30"), "正常条目", Source::Main, 1).unwrap();
        let moved = insert(c, &k, day("2026-12-01"), "被挪动日期", Source::Main, 2).unwrap();
        c.execute(
            "UPDATE entries SET entry_date = '2026-11-30' WHERE id = ?1",
            [&moved.id],
        )
        .unwrap();
        let list = list_day(c, &k, day("2026-11-30")).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, good.id);
        assert!(!list[0].decrypt_failed);
        assert_eq!(list[0].text, "正常条目");
        assert_eq!(list[1].id, moved.id);
        assert!(list[1].decrypt_failed);
        assert!(list[1].text.is_empty());
    }

    #[test]
    fn plaintext_not_in_database_bytes() {
        // AC-06：库里看不到明文句子
        let s = Store::open_in_memory().unwrap();
        let c = s.conn();
        let k = DataKey::generate();
        insert(
            c,
            &k,
            day("2026-12-01"),
            "天似穹庐笼盖四野",
            Source::Main,
            1,
        )
        .unwrap();
        let ct: Vec<u8> = c
            .query_row("SELECT ciphertext FROM entries", [], |r| r.get(0))
            .unwrap();
        let needle = "穹庐".as_bytes();
        assert!(!ct.windows(needle.len()).any(|w| w == needle));
    }

    #[test]
    fn move_to_date_reencrypts() {
        let s = Store::open_in_memory().unwrap();
        let c = s.conn();
        let k = DataKey::generate();
        let e = insert(c, &k, day("2026-12-01"), "挪一挪", Source::Main, 1).unwrap();
        move_to_date(c, &k, &e.id, day("2026-11-29"), 2).unwrap();
        let back = get(c, &k, &e.id).unwrap().unwrap();
        assert_eq!(back.entry_date, day("2026-11-29"));
        assert_eq!(back.text, "挪一挪");
    }
}
