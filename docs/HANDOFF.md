# XzIsland Native 双 AI 协同交接单 (`docs/HANDOFF.md`)

> 本文档是 **Antigravity (`feat/ui`)** 与 **Codex (`feat/core` via `D:\Project\XzWinTools-core`)** 的单一协同事实来源。

---

## 当前里程碑状态：v2.3 设置中心全面居中、第一层模块化硬件遥测、第二层彩色极简矢量图标与仿 iOS 长按拖拽已完成

- **核心升级与交付清单（v2.3）**：
  1. **设置中心全局文字与图标居中校准（`crates/xz-settings/src/{window.rs, ui/widgets.rs}`）**：
     - 修复侧栏 6 枚导航按钮文字与图标贴顶偏移，外层显式包裹 `height(Length::Fill)` + `align_y(Vertical::Center)` 与对称 `Padding`，使其与 `FluentMica` `3×16px` 天蓝指示条精准同轴；统一修正 `secondary_button`、`compact_icon_button`、`primary_button` 与 `segmented_control` 的 CJK 行盒居中。
  2. **第一层悬停胶囊高度模块化 + 全量硬件遥测（`crates/xz-core/`, `crates/xz-bridges/`, `crates/xz-render/`）**：
     - 统一三态宽度上限由 `760px` 放宽至 **`960px`**（默认 `560px`），新增 `PeekBarConfig` 支持 11 类微模块自由开关、排序与溢出优雅省略：`MiniMedia`、`Waveform`、`Microphone`、`Battery`（无电池台式机自动隐藏）、`Cpu`（% + GHz）、`Gpu`（% + VRAM G）、`Memory`（% + used G）、`Network`（↑↓ B/s–MB/s）、`DiskIo`（R/W）、`Clock`、`PluginRings`。
     - `xz-bridges/src/system.rs` 与 `system/pdh.rs` 纯 Rust 离线集成 `sysinfo`、DXGI 显存、动态 `pdh.dll`（GPU 引擎占用 + 磁盘读写）与 CoreAudio 麦克风检测，并在 Dormant 待机态跳过重度采集维持 `0.000%` 功耗。
  3. **第二层 iOS 26/27 Liquid Glass 多彩极简矢量重构（`crates/xz-render/src/{panel_icons.rs, renderer.rs, dcomp.rs}`）**：
     - 遵循 `ui-ux-pro-max`、`frontend-ui-engineering` 与 Stitch 生成稿（[stitch-v23-island.png](file:///d:/Project/XzWinTools/docs/design-refs/stitch-v23-island.png) / `docs/DESIGN.md` 第 6 章）：顶栏 5 导航 + 右侧固定/设置全面改用预烘焙纯矢量彩色图标与语义发光高亮胶囊，悬停时浮现极简暗玻璃中文微气泡提示；`2×2` 控制磁贴改用居中大号彩色图标 + 状态指示；二级「系统」页与主页时钟卡同步升级硬件圆环视觉（亮/暗对比均经单元测试验证 >= 4.5:1）。
  4. **取消「布局」按键，改为双层仿 iOS 360ms 长按浮起拖动（`crates/xz-render/src/window.rs`）**：
     - 移除 `Action::Layout` 与旧 `edit_layout`；为第一层微模块（`Slot::Peek`）与第二层主页三栏/`2×2` 磁贴（`Slot::Column` / `Slot::Tile`）实现统一 `PressTracker`：360ms 内短按维持原点击逻辑不误触；长按 360ms 蓄力后浮起放大（`1.045×` + 阴影 + 速度微倾斜），拖移越过同类邻位中线时实时换序，其余组件由独立 240Hz `SpringChannel` 丝滑让位，松手果冻落位并立即保存广播同步设置中心。

---

## v2.3 实测验证记录（`d:\Project\XzWinTools`）

- **全仓质量门禁（最终代码态）**：
  - `cargo --offline fmt --check`：退出码 `0`
  - `cargo clippy --offline --workspace --all-targets -- -D warnings`：退出码 `0`
  - `cargo test --offline --workspace`：**36/36** 非忽略单元测试通过（`xz-bridges` 6、`xz-core` 17、`xz-plugins` 2、`xz-render` 10 + 1 ignored、`xz-settings` 1、`xz-app` 0）
  - 宿主机渲染集成测试 `composition_window_presents_handles_clicks_and_returns_to_idle`：在真实桌面通过（Dormant `0.000%` 单核 / `0.000%` 32 核）
  - Release 编译与 CLI 冒烟：`target\release\xz-island.exe` 体积 **`6,903,296 bytes` (`6.58 MB`)**，`--check-config` 与 `--print-prompt mcp` 均退出码 `0`
- **真机实测（`cua-driver` 桌面验收）**：
  - 连续 3 次拉起 `--settings` 进程数严格 **= 1**；设置窗口内存 `WorkingSet64` 保持 **`24.19–26.84 MB`**（`Private 15.94–17.86 MB`）。
  - 实机截屏核验 `ObsidianGlass`、`FluentMica` 与底部「第一层悬停胶囊微模块（11 类）」面板：全部文字图标垂直居中对齐、无溢出无偏移，测试后已恢复用户原 `%APPDATA%\XzIsland\config.toml`。

---

## 历史记录：v2.2 双进程单实例、双主题设置中心、iOS 27 悬浮窗、模块自由排布与 `tiny-skia` 极限内存瘦身（归档）

- **核心升级与交付清单（v2.2）**：
  1. **Bug #1 修复：双进程互斥单实例 + 窗口唤醒（`crates/xz-bridges/src/environment.rs`, `crates/xz-app/src/main.rs`）**：
     - 独立守护 `Local\XzIsland.Main.SingleInstance` 与 `Local\XzIsland.Settings.SingleInstance` 命名 Win32 互斥锁；重复点击托盘/灵动岛打开设置或重复启动主岛时自动通过 `focus_window_by_title("XzIsland 设置中心")`（`ShowWindow(SW_RESTORE)` + `SetForegroundWindow`）激活已有窗口后立即退出，杜绝多设置窗口堆积。
  2. **设置中心 UI 重塑与 iOS 27 弹簧引擎（`crates/xz-settings/src/{window.rs, ui/}`）**：
     - 新增独立于灵动岛玻璃材质的双设置皮肤 `SettingsUiTheme`（`ObsidianGlass` 液态暗夜玻璃默认 | `FluentMica` Win11 原生云母 + DWM 暗色 Mica 标题栏同步）。
     - 在 `crates/xz-settings/src/ui/motion.rs` 实现 240Hz 子步进二阶弹簧引擎，内置 `PRESS_TACTILE`、`LIQUID_PILL`、`TOGGLE_JELLY`、`PAGE_SETTLE` 4 组调参常量；动画收敛后切回 `Subscription::none()` 实现 0 FPS 休眠。
     - `220px` 侧边栏采用 6 枚 16×16 矢量几何图标替换 `01–06` 数字编号；全页面控件替换为左文右开关 `toggle_row`、`4px` 精细滑块与物理滑动分段控制器。
  3. **悬浮窗内部 iOS 27 深空黑曜 Bento 重构与矢量图标化（`crates/xz-render/src/{dcomp.rs, renderer.rs, window.rs, panel_icons.rs}`）**：
     - 收紧默认展开高度至 `expanded_height = 276.0`，移除旧底栏并居中底部 `36×4px` 胶囊把手；新增 `ID2D1LinearGradientBrush` 1px 渐变边框与缓存机制。
     - 三栏 Bento 主页卡片：媒体卡（专辑取色氛围辐射 + 5 柱波形 + 渐变进度条与左右独立时间 + 矢量播控按钮）、时钟与双环（`CPU`/`VOL` `4px` 圆帽渐变圆环 + `8px` 辉光弧）、`2×2` 控制中心磁贴（`悬停展开`、`可穿透`、`静音`、`专注模式`），同步保留实时点击回弹。
  4. **主页模块与控制磁贴自由编辑（`crates/xz-core/src/config.rs`, `crates/xz-render/`, `crates/xz-settings/`）**：
     - `HomeLayoutConfig { columns: [HomeModuleKind; 3], quick_tiles: [QuickTileKind; 4] }` 支持 `sanitize()` 去重校验并持久化至 `config.toml`。
     - 展开态顶栏新增「布局」切换模式：直接拖拽 Bento 专栏或 `2×2` 磁贴进行交换保存并广播同步；设置中心「个性化 -> 悬浮窗模块排布」提供双向同步排序按钮与恢复默认。
  5. **全链路内存与冷启动优化（`Cargo.toml`, `crates/xz-render/src/{renderer.rs, backdrop.rs}`, `crates/xz-settings/`）**：
     - `iced` 从 `wgpu`（DX12 + Vulkan + NV Pbuffer）彻底切换至纯软件 `tiny-skia` + `[profile.release]`（`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = true`）。
     - `xz-render` 在 Dormant 静止休眠时释放后台 backdrop 位图缓冲区、缓存 D2D 笔刷/描边/文字格式并调用 `trim_working_set()`（`K32EmptyWorkingSet`）。

---

## v2.2 实测对比与门禁记录（`d:\Project\XzWinTools`）

| 指标 | v2.1 基线（`wgpu`） | v2.2 实测（`tiny-skia` + D2D 缓存） | 变化幅度 |
| :--- | :--- | :--- | :--- |
| 单文件 Release 体积 (`target\release\xz-island.exe`) | `12,680,192 bytes` (`12.09 MB`) | `6,784,512 bytes` (`6.47 MB`) | **-46.5%** |
| 设置进程常驻内存 (`WorkingSet64` / `Private`) | `287.1 MB`（含 `wgpu` 开销） | `25.25–32.10 MB`（Private `16.19–21.76 MB`） | **-88.8% ~ -91.2%** |
| 设置窗口冷启动就绪耗时（`cua-driver` 实测） | `~5.2 s` | `~1–2 s` | **-65%+** |
| 连续 3 次重复启动 `--settings` 进程数 | 多开堆积（Bug #1） | 严格 `1` 个（激活原窗口） | **已闭环修复** |

- **全仓质量门禁（最终代码态）**：
  - `cargo --offline fmt --check`：退出码 `0`
  - `cargo clippy --offline --workspace --all-targets -- -D warnings`：退出码 `0`
  - `cargo test --offline --workspace`：**29/29** 非忽略单元测试通过（`xz-bridges` 4、`xz-core` 15、`xz-plugins` 2、`xz-render` 7 + 1 ignored、`xz-settings` 1、`xz-app` 0）
  - 宿主机渲染集成测试 `composition_window_presents_handles_clicks_and_returns_to_idle`：在真实桌面通过（Dormant `0.000%` CPU）
  - Release CLI 冒烟（`--check-config`、`--print-prompt mcp`）：退出码均 `0`
- **视觉实机复验（`cua-driver` 150% DPI / `1622×1125` 原生截屏）**：
  - 实测发现并绕过上游 `iced_tiny_skia 0.13.0` 两项缺陷（`Canvas` `clip_bounds` 未乘 `group.transformation()` 与 `Svg` 双重乘以 `scale_factor`），改用全原生 `renderer.fill_quad` 自定义 `Widget`（`NavIconQuad`、`ToggleQuad`、`SegmentedQuad`、`SidebarPillQuad`、`PreviewStageQuad`）；实测 `ObsidianGlass`、`FluentMica` 与「性能与帧率」全部控件像素级对齐、无方框字、无偏移。

---

## 弹簧物理参数与关键 Gotchas

- **设置中心弹簧调参入口**：[crates/xz-settings/src/ui/motion.rs](file:///d:/Project/XzWinTools/crates/xz-settings/src/ui/motion.rs)（可调 `PRESS_TACTILE`、`LIQUID_PILL`、`TOGGLE_JELLY`、`PAGE_SETTLE` 的 `damping` 与 `response`）。
- **主灵动岛弹簧调参入口**：[crates/xz-core/src/state.rs](file:///d:/Project/XzWinTools/crates/xz-core/src/state.rs)。
- **新增渲染陷阱（`iced_tiny_skia 0.13.0`）**：禁止在设置中心使用 `Canvas` 与 `Svg`（`tiny-skia` 后端在滚动区或 >100% DPI 下会引发裁剪偏移与双重缩放），新增图形或指示器请统一继承 `renderer.fill_quad` 模式。

---

## 历史记录：v2.1 边缘顺滑、Wisland 毛玻璃、纯黑双主题与设置中心 UI 重塑（归档）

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
