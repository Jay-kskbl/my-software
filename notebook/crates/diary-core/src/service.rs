//! 门面 `Core`：桌面外壳（Tauri 命令）只通过它访问数据。所有守卫在这里统一执行（plan §4.6）：
//!
//! | 层级 | 规则 |
//! | --- | --- |
//! | 免口令（开放区） | 目标记录 `entry_date == open_day`，越界拒绝；写入前后各 reconcile 一次 |
//! | 提醒窗专用 | 只写 `open_day − 1`，凭 10 分钟内有效的内存 token 更正 / 撤销，不返回任何已有历史 |
//! | 待办（免口令） | 不受 `open_day` 限制；未解锁时私密项只返回占位、修改一律拒绝；quick / reminder 永不返回私密项 |
//! | 需解锁 | 往日读取、改口令、重置日期基准、恢复码与 PIN 管理等 |
//!
//! `Core` 不是 `Sync`，由 [`crate::actor::DbHandle`] 独占；每次调用后外壳用 [`Core::take_effects`]
//! 取走 reconcile 产生的效果（封存、提醒……）去驱动界面。

use crate::backup::{self, BackupInfo};
use crate::config::EngineConfig;
use crate::crypto::{random_bytes, DataKey};
use crate::drafts::{self, Draft, DraftSlot};
use crate::entries::{self, Entry, Source};
use crate::envelope::{KdfParams, KeyProtector, KeyStore};
use crate::error::{CoreError, Result};
use crate::guard::{require_channel, require_open_day, require_unlocked, Channel};
use crate::marks::{self, Outcome};
use crate::reconcile::{self, seal_boundary_ms, Effect, EngineState, Trigger};
use crate::store::Store;
use crate::time::{
    day_start_local, logical_date, midnight, next_day, prev_day, Clock, Moment, Slot, MS_PER_MINUTE,
};
use crate::todos::arrange::{arrange, classify, focus_candidates, overdue_days, Group};
use crate::todos::model::{Due, NewTodo, Priority, RepeatRule, TodoItem, TodoMeta, TodoPatch};
use crate::todos::repo as todo_repo;
use crate::unlock::{self, Access, Gate};
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;

/// 补记后可「继续编辑 / 撤销」的时长（§3.4.4）。
pub const MAKEUP_EDIT_MS: i64 = 10 * MS_PER_MINUTE;

const MAIN: &[Channel] = &[Channel::Main];
const MAIN_QUICK: &[Channel] = &[Channel::Main, Channel::Quick];
const REMINDER: &[Channel] = &[Channel::Reminder];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreStatus {
    /// 首次启动，需要三步引导
    NeedsSetup,
    /// 有库但本机保护解不开（换机 / 重装 / 重置 Windows 密码），需要口令或恢复码（§6.5）
    NeedsRecovery,
    Ready,
}

#[derive(Clone, Debug, Serialize)]
pub struct OpenDayInfo {
    pub open_day: NaiveDate,
    pub logical_today: NaiveDate,
    /// 下一次封存的时刻（UTC 毫秒），今日页「距封存」倒计时用
    pub seal_at_ms: i64,
    pub rollover_hour: u8,
    /// 子夜已过但仍在写：这条仍记到 open_day
    pub deferred: bool,
    pub clock_check_pending: bool,
    pub clock_behind_days: i64,
    /// 刚把日界线调晚导致当前时刻暂时早于新日界线，正在等待今日新日界线到来（非时钟回拨）。
    pub rollover_waiting: bool,
    pub reminder_level: u8,
    pub today_count: i64,
    pub today_chars: i64,
    pub unlocked: bool,
    /// 自动落锁时刻（未解锁为 None）
    pub lock_at_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum UnlockOutcome {
    /// 解锁成功；`recent_failures` 为上次成功以来的失败时刻
    Unlocked { recent_failures: Vec<i64> },
    /// 口令不对，还可尝试 `remaining` 次
    Wrong { remaining: u32 },
    /// 需要等待
    Wait { until_ms: i64 },
}

/// 发给前端的待办。私密且未解锁时 `locked = true`，除 id / 分组 / 位置外一律为空（D11）。
#[derive(Clone, Debug, Serialize)]
pub struct TodoDto {
    pub id: String,
    pub parent_id: Option<String>,
    pub locked: bool,
    /// 单行密文或 AAD 校验失败（只影响本条，AC-34）。
    #[serde(default)]
    pub decrypt_failed: bool,
    pub is_private: bool,
    pub group: Option<Group>,
    pub position: i64,
    pub text: Option<String>,
    pub start_date: Option<NaiveDate>,
    /// 开始至今的天数（「11月28日起 · 已 4 天」）
    pub days_since_start: Option<i64>,
    pub priority: Option<Priority>,
    pub due: Option<Due>,
    pub overdue_days: Option<i64>,
    pub remind_at: Option<i64>,
    pub repeat: Option<RepeatRule>,
    pub series_id: Option<String>,
    pub done_at: Option<i64>,
    pub subtasks_total: i64,
    pub subtasks_done: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TodoOverview {
    pub overdue: Vec<TodoDto>,
    pub today: Vec<TodoDto>,
    pub later: Vec<TodoDto>,
    /// 侧栏角标：已逾期的未完成项（含私密，不泄露内容）
    pub overdue_count: usize,
    pub unlocked: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct TodoFocus {
    pub item: TodoDto,
    /// 当前是第几条（从 0 开始）与候选总数，供「›」换一条
    pub index: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct ToggleResult {
    pub done: bool,
    pub done_at: Option<i64>,
    pub spawned: Option<String>,
    pub retracted: Option<String>,
    pub kept_successor: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MakeupReceipt {
    pub token: String,
    pub day: NaiveDate,
    pub entry_id: String,
    pub editable_until_ms: i64,
}

struct MakeupToken {
    token: String,
    entry_id: String,
    expires_ms: i64,
}

pub struct Core {
    store: Store,
    clock: Arc<dyn Clock>,
    protector: Option<Arc<dyn KeyProtector>>,
    kdf: KdfParams,
    cfg: EngineConfig,
    key: Option<DataKey>,
    has_keystore: bool,
    access: Access,
    makeup: Option<MakeupToken>,
    pending: Vec<Effect>,
}

impl Core {
    /// 打开数据库并尝试用本机保护（DPAPI）解开数据密钥。
    pub fn open(
        path: &Path,
        clock: Arc<dyn Clock>,
        protector: Option<Arc<dyn KeyProtector>>,
    ) -> Result<Core> {
        Core::with_store(Store::open(path)?, clock, protector, KdfParams::default())
    }

    pub fn with_store(
        store: Store,
        clock: Arc<dyn Clock>,
        protector: Option<Arc<dyn KeyProtector>>,
        kdf: KdfParams,
    ) -> Result<Core> {
        let cfg = EngineConfig::load(store.conn())?;
        let ks = KeyStore::load(store.conn())?;
        let key = match (&ks, &protector) {
            (Some(ks), Some(p)) => ks.unlock_with_protector(p.as_ref()).ok(),
            _ => None,
        };
        Ok(Core {
            has_keystore: ks.is_some(),
            store,
            clock,
            protector,
            kdf,
            cfg,
            key,
            access: Access::Locked,
            makeup: None,
            pending: Vec::new(),
        })
    }

    pub fn status(&self) -> CoreStatus {
        if self.key.is_some() {
            CoreStatus::Ready
        } else if self.has_keystore {
            CoreStatus::NeedsRecovery
        } else {
            CoreStatus::NeedsSetup
        }
    }

    pub fn config(&self) -> &EngineConfig {
        &self.cfg
    }

    pub fn access(&self) -> Access {
        self.access
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    fn now(&self) -> Moment {
        self.clock.now()
    }

    fn key(&self) -> Result<&DataKey> {
        match &self.key {
            Some(k) => Ok(k),
            None if self.has_keystore => Err(CoreError::NeedsRecovery),
            None => Err(CoreError::NotInitialized),
        }
    }

    fn state(&self) -> Result<EngineState> {
        EngineState::load(self.store.conn())?.ok_or(CoreError::NotInitialized)
    }

    fn open_day(&self) -> Result<NaiveDate> {
        Ok(self.state()?.open_day)
    }

    /// 取走累积的效果（每次命令后由外壳调用）。
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.pending)
    }

    // ------------------------------------------------------------------ 首次设置与恢复

    /// 首次设置第 ③ 步（§3.3.1）：创建数据密钥与信封、初始化开放日。
    pub fn setup(&mut self, password: &str, hint: Option<String>) -> Result<()> {
        if self.has_keystore {
            return Err(CoreError::AlreadyInitialized);
        }
        let now = self.now();
        let (key, ks) = KeyStore::create(password, hint, self.kdf, self.protector.as_deref())?;
        let cfg = self.cfg.clone();
        let tx = self.store.conn_mut().transaction()?;
        ks.save(&tx)?;
        if EngineState::load(&tx)?.is_none() {
            EngineState::init(&tx, now, &cfg)?;
        }
        tx.commit()?;
        self.key = Some(key);
        self.has_keystore = true;
        Ok(())
    }

    /// 「需要口令来恢复数据访问」：凭口令或恢复码解开 `K`，再用本机保护重新包裹（§3.3.4、§6.5）。
    pub fn recover(&mut self, secret: backup::Secret<'_>) -> Result<()> {
        let mut ks = KeyStore::load(self.store.conn())?.ok_or(CoreError::NotInitialized)?;
        let key = match secret {
            backup::Secret::Password(p) => ks.unlock_with_password(p)?,
            backup::Secret::RecoveryCode(c) => ks.unlock_with_recovery(c)?,
        };
        if let Some(p) = &self.protector {
            ks.rewrap_protector(&key, p.as_ref())?;
            ks.save(self.store.conn())?;
        }
        if EngineState::load(self.store.conn())?.is_none() {
            let (now, cfg) = (self.now(), self.cfg.clone());
            EngineState::init(self.store.conn(), now, &cfg)?;
        }
        self.key = Some(key);
        Ok(())
    }

    // ------------------------------------------------------------------ 时间引擎

    fn run_reconcile(&mut self, why: Trigger) -> Result<()> {
        if self.key.is_none() {
            return Ok(());
        }
        let now = self.now();
        let cfg = self.cfg.clone();
        let tx = self.store.conn_mut().transaction()?;
        let fx = reconcile::reconcile(&tx, now, why, &cfg)?;
        tx.commit()?;
        self.pending.extend(fx);
        Ok(())
    }

    /// 启动 / 唤醒 / 会话解锁 / 心跳时调用；同时检查闲置自动落锁。
    pub fn reconcile(&mut self, why: Trigger) -> Result<Vec<Effect>> {
        self.run_reconcile(why)?;
        let now = self.now();
        if self
            .access
            .idle_expired(now.epoch_ms, self.cfg.auto_lock_minutes)
        {
            self.lock();
        }
        Ok(self.take_effects())
    }

    /// 「时间没问题，继续」。
    pub fn confirm_clock(&mut self) -> Result<Vec<Effect>> {
        self.reconcile(Trigger::UserConfirm)
    }

    /// 「改记到新的一天」：跨零点延后封存时用户主动推进。
    pub fn force_advance(&mut self) -> Result<Vec<Effect>> {
        let now = self.now();
        let cfg = self.cfg.clone();
        let tx = self.store.conn_mut().transaction()?;
        let fx = reconcile::force_advance(&tx, now, &cfg)?;
        tx.commit()?;
        self.pending.extend(fx);
        Ok(self.take_effects())
    }

    pub fn open_day_info(&self) -> Result<OpenDayInfo> {
        let now = self.now();
        let st = self.state()?;
        let logical = logical_date(now.local, self.cfg.day_rollover_hour);
        let (today_count, today_chars) = entries::day_stats(self.store.conn(), st.open_day)?;
        let rollover_waiting = st.is_rollover_waiting(now, &self.cfg);
        Ok(OpenDayInfo {
            open_day: st.open_day,
            logical_today: logical,
            seal_at_ms: seal_boundary_ms(st.open_day, now, &self.cfg),
            rollover_hour: self.cfg.day_rollover_hour,
            deferred: st.clock_check_pending.is_none() && logical > st.open_day,
            clock_check_pending: st.clock_check_pending.is_some(),
            clock_behind_days: if logical < st.open_day && !rollover_waiting {
                (st.open_day - logical).num_days()
            } else {
                0
            },
            rollover_waiting,
            reminder_level: st.reminder_level,
            today_count,
            today_chars,
            unlocked: self.access.is_unlocked(),
            lock_at_ms: self.access.lock_at(self.cfg.auto_lock_minutes),
        })
    }

    pub fn settings(&self) -> EngineConfig {
        self.cfg.clone()
    }

    /// 修改引擎设置（主窗口）。改日界线后立即 reconcile 一次。
    pub fn update_settings(&mut self, ch: Channel, cfg: EngineConfig) -> Result<()> {
        require_channel(ch, MAIN)?;
        let rollover_increased = cfg.day_rollover_hour > self.cfg.day_rollover_hour;
        cfg.save(self.store.conn())?;
        self.cfg = cfg;
        if rollover_increased {
            let now = self.now();
            reconcile::mark_rollover_hold(self.store.conn(), now, &self.cfg)?;
        }
        self.run_reconcile(Trigger::Write)
    }

    /// 手动恢复被降频 / 暂停的提醒。
    pub fn resume_reminders(&mut self, ch: Channel) -> Result<()> {
        require_channel(ch, MAIN)?;
        if reconcile::reset_reminder_level(self.store.conn())? {
            self.pending.push(Effect::ReminderLevelChanged { level: 0 });
        }
        Ok(())
    }

    /// 「重置日期基准」（需解锁，§3.1.3 第 6 条）。
    pub fn rebase_open_day(&mut self, ch: Channel, day: NaiveDate) -> Result<()> {
        require_channel(ch, MAIN)?;
        require_unlocked(&self.access)?;
        let (now, cfg) = (self.now(), self.cfg.clone());
        reconcile::rebase_open_day(self.store.conn(), day, now, &cfg)
    }

    // ------------------------------------------------------------------ 今日开放区

    pub fn today_list(&mut self, ch: Channel) -> Result<Vec<Entry>> {
        require_channel(ch, MAIN_QUICK)?;
        let day = self.open_day()?;
        entries::list_day(self.store.conn(), self.key()?, day)
    }

    /// 记下一条：写入前 reconcile 定 `entry_date = open_day`；可同时清掉对应草稿；写入后再 reconcile。
    pub fn today_create(&mut self, ch: Channel, text: &str, clear_draft: bool) -> Result<Entry> {
        require_channel(ch, MAIN_QUICK)?;
        self.run_reconcile(Trigger::Write)?;
        let day = self.open_day()?;
        let now = self.now();
        let (source, slot) = match ch {
            Channel::Quick => (Source::Quick, DraftSlot::Quick),
            _ => (Source::Main, DraftSlot::Main),
        };
        let key = self.key()?.clone();
        let tx = self.store.conn_mut().transaction()?;
        let e = entries::insert(&tx, &key, day, text, source, now.epoch_ms)?;
        if clear_draft {
            drafts::clear(&tx, slot)?;
        }
        tx.commit()?;
        self.run_reconcile(Trigger::Write)?;
        Ok(e)
    }

    fn require_open_entry(&self, id: &str, want_deleted: bool) -> Result<()> {
        let (day, deleted_at) =
            entries::date_of(self.store.conn(), id)?.ok_or(CoreError::NotFound)?;
        require_open_day(day, self.open_day()?)?;
        if deleted_at.is_some() != want_deleted {
            return Err(CoreError::NotFound);
        }
        Ok(())
    }

    pub fn today_update(&mut self, ch: Channel, id: &str, text: &str) -> Result<Entry> {
        require_channel(ch, MAIN_QUICK)?;
        self.run_reconcile(Trigger::Write)?;
        self.require_open_entry(id, false)?;
        let now = self.now();
        entries::update_text(self.store.conn(), self.key()?, id, text, now.epoch_ms)
    }

    pub fn today_delete(&mut self, ch: Channel, id: &str) -> Result<()> {
        require_channel(ch, MAIN_QUICK)?;
        self.run_reconcile(Trigger::Write)?;
        self.require_open_entry(id, false)?;
        entries::soft_delete(self.store.conn(), id, self.now().epoch_ms)
    }

    pub fn today_restore(&mut self, ch: Channel, id: &str) -> Result<()> {
        require_channel(ch, MAIN_QUICK)?;
        self.run_reconcile(Trigger::Write)?;
        self.require_open_entry(id, true)?;
        entries::restore(self.store.conn(), id)
    }

    /// 今日页「最近删除」（只列开放日）。
    pub fn today_trash(&mut self, ch: Channel) -> Result<Vec<Entry>> {
        require_channel(ch, MAIN)?;
        let day = self.open_day()?;
        entries::list_trash_day(self.store.conn(), self.key()?, day)
    }

    /// 永久删除开放日回收站里的一条（界面二次确认）。
    pub fn today_purge(&mut self, ch: Channel, id: &str) -> Result<()> {
        require_channel(ch, MAIN)?;
        self.require_open_entry(id, true)?;
        entries::purge(self.store.conn(), id)
    }

    // ------------------------------------------------------------------ 草稿

    fn draft_slot_for(ch: Channel) -> DraftSlot {
        match ch {
            Channel::Quick => DraftSlot::Quick,
            Channel::Main => DraftSlot::Main,
            Channel::Reminder => DraftSlot::Makeup,
        }
    }

    pub fn draft_save(&mut self, ch: Channel, text: &str) -> Result<()> {
        let now = self.now();
        drafts::save(
            self.store.conn(),
            self.key()?,
            Core::draft_slot_for(ch),
            text,
            now.epoch_ms,
        )
    }

    pub fn draft_load(&self, ch: Channel) -> Result<Option<Draft>> {
        drafts::load(self.store.conn(), self.key()?, Core::draft_slot_for(ch))
    }

    pub fn draft_clear(&mut self, ch: Channel) -> Result<()> {
        drafts::clear(self.store.conn(), Core::draft_slot_for(ch))
    }

    // ------------------------------------------------------------------ 解锁与落锁

    fn after_unlock(&mut self, ok: bool) -> Result<UnlockOutcome> {
        let now = self.now().epoch_ms;
        if ok {
            let recent_failures = unlock::record_success(self.store.conn(), now)?;
            self.access = Access::unlocked_at(now);
            Ok(UnlockOutcome::Unlocked { recent_failures })
        } else {
            Ok(match unlock::record_failure(self.store.conn(), now)? {
                Gate::Open { remaining } => UnlockOutcome::Wrong { remaining },
                Gate::Wait { until_ms } => UnlockOutcome::Wait { until_ms },
            })
        }
    }

    fn check_gate(&self) -> Result<Option<UnlockOutcome>> {
        Ok(
            match unlock::gate(self.store.conn(), self.now().epoch_ms)? {
                Gate::Wait { until_ms } => Some(UnlockOutcome::Wait { until_ms }),
                Gate::Open { .. } => None,
            },
        )
    }

    /// 口令解锁往日（Argon2 约 200–500 ms，在 actor 线程上执行）。
    pub fn unlock_password(&mut self, ch: Channel, password: &str) -> Result<UnlockOutcome> {
        require_channel(ch, MAIN)?;
        if let Some(wait) = self.check_gate()? {
            return Ok(wait);
        }
        let ks = KeyStore::load(self.store.conn())?.ok_or(CoreError::NotInitialized)?;
        let ok = match ks.unlock_with_password(password) {
            Ok(_) => true,
            Err(CoreError::BadPassword) => false,
            Err(e) => return Err(e),
        };
        self.after_unlock(ok)
    }

    /// 本机 PIN 解锁（仅本机便捷，不参与信封）。
    pub fn unlock_pin(&mut self, ch: Channel, pin: &str) -> Result<UnlockOutcome> {
        require_channel(ch, MAIN)?;
        if let Some(wait) = self.check_gate()? {
            return Ok(wait);
        }
        let p = self
            .protector
            .clone()
            .ok_or_else(|| CoreError::Protector("本机不支持 PIN".into()))?;
        let ks = KeyStore::load(self.store.conn())?.ok_or(CoreError::NotInitialized)?;
        let ok = ks.verify_pin(pin, p.as_ref())?;
        self.after_unlock(ok)
    }

    /// 落锁：点击锁定 · 关闭主窗口 · Win+L · 闲置超时（§3.3.2）。
    pub fn lock(&mut self) {
        self.access = Access::Locked;
    }

    pub fn password_hint(&self) -> Result<Option<String>> {
        Ok(KeyStore::load(self.store.conn())?.and_then(|k| k.password_hint))
    }

    /// 改口令（需解锁）。旧备份仍需旧口令（§3.8）。
    pub fn change_password(
        &mut self,
        ch: Channel,
        old: &str,
        new: &str,
        hint: Option<String>,
    ) -> Result<()> {
        require_channel(ch, MAIN)?;
        require_unlocked(&self.access)?;
        let mut ks = KeyStore::load(self.store.conn())?.ok_or(CoreError::NotInitialized)?;
        ks.change_password(old, new, hint)?;
        ks.save(self.store.conn())
    }

    /// 生成（或重新生成）恢复码，只返回这一次（需解锁）。
    pub fn enable_recovery_code(&mut self, ch: Channel) -> Result<String> {
        require_channel(ch, MAIN)?;
        require_unlocked(&self.access)?;
        let key = self.key()?.clone();
        let mut ks = KeyStore::load(self.store.conn())?.ok_or(CoreError::NotInitialized)?;
        let code = ks.enable_recovery(&key)?;
        ks.save(self.store.conn())?;
        Ok(code)
    }

    /// 设置本机 PIN（需解锁）；传 `None` 清除。
    pub fn set_pin(&mut self, ch: Channel, pin: Option<&str>) -> Result<()> {
        require_channel(ch, MAIN)?;
        require_unlocked(&self.access)?;
        let mut ks = KeyStore::load(self.store.conn())?.ok_or(CoreError::NotInitialized)?;
        match pin {
            Some(pin) => {
                let p = self
                    .protector
                    .clone()
                    .ok_or_else(|| CoreError::Protector("本机不支持 PIN".into()))?;
                ks.set_pin(pin, p.as_ref())?;
            }
            None => ks.clear_pin(),
        }
        ks.save(self.store.conn())
    }

    // ------------------------------------------------------------------ 往日（M3 起扩充）

    /// 读取往日某一天（需解锁；只读封存区，开放日请用 today_list）。
    pub fn history_day(&mut self, ch: Channel, day: NaiveDate) -> Result<Vec<Entry>> {
        require_channel(ch, MAIN)?;
        require_unlocked(&self.access)?;
        if day >= self.open_day()? {
            return Err(CoreError::Invalid("开放日请在「今日」查看".into()));
        }
        let now = self.now().epoch_ms;
        self.access.touch(now);
        entries::list_day(self.store.conn(), self.key()?, day)
    }

    // ------------------------------------------------------------------ 补记提醒卡（reminder 窗口）

    fn yesterday(&self) -> Result<NaiveDate> {
        Ok(prev_day(self.open_day()?))
    }

    /// 提醒卡上显示的日期必须仍是「昨天」：卡片排队期间或开着跨过日界线后，
    /// 旧卡的操作一律拒绝，避免把文字写进另一天。
    fn require_card_day(&self, day: NaiveDate) -> Result<NaiveDate> {
        let y = self.yesterday()?;
        if day != y {
            return Err(CoreError::Invalid(
                "这张提醒已过期（日期已经变了），请关掉它".into(),
            ));
        }
        Ok(y)
    }

    fn valid_token(&self, token: &str) -> Result<String> {
        match &self.makeup {
            Some(t) if t.token == token && self.now().epoch_ms < t.expires_ms => {
                Ok(t.entry_id.clone())
            }
            _ => Err(CoreError::TokenExpired),
        }
    }

    /// 就地补记昨日：只写 `open_day − 1`（且须与卡片上的 `day` 一致），返回 10 分钟内有效的 token（§3.4.4）。
    pub fn makeup_submit(
        &mut self,
        ch: Channel,
        day: NaiveDate,
        text: &str,
    ) -> Result<MakeupReceipt> {
        require_channel(ch, REMINDER)?;
        self.run_reconcile(Trigger::Write)?;
        let y = self.require_card_day(day)?;
        let now = self.now();
        let key = self.key()?.clone();
        let tx = self.store.conn_mut().transaction()?;
        let e = entries::insert(&tx, &key, y, text, Source::Makeup, now.epoch_ms)?;
        marks::resolve_shown(&tx, y, Outcome::MadeUp)?;
        drafts::clear(&tx, DraftSlot::Makeup)?;
        tx.commit()?;
        if reconcile::reset_reminder_level(self.store.conn())? {
            self.pending.push(Effect::ReminderLevelChanged { level: 0 });
        }
        let token = random_bytes(16)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let receipt = MakeupReceipt {
            token: token.clone(),
            day: y,
            entry_id: e.id.clone(),
            editable_until_ms: now.epoch_ms + MAKEUP_EDIT_MS,
        };
        self.makeup = Some(MakeupToken {
            token,
            entry_id: e.id,
            expires_ms: receipt.editable_until_ms,
        });
        Ok(receipt)
    }

    /// 凭 token 更正刚补记的内容（不读取任何其他历史）。
    pub fn makeup_update(&mut self, ch: Channel, token: &str, text: &str) -> Result<()> {
        require_channel(ch, REMINDER)?;
        let id = self.valid_token(token)?;
        let now = self.now().epoch_ms;
        entries::update_text(self.store.conn(), self.key()?, &id, text, now)?;
        Ok(())
    }

    /// 凭 token 撤销刚补记的一条（移入往日回收站）。
    pub fn makeup_undo(&mut self, ch: Channel, token: &str) -> Result<()> {
        require_channel(ch, REMINDER)?;
        let id = self.valid_token(token)?;
        entries::soft_delete(self.store.conn(), &id, self.now().epoch_ms)?;
        self.makeup = None;
        Ok(())
    }

    /// 「昨天无事可记」。
    pub fn mark_rest(&mut self, ch: Channel, day: NaiveDate) -> Result<()> {
        require_channel(ch, REMINDER)?;
        let y = self.require_card_day(day)?;
        let now = self.now().epoch_ms;
        marks::set_rest_mark(self.store.conn(), y, now)?;
        marks::resolve_shown(self.store.conn(), y, Outcome::Rest)?;
        if reconcile::reset_reminder_level(self.store.conn())? {
            self.pending.push(Effect::ReminderLevelChanged { level: 0 });
        }
        Ok(())
    }

    /// 「今天不再提醒」（提醒卡上的按钮）。
    pub fn mute_today_reminder(&mut self, ch: Channel, day: NaiveDate) -> Result<()> {
        require_channel(ch, REMINDER)?;
        let y = self.require_card_day(day)?;
        marks::mute_day(self.store.conn(), y, self.now().epoch_ms)
    }

    /// 托盘「暂停提醒一天」：静音针对当前「昨天」的剩余提醒（只由 Rust 侧调用，不经 IPC）。
    pub fn pause_reminders_today(&mut self) -> Result<()> {
        let y = self.yesterday()?;
        marks::mute_day(self.store.conn(), y, self.now().epoch_ms)
    }

    /// 「稍后」：午间卡 → 等 20:00 再提醒；晚间卡 → 改为不再提醒（§3.4.2）。
    pub fn reminder_later(&mut self, ch: Channel, day: NaiveDate, slot: Slot) -> Result<()> {
        require_channel(ch, REMINDER)?;
        let y = self.require_card_day(day)?;
        match slot {
            Slot::Noon => marks::resolve_shown(self.store.conn(), y, Outcome::Dismissed),
            Slot::Evening => marks::mute_day(self.store.conn(), y, self.now().epoch_ms),
        }
    }

    // ------------------------------------------------------------------ 待办

    fn reveal(&self) -> bool {
        self.access.is_unlocked()
    }

    /// 私密项的修改须已解锁；quick / reminder 通道永远不能碰私密项。
    fn guard_todo(&self, ch: Channel, id: &str) -> Result<TodoMeta> {
        let m = todo_repo::get_meta(self.store.conn(), id)?.ok_or(CoreError::NotFound)?;
        if m.is_private {
            match ch {
                Channel::Main => require_unlocked(&self.access)?,
                _ => return Err(CoreError::Forbidden),
            }
        }
        Ok(m)
    }

    fn to_dto(&self, it: TodoItem, now: Moment) -> TodoDto {
        let rollover = self.cfg.day_rollover_hour;
        let m = &it.meta;
        let group = if m.done_at.is_none() && m.parent_id.is_none() {
            Some(classify(m, now, rollover))
        } else {
            None
        };
        if it.decrypt_failed {
            return TodoDto {
                id: m.id.clone(),
                parent_id: m.parent_id.clone(),
                locked: false,
                decrypt_failed: true,
                is_private: m.is_private,
                group,
                position: m.position,
                text: None,
                start_date: Some(m.start_date),
                days_since_start: None,
                priority: Some(m.priority),
                due: m.due,
                overdue_days: (group == Some(Group::Overdue))
                    .then(|| overdue_days(m, now, rollover)),
                remind_at: m.remind_at,
                repeat: m.repeat.clone(),
                series_id: m.series_id.clone(),
                done_at: m.done_at,
                subtasks_total: it.subtasks_total,
                subtasks_done: it.subtasks_done,
            };
        }
        if it.text.is_none() {
            return TodoDto {
                id: m.id.clone(),
                parent_id: m.parent_id.clone(),
                locked: true,
                decrypt_failed: false,
                is_private: true,
                group,
                position: m.position,
                text: None,
                start_date: None,
                days_since_start: None,
                priority: None,
                due: None,
                overdue_days: None,
                remind_at: None,
                repeat: None,
                series_id: None,
                done_at: None,
                subtasks_total: 0,
                subtasks_done: 0,
            };
        }
        let today = logical_date(now.local, rollover);
        TodoDto {
            id: m.id.clone(),
            parent_id: m.parent_id.clone(),
            locked: false,
            decrypt_failed: false,
            is_private: m.is_private,
            group,
            position: m.position,
            start_date: Some(m.start_date),
            days_since_start: Some((today - m.start_date).num_days().max(0)),
            priority: Some(m.priority),
            due: m.due,
            overdue_days: (group == Some(Group::Overdue)).then(|| overdue_days(m, now, rollover)),
            remind_at: m.remind_at,
            repeat: m.repeat.clone(),
            series_id: m.series_id.clone(),
            done_at: m.done_at,
            subtasks_total: it.subtasks_total,
            subtasks_done: it.subtasks_done,
            text: it.text,
        }
    }

    /// 待办页：分组列表（免口令；私密项未解锁时为占位）。
    pub fn todo_overview(&mut self, ch: Channel) -> Result<TodoOverview> {
        require_channel(ch, MAIN)?;
        let now = self.now();
        let items = todo_repo::list_open(self.store.conn(), self.key()?, self.reveal())?;
        let a = arrange(items, now, self.cfg.day_rollover_hour);
        let overdue_count = a.overdue.len();
        Ok(TodoOverview {
            overdue: a.overdue.into_iter().map(|t| self.to_dto(t, now)).collect(),
            today: a.today.into_iter().map(|t| self.to_dto(t, now)).collect(),
            later: a.later.into_iter().map(|t| self.to_dto(t, now)).collect(),
            overdue_count,
            unlocked: self.reveal(),
        })
    }

    /// 侧栏角标（只读明文列）。
    pub fn todo_overdue_count(&self) -> Result<usize> {
        let now = self.now();
        let metas = todo_repo::list_open_meta(self.store.conn())?;
        Ok(metas
            .iter()
            .filter(|m| classify(m, now, self.cfg.day_rollover_hour) == Group::Overdue)
            .count())
    }

    pub fn todo_create(&mut self, ch: Channel, new: NewTodo) -> Result<TodoDto> {
        require_channel(ch, MAIN)?;
        let now = self.now();
        let cfg = self.cfg.clone();
        let meta = todo_repo::create(self.store.conn(), self.key()?, new, now, &cfg)?;
        let item = todo_repo::get_items(self.store.conn(), self.key()?, &[meta.id], true)?
            .pop()
            .ok_or(CoreError::NotFound)?;
        // 新建的私密项在未解锁时也按占位返回
        let item = if item.meta.is_private && !self.reveal() {
            TodoItem { text: None, ..item }
        } else {
            item
        };
        Ok(self.to_dto(item, now))
    }

    pub fn todo_update_text(&mut self, ch: Channel, id: &str, text: &str) -> Result<()> {
        require_channel(ch, MAIN)?;
        self.guard_todo(ch, id)?;
        let now = self.now().epoch_ms;
        todo_repo::update_text(self.store.conn(), self.key()?, id, text, now)
    }

    pub fn todo_update_fields(&mut self, ch: Channel, id: &str, patch: &TodoPatch) -> Result<()> {
        require_channel(ch, MAIN)?;
        self.guard_todo(ch, id)?;
        let (now, cfg) = (self.now(), self.cfg.clone());
        todo_repo::update_fields(self.store.conn(), id, patch, now, &cfg).map(|_| ())
    }

    /// 设为私密（隐藏方向）无需解锁；取消私密须解锁（D11）。
    pub fn todo_set_private(&mut self, ch: Channel, id: &str, private: bool) -> Result<()> {
        require_channel(ch, MAIN)?;
        if !private {
            require_unlocked(&self.access)?;
        }
        todo_repo::set_private(self.store.conn(), id, private, self.now().epoch_ms)
    }

    /// 勾选 / 取消勾选。quick 与 reminder 通道只能操作非私密项。
    pub fn todo_toggle(&mut self, ch: Channel, id: &str, done: bool) -> Result<ToggleResult> {
        self.guard_todo(ch, id)?;
        let (now, cfg) = (self.now(), self.cfg.clone());
        let key = self.key()?.clone();
        let tx = self.store.conn_mut().transaction()?;
        let r = if done {
            let o = todo_repo::complete(&tx, &key, id, now, &cfg)?;
            ToggleResult {
                done: true,
                done_at: Some(o.done_at),
                spawned: o.spawned,
                retracted: None,
                kept_successor: false,
            }
        } else {
            let o = todo_repo::uncomplete(&tx, id, now, &cfg, false)?;
            ToggleResult {
                done: false,
                done_at: None,
                spawned: None,
                retracted: o.retracted,
                kept_successor: o.kept_successor,
            }
        };
        tx.commit()?;
        Ok(r)
    }

    /// 6 秒内「撤销」勾选：连同这次一并完成的子任务、生成的下一条一起收回。
    pub fn todo_undo_complete(&mut self, ch: Channel, id: &str) -> Result<ToggleResult> {
        self.guard_todo(ch, id)?;
        let (now, cfg) = (self.now(), self.cfg.clone());
        let tx = self.store.conn_mut().transaction()?;
        let o = todo_repo::uncomplete(&tx, id, now, &cfg, true)?;
        tx.commit()?;
        Ok(ToggleResult {
            done: false,
            done_at: None,
            spawned: None,
            retracted: o.retracted,
            kept_successor: o.kept_successor,
        })
    }

    pub fn todo_delete(&mut self, ch: Channel, id: &str) -> Result<()> {
        require_channel(ch, MAIN)?;
        self.guard_todo(ch, id)?;
        todo_repo::soft_delete(self.store.conn(), id, self.now().epoch_ms)
    }

    pub fn todo_restore(&mut self, ch: Channel, id: &str) -> Result<()> {
        require_channel(ch, MAIN)?;
        self.guard_todo(ch, id)?;
        let (now, cfg) = (self.now(), self.cfg.clone());
        todo_repo::restore(self.store.conn(), id, now, &cfg)
    }

    pub fn todo_purge(&mut self, ch: Channel, id: &str) -> Result<()> {
        require_channel(ch, MAIN)?;
        self.guard_todo(ch, id)?;
        todo_repo::purge(self.store.conn(), id)
    }

    /// 手动排序（一组并列项的新顺序）。未解锁时不能拖动私密项。
    pub fn todo_reorder(&mut self, ch: Channel, ids: &[String]) -> Result<()> {
        require_channel(ch, MAIN)?;
        for id in ids {
            self.guard_todo(ch, id)?;
        }
        let now = self.now().epoch_ms;
        let tx = self.store.conn_mut().transaction()?;
        todo_repo::reorder(&tx, ids, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn todo_add_subtask(
        &mut self,
        ch: Channel,
        parent_id: &str,
        text: &str,
    ) -> Result<TodoDto> {
        require_channel(ch, MAIN)?;
        self.guard_todo(ch, parent_id)?;
        let (now, cfg) = (self.now(), self.cfg.clone());
        let m = todo_repo::add_subtask(self.store.conn(), self.key()?, parent_id, text, now, &cfg)?;
        let item = todo_repo::get_items(self.store.conn(), self.key()?, &[m.id], true)?
            .pop()
            .ok_or(CoreError::NotFound)?;
        Ok(self.to_dto(item, now))
    }

    pub fn todo_subtasks(&mut self, ch: Channel, parent_id: &str) -> Result<Vec<TodoDto>> {
        require_channel(ch, MAIN)?;
        self.guard_todo(ch, parent_id)?;
        let now = self.now();
        let items = todo_repo::list_subtasks(self.store.conn(), self.key()?, parent_id, true)?;
        Ok(items.into_iter().map(|t| self.to_dto(t, now)).collect())
    }

    /// 已完成区：某个自然月（本地时间）完成的顶层待办，按需分页加载（D10）。
    pub fn todo_done_month(&mut self, ch: Channel, year: i32, month: u32) -> Result<Vec<TodoDto>> {
        require_channel(ch, MAIN)?;
        let now = self.now();
        let start = NaiveDate::from_ymd_opt(year, month, 1)
            .ok_or_else(|| CoreError::Invalid("月份不对".into()))?;
        let (ny, nm) = if month == 12 {
            (year + 1, 1)
        } else {
            (year, month + 1)
        };
        let end = NaiveDate::from_ymd_opt(ny, nm, 1)
            .ok_or_else(|| CoreError::Invalid("月份不对".into()))?;
        let from = now.epoch_of(start.and_time(midnight()));
        let to = now.epoch_of(end.and_time(midnight()));
        let items =
            todo_repo::list_done_between(self.store.conn(), self.key()?, from, to, self.reveal())?;
        Ok(items.into_iter().map(|t| self.to_dto(t, now)).collect())
    }

    /// 往日日页的「当天完成 N 项」（随往日门禁，§3.10.9）。
    pub fn todo_done_on(&mut self, ch: Channel, day: NaiveDate) -> Result<Vec<TodoDto>> {
        require_channel(ch, MAIN)?;
        require_unlocked(&self.access)?;
        let now = self.now();
        let rollover = self.cfg.day_rollover_hour;
        let from = now.epoch_of(day_start_local(day, rollover));
        let to = now.epoch_of(day_start_local(next_day(day), rollover));
        let items = todo_repo::list_done_between(self.store.conn(), self.key()?, from, to, true)?;
        Ok(items.into_iter().map(|t| self.to_dto(t, now)).collect())
    }

    /// 待办「最近删除」：未解锁时不列私密项。
    pub fn todo_trash(&mut self, ch: Channel) -> Result<Vec<TodoDto>> {
        require_channel(ch, MAIN)?;
        let now = self.now();
        let reveal = self.reveal();
        let items = todo_repo::list_trash(self.store.conn(), self.key()?, reveal)?;
        Ok(items
            .into_iter()
            .filter(|t| reveal || !t.meta.is_private)
            .map(|t| self.to_dto(t, now))
            .collect())
    }

    /// 悬浮条上的「一条待办」（D9）：第 `skip` 个候选（「›」换一条），永不返回私密项。
    pub fn todo_focus(&mut self, ch: Channel, skip: usize) -> Result<Option<TodoFocus>> {
        require_channel(ch, MAIN_QUICK)?;
        let now = self.now();
        let items: Vec<TodoItem> = todo_repo::list_open(self.store.conn(), self.key()?, false)?
            .into_iter()
            .filter(|t| !t.decrypt_failed)
            .collect();
        let a = arrange(items, now, self.cfg.day_rollover_hour);
        let cands = focus_candidates(&a);
        let total = cands.len();
        if total == 0 {
            return Ok(None);
        }
        let index = skip % total;
        let item = cands[index].clone();
        Ok(Some(TodoFocus {
            item: self.to_dto(item, now),
            index,
            total,
        }))
    }

    /// 待办到点卡的内容：按 §3.10.4 排序；私密项不带文字。
    pub fn todo_remind_items(&mut self, ch: Channel, ids: &[String]) -> Result<Vec<TodoDto>> {
        require_channel(ch, &[Channel::Reminder, Channel::Main])?;
        let now = self.now();
        let items = todo_repo::get_items(self.store.conn(), self.key()?, ids, false)?;
        let open: Vec<TodoItem> = items
            .into_iter()
            .filter(|t| t.meta.done_at.is_none())
            .collect();
        let a = arrange(open, now, self.cfg.day_rollover_hour);
        Ok(a.overdue
            .into_iter()
            .chain(a.today)
            .chain(a.later)
            .map(|t| self.to_dto(t, now))
            .collect())
    }

    /// 「稍后」（10 分钟 / 1 小时 / 明早）：私密项也可以（不涉及内容）。返回剩余次数。
    pub fn todo_snooze(&mut self, ch: Channel, id: &str, until_ms: i64) -> Result<i64> {
        require_channel(ch, &[Channel::Reminder, Channel::Main])?;
        if until_ms <= self.now().epoch_ms {
            return Err(CoreError::Invalid("稍后的时间应晚于现在".into()));
        }
        todo_repo::snooze(self.store.conn(), id, until_ms)
    }

    // ------------------------------------------------------------------ 备份

    /// 生成一份备份（引擎的自动备份直接调用；手动备份的命令另需解锁）。
    pub fn backup_to_dir(&mut self, dir: &Path) -> Result<BackupInfo> {
        let name = backup::backup_file_name(self.now());
        backup::create_backup(self.store.conn(), &dir.join(name))
    }

    /// 当前月份（本地时间），已完成区默认展开本月。
    pub fn current_month(&self) -> (i32, u32) {
        let d = self.now().local.date();
        (d.year(), d.month())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{dt, fast_kdf, FakeProtector};
    use crate::time::FixedClock;

    fn core_at(s: &str) -> (Core, Arc<FixedClock>) {
        let clock = Arc::new(FixedClock::at(dt(s)));
        let protector: Arc<dyn KeyProtector> = Arc::new(FakeProtector { machine: 1 });
        let core = Core::with_store(
            Store::open_in_memory().unwrap(),
            clock.clone(),
            Some(protector),
            fast_kdf(),
        )
        .unwrap();
        (core, clock)
    }

    #[test]
    fn today_is_open_yesterday_is_sealed() {
        // AC-01 / AC-02 / AC-03
        let (mut c, clock) = core_at("2026-12-01 09:00");
        assert_eq!(c.status(), CoreStatus::NeedsSetup);
        c.setup("password-1", None).unwrap();
        assert_eq!(c.status(), CoreStatus::Ready);
        let e = c.today_create(Channel::Quick, "早上好", true).unwrap();
        c.today_update(Channel::Main, &e.id, "早上好呀").unwrap();
        assert_eq!(c.today_list(Channel::Main).unwrap()[0].text, "早上好呀");
        // 提醒窗不能读今日
        assert!(matches!(
            c.today_list(Channel::Reminder),
            Err(CoreError::Forbidden)
        ));

        clock.set_local(dt("2026-12-02 00:00:30"));
        let fx = c.reconcile(Trigger::Heartbeat).unwrap();
        assert!(fx.iter().any(|f| matches!(f, Effect::DaySealed { .. })));
        assert!(c.today_list(Channel::Main).unwrap().is_empty());
        // 昨天的那条已封存：今日区不能改
        assert!(matches!(
            c.today_update(Channel::Main, &e.id, "x"),
            Err(CoreError::Sealed)
        ));
        // 往日需要解锁
        let d = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        assert!(matches!(
            c.history_day(Channel::Main, d),
            Err(CoreError::Locked)
        ));
        assert!(matches!(
            c.unlock_password(Channel::Main, "wrong-pass").unwrap(),
            UnlockOutcome::Wrong { remaining: 2 }
        ));
        assert!(matches!(
            c.unlock_password(Channel::Main, "password-1").unwrap(),
            UnlockOutcome::Unlocked { .. }
        ));
        assert_eq!(c.history_day(Channel::Main, d).unwrap().len(), 1);
        // 闲置 15 分钟自动落锁
        clock.advance_ms(16 * MS_PER_MINUTE);
        c.reconcile(Trigger::Heartbeat).unwrap();
        assert!(!c.access().is_unlocked());
    }

    #[test]
    fn private_todo_guard() {
        // AC-28
        let (mut c, _clock) = core_at("2026-12-01 09:00");
        c.setup("password-1", None).unwrap();
        let secret = c
            .todo_create(
                Channel::Main,
                NewTodo {
                    text: "给她准备生日礼物".into(),
                    is_private: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(secret.locked && secret.text.is_none() && secret.priority.is_none());
        let plain = c
            .todo_create(
                Channel::Main,
                NewTodo {
                    text: "交电费".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        // 悬浮条只看到非私密的那条，也不能勾私密项
        let f = c.todo_focus(Channel::Quick, 0).unwrap().unwrap();
        assert_eq!(f.item.id, plain.id);
        assert_eq!(f.total, 1);
        assert!(matches!(
            c.todo_toggle(Channel::Quick, &secret.id, true),
            Err(CoreError::Forbidden)
        ));
        // 主窗口未解锁：占位、不可改、不可取消私密
        let ov = c.todo_overview(Channel::Main).unwrap();
        assert_eq!(ov.today.iter().filter(|t| t.locked).count(), 1);
        assert!(matches!(
            c.todo_update_text(Channel::Main, &secret.id, "x"),
            Err(CoreError::Locked)
        ));
        assert!(matches!(
            c.todo_set_private(Channel::Main, &secret.id, false),
            Err(CoreError::Locked)
        ));
        // 提醒卡永不带私密文字
        let items = c
            .todo_remind_items(Channel::Reminder, std::slice::from_ref(&secret.id))
            .unwrap();
        assert!(items[0].text.is_none());
        // 解锁后可见、可改
        c.unlock_password(Channel::Main, "password-1").unwrap();
        let ov = c.todo_overview(Channel::Main).unwrap();
        assert!(ov
            .today
            .iter()
            .any(|t| t.text.as_deref() == Some("给她准备生日礼物")));
        c.todo_toggle(Channel::Main, &secret.id, true).unwrap();
    }

    #[test]
    fn makeup_token_flow() {
        // AC-19（补记部分）
        let (mut c, clock) = core_at("2026-11-30 09:00");
        c.setup("password-1", None).unwrap();
        clock.set_local(dt("2026-12-02 12:00"));
        let fx = c.reconcile(Trigger::Resume).unwrap();
        assert!(fx.iter().any(|f| matches!(f, Effect::Remind { .. })));
        let y = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        // 过期的卡（日期不是当前的「昨天」）一律拒绝
        let stale = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        assert!(matches!(
            c.makeup_submit(Channel::Reminder, stale, "x"),
            Err(CoreError::Invalid(_))
        ));
        let r = c
            .makeup_submit(Channel::Reminder, y, "昨天去了海边")
            .unwrap();
        assert_eq!(r.day, y);
        c.makeup_update(Channel::Reminder, &r.token, "昨天去了海边，风很大")
            .unwrap();
        clock.advance_ms(11 * MS_PER_MINUTE);
        assert!(matches!(
            c.makeup_update(Channel::Reminder, &r.token, "再改"),
            Err(CoreError::TokenExpired)
        ));
        // 晚间不再提醒
        clock.set_local(dt("2026-12-02 20:00"));
        let fx = c.reconcile(Trigger::Heartbeat).unwrap();
        assert!(!fx.iter().any(|f| matches!(f, Effect::Remind { .. })));
    }

    #[test]
    fn dpapi_failure_needs_recovery() {
        let clock: Arc<FixedClock> = Arc::new(FixedClock::at(dt("2026-12-01 09:00")));
        let here: Arc<dyn KeyProtector> = Arc::new(FakeProtector { machine: 1 });
        let mut c = Core::with_store(
            Store::open_in_memory().unwrap(),
            clock.clone(),
            Some(here),
            fast_kdf(),
        )
        .unwrap();
        c.setup("password-1", None).unwrap();
        c.today_create(Channel::Main, "换机之前", false).unwrap();
        // 模拟「库被拷到新电脑」：把同一个库交给另一台机器的保护器
        let Core { store, .. } = c;
        let there: Arc<dyn KeyProtector> = Arc::new(FakeProtector { machine: 2 });
        let mut c2 = Core::with_store(store, clock, Some(there), fast_kdf()).unwrap();
        assert_eq!(c2.status(), CoreStatus::NeedsRecovery);
        assert!(matches!(
            c2.today_list(Channel::Main),
            Err(CoreError::NeedsRecovery)
        ));
        c2.recover(backup::Secret::Password("password-1")).unwrap();
        assert_eq!(c2.today_list(Channel::Main).unwrap()[0].text, "换机之前");
    }

    #[test]
    fn changing_rollover_hour_does_not_claim_clock_behind() {
        let clock = Arc::new(FixedClock::at(dt("2026-12-03 03:00")));
        let mut c = Core::with_store(
            Store::open_in_memory().unwrap(),
            clock.clone(),
            Some(Arc::new(FakeProtector { machine: 1 })),
            fast_kdf(),
        )
        .unwrap();
        c.setup("password-1", None).unwrap();
        // 03:00 把日界线从 00:00 调到 04:00：逻辑日暂落到前一天，但不应误报时钟回拨
        let mut cfg = c.settings();
        cfg.day_rollover_hour = 4;
        c.update_settings(Channel::Main, cfg).unwrap();
        let fx = c.take_effects();
        assert!(!fx.iter().any(|f| matches!(f, Effect::ClockBehind { .. })));
        let info = c.open_day_info().unwrap();
        assert!(info.rollover_waiting);
        assert_eq!(info.clock_behind_days, 0);
        // 过了 04:00 自动恢复正常
        clock.set_local(dt("2026-12-03 04:01"));
        c.reconcile(Trigger::Heartbeat).unwrap();
        let info = c.open_day_info().unwrap();
        assert!(!info.rollover_waiting);
        assert_eq!(info.clock_behind_days, 0);
        // 若真实把系统时钟拨回昨天，仍正常报时钟回拨
        clock.set_local(dt("2026-12-02 10:00"));
        let fx = c.reconcile(Trigger::Heartbeat).unwrap();
        assert!(fx.iter().any(|f| matches!(f, Effect::ClockBehind { .. })));
        let info = c.open_day_info().unwrap();
        assert!(!info.rollover_waiting);
        assert_eq!(info.clock_behind_days, 1);
    }

    /// 【审查新增 2026-12-04，未运行】日界线过渡期内，同一天里把系统时钟往回拨也要报回拨。
    #[test]
    fn clock_rollback_during_rollover_hold_is_still_reported() {
        let clock = Arc::new(FixedClock::at(dt("2026-12-03 03:00")));
        let mut c = Core::with_store(
            Store::open_in_memory().unwrap(),
            clock.clone(),
            Some(Arc::new(FakeProtector { machine: 1 })),
            fast_kdf(),
        )
        .unwrap();
        c.setup("password-1", None).unwrap();
        let mut cfg = c.settings();
        cfg.day_rollover_hour = 4;
        c.update_settings(Channel::Main, cfg).unwrap();
        let _ = c.take_effects();
        assert!(c.open_day_info().unwrap().rollover_waiting);
        // 过渡期内把时钟从 03:00 拨回 02:30（同一自然日）：不再被当成过渡
        clock.set_local(dt("2026-12-03 02:30"));
        let fx = c.reconcile(Trigger::Heartbeat).unwrap();
        assert!(fx.iter().any(|f| matches!(f, Effect::ClockBehind { .. })));
        assert!(!c.open_day_info().unwrap().rollover_waiting);
    }
}
