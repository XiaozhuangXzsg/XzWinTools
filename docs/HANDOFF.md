# XzIsland Native 双 AI 协同交接单 (`docs/HANDOFF.md`)

> 本文档是 **Antigravity (`feat/ui`)** 与 **Codex (`feat/core` via `D:\Project\XzWinTools-core`)** 的单一协同事实来源。

---

## 当前里程碑状态：v2.1 边缘顺滑、Wisland 毛玻璃、纯黑双主题与设置中心 UI 重塑已完成

- 旧版 Tauri/Web 原型保留于 `archive/tauri-prototype`（`2cee4f8`）。
- **核心架构与视觉升级要点（v2.1）**：
  1. **边缘顺滑修复（`crates/xz-render/src/{geometry.rs, dcomp.rs}`）**：填充路径顶边按 `wisland/ui/shape.py` 外延至 `y = -1.5` 彻底消除 `y = 0` 顶边横线接缝；新增开放下轮廓 `rim_outline()` 仅描可见边缘（1px 外暗线 + 垂直渐变内高光）。
  2. **移植 `AsamiAkito/wisland` 真毛玻璃（`crates/xz-render/src/backdrop.rs`）**：初始化设置 `WDA_EXCLUDEFROMCAPTURE`（`0x11`），后台独立线程仅在活动且需要模糊时运行，通过 `GDI StretchBlt(HALFTONE, SRCCOPY)`（禁用 `CAPTUREBLT` 防闪烁）按 `blur_downscale`（`6..=20`）降采样 + 两遍 3×3 盒式模糊 + `LuminanceTracker` 3 秒亮度滞回。
  3. **5 档主题支持（含绝对纯黑双主题）**：`Auto`、`PureBlack`（`#000000` 无模糊物理刘海，直接挂起采样线程零额外开销）、`PureBlackGlass`（`#000000` + 实时毛玻璃）、`Dark`、`Light`。
  4. **三态严格同宽 + 纯纵向 240Hz 果冻动效（`crates/xz-core/src/{config.rs, state.rs}`）**：`Dormant` / `HoverPeek` / `ExpandedPanel` 统一共用 `island_width`（默认 `560.0`，`360..=760px`），切换零横向抖动仅做纵向弹性延展；240Hz 子步进错峰弹簧配合 `pull_y` / `tilt_x` 指针微牵引与 `press_recoil` 点击回弹，收敛后即回落 0 FPS 休眠。
  5. **Stitch v2 主题自适应设置中心 + 托盘快切（`crates/xz-settings/src/{window.rs, tray.rs}`）**：新增 `NotchPreviewCanvas` 实时三态预览舞台、3 套随主题同步切换的控制台皮肤、5 档主题色板卡、统一宽度滑块及托盘 5 档主题右键快切；同时修复了原手动全量读取 19.7 MB `msyh.ttc` 阻塞 `iced`/`fontdb` 冷启动导致的慢显影问题。

---

## 已实测通过的验证记录（主工作区 `d:\Project\XzWinTools`）

- `cargo --offline fmt --check`：退出码 `0`
- `cargo clippy --offline --workspace --all-targets -- -D warnings`：退出码 `0`（0 警告）
- `cargo test --offline --workspace`：**22/22** 非忽略测试通过（`xz-core` 12、`xz-bridges` 3、`xz-plugins` 2、`xz-render` 5）
- 宿主桌面真实交互冒烟测试 `cargo test --offline -p xz-render --lib composition_window_presents_handles_clicks_and_returns_to_idle -- --ignored --nocapture`：在真实桌面会话下 **通过**（`StretchBlt` 无 `E_ACCESSDENIED` 报错，Dormant CPU 仅 `0.781%` 单逻辑核 / `0.024%` 全机 32 核）
- `cargo build --offline --release -p xz-app`：退出码 `0`，产物 `target\release\xz-island.exe`（`12.09 MB`）
- `cua-driver` 实机设置中心截图验收（`launch_app` + `get_window_state` `1080×750`）：验证中文渲染清晰无方框、顶部实时凹弧画布与 5 主题卡片布局完整。

---

## 实机体验注意事项

1. 主灵动岛启用 `WDA_EXCLUDEFROMCAPTURE`（`0x11`）以避免背景模糊自嵌套鬼影，因此标准屏幕截图 API 会将其透明排除；真实玻璃穿透与 240Hz 果冻弹力手感请直接通过实体屏幕观察确认。
2. 如桌面上已有旧版 v2.0 `xz-island.exe` 正在运行（共享同一 Win32 类名 `XzIsland.Native.Notch`），请先右键托盘退出旧进程再启动新版 `target\release\xz-island.exe`。

---

## 下一阶段规划（Phase N3）

1. WASM 沙箱插件运行时（`wasmtime`）接入与热加载强化。
2. 实机多屏高 DPI 热切换与 `Auto` 3 秒亮度滞回长时体感微调。
