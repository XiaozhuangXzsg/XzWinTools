# XzIsland 双 AI 协同交接任务书 (`docs/HANDOFF.md`)

> 本文档用于 **Antigravity (`feat/ui`)** 与 **Codex (`feat/core` via Pebrel)** 之间的精确里程碑交接。

---

## 当前状态（由 Antigravity 与 Codex Phase 0 审计更新）
- **当前阶段**：Phase 0 已在 `main` 完成，并由 `codex exec`（`gpt-6.2-sol`）完成首轮工程交叉审计（详情见 `docs/CODEX_PHASE0_REVIEW.md`）。
- **已合入的 Codex 审计改进**：
  - 契约补齐 `IslandHitRect`（含 `dpr` 与 `geometryVersion`）、`MonitorDescriptor`、`updateWidgetBounds` 与 `artworkUrl`；
  - `validatePluginManifest` 禁止 `entry` 绝对路径与 `..` 路径穿越；
  - `quick-deck` 网页嵌入强制 `validateWebEmbedUrl`（仅放行公开 `https://`，阻断私网/环回地址），并收紧 iframe `sandbox="allow-scripts"`。
- **交接目标**：请 **Codex** 在独立 Worktree `d:\Project\XzWinTools-core`（分支 `feat/core`）中，严格按照 `packages/contract/src/index.ts` 的 TypeScript 接口与下述原子任务清单，搭建 `src-tauri/` 桌面原生后端。

---

## 前置检查（开始写 Rust 代码前先跑一次）

在 `d:\Project\XzWinTools-core` 中执行：
```powershell
rustc --version
cargo --version
```
若未安装 `rustc` / `cargo`，请先停止并向用户报告缺少 Rustup + Visual Studio C++ Build Tools (MSVC)，不要盲目替代方案。

---

## Phase 1 给 Codex 的原子任务清单（按顺序逐步完成，省 Plus 额度）

> **模型与推理档位建议**：
> - 任务 1.1：`gpt-6-luna`（`low`）
> - 任务 1.2 & 1.3：`gpt-6.2-sol`（`medium`）
> - 任务 1.4（Win32 Z-Order / 抗 Win+D / Sparse Package）：`gpt-6.2-sol`（`high`）

### 任务 1.1：初始化 Tauri v2 骨架 + `tauri-specta` 契约对齐
- 在 `src-tauri/` 初始化 Tauri v2 Rust 工程，对接根前端 `apps/shell/dist` 与开发服务 `http://localhost:5173`。
- 集成 `tauri-specta`（或与 `packages/contract/src/index.ts` 一一对应的强类型序列化 Struct），覆盖 `HostBridge` 全部 Command 与 Event。
- **验收**：`cargo check` 通过。

### 任务 1.2：主灵动岛 Win32 窗口引擎（`src-tauri/src/window_manager.rs`）
- 创建主岛无边框透明窗口，启用 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`，确保点击胶囊绝不抢占前台办公/游戏焦点，且不出现在任务栏与 Alt+Tab。
- 实现动态鼠标穿透：前端上报胶囊实际渲染 `Rect`（含展开态边界），Rust 侧结合光标位置实时切换 `WS_EX_TRANSPARENT`（胶囊外空白区 100% 穿透给浏览器标签页）。
- 实现全屏避让：轮询或事件监听 `SHQueryUserNotificationState` + 前台全屏矩形比对，检测到全屏游戏/视频时向前端广播 `fullscreen-state` 并隐藏/退让。
- 支持 `IslandDisplayMode`（`floating-pill` vs `docked-notch`）与 `MonitorStrategy`（`primary` vs `active`）多屏 DPI 精准居中。

### 任务 1.3：Windows 原生数据桥接（`src-tauri/src/bridges/`）
- `media.rs`：使用 `windows` crate 接入 WinRT `GlobalSystemMediaTransportControlsSessionManager`，实时采集曲目、歌手、播放状态、封面缩略图（Base64/Asset URL）与播控指令。
- `system.rs`：使用 `sysinfo` 采集 CPU/内存/网卡上下行速率，配合 Windows Core Audio (`IAudioEndpointVolume`) 读取与调节系统音量及静音。
- `clipboard.rs`：通过 Win32 `AddClipboardFormatListener` 监听剪贴板文本变更并维护最近历史环缓存。
- `notifications.rs`：主路径支持 Sparse Package Identity 的 WinRT `UserNotificationListener`；若当前运行环境无 Package Identity，**必须优雅降级**至内部通知总线/Webhook，严禁 panic。

### 任务 1.4：多独立悬浮窗调度 & L1 插件运行时（`src-tauri/src/plugin_runtime.rs`）
- 按前端 `WidgetInstanceState` 动态创建/销毁独立透明悬浮窗（URL 指向 `apps/shell` 对应 `?surface=widget&instanceId=...`）。
- 每个悬浮窗独立支持 `layerMode`:
  - `'always-on-top'` -> `HWND_TOPMOST`
  - `'desktop'` -> 贴桌面底层 Z-Order（置于普通窗口下，且拦截/处理 `Win+D` 最小化消息保持贴桌面不消失）。
- 扫描 `%APPDATA%/XzIsland/plugins/` 外部 L1 插件目录，校验 `manifest.json` 合法性与权限白名单，支持热刷新列表。

---

## Codex 交付与验收规范
每次完成一个子任务，Codex 必须运行并贴出以下真实输出：
```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
完成后在本文件底部追加「Codex 交付记录」（改动文件、新增/变更契约字段、测试命令实测输出、遗留注意点），再由 Antigravity 做联调与视觉验收。

---

## Phase 1 双 AI 交付记录（2026-12-04）

- **Codex (`feat/core` · `D:\Project\XzWinTools-core`)**：完成 Task 1.1 – 1.3，交付完整 `src-tauri/` 原生桌面引擎：
  - `src-tauri/src/contract.rs` & `state.rs`：1:1 对齐 `@xz-island/contract` 强类型 DTO 与 26 个规范 IPC 命令，广播 `xz://snapshot`。
  - `src-tauri/src/window_manager.rs`：主岛无焦点置顶（`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`）、基于 `report_island_hit_rect` 的动态 `WS_EX_TRANSPARENT` 穿透、全屏避让（`SHQueryUserNotificationState` + 前台窗口比对）、多屏定位，以及真实透明独立悬浮窗动态创建/关闭与单窗层切换（`HWND_TOPMOST` vs `HWND_BOTTOM`）。
  - `src-tauri/src/bridges/`：`system.rs`（`sysinfo` + Core Audio `IAudioEndpointVolume`）、`media.rs`（WinRT SMTC）、`clipboard.rs`（`GetClipboardSequenceNumber` 监听与读写）、`notifications.rs`（WinRT `UserNotificationListener` 探测与无 Package Identity 安全降级）。
  - `src-tauri/src/plugin_runtime.rs`：扫描 `%APPDATA%\XzIsland\plugins`，强制目录隔离与入口规范化防穿越检验，接入 `list_external_plugins`。
- **Antigravity (`feat/ui` · `d:\Project\XzWinTools`)**：
  - 新增 `apps/shell/src/bridge/TauriHostBridge.ts`（含 `isTauriRuntime()`、`parseSurfaceRoute()`、`createHostBridge()`）及多宿主路由（`preview` / `island` / `widget`），在 `IslandHost` 增加展开态设置入口，保持纯浏览器预览与 Tauri 透明窗体双模共存。
  - 已与 `feat/core` 零冲突合并，并在本地通过：`npm.cmd run typecheck`、`npm.cmd run test`（10/10）、`npm.cmd run build`、`cargo --offline fmt --check`、`cargo clippy --offline --all-targets -- -D warnings`、`cargo test --offline`（9/9）、`cargo build --offline`（生成 `src-tauri/target/debug/xz-island.exe`）与浏览器回归验收。
- **待用户桌面实机体验核验项**：实际桌面运行 `xz-island.exe` 时的 SMTC 播放器联动、最大化浏览器标签页点击穿透、混合 DPI 多屏定位与 `Win+D` 行为。

