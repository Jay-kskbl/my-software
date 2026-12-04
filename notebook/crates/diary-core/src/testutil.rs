//! 单测辅助：时间构造、测试库、测试用密钥保护器。

use crate::envelope::{KdfParams, KeyProtector};
use crate::error::{CoreError, Result};
use chrono::{NaiveDate, NaiveDateTime};
use zeroize::Zeroizing;

/// `"2026-12-02 12:05"` → NaiveDateTime。
pub fn dt(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S"))
        .expect("测试时间格式应为 YYYY-MM-DD HH:MM[:SS]")
}

pub fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").expect("测试日期格式应为 YYYY-MM-DD")
}

/// 测试用的极快 KDF 参数（Argon2 最小合法参数），生产代码不得使用。
pub fn fast_kdf() -> KdfParams {
    KdfParams {
        m_kib: 64,
        t: 1,
        p: 1,
    }
}

/// 模拟 DPAPI：与「本机」绑定的可逆变换。`machine` 不同即解不开（模拟换机）。
pub struct FakeProtector {
    pub machine: u8,
}

impl KeyProtector for FakeProtector {
    fn protect(&self, data: &[u8]) -> Result<Vec<u8>> {
        let mut out = vec![0xD9, self.machine];
        out.extend(data.iter().map(|b| b ^ 0x5A ^ self.machine));
        Ok(out)
    }

    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        if blob.len() < 2 || blob[0] != 0xD9 || blob[1] != self.machine {
            return Err(CoreError::Protector(
                "模拟 DPAPI：不是本机包裹的数据".into(),
            ));
        }
        Ok(Zeroizing::new(
            blob[2..].iter().map(|b| b ^ 0x5A ^ self.machine).collect(),
        ))
    }
}
