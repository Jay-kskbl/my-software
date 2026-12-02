# 修改记录：T24an 修复 experiment_runs.started_at 记录真实开始时间（2026-12-02）

- 来源：`docs/交接指南.md` §3.1 第 4 项。Barry 于 2026-12-02 批准在代码冻结（`exp-code-v1`）前修复，并要求注明修改者与所用模型
- 编号：接主仓库已有编号 `T24am`，编为 `T24an`
- 任务性质：小修复，不带 🔒；不改表结构（不新增迁移）、不改索引、不改接口契约、不改配置、不改附录 A、不引入新依赖
- 修改者：Antigravity（Gemini 4 Neon）

## 发现与根因（含实测发现的第二处关联缺陷）

1. **`experiment_runs.started_at` 实际记成结束时间**：`backend/app/modules/experiments/__main__.py` 的 `cmd_run()` 在查询前记下 `started = datetime.now(UTC)` 并写入 `config.json["started_at"]`，但构造 `ExperimentRun(name=config.name, config={})` 时未传入 `started_at`，且在全部查询跑完之后才 `session.add(run_row); session.commit()`。数据库因此落回 `server_default=func.now()`，导致 `experiment_runs.started_at` 约等于（甚至略晚于）`finished_at`。
2. **运行前只读事务未闭合导致第 1 条查询日志早于 `started_at`（在真实 PostgreSQL 上连带发现）**：`cmd_run()` 在 `started = datetime.now(UTC)` 之前调用了 `_experiment_user`、`_preflight`、`_image_preflight`、`_outside_dataset`，之后又调用 `_snapshot_versions`，全程共享同一 `session` 且未结束该只读事务。PostgreSQL 的 `now()` 取的是当前事务开始时刻（`transaction_timestamp()`），因此第 1 条查询调用 `search()` 提交 `SearchLog` 时，`created_at` 记的是 `_preflight` 事务开始时刻（比 `started` 早几百毫秒到数秒）。实查 J4 刚在 `docmgr_docvqa` 跑出的两组 500 条运行证实：按 `config->>'started_at' .. finished_at` 查询 `search_logs`，`clip-only` 和 `B3` 都只查到 **499 / 500** 条，第 1 条查询均落在时间窗之外。

## 逐文件修改记录

| 文件 | 位置 | 修改前 | 修改后 | 原因与影响 |
|---|---|---|---|---|
| `backend/app/modules/experiments/__main__.py` | `cmd_run()` 第 564–630 行 | 先设 `started`，再在同一只读事务中执行 `_snapshot_versions`，构造 `ExperimentRun(name=config.name, config={})` 未传 `started_at` | 将 `versions = {**code_versions(), **_snapshot_versions(session, document_ids)}` 提前到 `started` 之前，随即调用 `session.rollback()` 闭合运行前只读事务，再记录 `started = datetime.now(UTC)` 并显式传入 `ExperimentRun(..., started_at=started)` | `experiment_runs.started_at` 与 `config.json["started_at"]` 精确一致；第 1 条查询在新事务中执行，`SearchLog.created_at` 严格落在 `[started_at, finished_at]` 内，T27 按时间窗统计可覆盖全部查询且不再漏掉第 1 条。实验指标、结果文件格式、命令退出码均不变 |
| `backend/tests/integration/test_experiments_db.py` | 末尾新增 `test_experiment_run_records_actual_start_time_not_insert_time` | 原有测试只断言 `row.finished_at is not None`，未校验 `row.started_at` 与 `SearchLog.created_at` 的时间关系 | 用每条查询延迟 50 ms 的假 OpenSearch 跑完整 `cmd_run`，断言 `row.started_at == datetime.fromisoformat(saved["started_at"])`、`finished_at - started_at >= 0.1 s`、且全部 `SearchLog.created_at` 落在 `[row.started_at, row.finished_at]` 之间 | 在真实 PostgreSQL 上同时验证两处修复 |
| `DEVPLAN.md` | §3 任务清单、§5 完成记录 | — | 增补 `T24an` 任务条目与完成记录（注明修改者 `Antigravity（Gemini 4 Neon）`） | 按项目留痕规范同步 |

## 验证与反证（Windows 11，Python 3.14.0，真实 PostgreSQL 16.15，空库 `docmgr_j_test`）

1. **反证 1（未改 `__main__.py`）**：运行新增测试 `test_experiment_run_records_actual_start_time_not_insert_time` 失败，`row.started_at` 为插入结束时刻，比 `config.json["started_at"]` 晚约 0.615 s。
2. **反证 2（仅补 `started_at=started`，未闭合运行前只读事务）**：`row.started_at == expected_started` 与 `finished_at - started_at >= 0.1 s` 通过，但 `all(row.started_at <= log.created_at <= row.finished_at)` 失败，直接暴露并复现了第 1 条查询日志早于 `started_at` 的问题（与 `docmgr_docvqa` 实查到的 `499/500` 一致）。
3. **修复后完整回归**：
   - `tests/integration/test_experiments_db.py`（23 项，含新增 1 项）+ `tests/unit/test_experiment_framework.py` + `tests/unit/test_experiment_pool.py` + `tests/unit/test_experiment_ocr_params.py` + `tests/unit/test_experiment_reocr.py`：**125 passed，0 failed，0 skipped**（耗时 20.42 s）；
   - `backend/` 下 `ruff check .`（`All checks passed!`）与 `ruff format --check .`（`136 files already formatted`）均通过。
- 未改动 `shared/`、`services/`、`frontend/`，未重跑这些目录的测试。没有新增未测试项。

## 修改建议（后续）

- 后续 T27 分析实验延迟时，可直接按 `experiment_runs.started_at` 与 `finished_at` 关联 `search_logs.created_at`（不再需要绕回 `config->>'started_at'`，也不会丢失第 1 条查询）；注意历史旧记录（如修复前的 W3 / J4 `docmgr_docvqa` 记录）仍保留当时的旧时间戳。
