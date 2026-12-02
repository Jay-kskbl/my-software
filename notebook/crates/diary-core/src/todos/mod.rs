//! 待办事项（plan §3.10，D7–D12）。
//!
//! - [`model`]：字段与取值（优先级、到期、重复规则）；
//! - [`arrange`]：分组（已逾期 / 今天 / 之后）与组内排序——待办页与悬浮条共用的纯函数（§3.10.4）；
//! - [`repeat`]：任务型重复的「下一次到期」计算（§3.10.5）；
//! - [`repo`]：SQLite 读写与加解密（AAD = `todo|id|start_date|enc_ver`）。
//!
//! 待办是持续任务清单：不绑日期、不随日界线封存、不进 `EntryCache`、不参与年度归档；
//! 唯一的口令门禁是「私密待办」，由 [`crate::service`] 统一把关。

pub mod arrange;
pub mod model;
pub mod repeat;
pub mod repo;
