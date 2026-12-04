# XzIsland Native 双 AI 协同交接单 (`docs/HANDOFF.md`)

> 本文档是 **Antigravity (`feat/ui`)** 与 **Codex (`feat/core` via `D:\Project\XzWinTools-core`)** 的单一协同事实来源。

---

## 当前里程碑状态：Phase N1–N2 纯 Rust v2 核心与界面已集成落地

- 旧版 Tauri/Web 原型已安全归档至分支 `archive/tauri-prototype`（`2cee4f8`），主干已彻底移除 WebView2 / Node / HTML 依赖。
- **6-Crate 纯 Rust Cargo Workspace** 已合入 `feat/ui` 并快进至本地 `main`：
  - `crates/xz-core`：三态状态机、`NotchAnimator` 阻尼弹簧、`FramePacer`（`Auto` 自适应 / `Manual(30..=240 FPS)` / Dormant 0 FPS 休眠）、TOML 配置持久化、`UiNode` 声明式 AST 与路径/HTTPS 安全校验（8 项单测通过）。
  - `crates/xz-bridges`（Codex 实现）：WinRT SMTC 媒体监测与控制、Windows Core Audio (`IAudioEndpointVolume`)、`sysinfo` CPU/内存/网络、工作集内存采样、`GetClipboardSequenceNumber` + `CF_UNICODETEXT` 剪贴板读写、安全 Package Identity 通知探测、全屏/电源/显示器刷新率/HKCU 自启及 `XzIsland.ReloadConfig` 广播（3 项单测通过）。
  - `crates/xz-plugins`：TOML 卡片与 MCP 桥接扫描加载器、`UiNode` 安全过滤与内置 3 套 AI Agent Prompt Studio 模板（`TOML 卡片` / `MCP 工具接入` / `WASM 插件`）（2 项单测通过）。
  - `crates/xz-render`（Codex 实现）：Win32 无焦点置顶分层窗口（`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP`）+ DirectComposition + Direct2D/DirectWrite（显式绑定 `Microsoft YaHei UI` 与 `Cascadia Mono`）+ 贴顶三阶贝塞尔内凹耳翼（`Dormant` / `HoverPeek` / `ExpandedPanel`）、精确曲线外点击穿透（动态 `WS_EX_TRANSPARENT`）及高分辨率等待定时器（2 项非忽略单测通过 + 1 项交互式窗口冒烟测试在 `feat/core` 显式运行通过）。
  - `crates/xz-settings`（Antigravity 实现）：系统托盘常驻菜单与按需独立 `iced 0.13`（`wgpu`）6 标签页设置中心（含内置 AI Agent Prompt Studio 一键复制、`Microsoft YaHei UI` 中文字体防方框）。
  - `crates/xz-app`（Antigravity 实现）：可执行入口 `xz-island.exe`，支持 `--settings`、`--check-config`、`--print-prompt <toml|mcp|wasm>` 与默认主守护循环（修复 `on_reload_plugins` 回调中的重复广播循环，并支持托盘 `RenderWakeup::Shutdown` 优雅退出）。

---

## 已实测通过的验证记录（主工作区 `d:\Project\XzWinTools`）

- `cargo --offline fmt --check`：退出码 `0`
- `cargo clippy --offline --workspace --all-targets -- -D warnings`：退出码 `0`
- `cargo test --offline --workspace`：15 passed, 0 failed（另 `xz-render` 的交互式桌面测试 `composition_window_presents_handles_clicks_and_returns_to_idle` 在 `#[ignore]` 模式下跳过，此前在 Codex 阶段实测通过）
- `cargo build --offline --release -p xz-app`：退出码 `0`，产物 `target\release\xz-island.exe`（12,394,496 字节 / 11.82 MB）
- 非交互式 Release 冒烟（`Start-Process -Wait -RedirectStandardOutput`）：
  - `xz-island.exe --check-config`：退出码 `0`，输出 `XzIsland Native config OK | fps=Auto | plugins=0`
  - `xz-island.exe --print-prompt mcp`：退出码 `0`，输出 44 行中文 MCP 桥接 Prompt 模板

---

## 待实机交互验证项

1. 真实 Windows 10/11 桌面的 **多显示器 DPI 热切换**、**跨进程 `WS_EX_TRANSPARENT` 凹弧外点击穿透** 与 **真实 SMTC 媒体播放器联调**。
2. 贴顶三态动画手感、`HoverPeek` 悬停延时与 `ExpandedPanel` 在真实壁纸上的可视观感（当前桌面背景透视采用半透明合成与高光描边，未开启桌面背景实时高斯模糊）。

---

## 下一阶段规划（Phase N3）

1. **DirectComposition 桌面背景真实模糊（Acrylic / HostBackdropBrush）**：在不破坏三阶贝塞尔内凹耳翼透明裁剪的前提下引入底层高斯模糊采样。
2. **WASM 沙箱运行时接入（`wasmtime`）**：基于 `xz-core` / `xz-plugins` 预留 `wasm` 清单契约落实内存/权限受限插件执行环境。
3. **多屏交互打磨与设置中心细节完善**：实机体验后微调弹簧阻尼、触控板/滚轮惯性与托盘菜单本地化细节。
