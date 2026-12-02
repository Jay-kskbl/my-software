# 未执行的测试（未测试 · Not Tested）

> 登记于 2026-12-02（工程骨架与 M1 底座）。实际运行通过后，从本文件中删除对应条目。
>
> 两类原因：
> - **〔工具〕**：本机没有 Rust 工具链和 npm 依赖，Barry 决定本轮不安装，代码未编译、测试未运行；
> - **〔实机〕**：需要 Windows 10 / 11 实机（DPAPI、系统事件、WebView2、输入法、多屏等），在 Mac 上无法执行。
>
> 本轮做过的代替检查（下文用编号引用）：
> - **〔A〕** 子代理按所列依赖版本的真实 API 逐文件静态复核；单测断言逐条推导，结论为可以通过；
> - **〔B〕** JSON 解析检查：`package.json`、`tsconfig.json`、`tauri.conf.json`、3 个 capability 文件全部通过；
> - **〔C〕** 脚本交叉核对：`build.rs` 60 条命令 = `lib.rs` 的 `generate_handler!`；`ipc.ts` 用到的命令名全部在清单中；capability 的 `allow-*` 全部有效；
> - **〔D〕** `scripts/gen_icons.py` 实际运行成功，生成的 PNG / ICO 可被识别，并目视检查过。

## 一、`diary-core` 单元测试（共 62 个）〔工具〕

运行方式：`cargo test -p diary-core`。代替检查：〔A〕。

| 模块 | 测试函数 | 对应验收 / 规则 |
| --- | --- | --- |
| `time.rs` | `logical_date_respects_rollover`、`moment_offset_roundtrip` | §3.1.1 日界线 |
| `crypto.rs` | `roundtrip_and_aad_binding`、`ciphertext_has_no_plaintext`、`packed_roundtrip` | AC-06、AC-20 |
| `envelope.rs` | `password_unlock_and_change`、`short_password_rejected`、`protector_and_machine_change`、`recovery_code_unlocks`、`pin_is_machine_bound`、`save_and_load_roundtrip` | AC-16（换机）、AC-17、AC-18 的信封部分、D1 |
| `store/mod.rs` | `migrates_to_latest_and_is_idempotent`、`refuses_newer_schema`、`app_state_roundtrip` | §4.7 迁移 |
| `entries.rs` | `insert_list_update_delete_restore`、`tampered_date_fails_to_decrypt`、`plaintext_not_in_database_bytes`、`move_to_date_reencrypts` | AC-01、AC-06、AC-19（删除 / 恢复）、AC-20 |
| `drafts.rs` | `save_keeps_started_at_and_clears_on_empty` | AC-15（草稿部分） |
| `reconcile.rs` | `advances_across_midnight`、`rollover_hour_four`、`writing_across_midnight_defers_seal`、`deferral_ends_after_idle_or_two_hours`、`clock_set_back_keeps_open_day`、`forward_jump_while_running_needs_confirmation`、`resume_after_long_sleep_is_not_a_jump`、`noon_makeup_silences_evening`、`ignored_noon_reminds_again_at_evening`、`boot_in_evening_only_shows_evening_once`、`first_day_has_no_reminder_for_yesterday`、`rest_mark_and_mute_silence`、`three_level_backoff`、`made_up_resets_streak`、`todo_reminders_fire_once_and_merge`、`rebase_rejects_later_entries` | AC-03、AC-04、AC-07、AC-08、AC-09、AC-10、AC-11、AC-31（核心部分）、§3.1.3 第 6 条 |
| `todos/model.rs` | `patch_distinguishes_missing_and_null` | §3.10.2 |
| `todos/arrange.rs` | `groups_and_order`、`rollover_four_keeps_late_night_in_yesterday`、`focus_skips_private_and_later` | §3.10.4、AC-29（选取逻辑） |
| `todos/repeat.rs` | `parse_and_format`、`weekly_mon_wed_examples`、`daily_and_weekdays` | AC-30（计算部分） |
| `todos/repo.rs` | `create_list_and_private_hiding`、`text_is_single_line_and_bounded`、`crossing_midnight_changes_nothing`、`repeat_completion_spawns_next_once`、`early_completion_moves_to_next_matching_day`、`uncomplete_retracts_untouched_successor`、`subtasks_cascade_on_complete_undo_and_delete`、`snooze_is_capped_at_three`、`tampered_start_date_fails_to_decrypt`、`reorder_reassigns_positions` | AC-26、AC-27、AC-30、AC-31（稍后封顶）、AC-33、AC-34（前半） |
| `unlock.rs` | `backoff_schedule`、`failures_then_success`、`idle_lock` | AC-25、§3.3.2 闲置落锁 |
| `guard.rs` | `channels_and_open_day` | §4.6 |
| `backup.rs` | `backup_restore_on_new_machine` | AC-16、AC-24、AC-34（后半）的最小链路 |
| `actor.rs` | `serializes_calls_and_survives_panic` | §4.7 单写连接 |
| `service.rs` | `today_is_open_yesterday_is_sealed`、`private_todo_guard`、`makeup_token_flow`、`dpapi_failure_needs_recovery` | AC-01、AC-02、AC-03、AC-19（补记部分，含过期卡被拒）、AC-28、§6.5 |

## 二、编译与构建〔工具〕

| 测试内容 | 运行方式 | 代替检查 |
| --- | --- | --- |
| Rust 工作区能否编译（含 `src-tauri`、`tauri-build` 的权限生成） | `cargo build`（先 `npm run build` 生成 `dist/`） | 〔A〕〔C〕 |
| `clippy` 无警告 | `cargo clippy --all-targets` | 无 |
| 前端类型检查（strict、`noUnusedLocals`） | `npm run typecheck` | 〔A〕（已改掉报告的未用常量） |
| 前端生产构建（三入口、Tailwind `@apply`） | `npm run build` | 〔A〕 |
| 悬浮窗入口 bundle ≤ 120 KB gzip | `npm run build` 后检查 `dist` | 无（M0 / CI 项） |

## 三、端到端（`npm run tauri dev`）〔工具〕〔实机〕

| 测试内容 | 对应验收 | 代替检查 |
| --- | --- | --- |
| 零窗口启动、托盘出现，首次打开主窗口进入三步引导，完成后今日页可用 | §3.3.1 | 〔A〕 |
| 悬浮条记一条 → 今日页出现；编辑、删除、6 秒撤销、最近删除恢复 | AC-01、AC-19 | 〔A〕 |
| 进入往日出现夜幕，口令错误 3 次进入等待，正确后可按日期查看；关闭主窗口即落锁 | AC-02、AC-25 | 〔A〕 |
| 待办新增 / 勾选 / 撤销 / 改字 / 删除，私密占位与解锁后可见；悬浮条待办条勾选与「›」 | AC-26、AC-28、AC-29 | 〔A〕 |
| 补记卡弹出、就地补记、10 分钟内更正 / 撤销、稍后 / 无事可记 / 今天不再提醒；待办到点卡 | AC-04、AC-19、AC-31 | 〔A〕 |
| 跨过日界线时今日页刷新、过期补记卡被作废 | AC-03 | 〔A〕 |
| 草稿强杀后恢复；提交后草稿不再被写回 | AC-15 | 〔A〕 |

## 四、Windows 实机项〔实机〕

| 测试内容 | 对应验收 / 探针 | 代替检查 |
| --- | --- | --- |
| DPAPI 包裹 / 解包；同库换 Windows 账户或换机后进入「恢复数据访问」并凭口令恢复 | AC-16、§6.5、P5 | 〔A〕（FFI 签名与 SDK 一致）；核心逻辑用模拟保护器写了单测（未运行） |
| 睡眠 / 休眠唤醒触发 `Resume`，不被误判为时钟前跳；Win+L 落锁、解锁后 reconcile | AC-09、AC-10、§3.3.2 | 〔A〕（常量与 SDK 一致） |
| 勿扰检测：全屏游戏、PPT 放映、安静时段不弹提醒，退出后补弹 | AC-12 | 〔A〕 |
| 透明悬浮窗：命中区域、阴影、DPI 100 / 125 / 150 / 200%、多屏拔插、右下角位置是否避开任务栏 | AC-14、P3 | 无 |
| 输入法组词中按 Enter 不提交（微软拼音 / 搜狗 / 五笔） | AC-13、P4 | 〔A〕 |
| 悬浮条徽标：单击拖动、双击打开主窗口（复核第 5 条改法需确认） | §3.2.1 | 〔A〕 |
| 单实例（二次启动打开主窗口）、托盘菜单各项、`Ctrl+Alt+D` 呼出 / 隐藏、开机自启 | §2 进程底座 | 〔A〕 |
| 「录屏时隐藏日记窗口」（`content_protected`）在屏幕共享 / 截图中生效 | AC-22 | 无 |
| 提醒窗口不抢焦点地弹出 | §3.4.2 | 无 |
| 内存与热键延迟预算（托盘空闲 ≤ 50 MB、悬浮窗 ≤ 150 MB、热键 → 可输入） | §4.8、P1、P2、AC-21 | 无（M0 探针） |
