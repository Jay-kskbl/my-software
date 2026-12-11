# 未执行的测试（未测试 · Not Tested）

> **最后更新**：2026-12-04（第 6 轮全量端到端收口完成）  
> **当前总进度（`test-plan.md` §5 共 94 项）**：**90 通过 / 0 失败 / 4 豁免（以后不再测） / 0 未测**  
> **静态检查与核心单测**：`cargo fmt --all -- --check` 退出 0，`cargo clippy --workspace --all-targets -- -D warnings` 0 警告，`cargo test -p diary-core` **66 passed, 0 failed**。

---

## 一、已完成并从本清单移出的历史轮次

- **第 1～2 轮（2026-12-03）**：L0～L2、62/62 单测、主窗口核心链路 30 项通过（证据见 [`test-runs/2026-12-03/`](test-runs/2026-12-03/)）。
- **第 3 轮（2026-12-03）**：修复关闭 `BUG-001`～`BUG-007`，补过 `HS-06`、`PF-03`。
- **第 4 轮（2026-12-03）**：完成 §5.14 全部 12 处对齐修复（单测 65/65），完成 release 安装包构建与 KDF 耗时测量（5 次中位数 `137.0 ms`）。
- **第 5 轮（2026-12-03）**：真实前台桌面新增 18 项通过（`INS-01`、`INS-06`、`HS-07`、`QB-01`～`07`、`PV-02/03/05`、`TO-12`、`DR-01`、`SC-02/05`、`PF-01`），修复关闭 `BUG-008`，累计 50 通过。
- **第 6 轮（2026-12-04，代码基线 `cea8de3`）**：
  - `63e5e2f` 审查修改专项回归 **4/4 通过**（[`R6-63e5e2f-Regress.txt`](test-runs/2026-12-04/R6-63e5e2f-Regress.txt)）+ `SY-06` 勿扰实机通过；
  - 剩余 44 项逐项执行，新增 **40 项通过（0 失败）**：
    - **A 组（4 项）**：`INS-07`、`DR-03`（[`R6-GroupA-Remaining.txt`](test-runs/2026-12-04/R6-GroupA-Remaining.txt)）、`PF-02`（[`R6-PF02-HotkeyLatency.txt`](test-runs/2026-12-04/R6-PF02-HotkeyLatency.txt)）、`SC-07`（前台目视）；
    - **B 组（30 项全通）**：`SL-01`～`10`、`HS-02`、`TD-06`、`RM-01`～`11`、`TO-07/09/10/13/14`、`SC-03`、`SC-06`（[`R6-GroupB-ClockShift.txt`](test-runs/2026-12-04/R6-GroupB-ClockShift.txt)、[`R6-GroupB-Retry11.txt`](test-runs/2026-12-04/R6-GroupB-Retry11.txt)、[`R6-GroupB-Last2.txt`](test-runs/2026-12-04/R6-GroupB-Last2.txt)、[`R6-RM10-TrayPause.txt`](test-runs/2026-12-04/R6-RM10-TrayPause.txt)）；
    - **C 组（4 项）**：`SY-01`、`SY-02`、`SY-06`、`SY-07`（前台实测）；
    - **D 组（2 项）**：`BK-01`、`BK-02`（[`R6-BK01-BK02-Recovery.txt`](test-runs/2026-12-04/R6-BK01-BK02-Recovery.txt)）。

---

## 二、编译与发布打包提示

- 静态检查、66/66 单元测试与 dev 构建均已全绿；
- **发布前待做**：重新执行 `npm run tauri build` 将 `BUG-008` 与 `63e5e2f`/`cea8de3` 的修复重新打入发布版 NSIS 安装包。

---

## 三、豁免项（经用户确认以后不再测，4 项）

| 测试内容 | 对应用例 | 状态 |
| --- | --- | --- |
| 开机自启注销重登验证 | `INS-04②` | **豁免（不再测）**：步骤 ① 注册表项 `--autostart` 已通过 |
| 真机睡眠越过 12:00 / 00:00 唤醒触发 `Resume` | `SY-03`、`SY-04` | **豁免（不再测）**：电源唤醒逻辑已由核心单测覆盖 |
| 虚拟机睡眠期间来宾时钟前跳 3 天唤醒不误报跳变 | `SY-05` | **豁免（不再测）**：本机无虚拟机环境；核心单测 `resume_after_long_sleep_is_not_a_jump` 已通过 |
