# My Diary · 星野

Windows 10 / 11 桌面日记 + 轻量待办。当天写的随时看，不用口令；跨过日界线后昨天的内容收进「往日」，要口令才能看；往年按年冷藏归档。待办是不封存的持续清单，单条可以设为私密。

- 设计依据：[`docs/design/plan-v1.3.md`](docs/design/plan-v1.3.md)（需求、架构、验收场景 AC-01～AC-35）
- 界面以原型为准：[`docs/design/xingye-prototype.html`](docs/design/xingye-prototype.html)；评审记录：[`docs/design/xingye-review.md`](docs/design/xingye-review.md)；原型截图：`docs/design/previews/`
- 技术栈：Tauri 2 + Rust（`rusqlite` / `aes-gcm` / `argon2`）+ React 18 + TypeScript + Tailwind 3（plan §4.1）

## 目录结构

```text
notebook/
├─ Cargo.toml                 Cargo 工作区（diary-core + src-tauri）
├─ crates/diary-core/         平台无关核心，可在任何系统上单测
│  └─ src/
│     ├─ time.rs              Moment / Clock / 逻辑日
│     ├─ reconcile.rs         所有「到点逻辑」的唯一入口（封存推进、漏记提醒、待办到点、回收站清理）
│     ├─ crypto.rs            AES-256-GCM 与 AAD
│     ├─ envelope.rs          密钥信封（口令 / DPAPI / 恢复码 / 本机 PIN）
│     ├─ store/               SQLite 连接、迁移（schema_v1.sql）、app_state
│     ├─ entries.rs drafts.rs marks.rs   日记、草稿、无事可记与提醒日志
│     ├─ todos/               待办：model / arrange（分组排序）/ repeat（任务型重复）/ repo
│     ├─ unlock.rs guard.rs   解锁退避、锁状态、权限守卫
│     ├─ backup.rs            库副本备份与恢复
│     ├─ service.rs           门面 Core：所有守卫在这里统一执行
│     └─ actor.rs             单写连接的 DB actor
├─ src-tauri/                 Tauri 桌面外壳
│  ├─ build.rs                应用命令清单（生成 allow-* 权限）
│  ├─ capabilities/           按窗口最小授权：main / quick / reminder
│  ├─ icons/                  由 scripts/gen_icons.py 生成
│  └─ src/                    托盘、热键、窗口、引擎心跳、60 个命令、platform/（Windows DPAPI 与系统事件）
├─ src/                       前端（Vite 多页，root = src）
│  ├─ windows/quick|main|reminder/   三个独立入口
│  ├─ features/               今日 / 待办 / 往日（夜幕）/ 设置 / 首次引导与恢复访问
│  ├─ design/                 tokens.css（夜野 / 昼野）、typography.css、motion.css、base.css
│  └─ lib/                    ipc.ts（类型化命令）、types.ts、ime.ts（输入法守卫）、format.ts、hooks.ts
├─ docs/
│  ├─ design/                 计划、评审、原型（从「日记程序架构与界面设计评审」会话复制）
│  ├─ changes/                逐文件修改记录
│  ├─ test-plan.md            测试方案、用例表单与准出标准
│  └─ untested.md             未执行的测试清单
└─ scripts/gen_icons.py       只用 Python 标准库生成应用图标
```

## 当前进度

**本轮完成：工程骨架 + M1 底座（plan §7.1）。所有代码都没有编译过，也没有运行过任何测试**（本机没有 Rust 工具链和 npm 依赖，本轮按 Barry 的决定不安装）。未测试项见 [`docs/untested.md`](docs/untested.md)，逐文件记录见 [`docs/changes/2026-12-02-工程骨架与M1底座.md`](docs/changes/2026-12-02-工程骨架与M1底座.md)。怎么测、用例怎么选、怎样判定没有问题，见 [`docs/test-plan.md`](docs/test-plan.md)。

已写：

- 时间引擎：`open_day` 水位线、幂等 `reconcile`、跨零点延后封存、回拨 / 前跳保护、双时段漏记提醒与三级降频
- 存储与加密：迁移、密钥信封、正文 AES-GCM（AAD 绑定 id 与日期）、加密草稿、备份 / 恢复 / 换机
- 待办：分组排序、任务型重复、子任务、到点提醒合并、稍后封顶 3 次、私密守卫
- Tauri 外壳：零窗口启动、托盘、`Ctrl+Alt+D`、单实例、开机自启、30 秒心跳、唤醒 / 锁屏事件、提醒卡排队
- 前端：三入口的可用骨架（悬浮条、今日页、待办页、夜幕解锁、设置、首次引导、恢复访问、补记 / 待办到点卡）

还没做（按里程碑）：

- **M0**：探针 P1–P8（内存、热键延迟、透明窗口、输入法、Argon2 耗时、5 万条基准）；字体切片流水线；实机编译并跑通单测
- **M2**：按原型补齐悬浮条三态、今日页天空带 / 草带 / 星茎、草生长动画、多屏位置记忆、待办页的到期 / 提醒 / 重复选择器与拖动排序
- **M3**：月历、日页、年度星图、补记任意日期、时钟异常与降频提示的完整界面
- **M3.5**：子任务界面、重复与到点提醒的界面联调
- **M4**：年度归档调取 / 释放与内存面板、子串搜索、备份目录与自动轮转、验证备份、TXT 导入
- **M5 / M6**：设置各页、恢复码与 PIN 界面、导出、Windows Hello、诊断日志、无障碍走查、NSIS 安装包

## 本机准备与运行

需要 **Rust（rustup）**、**Visual Studio C++ Build Tools**、**Node.js**；WebView2 运行时随 Windows 11 自带。按计划（M0）这些都由 Barry 自行授权安装，本轮没有安装任何东西。

```bash
npm install
```

```bash
npm run tauri dev
```

```bash
cargo test -p diary-core
```

```bash
npm run typecheck
```

```bash
python3 scripts/gen_icons.py
```

- `npm run tauri dev` 会先启动 Vite（`http://127.0.0.1:5173`），再编译并启动桌面程序。
- **打包或单独编译外壳之前，先执行 `npm run build` 生成 `dist/`**：`tauri::generate_context!` 在编译时会检查 `frontendDist`（`../dist`）是否存在。`npm run tauri build` 会自动先构建前端；直接 `cargo build -p my-diary` 不会。
- 图标已经生成并放在 `src-tauri/icons/`；只有改了徽标才需要重新运行脚本。

## 数据

- 数据目录：`%LOCALAPPDATA%\MyDiary\`，数据库为其中的 `diary.sqlite`（WAL + `synchronous=FULL`）。
- 正文、待办文字、草稿都用数据密钥加密；日期、条数、字数、待办的到期 / 优先级 / 私密标记等是明文元数据（plan §1.5 威胁模型）。
- 不要把数据目录放进 OneDrive 等同步目录（WAL 文件与云同步可能损坏库）。

## 非 Windows 开发机的限制

产品只面向 Windows；在 macOS / Linux 上只能编译和跑核心单测，桌面外壳能启动但：

- 没有 DPAPI：数据密钥没有本机包裹，**每次启动都要在「恢复数据访问」页输入口令**；
- 没有电源 / 会话事件：休眠唤醒只能靠心跳判断，Win+L 落锁不可用；
- 勿扰检测始终视为「不忙」；
- macOS 上窗口不透明（`transparent` 需要 `macos-private-api`，未开启）。
