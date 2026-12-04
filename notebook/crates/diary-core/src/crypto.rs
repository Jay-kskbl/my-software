//! 正文加密（plan §3.3.3）：AES-256-GCM，随机 12 字节 nonce，AAD 绑定记录身份。
//!
//! AAD 在计划的 `id ‖ entry_date ‖ enc_ver` 之前再加一个域前缀（`entry|` / `todo|` / `draft|`），
//! 防止不同表之间的密文被互相搬运；字段之间用 `|` 分隔，UUID 与日期都是定长文本，不存在歧义。

use crate::error::{CoreError, Result};
use aes_gcm::aead::generic_array::GenericArray;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::Aes256Gcm;
use rand::rngs::OsRng;
use rand::RngCore;
use std::fmt;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 12;
/// 当前算法 / 密钥版本（`enc_ver` 列）。
pub const ENC_VER: i64 = 1;

/// 数据密钥 `K`（或由口令派生的 `KEK`）。离开作用域即清零；`Debug` 不输出内容。
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct DataKey([u8; KEY_LEN]);

impl DataKey {
    pub fn generate() -> Self {
        let mut k = DataKey([0u8; KEY_LEN]);
        OsRng.fill_bytes(&mut k.0);
        k
    }

    pub fn from_slice(b: &[u8]) -> Result<Self> {
        if b.len() != KEY_LEN {
            return Err(CoreError::Crypto("密钥长度不对".into()));
        }
        let mut k = DataKey([0u8; KEY_LEN]);
        k.0.copy_from_slice(b);
        Ok(k)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    fn cipher(&self) -> Result<Aes256Gcm> {
        Aes256Gcm::new_from_slice(&self.0).map_err(|_| CoreError::Crypto("密钥长度不对".into()))
    }
}

impl fmt::Debug for DataKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DataKey(**)")
    }
}

/// 一次加密的结果：nonce 与密文（含 16 字节 GCM 标签）。
#[derive(Clone, Debug)]
pub struct Sealed {
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

pub fn seal(key: &DataKey, plaintext: &[u8], aad: &[u8]) -> Result<Sealed> {
    let mut nonce = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce);
    let ciphertext = key
        .cipher()?
        .encrypt(
            GenericArray::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CoreError::Crypto("加密失败".into()))?;
    Ok(Sealed {
        nonce: nonce.to_vec(),
        ciphertext,
    })
}

pub fn open(
    key: &DataKey,
    nonce: &[u8],
    ciphertext: &[u8],
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    if nonce.len() != NONCE_LEN {
        return Err(CoreError::Decrypt);
    }
    let plain = key
        .cipher()?
        .decrypt(
            GenericArray::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| CoreError::Decrypt)?;
    Ok(Zeroizing::new(plain))
}

/// 解密为 UTF-8 文本。返回的 `String` 由调用方负责尽快丢弃（不进日志）。
pub fn open_string(key: &DataKey, nonce: &[u8], ciphertext: &[u8], aad: &[u8]) -> Result<String> {
    let plain = open(key, nonce, ciphertext, aad)?;
    String::from_utf8(plain.to_vec()).map_err(|_| CoreError::Decrypt)
}

/// 「nonce ‖ 密文」打包成一个 BLOB（用于密钥包裹）。
pub fn seal_packed(key: &DataKey, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let s = seal(key, plaintext, aad)?;
    let mut out = s.nonce;
    out.extend_from_slice(&s.ciphertext);
    Ok(out)
}

pub fn open_packed(key: &DataKey, packed: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if packed.len() <= NONCE_LEN {
        return Err(CoreError::Decrypt);
    }
    let (nonce, ct) = packed.split_at(NONCE_LEN);
    open(key, nonce, ct, aad)
}

pub fn aad_entry(id: &str, entry_date: &str, enc_ver: i64) -> Vec<u8> {
    format!("entry|{id}|{entry_date}|{enc_ver}").into_bytes()
}

pub fn aad_todo(id: &str, start_date: &str, enc_ver: i64) -> Vec<u8> {
    format!("todo|{id}|{start_date}|{enc_ver}").into_bytes()
}

pub fn aad_draft(slot: &str) -> Vec<u8> {
    format!("draft|{slot}").into_bytes()
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    OsRng.fill_bytes(&mut v);
    v
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// 常量时间比较（用于 PIN 哈希比对）。
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_aad_binding() {
        let k = DataKey::generate();
        let aad = aad_entry("id-1", "2026-12-01", ENC_VER);
        let s = seal(&k, "今天的草地".as_bytes(), &aad).unwrap();
        assert_eq!(
            open_string(&k, &s.nonce, &s.ciphertext, &aad).unwrap(),
            "今天的草地"
        );
        // 改日期（AAD 变化）即解密失败：AC-20
        let moved = aad_entry("id-1", "2026-11-30", ENC_VER);
        assert!(matches!(
            open(&k, &s.nonce, &s.ciphertext, &moved),
            Err(CoreError::Decrypt)
        ));
        // 换密钥同样失败
        assert!(open(&DataKey::generate(), &s.nonce, &s.ciphertext, &aad).is_err());
    }

    #[test]
    fn ciphertext_has_no_plaintext() {
        let k = DataKey::generate();
        let s = seal(&k, "天苍苍野茫茫".as_bytes(), b"x").unwrap();
        let needle = "天苍苍".as_bytes();
        assert!(!s.ciphertext.windows(needle.len()).any(|w| w == needle));
    }

    #[test]
    fn packed_roundtrip() {
        let k = DataKey::generate();
        let p = seal_packed(&k, b"secret", b"aad").unwrap();
        assert_eq!(&open_packed(&k, &p, b"aad").unwrap()[..], b"secret");
        assert!(open_packed(&k, &p, b"other").is_err());
    }
}
