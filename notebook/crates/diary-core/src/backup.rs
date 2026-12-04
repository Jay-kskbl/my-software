//! 备份与恢复（plan §3.8、§4.5、§6.4，D1）。
//!
//! `.mydiarybak` 就是 SQLite 库副本（`VACUUM INTO`）：正文已由 `K` 加密，密钥信封随库携带，
//! 没有额外的自定义容器。生成后在副本上清除 DPAPI 与 PIN 包裹 → `VACUUM` 抹掉旧页 →
//! `integrity_check` → 校验 `user_version` → 改名落盘。恢复总要求输入该备份的口令（或恢复码）。

use crate::crypto::DataKey;
use crate::entries;
use crate::envelope::{KeyProtector, KeyStore};
use crate::error::{CoreError, Result};
use crate::store::{integrity_ok, schema_version, Store, SCHEMA_VERSION};
use crate::time::{parse_day, Moment};
use crate::todos::repo as todo_repo;
use chrono::NaiveDate;
use rusqlite::Connection;
use serde::Serialize;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

pub const BACKUP_EXT: &str = "mydiarybak";
/// 验证备份时抽样解密的条数。
const SAMPLE: i64 = 5;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BackupInfo {
    pub path: PathBuf,
    pub schema_version: i64,
    pub entry_count: i64,
    pub todo_count: i64,
    pub first_day: Option<NaiveDate>,
    pub last_day: Option<NaiveDate>,
    pub years: Vec<i32>,
    pub bytes: u64,
}

/// 解开备份用的凭据。
#[derive(Clone, Copy, Debug)]
pub enum Secret<'a> {
    Password(&'a str),
    RecoveryCode(&'a str),
}

/// `MyDiary-YYYYMMDD-HHMM.mydiarybak`
pub fn backup_file_name(now: Moment) -> String {
    format!("MyDiary-{}.{BACKUP_EXT}", now.local.format("%Y%m%d-%H%M"))
}

fn sidecar(p: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn stats(conn: &Connection, path: &Path) -> Result<BackupInfo> {
    let (entry_count, first, last): (i64, Option<String>, Option<String>) = conn.query_row(
        "SELECT COUNT(*), MIN(entry_date), MAX(entry_date) FROM entries WHERE deleted_at IS NULL",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let todo_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM todos WHERE deleted_at IS NULL",
        [],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare(
        "SELECT DISTINCT CAST(substr(entry_date, 1, 4) AS INTEGER) FROM entries WHERE deleted_at IS NULL ORDER BY 1",
    )?;
    let years = stmt
        .query_map([], |r| r.get::<_, i32>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(BackupInfo {
        path: path.to_path_buf(),
        schema_version: schema_version(conn)?,
        entry_count,
        todo_count,
        first_day: first.as_deref().and_then(parse_day),
        last_day: last.as_deref().and_then(parse_day),
        years,
        bytes: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
    })
}

/// 生成一份备份到 `dest`（不得已存在）。
pub fn create_backup(conn: &Connection, dest: &Path) -> Result<BackupInfo> {
    if dest.exists() {
        return Err(CoreError::BadBackup("目标文件已存在".into()));
    }
    if let Some(dir) = dest.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir)?;
        }
    }
    let tmp = sidecar(dest, ".partial");
    if tmp.exists() {
        fs::remove_file(&tmp)?;
    }
    let tmp_str = tmp.to_string_lossy().into_owned();
    conn.execute("VACUUM INTO ?1", [&tmp_str])?;

    let result = (|| -> Result<BackupInfo> {
        let b = Connection::open(&tmp)?;
        let _mode: String =
            b.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get(0))?;
        if let Some(mut ks) = KeyStore::load(&b)? {
            ks.strip_machine_bound();
            ks.save(&b)?;
        }
        // 重建一遍，让被清除的 DPAPI / PIN 包裹不残留在空闲页里
        b.execute_batch("VACUUM")?;
        if !integrity_ok(&b)? {
            return Err(CoreError::BadBackup("完整性检查未通过".into()));
        }
        if schema_version(&b)? != SCHEMA_VERSION {
            return Err(CoreError::BadBackup("库版本不一致".into()));
        }
        drop(b);
        fs::rename(&tmp, dest)?;
        let ro = Store::open_read_only(dest)?;
        stats(&ro, dest)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// 打开备份、验证凭据并抽样解密（「验证备份」/ 恢复前预览，§3.8）。不影响当前库。
pub fn inspect_backup(path: &Path, secret: Secret<'_>) -> Result<(BackupInfo, DataKey)> {
    let c = Store::open_read_only(path).map_err(|e| CoreError::BadBackup(e.to_string()))?;
    let v = schema_version(&c)?;
    if v > SCHEMA_VERSION {
        return Err(CoreError::NewerSchema {
            found: v,
            supported: SCHEMA_VERSION,
        });
    }
    if v < 1 {
        return Err(CoreError::BadBackup("不是 My Diary 的备份文件".into()));
    }
    if !integrity_ok(&c)? {
        return Err(CoreError::BadBackup("完整性检查未通过".into()));
    }
    let ks = KeyStore::load(&c)?.ok_or_else(|| CoreError::BadBackup("缺少密钥信封".into()))?;
    let key = match secret {
        Secret::Password(p) => ks.unlock_with_password(p)?,
        Secret::RecoveryCode(code) => ks.unlock_with_recovery(code)?,
    };
    // 抽样解密日记与待办
    let mut stmt = c.prepare("SELECT id FROM entries ORDER BY RANDOM() LIMIT ?1")?;
    let ids = stmt
        .query_map([SAMPLE], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        entries::get(&c, &key, &id)?;
    }
    let mut stmt = c.prepare("SELECT id FROM todos ORDER BY RANDOM() LIMIT ?1")?;
    let ids = stmt
        .query_map([SAMPLE], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        todo_repo::get_text(&c, &key, &id)?;
    }
    Ok((stats(&c, path)?, key))
}

/// 用备份替换 `db_path` 处的数据库，并用本机保护重新包裹 `K`（§4.5「恢复」、AC-16）。
///
/// 调用方须先：① 关闭当前库的连接；② 按需先对当前库做一次自动备份。
pub fn install_backup(
    backup: &Path,
    db_path: &Path,
    secret: Secret<'_>,
    protector: Option<&dyn KeyProtector>,
) -> Result<Store> {
    let (_info, key) = inspect_backup(backup, secret)?;
    let staging = sidecar(db_path, ".restoring");
    if staging.exists() {
        fs::remove_file(&staging)?;
    }
    fs::copy(backup, &staging)?;
    for suffix in ["-wal", "-shm"] {
        let p = sidecar(db_path, suffix);
        if p.exists() {
            fs::remove_file(&p)?;
        }
    }
    if db_path.exists() {
        fs::remove_file(db_path)?;
    }
    fs::rename(&staging, db_path)?;
    let store = Store::open(db_path)?;
    if let Some(p) = protector {
        let mut ks = KeyStore::load(store.conn())?
            .ok_or_else(|| CoreError::BadBackup("缺少密钥信封".into()))?;
        ks.rewrap_protector(&key, p)?;
        ks.save(store.conn())?;
    }
    Ok(store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::EngineConfig;
    use crate::crypto::new_id;
    use crate::entries::Source;
    use crate::testutil::{day, dt, fast_kdf, FakeProtector};
    use crate::todos::model::NewTodo;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> TempDir {
            let p = std::env::temp_dir().join(format!("mydiary-test-{}", new_id()));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn backup_restore_on_new_machine() {
        // AC-16 / AC-24 / AC-34（后半）的最小链路
        let dir = TempDir::new();
        let here = FakeProtector { machine: 1 };
        let there = FakeProtector { machine: 2 };
        let db = dir.0.join("diary.sqlite");
        let store = Store::open(&db).unwrap();
        let (key, mut ks) = KeyStore::create("password-1", None, fast_kdf(), Some(&here)).unwrap();
        ks.set_pin("2468", &here).unwrap();
        ks.save(store.conn()).unwrap();
        let e = entries::insert(
            store.conn(),
            &key,
            day("2026-11-30"),
            "往日的一句",
            Source::Main,
            1,
        )
        .unwrap();
        let now = Moment::at_local(dt("2026-12-01 10:00"));
        let t = todo_repo::create(
            store.conn(),
            &key,
            NewTodo {
                text: "私密计划".into(),
                is_private: true,
                ..Default::default()
            },
            now,
            &EngineConfig::default(),
        )
        .unwrap();

        let bak = dir.0.join(backup_file_name(now));
        let info = create_backup(store.conn(), &bak).unwrap();
        assert_eq!((info.entry_count, info.todo_count), (1, 1));
        assert_eq!(info.years, vec![2026]);
        // 备份里没有本机绑定的包裹
        let ro = Store::open_read_only(&bak).unwrap();
        let bks = KeyStore::load(&ro).unwrap().unwrap();
        assert!(bks.wrapped_by_dpapi.is_none() && bks.pin_blob.is_none());
        drop(ro);
        // 口令不对
        assert!(matches!(
            inspect_backup(&bak, Secret::Password("nope-nope")),
            Err(CoreError::BadPassword)
        ));

        // 「新电脑」：仅凭口令恢复
        let db2 = dir.0.join("new-machine.sqlite");
        let restored =
            install_backup(&bak, &db2, Secret::Password("password-1"), Some(&there)).unwrap();
        let ks2 = KeyStore::load(restored.conn()).unwrap().unwrap();
        let k2 = ks2.unlock_with_protector(&there).unwrap();
        assert_eq!(
            entries::get(restored.conn(), &k2, &e.id)
                .unwrap()
                .unwrap()
                .text,
            "往日的一句"
        );
        let m = todo_repo::get_meta(restored.conn(), &t.id)
            .unwrap()
            .unwrap();
        assert!(m.is_private);
        assert_eq!(
            todo_repo::get_text(restored.conn(), &k2, &t.id).unwrap(),
            "私密计划"
        );
    }
}
