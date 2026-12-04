//! 草稿（plan §3.2.2）：400 ms 防抖后由前端调用 `save`，经 `K` 加密落盘（不用 localStorage）。
//!
//! `started_at` 记录这份草稿第一次落盘的时刻，供 reconcile 判断「跨零点仍在写」而延后封存（§3.1.3 第 3 条）。

use crate::crypto::{aad_draft, open_string, seal, DataKey};
use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftSlot {
    /// 悬浮输入条
    Quick,
    /// 主窗口撰写区
    Main,
    /// 补记提醒卡
    Makeup,
}

impl DraftSlot {
    pub fn as_str(self) -> &'static str {
        match self {
            DraftSlot::Quick => "quick",
            DraftSlot::Main => "main",
            DraftSlot::Makeup => "makeup",
        }
    }

    pub fn parse(s: &str) -> Option<DraftSlot> {
        match s {
            "quick" => Some(DraftSlot::Quick),
            "main" => Some(DraftSlot::Main),
            "makeup" => Some(DraftSlot::Makeup),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Draft {
    pub slot: DraftSlot,
    pub text: String,
    pub started_at: i64,
    pub updated_at: i64,
}

/// 草稿的时间信息（不解密），reconcile 用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DraftActivity {
    pub slot: DraftSlot,
    pub started_at: i64,
    pub updated_at: i64,
}

/// 保存草稿。内容为空白即删除草稿；已存在时保留原 `started_at`。
pub fn save(
    conn: &Connection,
    key: &DataKey,
    slot: DraftSlot,
    text: &str,
    now_ms: i64,
) -> Result<()> {
    if text.trim().is_empty() {
        return clear(conn, slot);
    }
    let sealed = seal(key, text.as_bytes(), &aad_draft(slot.as_str()))?;
    conn.execute(
        "INSERT INTO drafts (slot, started_at, updated_at, nonce, ciphertext)
         VALUES (?1, ?2, ?2, ?3, ?4)
         ON CONFLICT(slot) DO UPDATE SET
            updated_at = excluded.updated_at, nonce = excluded.nonce, ciphertext = excluded.ciphertext",
        params![slot.as_str(), now_ms, sealed.nonce, sealed.ciphertext],
    )?;
    Ok(())
}

pub fn load(conn: &Connection, key: &DataKey, slot: DraftSlot) -> Result<Option<Draft>> {
    let row: Option<(i64, i64, Vec<u8>, Vec<u8>)> = conn
        .query_row(
            "SELECT started_at, updated_at, nonce, ciphertext FROM drafts WHERE slot = ?1",
            [slot.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some((started_at, updated_at, nonce, ct)) => Ok(Some(Draft {
            slot,
            text: open_string(key, &nonce, &ct, &aad_draft(slot.as_str()))?,
            started_at,
            updated_at,
        })),
    }
}

pub fn clear(conn: &Connection, slot: DraftSlot) -> Result<()> {
    conn.execute("DELETE FROM drafts WHERE slot = ?1", [slot.as_str()])?;
    Ok(())
}

pub fn activity(conn: &Connection) -> Result<Vec<DraftActivity>> {
    let mut stmt = conn.prepare("SELECT slot, started_at, updated_at FROM drafts")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(s, started_at, updated_at)| {
            DraftSlot::parse(&s).map(|slot| DraftActivity {
                slot,
                started_at,
                updated_at,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn save_keeps_started_at_and_clears_on_empty() {
        let s = Store::open_in_memory().unwrap();
        let c = s.conn();
        let k = DataKey::generate();
        save(c, &k, DraftSlot::Quick, "写到一半", 100).unwrap();
        save(c, &k, DraftSlot::Quick, "写到一半，继续", 200).unwrap();
        let d = load(c, &k, DraftSlot::Quick).unwrap().unwrap();
        assert_eq!((d.started_at, d.updated_at), (100, 200));
        assert_eq!(d.text, "写到一半，继续");
        assert_eq!(activity(c).unwrap().len(), 1);
        save(c, &k, DraftSlot::Quick, "   ", 300).unwrap();
        assert!(load(c, &k, DraftSlot::Quick).unwrap().is_none());
    }
}
