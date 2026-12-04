# XzIsland Native 双 AI 协同交接单 (`docs/HANDOFF.md`)

> 本文档是 **Antigravity (`feat/ui`)** 与 **Codex (`feat/core` via `D:\Project\XzWinTools-core`)** 在纯 Rust v2 阶段的任务锚点。

---

## 当前阶段：Pure Rust v2（彻底移除 WebView）

- 旧版 Tauri/Web 原型已安全归档至分支 `archive/tauri-prototype`。
- `main` 已重构为 6-crate 纯 Rust Cargo Workspace：
  - `crates/xz-core`（三态状态机、弹簧物理、自动/手动帧率引擎、配置持久化、UiNode AST）
  - `crates/xz-bridges`（纯 Rust SMTC / CoreAudio / `sysinfo` / 剪贴板 / 通知探测 / 全屏·电源·高刷检测）
  - `crates/xz-plugins`（TOML 卡片 + MCP 桥接 + AI Agent Prompt 模板 + WASM 预留）
  - `crates/xz-render`（**Codex 独占主导**）
  - `crates/xz-settings` & `crates/xz-app`（**Antigravity 主导**）

---

## 给 Codex 的任务书（Phase N1：Win32 + DirectComposition + Direct2D 灵动岛渲染引擎）

### 约束与环境（必读）
1. 严格只修改 `crates/xz-render/` 内部文件（绝不触碰 `crates/xz-settings/`、`crates/xz-app/`、`docs/DESIGN.md`）。
2. Cargo 依赖已由宿主预热进离线缓存；所有命令带 `--offline` 且前置 `$env:USERPROFILE\.cargo\bin` 到 `PATH`。
3. 严禁引入 `webview2` / `wry` / `tauri` 等任何网页渲染依赖。

### `crates/xz-render` 核心交付要求
1. **无焦点置顶透明窗口**：
   - `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP`（或兼容回退），绝不抢前台窗口焦点、不入任务栏/Alt+Tab。
   - 顶部水平居中定位在 `primary` 或 `active` 显示器 `y = 0`（随 DPI 缩放精确换算）。
2. **DirectComposition + Direct2D/DirectWrite 平滑内凹弧毛玻璃渲染**：
   - 使用 `D3D11CreateDevice` + `DXGI` `CreateSwapChainForComposition` (`PREMULTIPLIED`) + `IDCompositionDevice` + `ID2D1DeviceContext` + `IDWriteFactory`。
   - 必须加载 `Microsoft YaHei UI`（中文与常规文字）和 `Cascadia Mono` / `Consolas`（数字 `tabular-nums`）。
   - **三态几何与动效**：由 `xz_core::NotchAnimator` 驱动三阶贝塞尔内凹耳翼 `ID2D1PathGeometry`（左右上角平滑贴屏幕顶边 `y = 0`、下端大圆角），按 `docs/DESIGN.md` 精确渲染：
     - `Dormant`：默认约 `96×6` 贴顶微刘海 + 播放/通知微光指示线。
     - `HoverPeek`：悬停单行胶囊（约 `356×38`），封面圆角图标 + 单行标题 + 波形条 + 3 状态圆点，支持滚轮切卡。
     - `ExpandedPanel`：点击展开大面板（约 `640×308`），顶部图标导航条（含图钉固定与齿轮打开设置）+ 主页三栏（媒体播控 / 中心时间与状态 / `2×2` 快捷开关）+ 底部插件入口 + Notifications/System/Clipboard/Plugins 子页。
   - 支持开启 `show_perf_overlay` 时在右上角/左下角显示实时 `FPS | ms | MB` 微监控角标。
3. **精准凹弧区域命中测试与智能/手动帧率循环**：
   - 精确判断鼠标是否处于当前凹弧几何轮廓内：外部区域设置 `WS_EX_TRANSPARENT` 100% 穿透；进入 Dormant 微刘海区停留满 `hover_delay_ms` 切换至 `HoverPeek`；点击切换 `ExpandedPanel`（点击设置图标触发打开设置回调）；点击外部或移出超时收起。
   - 使用 `CreateWaitableTimerExW(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION)` 配合 `xz_core::FramePacer`：支持手动锁定 `30–240 FPS` 与智能自动调频（动画期跑满刷新率，Dormant 静态期进入 **0 FPS 事件阻塞休眠**）。
   - 监听 `RegisterWindowMessageW("XzIsland.ReloadConfig")` 立即热加载用户通过设置中心修改的个性化与帧率参数。
4. **验收门禁**：
   - `cargo --offline fmt --check`
   - `cargo clippy --offline -p xz-render --all-targets -- -D warnings`
   - `cargo test --offline -p xz-render`（包含凹弧几何边界与点命中测试单测）。
