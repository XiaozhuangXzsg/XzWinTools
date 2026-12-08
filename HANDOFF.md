# XzIsland Native 项目交接入口 (`HANDOFF.md`)

> **单一事实来源**：完整工程总规范见 [AGENTS.md](AGENTS.md)，详细阶段变更、文件索引、测试基线与真机核验清单见 [docs/HANDOFF.md](docs/HANDOFF.md)。本文件仅保留当前最新交接摘要，防止旧日志误导。

## 当前最新状态摘要（分支 `feat/ui` · v5.2.0-wip）

1. **100% 纯原生单一图形栈（已彻底移除 `iced` / `wgpu` / `winit` / `tiny-skia`）**：
   - 主岛、桌面悬浮窗、插件悬浮窗与按需独立设置中心统一采用 **Win32 + DirectComposition (`WS_EX_NOREDIRECTIONBITMAP`) + Direct2D / DirectWrite + D3D11 HLSL**；
   - 单文件 Release 二进制 `xz-island.exe` 体积为 **4.64 MB**，严禁回退引入 WebView2 / Node / HTML / `iced`。
2. **本阶段已完成的核心改造**：
   - **纯原生 NTQQ 极简设置中心**（`crates/xz-settings/src/native_ui/` & `window.rs`）：左侧 208px 直连 GPU 实时桌面采集 + 高斯磨砂 / HLSL 光学液态折射（失焦与拖动均 120–240Hz 实时透出背景），右侧无缝直切 100% 纯实体画布；6 栏极简导航、3 大核心主题（琉璃磨砂 / 液态玻璃 / 极夜纯黑）+ 浅/深/跟随系统子选项、无损预设替换滑块、Win32 原生文件夹选择与中文 IME 输入弹窗；
   - **灵动岛与桌面体验升级**：主页移除右侧四键并整合静音长按锚点调音、系统监控双端重设计 + 2.4G HID/蓝牙统一无线外设电量（`peripherals.rs`）、中转架原生 OLE `IDropTarget` 拖放与防误缩回锁定（`ole_dnd.rs`）、全列表 GPU 垂直边缘渐变模糊（`with_vertical_fade_clip`）、彻底取消番茄钟；
   - **全局流畅度与交互优化**：悬浮窗突破 `WM_TIMER` 64Hz 限制升级为高精度事件驱动循环（动态 `timeBeginPeriod(1)` 跑满 60–240Hz，静帧 0 FPS 休眠）、四边 16dp 磁吸对齐（按住 `Alt` 跳过）、主岛与设置窗 `Esc` / 方向键快捷操作。
3. **视觉设计基准**：全部最新 Stitch 设计稿已随仓库归档于 `.stitch/designs/`（最新设置中心定稿为 `.stitch/designs/settings-ntqq-native.png`）。
4. **已实测通过的验证基线**：
   - `cargo fmt --check` 通过；
   - `cargo clippy --workspace --all-targets -- -D warnings` 通过（0 warnings）；
   - `cargo test --workspace` 通过（**234 passed, 0 failed, 2 ignored**）；
   - `cargo build --release -p xz-app` 通过（4.64 MB，CLI `--version` / `--check-config` 退出码 0）。
5. **待办与真机确认**：详见 [docs/HANDOFF.md](docs/HANDOFF.md)「待下一位开发者 / Antigravity 接手验证与后续项」。
