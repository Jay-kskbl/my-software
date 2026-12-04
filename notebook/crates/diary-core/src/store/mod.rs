//! SQLite 存储（plan §4.3、§4.7）：连接、PRAGMA、`user_version` 迁移、`app_state` 读写。
//!
//! - WAL + `synchronous=FULL`：断电不丢已提交记录；
//! - 拒绝打开更高版本的库（防止旧程序写坏新格式）；
//! - 单写连接由 [`crate::actor::DbActor`] 独占，跨线程只传消息。

use crate::error::{CoreError, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::path::Path;
use std::time::Duration;

/// 本程序支持的最高库版本。
pub const SCHEMA_VERSION: i64 = 1;

/// 迁移脚本：下标 i 把库从版本 i 升到 i+1。
const MIGRATIONS: &[&str] = &[include_str!("schema_v1.sql")];

pub struct Store {
    conn: Connection,
}

impl Store {
    /// 打开（不存在则创建）并迁移到最新版本。
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let conn = Connection::open(path)?;
        Store::init(conn)
    }

    pub fn open_in_memory() -> Result<Store> {
        Store::init(Connection::open_in_memory()?)
    }

    /// 只读打开（验证备份、预览恢复用），不做迁移。
    pub fn open_read_only(path: &Path) -> Result<Connection> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Ok(conn)
    }

    fn init(mut conn: Connection) -> Result<Store> {
        conn.busy_timeout(Duration::from_secs(5))?;
        // journal_mode 会返回一行结果，必须用 pragma_update_and_check 读掉；内存库会返回 "memory"。
        let _mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        // 2 = FULL
        conn.pragma_update(None, "synchronous", 2)?;
        conn.pragma_update(None, "foreign_keys", 1)?;
        migrate(&mut conn)?;
        Ok(Store { conn })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// 运行 `PRAGMA integrity_check`，返回是否为 "ok"。
    pub fn integrity_ok(&self) -> Result<bool> {
        integrity_ok(&self.conn)
    }
}

pub fn schema_version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

pub fn integrity_ok(conn: &Connection) -> Result<bool> {
    let r: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    Ok(r == "ok")
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let current = schema_version(conn)?;
    if current > SCHEMA_VERSION {
        return Err(CoreError::NewerSchema {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let target = i as i64 + 1;
        if current < target {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", target)?;
            tx.commit()?;
        }
    }
    Ok(())
}

// ---------- app_state：引擎状态（明文、非敏感） ----------

pub fn state_get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM app_state WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()?)
}

pub fn state_set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO app_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn state_del(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("DELETE FROM app_state WHERE key = ?1", [key])?;
    Ok(())
}

pub fn state_get_i64(conn: &Connection, key: &str) -> Result<Option<i64>> {
    Ok(state_get(conn, key)?.and_then(|v| v.parse().ok()))
}

pub fn state_set_opt_i64(conn: &Connection, key: &str, value: Option<i64>) -> Result<()> {
    match value {
        Some(v) => state_set(conn, key, &v.to_string()),
        None => state_del(conn, key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_to_latest_and_is_idempotent() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(schema_version(store.conn()).unwrap(), SCHEMA_VERSION);
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        migrate(&mut conn).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn refuses_newer_schema() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        assert!(matches!(
            migrate(&mut conn),
            Err(CoreError::NewerSchema { .. })
        ));
    }

    #[test]
    fn app_state_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        let c = store.conn();
        assert_eq!(state_get(c, "open_day").unwrap(), None);
        state_set(c, "open_day", "2026-12-01").unwrap();
        state_set(c, "open_day", "2026-12-02").unwrap();
        assert_eq!(
            state_get(c, "open_day").unwrap().as_deref(),
            Some("2026-12-02")
        );
        state_set_opt_i64(c, "x", Some(5)).unwrap();
        assert_eq!(state_get_i64(c, "x").unwrap(), Some(5));
        state_set_opt_i64(c, "x", None).unwrap();
        assert_eq!(state_get_i64(c, "x").unwrap(), None);
    }
}
