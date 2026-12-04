# 下载资源与外部工具位置台账（downloads.md）

> **维护依据：** 遵循 `%NOTEBOOK_ROOT%\daily work\SYSTEM.md` §22（下载资源与文件位置追踪规范）及 `docs/test-plan.md` §2.2。  
> **存储约定：** 按 Barry 授权（2026-12-03），所有新增下载的安装器、编译工具链、包缓存及构建产物统一存放在 **`%NOTEBOOK_ROOT%\tools\`** 目录下。  
> **路径占位符（审查修改 2026-12-04）：** 为避免把作者机器的用户名和盘符提交进仓库，原文中的 `F:\notebook` 统一写作 `%NOTEBOOK_ROOT%`（作者机器上即 `F:\notebook`），`C:\Users\<用户名>\AppData\Local` 写作 `%LOCALAPPDATA%`。`SYSTEM.md` 位于仓库之外，不随仓库提供。  
> **维护原则：** 每完成一项下载或安装后立即核实真实路径、大小、版本与 SHA-256 并登记入表；未完成或待验证项如实标注状态。

---

## 1. 本机已有环境基线（本次任务前已存在，未重新下载）

| 资源名称 | 用途 | 版本 | 实际保存路径 | 必需程度 | 备注 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Node.js & npm | 前端构建与调用 Tauri CLI | `v24.13.0` / `npm 11.6.2` | `F:\node.js\node.exe` | 开发必需 | 本机原有安装 |
| Microsoft Edge WebView2 Runtime | Tauri 2 桌面窗口渲染内核 | `158.0.4370.45` | `C:\Program Files (x86)\Microsoft\EdgeWebView\Application` | 运行必需 | Windows 11 系统自带 |
| Visual Studio Community 2022 Preview (MSVC) | 提供 Rust MSVC 链接器 `link.exe` 与 C 编译器 `cl.exe` | `17.14.0 Preview 1.1`（`MSVC 14.44.34823`） | `C:\Program Files\Microsoft Visual Studio\2022\Preview\VC\Tools\MSVC\14.44.34823` | 开发必需 | 本机原有 Preview 实例（需 `vswhere -prerelease` 检出），`rustc` 与 `cc` 直接复用该编译器完成构建 |
| Windows 10/11 SDK | Win32 API / DPAPI 链接库（`crypt32.lib`、`ucrt.lib` 等） | `10.0.22621.0` | `C:\Program Files (x86)\Windows Kits\10` | 开发必需 | 本机原有安装，已在注册表注册 |
| Python 3（含 `sqlite3`） | 执行测试数据库检查脚本与图标生成脚本 | `3.14.0`（`sqlite3 3.50.4`） | `%LOCALAPPDATA%\Programs\Python\Python314\python.exe` | 测试使用 | 通过 `C:\Windows\py.exe -3.14` 调用 |
| Git | 版本控制 | `2.45.1.windows.1` | `C:\Program Files\Git\cmd\git.exe` | 开发必需 | 本机原有安装 |

---

## 2. 新增下载与安装台账（2026-12-03 起，统一存放于 `%NOTEBOOK_ROOT%\tools\`）

| 资源名称 | 用途 | 来源 | 下载地址 | 获取日期 | 版本 | 实际文件名 | 实际保存路径 | 文件大小 | 必需程度 | 校验信息 (SHA-256) | 备注 |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| Rustup 安装引导程序 | 安装并管理本机 Rust 工具链 | Rust 官方 | `https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe` | 2026-12-03 | `rustup 1.29.3` | `rustup-init.exe` | `%NOTEBOOK_ROOT%\tools\installers\rustup-init.exe` | 12.24 MB (12,839,424 B) | 开发必需 | `38027D51D69A5D05493627A0634DBEA52D6CD793C8F072D2373D3F4163EEC7DB` | MIT / Apache-2.0 |
| Rust MSVC 编译工具链 | 编译 `diary-core` 与 `src-tauri`、执行单测与 `clippy` | Rust 官方 | 由 `rustup-init.exe` 从 `https://static.rust-lang.org` 获取 | 2026-12-03 | `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1` / `clippy 0.1.100` | 工具链目录（含 `rustc.exe`、`cargo.exe`） | `%NOTEBOOK_ROOT%\tools\rust\rustup` & `%NOTEBOOK_ROOT%\tools\rust\cargo` | 1,510.75 MB | 开发必需 | 由 `rustup` 官方清单 SHA-256 校验通过 | 已配置用户环境变量 `RUSTUP_HOME`、`CARGO_HOME`、`CARGO_TARGET_DIR` 均指向 `%NOTEBOOK_ROOT%\tools\rust\` |
| 前端 npm 依赖包与缓存 | React 18、Vite 5、Tailwind 3、TypeScript 5.6、`@tauri-apps/api` & `cli` | npm 官方源 | `https://registry.npmjs.org/` | 2026-12-03 | 共 136 个包（锁定于 `package-lock.json`） | `node_modules` & npm 缓存目录 | `%NOTEBOOK_ROOT%\daily work\notebook\node_modules`（86.93 MB）；缓存：`%NOTEBOOK_ROOT%\tools\npm-cache`（184.27 MB） | 合计 271.20 MB | 开发与构建必需 | `package-lock.json` 完整性哈希校验通过 | `npm run typecheck` 与 `npm run build` 已实测通过 |
| 后端 Cargo Crates 依赖包 | `diary-core` 与 `src-tauri` 编译依赖（`rusqlite`、`aes-gcm`、`argon2`、`tauri` 等） | Crates.io 官方源 | `https://index.crates.io/` & `https://static.crates.io/` | 2026-12-03 | 共 503 个包（锁定于 `Cargo.lock`） | `.crate` 压缩包与解压源码目录 | `%NOTEBOOK_ROOT%\tools\rust\cargo\registry` | 810.26 MB | 开发与编译必需 | `Cargo.lock` SHA-256 校验通过 | 通过 `cargo fetch` 全量拉取至 F 盘 |
| Visual Studio 2022 Build Tools 引导程序 | 安装 MSVC C++ 编译器 `cl.exe` 与链接器 `link.exe` | 微软官方 | `https://aka.ms/vs/17/release/vs_buildtools.exe` | 2026-12-03 | `17.14.37906.3` | `vs_buildtools.exe` | `%NOTEBOOK_ROOT%\tools\installers\vs_buildtools.exe` | 4.27 MB (4,474,072 B) | 可选备用 | `8AAF70D164808D313EE6226AF5D1E3B2DB43C60BE551BFEB2B70CE139D792C37` | 下载留档备用；实际编译直接复用了本机已装的 VS 2022 Preview (`MSVC 14.44.34823`)，`%NOTEBOOK_ROOT%\tools\VSBuildTools` 为空 |
| NSIS 打包工具与 Tauri 插件 | `npm run tauri build` 生成 Windows NSIS 安装包 | Tauri 官方 GitHub Releases | `https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip` 与 `https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.6.1/nsis_tauri_utils.zip` | 2026-12-03 | `NSIS 3.13` / `nsis_tauri_utils v0.6.1` | `NSIS-3.13/`、`NSIS-plugins/nsis_tauri_utils-0.6.1/` | `%NOTEBOOK_ROOT%\tools\tauri-cache\`（通过目录联接 `%LOCALAPPDATA%\tauri` 指向 F 盘，C 盘不占空间） | 6.91 MB (7,245,963 B，共 447 个文件) | 发布构建必需 | 由 Tauri CLI 内置哈希校验通过（`validating hash`） | 经 Barry 同意后于执行 `npm run tauri build` 时自动获取并解压 |

---

## 3. F: 盘环境变量与编译产物位置说明（可复现配置）

为确保所有工具链、缓存与数 GB 编译中间产物均保存在 `F:` 盘而不占用系统盘，已写入当前 Windows 用户级环境变量：

- `RUSTUP_HOME = %NOTEBOOK_ROOT%\tools\rust\rustup`
- `CARGO_HOME = %NOTEBOOK_ROOT%\tools\rust\cargo`（并将 `%NOTEBOOK_ROOT%\tools\rust\cargo\bin` 加入用户 `PATH`）
- `CARGO_TARGET_DIR = %NOTEBOOK_ROOT%\tools\rust\target`
  - 调试版可执行文件：`%NOTEBOOK_ROOT%\tools\rust\target\debug\my-diary.exe`
  - 发布版可执行文件：`%NOTEBOOK_ROOT%\tools\rust\target\release\my-diary.exe`（`10.20 MB`，`10,696,192 B`，SHA-256 `7DB150925C344595EFE135981A3771C1A7B4377DCA6694AAB57E93CA78A7D744`）
  - 发布版 NSIS 安装包：`%NOTEBOOK_ROOT%\tools\rust\target\release\bundle\nsis\My Diary_0.1.0_x64-setup.exe`（`2.64 MB`，`2,765,373 B`，SHA-256 `D9E7FE0E9D6F70CB5907B871E43A975761F5D356DEECDCBEF628DB79AC4D6E5A`）
- Tauri 打包工具缓存联接：`%LOCALAPPDATA%\tauri` → `%NOTEBOOK_ROOT%\tools\tauri-cache`
- 前端 npm 缓存指定命令：`npm install --cache "%NOTEBOOK_ROOT%\tools\npm-cache"`

