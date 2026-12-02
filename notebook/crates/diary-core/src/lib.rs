//! My Diary 平台无关核心（plan-v1.3 §4）。
//!
//! 本 crate 不依赖 Tauri 与 Windows API，可在任何系统上编译和单测：
//! - [`time`]：`Moment` / `Clock` 抽象与逻辑日（§3.1.1、§4.4「Clock 抽象」）；
//! - [`reconcile`]：所有「到点逻辑」的唯一入口（§4.4）；
//! - [`crypto`] / [`envelope`]：AES-256-GCM（AAD）与密钥信封（§3.3.3、§4.5）；
//! - [`store`]：SQLite 连接、迁移与 `app_state`（§4.3、§4.7）；
//! - [`entries`] / [`drafts`] / [`marks`]：日记、草稿、无事可记与提醒日志；
//! - [`todos`]：待办（§3.10）；
//! - [`unlock`] / [`guard`]：解锁退避与权限守卫（§3.3.2、§4.6）；
//! - [`backup`]：库副本备份与恢复（§3.8、§4.5）；
//! - [`service`]：供桌面外壳调用的门面 `Core`；[`actor`]：单写连接的 DB actor（§4.7）。
//!
//! Windows 专属能力（DPAPI、电源 / 会话事件、勿扰检测）在 `src-tauri` 中实现，
//! 通过 [`envelope::KeyProtector`] 注入。

pub mod actor;
pub mod backup;
pub mod config;
pub mod crypto;
pub mod drafts;
pub mod entries;
pub mod envelope;
pub mod error;
pub mod guard;
pub mod marks;
pub mod reconcile;
pub mod service;
pub mod store;
pub mod time;
pub mod todos;
pub mod unlock;

pub use error::{CoreError, Result};

#[cfg(test)]
pub(crate) mod testutil;
