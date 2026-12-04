//! 密钥信封（plan §3.3.3、§3.3.4、§4.5，D1）。
//!
//! ```text
//! K    = 随机 32 B 数据密钥（创建后不变）
//! KEK  = Argon2id(口令, kdf_salt, kdf_params)
//! wrapped_by_password = nonce ‖ AES-GCM(KEK, K)
//! wrapped_by_dpapi    = KeyProtector::protect(K)           # 日常免口令；备份副本中清除
//! wrapped_by_recovery = nonce ‖ AES-GCM(KDF(恢复码), K)     # 可选
//! pin_blob            = KeyProtector::protect(salt ‖ Argon2id(PIN, salt))   # 仅本机，不参与信封
//! ```
//!
//! DPAPI 本身在 `src-tauri` 的 Windows 平台模块里实现，这里只依赖 [`KeyProtector`] 抽象。

use crate::crypto::{ct_eq, open_packed, random_bytes, seal_packed, DataKey, KEY_LEN};
use crate::error::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub const MIN_PASSWORD_CHARS: usize = 8;
const SALT_LEN: usize = 16;
/// 恢复码字母表：去掉易混的 I / O / 0 / 1。
const RECOVERY_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const RECOVERY_CHARS: usize = 25;

/// 与本机绑定的密钥保护（Windows 上为 DPAPI `CryptProtectData`）。
pub trait KeyProtector: Send + Sync {
    fn protect(&self, data: &[u8]) -> Result<Vec<u8>>;
    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>>;
}

/// Argon2id 参数（存于 `kdf_params`，可升级）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    /// 内存（KiB）
    pub m_kib: u32,
    /// 迭代次数
    pub t: u32,
    /// 并行度
    pub p: u32,
}

impl Default for KdfParams {
    /// 计划给的起点：m≈64 MiB、t≈3、p=1；M0 探针按 200–500 ms 实测后调整（§4.5）。
    fn default() -> Self {
        KdfParams {
            m_kib: 64 * 1024,
            t: 3,
            p: 1,
        }
    }
}

pub fn derive_kek(secret: &[u8], salt: &[u8], params: &KdfParams) -> Result<DataKey> {
    let p = argon2::Params::new(params.m_kib, params.t, params.p, Some(KEY_LEN))
        .map_err(|e| CoreError::Crypto(e.to_string()))?;
    let a2 = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, p);
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    a2.hash_password_into(secret, salt, &mut out[..])
        .map_err(|e| CoreError::Crypto(e.to_string()))?;
    DataKey::from_slice(&out[..])
}

pub fn validate_password(pw: &str) -> Result<()> {
    if pw.chars().count() < MIN_PASSWORD_CHARS {
        return Err(CoreError::WeakPassword);
    }
    Ok(())
}

pub fn validate_pin(pin: &str) -> Result<()> {
    let n = pin.chars().count();
    if !(4..=8).contains(&n) || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(CoreError::BadPin);
    }
    Ok(())
}

/// `key_store` 表的唯一一行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyStore {
    pub kdf_salt: Vec<u8>,
    pub kdf_params: KdfParams,
    pub wrapped_by_password: Vec<u8>,
    pub wrapped_by_dpapi: Option<Vec<u8>>,
    pub wrapped_by_recovery: Option<Vec<u8>>,
    pub recovery_salt: Option<Vec<u8>>,
    pub pin_blob: Option<Vec<u8>>,
    pub password_hint: Option<String>,
    pub key_version: i64,
}

fn aad_wrap(kind: &str, key_version: i64) -> Vec<u8> {
    format!("wrap|{kind}|v{key_version}").into_bytes()
}

fn normalize_hint(hint: Option<String>) -> Option<String> {
    hint.map(|h| h.trim().to_string()).filter(|h| !h.is_empty())
}

impl KeyStore {
    /// 首次设置：生成 `K`，用口令（及可用时的本机保护）包裹。
    pub fn create(
        password: &str,
        hint: Option<String>,
        params: KdfParams,
        protector: Option<&dyn KeyProtector>,
    ) -> Result<(DataKey, KeyStore)> {
        validate_password(password)?;
        let key = DataKey::generate();
        let key_version = 1;
        let kdf_salt = random_bytes(SALT_LEN);
        let kek = derive_kek(password.as_bytes(), &kdf_salt, &params)?;
        let wrapped_by_password =
            seal_packed(&kek, key.as_bytes(), &aad_wrap("password", key_version))?;
        let wrapped_by_dpapi = match protector {
            Some(p) => Some(p.protect(key.as_bytes())?),
            None => None,
        };
        let ks = KeyStore {
            kdf_salt,
            kdf_params: params,
            wrapped_by_password,
            wrapped_by_dpapi,
            wrapped_by_recovery: None,
            recovery_salt: None,
            pin_blob: None,
            password_hint: normalize_hint(hint),
            key_version,
        };
        Ok((key, ks))
    }

    /// 用口令解开 `K`。口令不对时 GCM 校验失败，返回 [`CoreError::BadPassword`]。
    pub fn unlock_with_password(&self, password: &str) -> Result<DataKey> {
        let kek = derive_kek(password.as_bytes(), &self.kdf_salt, &self.kdf_params)?;
        let raw = open_packed(
            &kek,
            &self.wrapped_by_password,
            &aad_wrap("password", self.key_version),
        )
        .map_err(|_| CoreError::BadPassword)?;
        DataKey::from_slice(&raw)
    }

    /// 日常启动：用本机保护（DPAPI）解开 `K`。失败即需要走「恢复数据访问」（§6.5）。
    pub fn unlock_with_protector(&self, p: &dyn KeyProtector) -> Result<DataKey> {
        let blob = self
            .wrapped_by_dpapi
            .as_ref()
            .ok_or(CoreError::NeedsRecovery)?;
        let raw = p.unprotect(blob).map_err(|_| CoreError::NeedsRecovery)?;
        DataKey::from_slice(&raw).map_err(|_| CoreError::NeedsRecovery)
    }

    /// 换机 / 重装 / DPAPI 失效后，凭口令或恢复码解开 `K` 再用本机保护重新包裹。
    pub fn rewrap_protector(&mut self, key: &DataKey, p: &dyn KeyProtector) -> Result<()> {
        self.wrapped_by_dpapi = Some(p.protect(key.as_bytes())?);
        Ok(())
    }

    /// 改口令：验证旧口令 → 新盐 + 新口令重新包裹 `K`；正文不重加密（§3.3.4）。
    pub fn change_password(&mut self, old: &str, new: &str, hint: Option<String>) -> Result<()> {
        let key = self.unlock_with_password(old)?;
        self.reset_password(&key, new, hint)
    }

    /// 在已另行验证身份（恢复码 / Windows 身份）的前提下重设口令。调用方负责先完成验证。
    pub fn reset_password(&mut self, key: &DataKey, new: &str, hint: Option<String>) -> Result<()> {
        validate_password(new)?;
        let salt = random_bytes(SALT_LEN);
        let kek = derive_kek(new.as_bytes(), &salt, &self.kdf_params)?;
        self.wrapped_by_password = seal_packed(
            &kek,
            key.as_bytes(),
            &aad_wrap("password", self.key_version),
        )?;
        self.kdf_salt = salt;
        self.password_hint = normalize_hint(hint);
        Ok(())
    }

    /// 生成恢复码并用它再包一份 `K`。恢复码只返回这一次，不落盘。
    pub fn enable_recovery(&mut self, key: &DataKey) -> Result<String> {
        let code = generate_recovery_code();
        let salt = random_bytes(SALT_LEN);
        let kek = derive_kek(
            normalize_recovery(&code).as_bytes(),
            &salt,
            &self.kdf_params,
        )?;
        self.wrapped_by_recovery = Some(seal_packed(
            &kek,
            key.as_bytes(),
            &aad_wrap("recovery", self.key_version),
        )?);
        self.recovery_salt = Some(salt);
        Ok(code)
    }

    pub fn has_recovery(&self) -> bool {
        self.wrapped_by_recovery.is_some()
    }

    pub fn unlock_with_recovery(&self, code: &str) -> Result<DataKey> {
        let (wrapped, salt) = match (&self.wrapped_by_recovery, &self.recovery_salt) {
            (Some(w), Some(s)) => (w, s),
            _ => return Err(CoreError::BadRecoveryCode),
        };
        let kek = derive_kek(normalize_recovery(code).as_bytes(), salt, &self.kdf_params)?;
        let raw = open_packed(&kek, wrapped, &aad_wrap("recovery", self.key_version))
            .map_err(|_| CoreError::BadRecoveryCode)?;
        DataKey::from_slice(&raw)
    }

    pub fn clear_recovery(&mut self) {
        self.wrapped_by_recovery = None;
        self.recovery_salt = None;
    }

    /// 本机 PIN：仅用于本机便捷解锁往日，不参与信封（D1）。
    pub fn set_pin(&mut self, pin: &str, p: &dyn KeyProtector) -> Result<()> {
        validate_pin(pin)?;
        let salt = random_bytes(SALT_LEN);
        let hash = derive_kek(pin.as_bytes(), &salt, &self.kdf_params)?;
        let mut payload = Zeroizing::new(salt);
        payload.extend_from_slice(hash.as_bytes());
        self.pin_blob = Some(p.protect(&payload)?);
        Ok(())
    }

    pub fn has_pin(&self) -> bool {
        self.pin_blob.is_some()
    }

    pub fn verify_pin(&self, pin: &str, p: &dyn KeyProtector) -> Result<bool> {
        let blob = match &self.pin_blob {
            Some(b) => b,
            None => return Ok(false),
        };
        let payload = p.unprotect(blob)?;
        if payload.len() != SALT_LEN + KEY_LEN {
            return Ok(false);
        }
        let (salt, expected) = payload.split_at(SALT_LEN);
        let hash = derive_kek(pin.as_bytes(), salt, &self.kdf_params)?;
        Ok(ct_eq(hash.as_bytes(), expected))
    }

    pub fn clear_pin(&mut self) {
        self.pin_blob = None;
    }

    /// 备份副本里清除与本机绑定的包裹（对他处无用，§3.8）。
    pub fn strip_machine_bound(&mut self) {
        self.wrapped_by_dpapi = None;
        self.pin_blob = None;
    }

    pub fn load(conn: &Connection) -> Result<Option<KeyStore>> {
        let row = conn
            .query_row(
                "SELECT kdf_salt, kdf_params, wrapped_by_password, wrapped_by_dpapi,
                        wrapped_by_recovery, recovery_salt, pin_blob, password_hint, key_version
                   FROM key_store WHERE id = 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, Option<Vec<u8>>>(3)?,
                        r.get::<_, Option<Vec<u8>>>(4)?,
                        r.get::<_, Option<Vec<u8>>>(5)?,
                        r.get::<_, Option<Vec<u8>>>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, i64>(8)?,
                    ))
                },
            )
            .optional()?;
        let Some((kdf_salt, params_json, wbp, wbd, wbr, rs, pin, hint, kv)) = row else {
            return Ok(None);
        };
        Ok(Some(KeyStore {
            kdf_salt,
            kdf_params: serde_json::from_str(&params_json)?,
            wrapped_by_password: wbp,
            wrapped_by_dpapi: wbd,
            wrapped_by_recovery: wbr,
            recovery_salt: rs,
            pin_blob: pin,
            password_hint: hint,
            key_version: kv,
        }))
    }

    pub fn save(&self, conn: &Connection) -> Result<()> {
        conn.execute(
            "INSERT INTO key_store (id, kdf_salt, kdf_params, wrapped_by_password, wrapped_by_dpapi,
                                    wrapped_by_recovery, recovery_salt, pin_blob, password_hint, key_version)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                kdf_salt = excluded.kdf_salt, kdf_params = excluded.kdf_params,
                wrapped_by_password = excluded.wrapped_by_password,
                wrapped_by_dpapi = excluded.wrapped_by_dpapi,
                wrapped_by_recovery = excluded.wrapped_by_recovery,
                recovery_salt = excluded.recovery_salt, pin_blob = excluded.pin_blob,
                password_hint = excluded.password_hint, key_version = excluded.key_version",
            params![
                self.kdf_salt,
                serde_json::to_string(&self.kdf_params)?,
                self.wrapped_by_password,
                self.wrapped_by_dpapi,
                self.wrapped_by_recovery,
                self.recovery_salt,
                self.pin_blob,
                self.password_hint,
                self.key_version,
            ],
        )?;
        Ok(())
    }
}

/// 25 位恢复码，按 5 位一组用 `-` 分隔，约 125 bit 熵。
pub fn generate_recovery_code() -> String {
    let bytes = random_bytes(RECOVERY_CHARS);
    let mut s = String::with_capacity(RECOVERY_CHARS + 4);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && i % 5 == 0 {
            s.push('-');
        }
        s.push(RECOVERY_ALPHABET[(*b as usize) % RECOVERY_ALPHABET.len()] as char);
    }
    s
}

/// 规范化用户输入的恢复码：去掉分隔符与空白、转大写。
pub fn normalize_recovery(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::testutil::{fast_kdf, FakeProtector};

    #[test]
    fn password_unlock_and_change() {
        let (k, mut ks) = KeyStore::create("correct horse", None, fast_kdf(), None).unwrap();
        assert_eq!(
            ks.unlock_with_password("correct horse").unwrap().as_bytes(),
            k.as_bytes()
        );
        assert!(matches!(
            ks.unlock_with_password("wrong pass!"),
            Err(CoreError::BadPassword)
        ));
        ks.change_password("correct horse", "new secret 9", Some("提示".into()))
            .unwrap();
        assert!(ks.unlock_with_password("correct horse").is_err());
        assert_eq!(
            ks.unlock_with_password("new secret 9").unwrap().as_bytes(),
            k.as_bytes()
        );
    }

    #[test]
    fn short_password_rejected() {
        assert!(matches!(
            KeyStore::create("1234567", None, fast_kdf(), None),
            Err(CoreError::WeakPassword)
        ));
    }

    #[test]
    fn protector_and_machine_change() {
        let here = FakeProtector { machine: 1 };
        let there = FakeProtector { machine: 2 };
        let (k, mut ks) = KeyStore::create("password-1", None, fast_kdf(), Some(&here)).unwrap();
        assert_eq!(
            ks.unlock_with_protector(&here).unwrap().as_bytes(),
            k.as_bytes()
        );
        // 换机：DPAPI 解不开 → 需要恢复
        assert!(matches!(
            ks.unlock_with_protector(&there),
            Err(CoreError::NeedsRecovery)
        ));
        let k2 = ks.unlock_with_password("password-1").unwrap();
        ks.rewrap_protector(&k2, &there).unwrap();
        assert_eq!(
            ks.unlock_with_protector(&there).unwrap().as_bytes(),
            k.as_bytes()
        );
    }

    #[test]
    fn recovery_code_unlocks() {
        let (k, mut ks) = KeyStore::create("password-1", None, fast_kdf(), None).unwrap();
        let code = ks.enable_recovery(&k).unwrap();
        assert_eq!(code.len(), 29);
        let typed = code.to_lowercase().replace('-', " ");
        assert_eq!(
            ks.unlock_with_recovery(&typed).unwrap().as_bytes(),
            k.as_bytes()
        );
        assert!(matches!(
            ks.unlock_with_recovery("AAAAA-AAAAA"),
            Err(CoreError::BadRecoveryCode)
        ));
    }

    #[test]
    fn pin_is_machine_bound() {
        let here = FakeProtector { machine: 1 };
        let (_k, mut ks) = KeyStore::create("password-1", None, fast_kdf(), Some(&here)).unwrap();
        assert!(matches!(ks.set_pin("12ab", &here), Err(CoreError::BadPin)));
        ks.set_pin("2468", &here).unwrap();
        assert!(ks.verify_pin("2468", &here).unwrap());
        assert!(!ks.verify_pin("1357", &here).unwrap());
        ks.strip_machine_bound();
        assert!(!ks.has_pin());
        assert!(ks.wrapped_by_dpapi.is_none());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        let (_k, ks) =
            KeyStore::create("password-1", Some(" 小时候的猫 ".into()), fast_kdf(), None).unwrap();
        ks.save(store.conn()).unwrap();
        let loaded = KeyStore::load(store.conn()).unwrap().unwrap();
        assert_eq!(loaded, ks);
        assert_eq!(loaded.password_hint.as_deref(), Some("小时候的猫"));
    }
}
