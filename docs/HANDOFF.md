# XzIsland Native 双 AI 协同交接单 (`docs/HANDOFF.md`)

> 本文档是跨会话与跨开发者 Antigravity / Codex 的**单一事实交接入口**。接手本项目时，请先通读根目录 [AGENTS.md](../AGENTS.md) 与本节最新快照，并查看 [.stitch/designs/](../.stitch/designs/) 中的最新视觉设计稿。

---

## 当前交接快照：v5.2.0-wip 纯原生零 `iced` 设置中心 + 液态玻璃高刷 + 2.4G 外设电量（分支 `feat/ui`）

### 1. 当前核心架构真相（接手必读）
- **100% 纯原生单一图形栈**：已**彻底移除 `iced` / `wgpu` / `winit` / `tiny-skia` 全部依赖树**（见 `Cargo.toml`、`crates/xz-settings/Cargo.toml`）。主岛、桌面悬浮窗、插件悬浮窗与按需独立设置中心现已 100% 统一为 **Win32 + DirectComposition (`WS_EX_NOREDIRECTIONBITMAP` + `DXGI_ALPHA_MODE_PREMULTIPLIED`) + Direct2D / DirectWrite + D3D11 HLSL**，单文件 Release 体积从 ~20 MB 骤降至 **4.64 MB**，全仓严格 Clippy 仅需 ~1 秒。
- **严禁回退引入 WebView2 / Node / HTML / `iced` / `wgpu`**；所有旧版 `config.toml` 字段（含 `settings_renderer`、`obsidian-glass`、`fluent-mica`、`pomodoro`、`quick-tiles`）均保留反序列化向后兼容，绝不破坏升级路径。
- **前端与非前端分工规范**：一切新 UI / 视觉改造优先通过 **Stitch** 出设计稿并归档至 `.stitch/designs/`，再以纯 Rust Direct2D/DirectWrite + HLSL 还原；非 UI 底层系统/驱动/节拍代码保持 MIT 净室、零新增外部 crate、支持 `--offline` 编译。

### 2. 本阶段已落地变更清单（均在 `feat/ui` 当前工作树，已通过全量离线测试）

#### 批次 A — 液态玻璃与桌面收纳盒 4 项修复
- 消除液态玻璃边缘双白线割裂（移除 `liquid_shader.rs` 中 `RING_INSET_DP` 内环，改为单层连续平滑高光 `rimLip + rimGlow + fresnel`）；
- 修复桌面悬浮窗失焦/鼠标移开后液态背景定格不刷新（`gpu_backdrop.rs`、`dcomp.rs`、`desktop_widgets.rs`、`floating_widget/native.rs`、`window.rs` 零拷贝 `poll_gpu_backdrop`）；
- 消除零边距悬浮窗四角灰色直角底（`shadow_alpha = 0.0`）；
- 修复 `FileBox` 顶部工具栏（列表/名称/打开）鼠标穿透点击滚出图标的问题（命中区 `intersect_rect` 裁剪 + 顶栏后绘）。

#### 批次 B — 灵动岛 v5.2.0 7 项核心升级
- **主页精简 + 静音长按锚点调音**（`xz-core/src/config.rs`、`xz-render/src/{renderer.rs,window.rs}`、`xz-bridges/src/system.rs`）：移除主页右侧 4 枚快捷磁贴（保留在设置/托盘），媒体与时钟自动配比（~62% / 38%）；静音整合入媒体控制，短按静音、按住 `>=160ms` 或横拖 `>=4dp` 弹出锚点对齐音量浮层（静音键中心 == 当前音量），拖至 `0%` 自动同步静音；
- **系统监控 UI 双端重设计**（`renderer.rs`、`desktop_widgets.rs`、`dcomp.rs`）：灵动岛「系统」页与桌面 `SysMonitor` 悬浮窗均升级为精密圆环仪表 + 面积折线图（`sparkline_area`）+ 统一无线外设电量卡片；
- **中转架原生 OLE 拖放 + 防缩回锁定**（新建 `crates/xz-render/src/ole_dnd.rs`、`window.rs`、`renderer.rs`）：STA `OleInitialize` + `IDropTarget` + `DoDragDrop(CF_HDROP)`，外部拖文件经过顶边刘海/胶囊自动临时抬起 `WS_EX_TRANSPARENT` 显示“松开鼠标暂放文件”；打开中转架锁定展开不因鼠标移开误缩回，并支持把暂存文件拖出；
- **全场景垂直边缘渐变模糊滚动**（`dcomp.rs::with_vertical_fade_clip`）：基于 Direct2D `PushLayer` + 线性透明度渐变画刷覆盖剪贴板、插件列表/详情、音频输出、桌面 `FileBox`（同步加弹簧滚动）、`NotesTodo`、浮动插件与新设置中心；
- **彻底取消番茄钟**（保留 `config.toml` serde 兼容，`WorkbenchView::default() = FileShelf`）；
- **液态玻璃动态背景高刷追踪**（`gpu_backdrop.rs`、`window.rs`、`desktop_widgets.rs`、`floating_widget/native.rs`）：单次排空最多 3 帧 DXGI 排队帧 + 450ms `active_backdrop_until` 高刷窗口（60–360Hz），静帧回落 65ms 低开销检查；
- **2.4G + 蓝牙统一无线外设电量模块**（新建 `crates/xz-bridges/src/peripherals.rs`、`bluetooth.rs`、`system.rs`）：纯 Rust Win32 `hid.dll`/`setupapi.dll` 净室实现，支持英菲克（ZHEN `1D57:FA65`、IN9 `248A:5B2F`）、RK/Royal Kludge（`0x1A`）、罗技 HID++ 2.0、雷蛇 90B XOR、自定义 `<data_dir>/peripheral_protocols.json`，以及 Windows PnP `DEVPKEY_Device_BatteryLevel`（覆盖 OnePlus Buds 等蓝牙 HFP/BLE 设备）。

#### 批次 C — 纯原生 NTQQ 极简设置中心（移除 `iced`）+ 全局高刷流畅度与交互升级
- **统一 3 大核心主题 + 自动/深/浅子选项 + 无损预设**（`crates/xz-core/src/config.rs`、`crates/xz-bridges/src/environment.rs`、`crates/xz-render/src/{window.rs,tray_popup.rs}`）：收束为「琉璃磨砂 / 液态玻璃 / 极夜纯黑」，新增 `windows_prefers_light_theme()` 读取系统明暗、`sync_theme_with_island` 一键同步、灵动岛液态玻璃极性覆盖，主界面滑块大幅精简为直觉预设 + 默认折叠高级微调；
- **纯原生 Win32 + DirectComposition 设置中心**（新建 `crates/xz-settings/src/native_ui/{mod.rs,theme.rs,widgets.rs,pages.rs,dialogs.rs}`、重写 `crates/xz-settings/src/window.rs`、删除旧 `crates/xz-settings/src/ui/`）：
  - 根治了 `wgpu-hal` DX12 硬编码 `CompositeAlphaMode::Opaque` 导致左侧无法半透明的底层问题；
  - 左侧 208px 导航栏直连 GPU 实时桌面采集 + 高斯磨砂 / HLSL 光学折射（失焦/拖动均 120–240Hz 实时透出背景），右侧无缝直切 100% 纯实体画布，6 栏极简导航（外观与主题 / 灵动岛与交互 / 桌面悬浮窗 / 通知与接力 / 插件生态 / 系统与关于），扁平单行表单 + 浮动下拉菜单 + 原生 Win32 `IFileOpenDialog` 文件夹选择器与中文 IME 模态输入框；
  - `crates/xz-render/src/dcomp.rs` 新增零闪烁 `Graphics::resize(width, height, dpi)`；
- **全局高刷循环、四边磁吸与快捷交互**（`desktop_widgets.rs`、`floating_widget/native.rs`、`window.rs`）：悬浮窗突破 `WM_TIMER` 64Hz 上限升级为高精度事件驱动循环（按需配对 `timeBeginPeriod(1)` / `timeEndPeriod(1)` 跑满 60–240Hz，静帧 0 FPS 休眠）、新增 16dp 四边磁吸（按住 `Alt` 跳过）、主岛/设置窗支持 `Esc` 与方向键快捷操作、拖拽期抑制低优后台轮询。

### 3. 已归档视觉设计稿（仓库内直接可看）
- `.stitch/designs/settings-ntqq-native.png`（当前最新纯原生 NTQQ 极简设置中心定稿）
- `.stitch/designs/settings-liuli-frosted.png` / `settings-liquid-glass.png`
- `.stitch/designs/stitch-v520-home-volume.png`（主页与静音长按音量浮层）
- `.stitch/designs/stitch-v520-sysmonitor-24g.png`（系统监控与 2.4G/蓝牙外设电量双端视图）
- `.stitch/designs/stitch-v520-shelf-edgefade.png`（中转架释放区与垂直渐变模糊边缘）

### 4. 最新实测验证基线（已实测通过）
- `cargo fmt --check`：通过
- `cargo clippy --offline --workspace --all-targets -- -D warnings`：通过（0 warnings，1.07s）
- `cargo test --workspace --offline`：**234 passed, 0 failed, 2 ignored**（`xz-bridges` 68+1、`xz-core` 65、`xz-plugins` 13、`xz-render` 87+1、`xz-settings` 1）
- `cargo build --release -p xz-app --offline`：通过，输出 `target\release-build\release\xz-island.exe`（**4.64 MB**），`--version` 与 `--check-config` 退出码 0。

### 5. 待下一位开发者 / Antigravity 接手验证与后续项
- **尚未执行**：`git commit`、`git push`、更新版本号到 `5.2.0` 与运行 `.\scripts\build-release.ps1` 正式发版（需等真机体验满意后由仓库维护者确认）。
- **物理桌面待人工核验项**：
  1. 新纯原生设置中心（`xz-island.exe --settings`）在彩色壁纸/网页前拖动的左侧 208px 实时半透明磨砂与液态折射观感、右侧实体可读性、下拉选单与原生弹窗/文件夹选择器；
  2. 灵动岛主页静音长按锚点调音、中转架拖入/锁定/拖出、垂直渐变模糊滚动、2.4G/蓝牙外设真实硬件电量读取；
  3. 悬浮窗 120–240Hz 动态背景折射流畅度与四边 16dp 磁吸（按 `Alt` 绕过）。

---

## v5.1.0 里程碑归档（此前阶段）

- **Codex `gpt-6.2-sol` (`feat/core`, `10b25b8`)**：
  - 新建 [gpu_backdrop.rs](crates/xz-render/src/gpu_backdrop.rs)：DXGI Desktop Duplication 零拷贝 GPU 桌面采集 + WIC 常驻 GPU 壁纸回退 + 220ms 双路平滑交叉淡入淡出 + 多屏/旋转/高 DPI 物理像素 1:1 UV 对齐 + 平滑背景亮度滤波；
  - 新建 [liquid_shader.rs](crates/xz-render/src/liquid_shader.rs)：100% MIT 净室 3-Pass D3D11 HLSL `ps_5_0` 物理液态玻璃管线（`d3dcompiler_47` 编译、SDF + `fwidth` 抗锯齿、物理 Snell 折射 + RGB 色散、融合 Gitee 45° 双对角白金内棱高光/4.5dp 内环折射壁/厚度微暗边、严格 Premultiplied Alpha，含真实 `d3dcompiler_47` 与 WARP 渲染测试）；
  - 升级 [desktop_layer.rs](crates/xz-render/src/desktop_layer.rs)：常驻 `Progman` Owner 绑定（失败优雅回退）+ 6 类 `SetWinEventHook` + `WM_WINDOWPOSCHANGING` 拦截 `SWP_HIDEWINDOW` 与 `-32000` 最小化坐标。
- **Antigravity Neon (`feat/ui`)**：
  - 彻底修复浏览器全屏/最大化左键误展微刘海（[window.rs](crates/xz-render/src/window.rs) 配对 `WS_EX_LAYERED | WS_EX_TRANSPARENT` 跨进程真穿透 + 全屏/浏览器左键双守卫）；
  - 重构灵动岛「插件」页为像素级平滑上下滑动一级列表（所有启用插件）+ 平滑滑入二级详情设置页（[renderer.rs](crates/xz-render/src/renderer.rs)、[window.rs](crates/xz-render/src/window.rs)，100% 拦截消费滚轮、右键优先退回一级列表）；
  - 将 GPU HLSL 物理液态玻璃与原生显示器刷新率（60–240Hz）实时拖动流光无缝接入 [dcomp.rs](crates/xz-render/src/dcomp.rs)、[desktop_widgets.rs](crates/xz-render/src/desktop_widgets.rs)、[floating_widget/native.rs](crates/xz-render/src/floating_widget/native.rs)、[floating_widget/paint.rs](crates/xz-render/src/floating_widget/paint.rs)、[window.rs](crates/xz-render/src/window.rs)，并为 [tray_popup.rs](crates/xz-render/src/tray_popup.rs) 补齐 `WDA_EXCLUDEFROMCAPTURE`。
- **实测验证通过**：
  - `cargo fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；`cargo test --workspace --offline`：**223 passed, 0 failed, 2 ignored**（`xz-bridges` 61+1、`xz-core` 64、`xz-plugins` 13、`xz-render` 81+1、`xz-settings` 4）；
  - `.\scripts\build-release.ps1 -Offline`：`dist\XzIsland-Setup-v5.1.0-x64.exe`（`5,846,113 bytes`，SHA-256 `c6588536722f646b2e1f97d724df1f6ba0d41e7e9b8f034e8d179054ab6336a4`）与 `dist\XzIsland-Portable-v5.1.0-x64.zip`（`5,543,477 bytes`，SHA-256 `a89f9fa5c42d862290b210e9c51d372f345df184875f8397385405bdf019a936`）；
  - 隔离沙箱成品验收：`xz-island 5.1.0` CLI `--version` / `--check-config` 通过，`builtin.file_box` 实机拉起 `FileBoxAlive=True WorkingSetMB=80.8`。

---

## v5.0.2 里程碑归档（已发布 GitHub）

- **贴顶浏览器精准识别与多屏/分屏适配（[environment.rs](crates/xz-bridges/src/environment.rs)）**：新增 `window_overlaps_top_notch` 与 `is_foreground_browser_at_notch(notch_rect)`，覆盖最大化及左右半屏贴顶分屏浏览器（扩充至 20 款主流浏览器），多显示器精准按刘海所在显示器判定不误触发。
- **待机微刘海全点击穿透 + 按需无锁 `WH_MOUSE_LL` 滚轮唤出（[window.rs](crates/xz-render/src/window.rs)）**：
  - 仅在 `IslandStyle::Notch && state == Dormant && !peek_pinned && browser_smart_guard && browser_at_notch` 时强制 `WS_EX_TRANSPARENT` 穿透、禁用悬停误唤出与 `near_strip` 磁吸下探（手动固定窄条 `HoverPeek` 与胶囊模式保持原有直接点击）；
  - 通过 RAII `BrowserWheelHook` 按需挂卸无锁 `WH_MOUSE_LL` 低级滚轮钩子：鼠标在顶部刘海热区向下滚轮时拦截消费（不滚底层网页）并 `PostMessageW(BROWSER_WHEEL_WAKE)` 唤醒 `Dormant -> HoverPeek`，随后继续向下滚展开 `ExpandedPanel`、向上滚逐级收回至 `Dormant` 自动恢复穿透（即使关闭 `wheel_resize_island` 也不死锁）。
- **设置中心文案同步（[crates/xz-settings/src/window.rs](crates/xz-settings/src/window.rs)）**：更新「浏览器换标签页智能防误触」为点击穿透 + 滚轮唤出说明并精简旧驻留延时滑块（`DisplayConfig::browser_dwell_ms` 保持 TOML 向后兼容）。
- **修复「显示桌面 (Win+D)」后桌面悬浮窗与副屏任务栏消失（[desktop_layer.rs](crates/xz-render/src/desktop_layer.rs)、[desktop_widgets.rs](crates/xz-render/src/desktop_widgets.rs)、[floating_widget/native.rs](crates/xz-render/src/floating_widget/native.rs)）**：
  - 彻底移除 `WM_WINDOWPOSCHANGING` 强塞 `HWND_BOTTOM` 并吞掉 `DefWindowProcW` 的旧逻辑，移除插件悬浮窗拖拽时的 `SetForegroundWindow` 抢焦点；
  - 通过只读识别 `Progman`/`WorkerW(SHELLDLL_DefView)` + `EVENT_SYSTEM_FOREGROUND` 实时跟随 + `plan_desktop_zorder` 连续区间判定，始终将桌面悬浮窗精准锚定在桌面图标宿主正上方、所有普通应用与主/副屏任务栏正下方。
- **实测验证通过**：
  - `cargo --offline fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；`cargo test --workspace --offline`：**211 passed, 0 failed, 2 ignored**（`xz-bridges` 61+1、`xz-core` 64、`xz-plugins` 13、`xz-render` 69+1、`xz-settings` 4）；
  - `.\scripts\build-release.ps1 -Offline`：`dist\XzIsland-Setup-v5.0.2-x64.exe`（`5,825,689 bytes`，SHA-256 `3367ee2d212bf87b1a30331787cef7dbfaf51c51612ad58738ef452bb0e741b3`）与 `dist\XzIsland-Portable-v5.0.2-x64.zip`（`5,518,115 bytes`，SHA-256 `96a565ba63a3d8129cfca228673032a2a387b8e1878edd09f98cf067561313bf`）；
  - 打包成品 CLI 冒烟：`xz-island.exe --version` → `xz-island 5.0.2`，`--check-config` → 退出码 `0`。

---

## v5.0.1 里程碑归档（已合并）

- **灵动岛右侧固定图标智能显隐（[renderer.rs](crates/xz-render/src/renderer.rs)）**：仅在 `IslandStyle::Notch && !peek_pinned` 时右侧才注册热区并显示固定图标；刘海已固定后或胶囊模式右侧彻底不显示图标也不占热区，不遮挡网速等最右模块（仍支持中键点击窄态或设置中心随时取消固定）。
- **自研琉璃动态右键菜单彻底根治外部关闭、防首次误触与右键重开（[context_menu.rs](crates/xz-render/src/context_menu.rs)、[desktop_widgets.rs](crates/xz-render/src/desktop_widgets.rs)、[floating_widget/native.rs](crates/xz-render/src/floating_widget/native.rs)）**：
  - 引入 `SetCapture` + 全局 `GetAsyncKeyState` 物理鼠标左/右/中键上升沿检测 + `MenuOutcome::{Selected, Dismissed, ReopenAt}`，彻底摆脱后台窗口 `SetForegroundWindow` 限制：点桌面/任务栏/其他软件或本悬浮窗任意处瞬间关闭；
  - 首次左键点悬浮窗内其他按钮仅关闭菜单且绝不触发底层按钮交互；
  - 右键点击悬浮窗另一部位立即关闭旧菜单并无缝在目标部位弹出新菜单（文件收纳箱同步高亮目标文件）。
- **全仓人性化交互体检与升级**：禁用桌面/插件悬浮窗 `Esc` 误关闭整个窗口、`Event::Up` 严格配对 `Event::Down`、右键展开期间暂停贴边自动收起、文件盒底缘悬停长文件名/按钮完整提示 + `Backspace`/鼠标侧键返回上级、同步加固 [tray_popup.rs](crates/xz-render/src/tray_popup.rs) 与 [window.rs](crates/xz-render/src/window.rs) 外部左右键点击干脆收起。
- **实测验证通过**：
  - `cargo --offline fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；`cargo test --workspace --offline`：**204 passed, 0 failed, 2 ignored**；
  - `.\scripts\build-release.ps1 -Offline`：`dist\XzIsland-Setup-v5.0.1-x64.exe`（`5,824,187 bytes`，SHA-256 `2eb5138b945fa81227cab21a68c8635c18e0b82be65799687cc2b7e1e400d979`）与 `dist\XzIsland-Portable-v5.0.1-x64.zip`（`5,514,472 bytes`，SHA-256 `08b5ac2d4d14df408c0e676f74223f3f4683b879e3e0c7742c2c06be9cec3a2d`）；
  - 隔离沙箱实机验收（`scratch\qa_v501`）：验证 `xz-island 5.0.1`、`AliveAfterEsc=True`、`MenuOpened=True Visible=True`、`ClosedOnOutsideLeft=True WidgetStillAlive=True`。

---

## v5.0.0 里程碑归档（已合并）

- **Codex `gpt-6.2-sol` (`feat/core`, `9ba4f3b`)**：
  - 升级工作区版本至 `5.0.0`（零新增外部依赖）；
  - 落地 `PluginCategory::{DesktopWidget, IslandModule, Hybrid}` 自动分类引擎与市场/加载器对齐（[ui_ast.rs](crates/xz-core/src/ui_ast.rs)、[loader.rs](crates/xz-plugins/src/loader.rs)、[marketplace.rs](crates/xz-plugins/src/marketplace.rs)）；
  - 扩展 `WidgetInstanceConfig` 向后兼容字段（`FileViewMode`、`FileSortMode`、`auto_dock_edge`）与目录排序函数（[config.rs](crates/xz-core/src/config.rs)、[folder_box.rs](crates/xz-bridges/src/folder_box.rs)）；
  - 新增纯 Rust WASAPI Loopback 6 频段实时频谱引擎（[audio_spectrum.rs](crates/xz-bridges/src/audio_spectrum.rs)）与 Windows 真实系统图标/图片缩略图提取器（[shell_icons.rs](crates/xz-bridges/src/shell_icons.rs)）。
- **Antigravity Neon (`feat/ui`)**：
  - 彻底去除 [dcomp.rs](crates/xz-render/src/dcomp.rs) 悬浮窗顶部 44% 偏粉色 `top_band` 色块，新增拖动旧模糊帧复用防闪烁与 GPU 文件图标位图缓存池；
  - 新建全仓通用自研丝滑琉璃动态菜单 [context_menu.rs](crates/xz-render/src/context_menu.rs)，彻底清零全仓 `TrackPopupMenu`/`CreatePopupMenu`，并升级 [tray_popup.rs](crates/xz-render/src/tray_popup.rs) Q 弹展开动效；
  - [desktop_widgets.rs](crates/xz-render/src/desktop_widgets.rs) 与 [floating_widget/native.rs](crates/xz-render/src/floating_widget/native.rs) 落地桌面底层锁底（`WM_WINDOWPOSCHANGING -> HWND_BOTTOM`，仅独立桌面歌词条默认置顶且支持切换）、像素级零闪烁拖拽 + 松手弹簧吸贴，以及 MIT 净室高度还原 DeskBox 文件收纳箱（真实高清图标/图片缩略图、网格/列表切换、子目录导航、排序与贴边自动收起胶囊）；
  - [main.rs](crates/xz-app/src/main.rs)、[window.rs](crates/xz-render/src/window.rs)、[renderer.rs](crates/xz-render/src/renderer.rs)、[crates/xz-settings/src/window.rs](crates/xz-settings/src/window.rs) 接入真实 WASAPI 频谱律动与插件三类双向路由。
- **实测验证通过**：
  - `cargo --offline fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；全仓搜索 `TrackPopupMenu`/`CreatePopupMenu`/`MessageBoxW` 0 命中；
  - `cargo test --workspace --offline`：**202 passed, 0 failed, 2 ignored**（`xz-bridges` 60+1、`xz-core` 64、`xz-plugins` 13、`xz-render` 61+1、`xz-settings` 4）；
  - `.\scripts\build-release.ps1 -Offline`：`dist\XzIsland-Setup-v5.0.0-x64.exe`（`5,817,804 bytes`，SHA-256 `322bc14f76dd7439cd292b0e2424f5e16fd9efcfa5a6cbc8343763d755af3916`）与 `dist\XzIsland-Portable-v5.0.0-x64.zip`（`5,510,686 bytes`，SHA-256 `392cda861b32b72829357e5521d744d5e5a6485fb1baf4e77175a331a53d233f`）；
  - 隔离沙箱实机验收（`scratch\qa_v500`）：`xz-island 5.0.0` CLI 校验通过；实机启动 4 类悬浮窗核验 `Topmost=False`（`file_box`/`sys_monitor`/`XzClean` 锁底）与 `Topmost=True`（`desktop_lyrics` 默认置顶），工作集 `52.8–69.7 MB`；实机右键触发自研 `XzIsland.Native.LiuliContextMenu` 40ms 内可见弹出并按 `Esc` 干净销毁，0 崩溃。
- **待确认 / 物理桌面体验项**：`git push` 与 GitHub Release `v5.0.0` 发布（待用户确认）；真实播放音乐验证 WASAPI 6 频段实时律动条跃动、DeskBox 真实文件图标与贴边自动收起及零闪烁拖拽手感请在物理显示器直接体验确认。

---

## v4.2.0 里程碑归档（已合并）

- **Codex `gpt-6.2-sol` (`feat/core`, `bf4c83f`)**：
  - 升级工作区版本至 `4.2.0`（`Cargo.toml` / `Cargo.lock`，零新增外部依赖）；
  - 重构 [backdrop.rs](crates/xz-render/src/backdrop.rs)：将 `liuli_blur` 降采样倍率由 `4–14×`（默认 `8×`）收细至 **`2–5×`（默认 `3×`）**，升级为 **3 遍大半径 `O(W·H)` 滑动窗口分离盒式模糊**（精准逼近高斯核；基准实测 `187×92` 中位数 `0.24 ms`，`374×184` 中位数 `0.98 ms`）；
  - 调优 [state.rs](crates/xz-core/src/state.rs) `NotchAnimator::trigger_press_recoil`（`velocity = 92.0 / stiffness = 460 / damping = 0.62`）与 `pulse`（`stiffness = 340 / damping = 0.74`），0.8s 内稳健收敛归零。
- **Antigravity Neon (`feat/ui`)**：
  - **纯净丝滑琉璃（[dcomp.rs](crates/xz-render/src/dcomp.rs)）**：彻底删除 `128×128` 静态颗粒噪点笔刷，将全岛与全部悬浮窗模糊背景上采样升级为 **`D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC`**；
  - **GPU 离屏中英文无割裂弹性合成（[dcomp.rs](crates/xz-render/src/dcomp.rs)、[renderer.rs](crates/xz-render/src/renderer.rs)、[window.rs](crates/xz-render/src/window.rs)）**：新增懒初始化 `content_layer` 离屏位图，在全岛点击压弹与切页脉冲帧先 1:1 清晰绘制中英文 UI 再 GPU 双三次整体缩放合成，彻底消除中英文割裂抖动，并补齐 Tab 内容入场柔和上浮（`tab_enter`）；
  - **桌面悬浮窗全局弹簧动效（[desktop_widgets.rs](crates/xz-render/src/desktop_widgets.rs)）**：全部 6 大内置悬浮微件接入 `fold_spring`、`press_spring`（GPU 离屏整卡回弹）与 `hover_spring`（琉璃描边与顶光呼吸），动效收敛自动回落 240ms 低功耗等待。
- **实测验证通过**：
  - `cargo --offline fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；
  - `cargo test --workspace --offline`：**187 passed, 0 failed, 2 ignored**（`xz-bridges` 52+1、`xz-core` 63、`xz-plugins` 11、`xz-render` 57+1、`xz-settings` 4）；
  - `.\scripts\build-release.ps1 -Offline`：`dist\XzIsland-Setup-v4.2.0-x64.exe`（`5,773,739 bytes`，SHA-256 `ae6df560128191925e222c7e18980000aef2f5c4c0deebf725820e820c09095f`）与 `dist\XzIsland-Portable-v4.2.0-x64.zip`（`5,442,899 bytes`，SHA-256 `459f5f5a7ca130f675168b9c0e98b949ce82a53bb4c90a36e49aeee68da4e278`）；
  - 隔离沙箱实机验收（`scratch\qa_v420`）：验证 CLI `--version`（`xz-island 4.2.0`）与 `--check-config`；实机启动 4 类悬浮窗（工作集 `52.9–67.0 MB`），并对 `builtin.file_box` 真实投递 `WM_LBUTTONDOWN`（触发 `press_spring` + `content_layer` GPU 合成）与 `WM_LBUTTONDBLCLK`（触发 `fold_spring` 平滑折叠），全程零崩溃、零 stderr。
- **待确认 / 物理桌面体验项**：`git push` 与 GitHub Release `v4.2.0` 发布（待用户确认）；主岛与悬浮窗均启用 `WDA_EXCLUDEFROMCAPTURE`，丝滑磨砂柔度、主岛/悬浮窗 Q 弹触感与中英文同步弹性效果请用户在物理显示器上直接体验确认。

---

## v4.1.0 里程碑归档（已合并）

- **Codex `gpt-6.2-sol` (`feat/core`, `9dc1c92`)**：落地 5 项全局琉璃配置（`liuli_dynamic_color` / `liuli_blur_strength` / `liuli_saturation` / `liuli_glass_opacity` / `liuli_rim_glow`）、`WallpaperPalette` + 原子通知读写方法、`xz-bridges::wallpaper` 原生 Win32 WIC `64×64` MCU 取色引擎、`BackdropWorker::configure_liuli` 多遍模糊与 `1.6×` 提鲜低功耗采样、以及 `xz-render::liuli::resolve_liuli_surface` 统一琉璃光学令牌。
- **Antigravity Neon (`feat/ui`)**：
  - 将全局琉璃实时模糊与壁纸动态取色全量接入灵动岛主岛（[dcomp.rs](crates/xz-render/src/dcomp.rs)、[renderer.rs](crates/xz-render/src/renderer.rs)、[window.rs](crates/xz-render/src/window.rs)）、全部 6 大内置桌面悬浮窗（[desktop_widgets.rs](crates/xz-render/src/desktop_widgets.rs)）、插件悬浮窗（[floating_widget/native.rs](crates/xz-render/src/floating_widget/native.rs) & [paint.rs](crates/xz-render/src/floating_widget/paint.rs)）以及设置中心实时调参面板（[crates/xz-settings/src/window.rs](crates/xz-settings/src/window.rs)）；
  - 修复并补强消息通知中心全部交互键（`MarkAllRead`、`MarkNotificationRead`、`ClearNotifications`、`FilterNotificationApp`、通知行 `CopyOtp`、悬停 `OpenVerifyUrl`、防普通按钮 `>360ms` 丢点击与 `MorphDrag` 误吞）；
  - 灵动岛悬停/展开歌词彻底去色块融入琉璃；模块唤出设置浮层接入 Q 弹锚点弹簧动画；DirectWrite 动画帧自动启用 `NO_SNAP + GRAYSCALE` 根治中英文点击错位抖动并补齐局部按钮点击弹性回弹。
- **实测验证通过**：
  - `cargo --offline fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；
  - `cargo test --workspace --offline`：**183 passed, 0 failed, 2 ignored**（`xz-bridges` 52+1、`xz-core` 62、`xz-plugins` 11、`xz-render` 54+1、`xz-settings` 4）；
  - `.\scripts\build-release.ps1 -Offline`：`dist\XzIsland-Setup-v4.1.0-x64.exe`（`5,772,426 bytes`，SHA-256 `4194b96b4a36aa5994662c91b9408101b90469244b6f16a299540d487686650f`）与 `dist\XzIsland-Portable-v4.1.0-x64.zip`（`5,440,667 bytes`，SHA-256 `a80c77cc4bf8495a77531715fdaa3598d8235acf0f7870da3bc912fd35292694`）；
  - 交互桌面 `cua-driver` 实机验收（隔离 `scratch\qa_v410`）：验证设置中心实时提取当前桌面壁纸主色 `#BA8799`、全局琉璃 4 枚无级滑块与动态配色生效（内存 `15.5 MB`），以及 4 类悬浮窗无崩溃稳定运行（`64–77 MB`）。
- **待确认 / 物理桌面体验项**：`git push` 与 GitHub Release `v4.1.0` 发布（待用户确认）；各悬浮窗与主岛启用了 `WDA_EXCLUDEFROMCAPTURE`（供无闪烁实时采样窗后背景），真实物理显示器上的琉璃通透质感、灵动岛无色块歌词、模块设置页 Q 弹手感与中英文点击弹性同步效果请用户在物理桌面直接体验确认。

---

## v4.0.0 里程碑归档（已合并）

- **Stitch v4.0 设计定稿**：归档于 `docs/design-refs/stitch-v40-island-redesign.png`、`docs/design-refs/stitch-v40-deskbox-widgets.png` 与 `docs/DESIGN.md` 第 15 节。
- **Phase A（灵动岛核心重塑、低延迟简体中文歌词、字体清晰度、3-Zone 贴边与三路通知/短信聚合）**：
  - 网易云 / QQ 音乐中文优先歌词 + `lrclib.net` 回退 + 纯 Rust 繁转简 + LRC `[offset:]` + 60Hz 插值 + `±100ms` 微调 + 实体背板加粗歌词字阶（`Font::LyricPeek` `15.5px` / `Font::LyricHero` `19.5px`）；
  - DirectWrite `EnhancedContrast = 1.0` + 接地阴影 `text_crisp`；`PeekZone::{Left, Center, Right}` 三区锚定与跨区拖拽，消除窄态右侧空白；展开页 `NotchTab::Plugins` 内联常用设置抽屉；
  - `wpndatabase.db`（`winsqlite3.dll`）+ Win32 UIA 气泡兜底 + DPAPI 加密本地 IMAPS 993（`secur32.dll` Schannel）+ 局域网 HTTP 短信网关（过滤 TUN `198.18.0.0/15` 准确识别本机局域网 IP + 纯 Rust 二维码配对）。
- **Phase B（DeskBox 风格纯 Rust MIT 净室模块化多悬浮窗桌面平台）**：
  - `crates/xz-render/src/desktop_widgets.rs` 统一 `WS_EX_NOREDIRECTIONBITMAP` 引擎实现 `builtin.file_box`（含多实例 `:work` 与 `WM_DROPFILES`）、`builtin.notes_todo`、`builtin.sys_monitor`、`builtin.mini_media`、`builtin.desktop_lyrics`，并与 `XzClean` 一并接入设置中心「桌面悬浮窗」和「通知与短信」两大新分页；
  - 修复并实机验证 TUN/代理环境插件市场下载（`live_downloads_official_marketplace_sources` 实网通过），补充放行 `fastly.jsdelivr.net` / `gcore.jsdelivr.net`。
- **实测验证通过（本地全量门禁 + 交互桌面实机视觉验收）**：
  - `cargo --offline fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；
  - `cargo test --workspace --offline`：**165 passed, 0 failed, 2 ignored**（`xz-bridges` 46+1、`xz-core` 57、`xz-plugins` 11、`xz-render` 47+1、`xz-settings` 4）；另 `live_downloads_official_marketplace_sources` 实网通过（1 passed）；
  - `.\scripts\build-release.ps1 -Offline`：`dist\XzIsland-Setup-v4.0.0-x64.exe`（`5,752,451 bytes`，SHA-256 `c6bee2ffa1966d2a78223bed4ac23c5b2d9e7f84b1238d5ab85501c8b8f83f4d`）与 `dist\XzIsland-Portable-v4.0.0-x64.zip`（`5,411,786 bytes`，SHA-256 `24c3eeaa3c5e0c41a3cf961acc0ee43829f1f0f2da39390acc0fdd95c21ee521`）；
  - 交互桌面 `cua-driver` 实机视觉验收（隔离 `scratch\qa_v400`）：验证设置中心「桌面悬浮窗」「通知与短信」（含纯 Rust 二维码 + 真实局域网 IP `192.168.8.3:37921` + IMAPS 993，内存 `27.0 MB`），以及 5 个桌面悬浮窗实时渲染（文件收纳箱列出真实桌面目录、性能监控实时仪表与折线、音乐微件与桌面歌词条实时抓取正在播放的《寄明月》封面与简体中文歌词）。
- **待确认 / 物理确认项**：`git push` 与 GitHub Release `v4.0.0` 发布（待用户确认后执行）、手机端真机扫码转发局域网短信、QQ/微信/真实邮箱实机弹窗到达体验、主岛顶部 3-Zone 手势拖拽手感。

---

## v3.1.0 里程碑归档（已合并）

- **Stitch v3.1 设计定稿**：完成 `XzClean` 极简胶囊与双层 iOS 编辑态视觉设计，归档于 `docs/design-refs/stitch-v31-xzclean.png`、`docs/design-refs/stitch-v31-island-edit.png` 与 `docs/DESIGN.md` 第 14 节。
- **插件 `XzClean` 升级（`1.1.0`，`com.xzisland.temp_dns_cleaner`）**：
  - 待机 `116×46 dp` 全圆角（`r = min(min(w, h)/2, 42.0)`）无文字胶囊，点击果冻弹射向左/中扩展 `+112 dp` 滚动播报 `-XXX.X MB · DNS`（或 `已清爽 · DNS`），3.2s 自动回缩进入 0 FPS 休眠。
  - 支持右下角鼠标拖动自由缩放（`76..=360 × 38..=220 dp`，持久化至 `data/widgets.toml`），并修复悬浮窗从 `SetWindowRgn` + `DWMSBT_TRANSIENTWINDOW` 切换为 `WS_EX_NOREDIRECTIONBITMAP` 预乘透明 DirectComposition 合成，消除缩放残影并实现全圆角抗锯齿边缘。
  - 右键原生弹窗菜单提供 5 套独立主题色块、`置顶窗口`、`深度提权清理`、`恢复默认尺寸`、`关闭`。
  - 市场与随包清单双源同步，LF `manifest.toml`（1212 bytes）SHA-256 锁定为 `c807e60a01b23147ccc6274d43e6d984c1318e6bd97abc46f18a96bd91f83f10`。
- **灵动岛双层 iOS 编辑态与自适应模块（`crates/xz-render`、`crates/xz-core`、`crates/xz-settings`）**：
  - 长按（`>= 360ms`）进入 iOS 抖动编辑态（`±1.1°`），覆盖 `HoverPeek` 与 `ExpandedPanel` 主页：支持左上角 `−` 移除徽标、`+` 添加抽屉、模块间垂直比例拖拽条与右缘宽高调整、空余空间自动将 `Auto` 模块升格为宽态（`Wide`），内置弹出设置面板支持 `自动 / 窄 / 标准 / 宽态` 切换及纯 Rust 多时区时钟（11 套常用时区预设、`±30 分钟` UTC 步进、12/24 小时制、秒针与时区徽标开关）。
  - 设置中心同步新增多时区世界时钟卡片与宽度比例重置操作。
- **实测验证通过（本地离线全量门禁 + 交互桌面实机视觉验收）**：
  - `cargo --offline fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；
  - `cargo test --workspace --offline`：`135 passed, 0 failed, 2 ignored`（`xz-bridges` 28+1、`xz-core` 48、`xz-plugins` 11、`xz-render` 44+1、`xz-settings` 4）；
  - `.\scripts\build-release.ps1 -Offline`：生成 `dist\XzIsland-Setup-v3.1.0-x64.exe`（`5,550,454 bytes`，SHA-256 `1b95e5ee5995468e0ad76292d7b60b20d98db88af06b497d3eb72845032264b7`）与 `dist\XzIsland-Portable-v3.1.0-x64.zip`（`5,119,310 bytes`，SHA-256 `c538b8dd738f05444ab242b8799159dd764226af5c26e3ed144d8a28aae3572a`）；
  - 交互桌面 `cua-driver` 实机视觉验收（隔离 `scratch\qa_v310`，`XzClean` `51.4 MB`，设置中心 `10.8 MB`）：验证待机全圆角无字胶囊、右下角拖拽放大至 `220×101 dp`（`218×99 px`）无任何残影、右键菜单与 5 主题色块切换至 `liquid-glass-light` 并写回 `widgets.toml`、设置中心 `v3.1.0` 中文渲染正常。
- **待确认 / 物理确认项**：`git push` 与 GitHub Release `v3.1.0` 发布（待用户确认后执行）、外网直连市场拉取、真实物理桌面顶栏长按手感以及用户本机真实 `%TEMP%` 清理（自动化验收期间刻意未触发删除操作以保护宿主机临时文件）。

---

## v3.0.0 里程碑归档（已合并）

- **Stitch v3.0 设计定稿**：生成真折射 Apple Liquid Glass 设置页与极净清道夫悬浮窗设计稿，归档于 `docs/design-refs/stitch-v30-liquid-settings.png`、`docs/design-refs/stitch-v30-cleaner-widget.png` 与 `docs/DESIGN.md` 第 13 节。
- **`xz-settings` 真正液态玻璃化改造**：
  - 将 `SettingsUiTheme::FrostedSplit` 与 `is_liquid` 解耦（左栏真 Acrylic 半透明磨砂，右栏 100% 实体零白框）；大幅降低 `border_subtle` 强白高光；移除 `grouped_well` 边框并移除竖向刺眼反光线。
  - 将 `SidebarPillQuad`、`DraggableSegmented` 与主选按钮改为竖向银蓝折射渐变 + 柔微顶缘描边 + 轻环境阴影。
  - 「插件中心」重构为「已安装插件 / 开源插件市场 / AI Prompt 工作室」三子页，支持本地文件夹导入、独立悬浮窗一键拉起、市场双源在线检索与自定义镜像源。
- **GitHub 开放插件市场与首个官方插件**：新增 `marketplace/{registry.json, README.md, plugins/temp-dns-cleaner/manifest.toml}`（SHA-256 `4e79549e24e4aa63ba48c456ea706a75848ab58fc182626c7c688ec27776676c`）、`.gitattributes`（LF 锁定防止跨平台哈希漂移）、`.github/workflows/marketplace-validate.yml`，并随包预装 `plugins/temp-dns-cleaner/manifest.toml` 与离线清单 `ai/marketplace-registry.json`。
- **实测验证通过（本地离线全量门禁 + 隔离实机验收）**：
  - `cargo --offline fmt --check`、`cargo clippy --offline --workspace --all-targets -- -D warnings` 0 警告；
  - `cargo test --workspace --offline`：`119 passed, 0 failed, 1 ignored`；
  - `.\scripts\build-release.ps1 -Offline`：生成 `dist\XzIsland-Setup-v3.0.0-x64.exe`（`5,498,661 bytes`，SHA-256 `c0a51c9...3abc47`）与 `dist\XzIsland-Portable-v3.0.0-x64.zip`（`5,042,715 bytes`，SHA-256 `7c83939...b611d8`）；
  - 隔离副本 CLI 冒烟（`--version`、`--check-config`、`--ai-context`）与 `cua-driver` 实机 GUI 验收通过：设置页（`39.1 MB`）零白框、单张 RTX 5070、市场卡片渲染正常；独立悬浮窗（`WorkingSetMB = 58.7 MB`）实测扫描 `3516.0 MB / 1885 个文件`、主题点切换即刻响应且无中文方框。
- **待联机 / 物理确认项**：`git push` 与 GitHub Release `v3.0.0` 发布（等用户确认后执行）、外网直连 GitHub Raw / jsDelivr CDN 在线安装、以及真实一键清理/提权清理按用户意愿自测。

---

## v3.0.0 后端与悬浮窗引擎（feat/core）

- 工作区版本同步到 `3.0.0`。`xz-core` 导出市场源常量、悬浮窗表面与两种清理权限，并提供 `WidgetTheme`、`WidgetInstanceConfig` 和 `widgets.toml` 读写接口。多个窗口进程通过文件锁协调配置保存。
- `xz-bridges::cleaner` 提供 `resolve_safe_temp_dir`、`scan_temp_dir`、`clean_temp_dir`、`flush_dns_cache`、`clean_temp_and_flush_dns` 和 `launch_elevated_deep_clean`。Windows 桥接按 LUID 和显卡特征去重，并提供 `close_windows_with_title_prefix`。
- `xz-plugins::marketplace` 导出 `fetch_marketplace_index`、`install_marketplace_plugin`、`import_local_plugin_dir`、`uninstall_plugin_by_id` 和 `sha256_hex`。安装分阶段校验文件与清单。更新期间扫描器通过共享锁读取完整版本，中断后可回退到备份。在线请求预检公网 DNS 并禁用重定向，实际连接仍由 WinHTTP 解析。
- `xz-render` 导出 `run_floating_widget` 与 `WIDGET_TITLE_PREFIX`，支持五套主题、清理预设及通用 `UiNode`。通过 `xz-island --widget <plugin-id>` 打开或前置每插件独立进程中的悬浮窗。主进程热重载共享插件快照，退出时联动关闭悬浮窗。
- 离线格式检查与全仓严格 Clippy 通过。指定五个 crate 共 115 项测试通过。全仓共 119 项通过、0 项失败、1 项已有的交互桌面测试跳过。隔离目录的 CLI 版本、插件识别与错误路径已冒烟验证。桌面启动审批未能发起，实际画面、刷新率与单实例前置留待桌面验收。实时市场请求、真实系统 TEMP 清理、UAC 和 DNS 刷新未实测。

---

## v2.9.0 后端改造（feat/core）

- `Cargo.toml` 与 `Cargo.lock` 将六个工作区 crate 同步到 `2.9.0`。`xz-app` 复用工作区的 `serde_json`。
- `xz-core` 统一解析自包含根目录及 `data/`、`plugins/`、`ai/`。启动读取配置时，从旧漫游 AppData 复制缺失的配置、文件架、速记、歌词和插件，保留旧目录以及新目标中的现有文件。`XZISLAND_HOME` 与 `XZISLAND_PLUGINS_DIR` 可覆盖运行时目录。
- `xz-bridges` 将歌词缓存切到 `data/lyrics/`，复用动态 WinHTTP 实现 GitHub Releases 检查，并让剪贴板接口兼容动态 Prompt。`xz-plugins` 按当前插件目录渲染模板，增加源码维护和发版模板。`xz-app` 提供 `--version` / `-V`、`--ai-context` 与 `--print-prompt repo`。
- 离线格式检查、四个目标 crate 和全仓严格 Clippy 均通过。目标 crate 共 64 项测试通过，全仓 102 项通过、0 项失败、1 项依赖交互桌面的 DirectComposition 测试按默认配置跳过。Cargo 对相同的 `homepage` 和 `repository` 保留一条清单提示。
- Windows Release 产物已离线构建。隔离目录验证了两个版本参数、配置检查、便携默认路径、环境变量覆盖、禁用插件的 JSON 字段和四类 Prompt。GitHub 更新检查的版本比较与响应解析已离线验证，实时请求留待联机验收。

---

## 当前里程碑状态：v2.9 交付完成（feat/ui / main / feat/core 同步）

- **Batch 0（Stitch 设计定稿）**：完成 v2.9 Desktop Showcase 生成（Screen ID `36e40607e04847d2a88fe1f89e368111`），成果归档于 `docs/design-refs/stitch-v29-showcase.png` 与 `docs/DESIGN.md` 第 12 节。
- **Batch 2（`xz-render` 主岛渲染与交互）**：
  - 移除 `home_surface()` 内嵌矩形背景色块，`dcomp.rs` 新增封面径向羽化渐变（`media_contour_glow`）与 1/64 DP 壳路径缓存，主页与媒体区彻底融入同一毛玻璃腔体。
  - 去圆形化极简交互：播控按钮、快捷瓦片与顶栏微控回归常态无框符号与微圆角矩形（`6–9px`）悬停微光，剪贴板切换为连续惯性滚轮 + 鼠标拖拽滑动与右侧自适应滚动条。
  - 新增 `panel_icons.rs` 的 `Workbench` / `Folder` / `Plus` 等距线性图标并接入 `NotchTab::Workbench`（专注番茄钟、文件拖入中转架、快捷速记便签）、顶栏麦/摄隐私微点、系统页蓝牙电量与胶囊瞬态音量/验证码 HUD。
  - 修正 DirectWrite 西文字体族名为 Windows 11 真实注册名 `"Segoe UI Variable Text"` 配合 `IDWriteFactory2` 混排回退链。
- **Batch 3（`xz-settings` 设置中心）**：
  - 实现第 5 套主题 `SettingsUiTheme::FrostedSplit`（“磨砂分体”，复用极性色调与穿透度滑块，强制开启 Win11 DWM Acrylic 实现左栏 `214px` 真实半透明磨砂，右栏工作区与卡片 100% 不透明实体）。
  - 新增 4 项字体体系预设（`现代混排` / `思源黑体` / `系统雅黑` / `自定义`）及自定义字体输入，并在 `iced` 渲染路径规避 CFF2 可变字体 `NotoSansSC-VF.ttf` 防止中文方框乱码。
  - 新增「效率工作台与无感增强能力」全量可开关/可定制控制组及 3 个新胶囊微模块配置项。
- **验证结论（最新源码实测通过）**：
  - `cargo --offline fmt --check` 与 `cargo clippy --offline --workspace --all-targets -- -D warnings` 全仓 0 警告通过；
  - `cargo test --workspace --offline`：`92 passed, 0 failed, 1 ignored`（`xz-app` 0 / `xz-bridges` 19 / `xz-core` 33 / `xz-plugins` 2 / `xz-render` 34 + 1 ignored / `xz-settings` 4）；
  - `composition_window_presents_handles_clicks_and_returns_to_idle`：`Notch dormant 0.000% CPU`、`Capsule dormant 0.000% CPU`（100% 事件休眠）；
  - Release 构建：`target\release\xz-island.exe`（`12,732,416 bytes`），`--check-config` / `--print-prompt mcp` 正常退出；
  - `cua-driver` 实机设置中心（`WorkingSetMB = 39.17 MB`）完成 4 场景截图目视验收：深色/浅色磨砂分体、工具箱开关组与字体预设栏均无方框乱码。

---

## v2.9 Batch 1（feat/core）

- 核心新增 `FrostedSplit`、四种 `FontPreset`、`ToolboxConfig` 和三个默认关闭的 Peek 模块。旧 TOML 在加载时补齐。`RuntimeSnapshot` 初始化番茄钟并读取文件架与备忘。`shelf.toml` 和 `notes.toml` 分别保留前 32 和 50 项，同目录临时文件写完后替换目标文件。
- 后台线程约每 2 秒读一次摄像头和麦克风的 ConsentStore，约每 30 秒查一次蓝牙电量。蓝牙仅上报注册表同时给出已连接状态与合法电量的设备，本机采样未找到可报值。亮度保留 `Option<u8>`，目前为 `None`。音量变化触发 1.6 秒 HUD，剪贴板识别的验证码使用独立开关和 5 秒有效期。
- Batch 2 从 `renderer::Action` 接入工作台子视图、番茄钟、文件架、备忘和验证码复制。`Frame::clipboard_scroll` 以条目为单位，滚轮可输入分数步长。拖放用 `WM_DROPFILES`，成功入架后切到 `Workbench / FileShelf`。工作台导航入口、正式工作台内容、Peek 模块和 HUD 绘制由 Batch 2 接线。
- DirectWrite 创建字体回退链并验证自定义字体是否已安装。主壳路径以 1/64 DP 量化键复用，媒体线性渐变用笔刷透明度跟随峰值，封面径向渐变在专辑主色变化时更新。静止帧跳过重复呈现，播放、活动波形、HUD 和动画继续绘制。Shell PIDL 调用启用了现有 `windows 0.58` 的 `Win32_UI_Shell_Common`，Cargo.lock 无变动。
- 设置端接线待 Batch 3。`SettingsUiTheme::FrostedSplit` 需覆盖 `theme.rs` 的配色、`widgets.rs` 的预览背景和 `window.rs` 的窗口背景及主题段索引。`PeekModuleKind::{Pomodoro,BluetoothBattery,Privacy}` 需覆盖 `widgets.rs` 的颜色、预览宽度和预览绘制，以及 `window.rs` 的显示名称。
- 离线格式检查和核心、桥接、插件、渲染四 crate 的严格 Clippy 通过。四 crate 共 88 个测试通过、0 个失败、1 个 DirectComposition 交互桌面测试按默认配置忽略。全仓 Clippy 和测试在 `xz-settings` 的上述 8 处穷尽匹配报 `E0004`。

## 当前里程碑状态：v2.8 Stitch 美学升级、6 样式 MediaDeck、Apple 弹簧歌词、沉浸听歌胶囊、滚轮缩放与可拖动分段控件已交付

- **Batch 0（Stitch MCP + UI/UX Pro Max 视觉基准）**：
  - 通过 Stitch MCP 生成 `XzIsland Native v2.8 Showcase`（Screen `4c532123c3614920b6520543b757da1c`），归档于 [stitch-v28-showcase.png](design-refs/stitch-v28-showcase.png)，规范写入 [docs/DESIGN.md](DESIGN.md) 第 11 节。
- **Batch 1–3 核心与 UI 交付（`crates/xz-core`, `crates/xz-bridges`, `crates/xz-app`, `crates/xz-render`, `crates/xz-settings`）**：
  1. **MediaDeck 左侧自适应宽裕布局 & 6 种音频动效（`dcomp.rs`, `renderer.rs`）**：左侧栏自适应 `split = (width * 0.48).clamp(256., 340.)`，拆分为居中 3 键播控行 + 独立 4 图标工具条；智能识别音乐播放器（仅音乐应用显示歌手，浏览器/视频隐藏歌手前缀）；新增 `media_spectrum_bars`、`media_pulse_rings`、`media_silk_ribbon` 与 6 档 `MediaVisualEffect` 全覆盖；支持进度条按住拖动实时预览 + 精确 Seek（`SeekDrag` / `Action::SeekTo`）。
  2. **胶囊上角裁剪修复、右键/中键/滚轮与微弱固定机制（`window.rs`, `renderer.rs`, `config.rs`, `frame_pacer.rs`）**：`Host::region` 采用邻接扫描线并集 `region_row_span` 消除胶囊左上/右上角缺口；展开态顶栏空白右键返回可见普通态、各子视图空白右键逐层回退；新增右上角微弱图钉（`Action::TogglePeekPin`）+ 中键切换 `peek_pinned`（锁定后底部保留 `12×2px` 微小指示点）；悬停滚轮展开/缩回（`wheel_resize_island`，可滚动子页面内优先滚动内容）；音频设备页支持垂直按住拖拽与滚轮选择。
  3. **QQ 音乐 / 网易云智能沉浸歌词胶囊 & Apple 弹簧歌词页（`state.rs`, `system.rs`, `lyrics.rs`, `dcomp.rs`, `renderer.rs`）**：`is_music_player_source` + `clean_media_metadata` 识别并清洗后缀；`FramePacer::compute_budget_for_surface` 与系统桥接在胶囊/固定条保持 `1 Hz` 空闲、播放时 `15–60 Hz` 实时刷新；`HoverPeek` 沉浸听歌态显示 `26×26` 封面 + 居中实时歌词 + 右侧 3 个极简播控图标（可直接点击）；`ExpandedPanel` 歌词采用 7 行 `lyric_scroll`（`210.0 / 0.78`）+ `lyric_pop` + `text_scaled` 连续弹簧分层滚动并支持点击跳转。
  4. **托盘退出联动关闭设置窗口 & 设置中心可拖动分段控件（`environment.rs`, `xz-app/main.rs`, `xz-settings/src/ui/widgets.rs`, `xz-settings/src/window.rs`）**：`on_exit` 与主循环收尾调用 `close_window_by_title("XzIsland 设置中心")` 投递 `WM_CLOSE`；设置中心新增自定义 `DraggableSegmented` 控件，支持全部 8 组横向分段条与 6 档视觉特效栏按住水平滑动选择，并暴露 `peek_pinned`、`smart_immersive_lyrics`、`wheel_resize_island` 开关。

- **v2.8 全仓实测验证记录（最终代码态）**：
  - `cargo --offline fmt --check` 与 `cargo clippy --offline --workspace --all-targets -- -D warnings`：通过（0 警告）
  - `cargo test --offline --workspace`：**81 passed, 0 failed, 1 ignored**（`xz-bridges` 17、`xz-core` 29、`xz-plugins` 2、`xz-render` 30 + 1 ignored、`xz-settings` 3、`xz-app` 0）
  - `composition_window_presents_handles_clicks_and_returns_to_idle`：通过（`Notch dormant: 0.000%`、`Capsule dormant: 0.781%` 单逻辑核 / `0.024%` 全核）
  - Release 构建与 CLI 冒烟：`target\release\xz-island.exe` 体积 **`12,358,144 bytes` (`11.79 MB`)**，`--check-config` 与 `--print-prompt mcp` 退出码 `0`
  - `cua-driver` 真机设置中心验证（水平拖动实测切换 `贴顶刘海 -> 悬浮胶囊`、`专辑轮廓 -> 同心声波`、`WASAPI 205%`；内存 `WorkingSet64` `15.6–33.3 MB`；`Alt+F4` 关闭 `"XzIsland 设置中心"` 后进程数归 `0`）。
  - *待物理屏幕确认项*：主岛因 `WDA_EXCLUDEFROMCAPTURE` 被截屏屏蔽，真机上的主岛胶囊上角/沉浸歌词视觉、QQ 音乐与网易云实际播放识别、滚轮缩放与右键/中键交互手感及托盘退出实机联动关闭需由用户在物理桌面确认。

## v2.8 Batch 1（feat/core）

- `PersonalizationConfig` 新增 `peek_pinned`、`smart_immersive_lyrics`、`wheel_resize_island`，旧 TOML 默认分别为 false、true、true。`MediaVisualEffect` 新增 `SpectrumBars`、`PulseRings`、`SilkRibbon`，Batch 1 暂用极简渲染，具体图形由 Batch 2 接入。
- `FramePacer::compute_budget_for_surface` 区分隐藏刘海、空闲可见条和活动可见条。可见条维持 1 Hz 或 15–30 Hz，系统桥接在胶囊与固定预览中继续采样硬件、音频设备及峰值。设置中心在托盘退出和渲染循环收尾时收到关闭请求。
- 胶囊原生裁剪按相邻扫描线并集补足上角。右键逐层返回或切换沉浸歌词，中键固定预览，滚轮缩放并优先滚动列表。进度条和音频列表支持按住拖动，以松手位置提交请求。
- `Frame` 传入 `immersive_music`、`peek_pinned`、`seek_preview`、`audio_scroll`、`audio_drag_index`、`lyric_scroll`、`lyric_pop`。同步歌词使用清理后的标题与歌手匹配缓存，同时支持读取旧缓存键。实际音频设备切换及 Win32 窗口关闭仍待交互桌面验收。

- 离线 fmt 与 Clippy 通过，工作区测试 81 个通过、0 个失败、1 个交互桌面测试按默认配置忽略。Cargo 清单与锁文件无变动。

## 当前里程碑状态：v2.7 极简单色主页、双形态悬浮胶囊、MediaDeck 声枢、原生 Acrylic 托盘与无条纹浮动设置中心已交付

- **v2.7 Batch 2B & Batch 3（`feat/ui`，由 Gemini 4 Neon 亲自操刀完成 UI 重塑与实机验收）**：
  1. **灵动岛极简单色主页 & MediaDeck（「声枢」）无缝媒体中枢（`crates/xz-render/src/{panel_icons.rs, dcomp.rs, renderer.rs, window.rs}`）**：
     - **极简无边框单色首页**：彻底去除右侧 `2×2` 旧版大椭圆彩色实体底座，重构为极简细线条矢量图标（`1.55px` 圆角描边）+ 图标下方小字短标签（悬停/激活仅微弱单色提亮），精简 `clock` 呼吸节奏并改用纯单色播放进度条与多音源圆点提示。
     - **MediaDeck 双层媒体中枢**：全幅媒体页无缝整合多音源会话 `< 1/N >` 实时切换（`CycleSession`）、封面点击直达播放源激活、分会话睡眠定时按钮（15/30/45/60m 循环 `CycleSleepTimer`）、CoreAudio 默认输出设备切换抽屉（`ToggleAudioOutputs` / `SetAudioOutput`，支持扬声器/耳机/蓝牙图标区分），以及 `dcomp.rs` 新增的专辑取色 `media_contour_glow` 与音频峰值驱动 `media_aurora_wave`。
  2. **设置中心无条纹浮动双层架构 & iOS 27 液态玻璃重设（`crates/xz-settings/src/ui/{theme.rs, widgets.rs}`, `crates/xz-settings/src/window.rs`, `docs/DESIGN.md` 第 10 节）**：
     - **彻底消除竖向条纹**：删除分段绘制的 `TransitionSeamQuad` 与 `sidebar_canvas_blend`，改为左侧 `214px` 半透明 Acrylic 磨砂导航侧栏 + 右侧 `18px` 大圆角浮动主工作区，彻底消除分割缝与竖向色带。
     - **iOS 27 液态玻璃重设与高对比度打磨**：大幅优化深邃液态与澄澈浅色双色板（调高外框/主面板光学穿透对比并保证深色背景上方浅色冰晶白磨砂与字色的高可辨识度），支持顶部高亮折射边与内散焦描边。
     - **现代 `5px` 胶囊悬浮滚动条 & v2.7 控件/双形态预览**：`view_content` 启用无轨道边框的 `5px` 细长圆角胶囊滚动条；新增默认显示形态（`贴顶刘海 | 悬浮胶囊`）、媒体视觉特效（`专辑轮廓光 | 极光波浪 | 极简纯净`）与 `WASAPI` 律动强度（`0%–300%`）控件，并将 `PreviewStageQuad` 同步升级为双形态与极简 `2×2` 线性预览。

- **v2.7 全仓实测验证记录（最终代码态）**：
  - `cargo --offline fmt --check` 与 `cargo clippy --offline --workspace --all-targets -- -D warnings`：退出码 `0`（0 警告）
  - `cargo test --offline --workspace`：**71 passed, 0 failed, 1 ignored**（`xz-bridges` 16、`xz-core` 26、`xz-plugins` 2、`xz-render` 24 + 1 ignored、`xz-settings` 3、`xz-app` 0）
  - 宿主机 `xz-render` DirectComposition 实机呈现回归：`composition_window_presents_handles_clicks_and_returns_to_idle` 通过（`Notch dormant: 0.781% / 0.024%`、`Capsule dormant: 0.000%` 逻辑核）
  - Release 单文件与 CLI 冒烟：`target\release\xz-island.exe` 体积 **`12,329,472 bytes` (`11.76 MB`)**，`--check-config`（`XzIsland Native config OK | fps=Auto | plugins=0`）与 `--print-prompt mcp` 退出码均为 `0`
  - 真机截图与内存（`cua-driver` · `wgpu GPU`）：实机检验深浅双色与纯黑设置中心画面，`WorkingSet64` 实测 **`19.81–37.5 MB`**（`< 100 MB` 预算）。

## v2.7 Batch 2A（feat/core）

- 主岛在贴顶刘海与悬浮胶囊间共用 Direct2D 壳体和命中曲线。胶囊待机以 10 dp 顶部间隙显示配置中的 peek bar 模块。向下拉动刘海并在 38 dp 及以上松开即可切换为胶囊。胶囊向上拖动时可在 28 dp 或进入距屏幕顶边 14 dp 的磁吸区时贴回，已识别的向上拖动也可松手确认。切换即时生效，保存至 TOML 并广播配置重载。保留 360 ms 长按换序。
- 托盘右键打开 252 × 344 dp 的原生 Direct2D/DirectWrite 弹窗，左键打开设置。弹窗提供岛形、六种主题、智能 / 60 / 120 / 240 FPS、显示 / 隐藏、插件热重载、设置和退出。支持 Windows 11 DWM Acrylic 时使用系统背景材质，其他系统使用深色实底。沿用 Microsoft YaHei UI、Cascadia Mono 与 Lucide 矢量图标。
- 离线格式检查、Clippy 和全仓测试通过。71 个测试通过，0 个失败，1 个交互测试在默认命令中忽略。单独运行交互测试已确认托盘窗口打开、Escape 关闭、设置命令回调、两种岛形待机时 Present 计数稳定。本次在宿主机两秒采样中，胶囊记录为 0.000% CPU。实机手动拖拽手感、Acrylic 视觉效果和多屏混合 DPI 表现尚未逐项验收。

## v2.7 Batch 1（feat/core）

- 个性化配置新增岛形、媒体视觉效果和节拍强度。旧 TOML 默认使用 Notch、AlbumContour 和 1.0。运行时快照同步提供媒体会话列表、选中索引、输出设备、音频峰值和选中会话的睡眠倒计时。
- SMTC 桥接按 WinRT 会话身份保留选择和独立睡眠计时器。默认优先选择正在播放的会话。索引对应快照中的列表顺序，计时到期后只暂停对应会话。现有 Windows crate 特性未生成集合投影，因此通过 WinRT ABI 读取 GetSessions 和向量视图。
- Core Audio 桥接枚举默认及可用输出设备，支持切换三个音频角色的默认端点。岛处于唤醒状态时约每两秒刷新设备列表，唤醒且播放时约每 60 ms 读取峰值。采样复用现有系统线程的空闲等待，由应用入口启动一次。Cargo 清单与锁文件均无变更。
- 离线格式检查、Clippy 和全仓测试通过。62 个测试通过，0 个失败，1 个需要交互桌面的 DirectComposition 测试按原配置忽略。只读冒烟枚举出 3 个音频输出端点。宿主机 SMTC 管理器请求返回 0x80070424，媒体控制和默认端点切换仍需交互验收。

## 当前里程碑状态：v2.6 无缝一体化状态岛、全幅歌词视图、实体硬件仪表与极夜纯黑无边框设置已交付

- **v2.6 Batch 2 & 3（`feat/ui`，由 Gemini 4 Neon 亲自设计优化并全量验收）**：
  1. **灵动岛视觉与交互精修（`xz-core`, `xz-bridges/src/lyrics.rs`, `xz-render/{dcomp, panel_icons, renderer, window}.rs`）**：
     - **顶栏鼠标按压左右拖拽切页（`Scrub-to-Select`）**：展开态顶部导航栏与歌词模式居中 `━ · · · ·` 指示器支持直接按下水平扫动切页与磁性回弹，同时保留单机直达。
     - **Tracel 式无缝一体首页**：取消首页 3 栏各自厚重边框，合并为连续玻璃表面并用微妙 `1px` 竖发丝分隔；顶部保留 `24%` 光学柔和顶缘高光，保留 360ms 长按浮起拖拽换序。
     - **全幅媒体 + 同步歌词分栏视图**：点击首页媒体空白区展开全幅双栏视图（顶栏 morph 为 `HH:MM · M月D日 周X` + 居中可拖拽 `━ · · · ·` + 右侧波形/麦克风/置顶/设置；下分左侧封面/进度/`elapsed`/`-remaining`/5 键控制 + 右侧 LRC 多行同步歌词或曲目元信息 + `纯音乐，请欣赏` 兜底）；由 `xz-bridges/src/lyrics.rs` 提供 `%APPDATA%\XzIsland\lyrics` 本地缓存与动态 `winhttp.dll`（零额外 crate 依赖）LRCLIB 异步匹配。
     - **BrimDeck 式实体硬件仪表 & 全主题边缘羽化**：`dcomp.rs` 新增 `tangible_pod`、`gauge_arc`、`segmented_bar`；所有 6 种灵动岛主题外缘统一渲染 4 层柔和羽化并采用 `D2D1_PRIMITIVE_BLEND_COPY` 清除壳体内部叠加区，确保透明玻璃内边缘纯净通透、纯黑刘海平滑过渡不突兀。
  2. **设置中心无边框磨砂+实体分层 & 「极夜纯黑」（`crates/xz-settings/src/{ui/theme.rs, ui/widgets.rs, window.rs}`）**：
     - 彻底移除设置页全部 13 处 `divider_line` 横线及默认卡片/侧栏硬边框，改用 `grouped_well` 内凹分组槽与横跨顶栏/主区的 `18px` 平滑 S-curve `TransitionSeamQuad`（左侧半透明磨砂 + 右侧实体内容渐隐融合）；新增「极夜纯黑 (`SettingsUiTheme::PureBlack`)」皮肤（OLED `#000000` 实体画布 + 半透明极黑磨砂侧栏）与 `enable_online_lyrics` 开关，同步更新 `PreviewStageQuad` 展开大窗与柔和羽化预览。

- **v2.6 全仓实测验证记录（`d:\Project\XzWinTools`）**：
  - `cargo --offline fmt --check` 与 `cargo clippy --offline --workspace --all-targets -- -D warnings`：退出码 `0`（0 警告）
  - `cargo test --offline --workspace`：**57/57** 非忽略单元测试通过（`xz-bridges` 13、`xz-core` 23、`xz-plugins` 2、`xz-render` 16 + 1 ignored、`xz-settings` 3、`xz-app` 0）
  - 宿主机 `xz-render` DirectComposition 实机呈现回归：`composition_window_presents_handles_clicks_and_returns_to_idle` 通过（`D2D1_PRIMITIVE_BLEND_COPY` 零报错，Dormant 待机 **0.000%** 单核 / **0.000%** 32 核）
  - Release 单文件与 CLI 冒烟：`target\release\xz-island.exe` 体积 **`12,317,696 bytes` (`11.75 MB`)**，`--check-config` 与 `--print-prompt mcp` 退出码均为 `0`
  - 真机截图与内存（`cua-driver`）：实机验收 `verify-settings-v26-borderless.png` 与 `verify-settings-v26-pureblack.png`，无任何硬边框、残影或文字裁切；`wgpu` 模式 `WorkingSet64` 实测 **`17.98–35.71 MB`**（远低于 `100 MB` 预算）。

## 历史记录（v2.5 归档）：双端独立 iOS 27 液态玻璃主题已完成（灵动岛光学管线 + 设置中心 Win11 Acrylic）

- **核心升级与交付清单（v2.5）**：
  1. **灵动岛 iOS 27 液态玻璃光学管线（`xz-core`, `xz-render/{backdrop, dcomp, renderer, window}.rs`）**：
     - `ThemeMode::LiquidGlass`（`liquid-glass`）：复用 3 秒亮度滞回在深色/浅色液态玻璃极性间自适应切换；采样阶段启用 `boost_vibrancy`（+25% 整数饱和度增强），Direct2D 叠加 `1.045×` 外缘透镜微折射、双层镜面高光倒角与 `.interactive()` 指针追光 `ID2D1RadialGradientBrush` 折射（待机 Dormant 仍保持 **0.000%** 休眠）；内部胶囊与磁贴启用 `liquid_capsule()` 立体玻璃叠玻璃绘制，双极性 WCAG 对比度均 ≥ 4.5:1。
     - 开放 `glass_refraction`（默认 `75%`）与 `glass_specular_glint`（默认开启），并在系统托盘右键菜单同步加入快切项。
  2. **设置中心独立 iOS 27 液态玻璃皮肤（`xz-bridges`, `crates/xz-settings/{theme, widgets, window}.rs`）**：
     - `SettingsUiTheme::LiquidGlass` 独立内置 **`LiquidGlassTone::{Dark, Light}`**（深邃液态 / 澄澈浅色）与设置窗通透度（`45%–92%`，默认 `68%`），与灵动岛主题完全解耦；`wgpu` 模式启用透明画布 + Win11 DWM Acrylic（`DWMWA_SYSTEMBACKDROP_TYPE = 3` + `Margins(-1)`），`tiny-skia` 模式回退高反差内景玻璃底板（详见 [DESIGN.md](DESIGN.md) 第 8 节）。

- **v2.5 实测验证记录（`d:\Project\XzWinTools`）**：
  - `cargo --offline fmt --check` 与 `cargo clippy --offline --workspace --all-targets -- -D warnings`：退出码 `0`（零警告）
  - `cargo test --offline --workspace`：**49/49** 非忽略单元测试通过（`xz-bridges` 9、`xz-core` 20、`xz-plugins` 2、`xz-render` 14 + 1 ignored、`xz-settings` 2、`xz-app` 0）
  - 宿主机 `xz-render` DirectComposition 实机呈现回归：`composition_window_presents_handles_clicks_and_returns_to_idle` 通过（Dormant **0.000%** 单核 / **0.000%** 32 核）
  - Release 单文件与 CLI 冒烟：`target\release\xz-island.exe` 体积 **`12,229,120 bytes` (`11.66 MB`)**，`--check-config` 与 `--print-prompt mcp` 均退出码 `0`
  - 真机截图与内存（`cua-driver`）：实机验收 `iOS 27 液态玻璃 · 深邃液态` 与 `澄澈浅色` 两套界面，`wgpu` + Acrylic 下 `WorkingSet64` 实测 **`18.10–24.17 MB`**（`< 100 MB` 预算）。

---

## 历史记录（v2.4 归档）：无边框无缝设置、双显卡切换、字体清晰度、动态胶囊展开页与浏览器防误触

- `xz-core` 新增 `liquid-glass` 岛体和设置主题配置、`LiquidGlassTone`、折射、指针反光和设置玻璃不透明度字段。旧配置缺少字段时自动使用默认值。
- `xz-bridges` 提供 `apply_settings_window_backdrop_kind`，支持深浅色 Acrylic 及原有 Obsidian、Mica。
- `xz-render` 复用 Auto 亮度滞回判定 Liquid Glass 深浅极性。只在 Liquid Glass 采样启用饱和度提升，Direct2D 绘制放大折射、冰蓝微光、跟随指针的反光和内外双层高光。
- 设置中心暂沿用 Obsidian 控件和背景。Liquid Glass 设置界面与 Acrylic 接线在 Step 2 完成。

## 当前里程碑状态：v2.4 无边框无缝设置、双显卡切换、字体清晰度、动态胶囊展开页与浏览器防误触已完成

- **核心升级与交付清单（v2.4）**：
  1. **设置中心预览残影根治 + 无边框无缝顶栏（`crates/xz-settings/src/{window.rs, ui/widgets.rs}`）**：
     - `PreviewStageQuad::draw` 全量包裹于 `renderer.with_layer(bounds, ...)` 严密裁剪边界，彻底杜绝收缩回弹溢出现象；去除导致 `tiny-skia` 脏区条纹与 CPU 掉帧的动态高斯大半径阴影（`PreviewStageQuad`、`card_box`、`primary_button`、`swatch_card`），三态高频切换零残影。
     - 关闭 Win32 原生标题栏（`decorations: false`），打造 `38px` 左侧侧栏同色无缝拖拽区 + 右侧自定义矢量 `─ / □ / ×` 按钮（支持双击最大化与窗口拖曳），并搭配 `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`。
  2. **GPU 双显卡切换（核显/独显）与设置双引擎（`Cargo.toml`, `xz-core`, `xz-bridges`, `xz-render/dcomp.rs`, `xz-settings`）**：
     - `xz-bridges::environment::enumerate_gpu_adapters()` 通过 DXGI 枚举本地物理 GPU（本机实测识别 `AMD Radeon(TM) 610M · 核显 (485 MB)` 与 `NVIDIA GeForce RTX 5070 Laptop GPU · 独显 (7891 MB)`），支持 `GpuPreference`（`Auto / LowPower / HighPerformance / AdapterLuid`）热重载无缝重创 D3D11 设备，主岛采用 `DXGI_SWAP_EFFECT_FLIP_DISCARD` 与多线程 D2D 上下文优化。
     - `iced` 启用 `["wgpu", "tiny-skia", "advanced"]`：设置中心默认启用 `wgpu` GPU 加速并随显卡偏好同步 `WGPU_POWER_PREFERENCE`，实测常驻 `WorkingSet64 = 24.8–38.4 MB`（远低于 100 MB 预算）；同时保留「轻量软件渲染（`tiny-skia`，约 10–25 MB）」一键切换开关。
  3. **灵动岛字体清晰度升级（`crates/xz-render/src/dcomp.rs`）**：
     - 放大 6 档基础字号并默认启用真粗体（`Microsoft YaHei UI SemiBold/Bold` 触发 `msyhbd.ttc`、`Cascadia Mono SemiBold/Bold`、`MicroMono 10.5pt`、`Small 11.5pt`、`Mono 12.5pt`、`Ui 13.5pt`、`Title 16pt`、`Clock 40pt`），挂载 DirectWrite `enhancedContrast = 0.85` 渲染参数；开放三档字号缩放（`100% / 110% / 120%`）与清晰加粗开关。
  4. **现代极简 Lucide 线性图标 + 动态胶囊导航与通知重构（`crates/xz-render/src/{panel_icons.rs, renderer.rs}`）**：
     - 全面重绘 `1.55px` 圆帽平滑贝塞尔线性图标；展开页顶栏改为未激活纯图标、当前激活 Tab 平滑展开为通透磨砂胶囊（图标 + 短标签）；通知页重构为顶部 3 聚合摘要卡（QQ/微信/邮件语义色徽标 + 大号计数 + 时间戳）+ `✓ 全部已读` 胶囊按钮（`Action::MarkAllRead`）+ 彩色圆点单行列表。
  5. **浏览器换标签页智能防误触（`crates/xz-bridges/src/environment.rs`, `crates/xz-render/src/window.rs`）**：
     - 引入 `HoverGuard` 门控：屏蔽左键拖拽、`hover_trigger_width_ratio` 中央窄热区（默认 `45%`）、`max_trigger_speed_px_s`（`420 px/s`）横扫速度滤波，以及前台最大化浏览器检测（仅在 `y <= 2.5px` 且居中驻留 `>= browser_dwell_ms` 默认 `360ms` 时唤出；单击微刘海可随时零延迟打开）。

---

## v2.4 实测验证记录（`d:\Project\XzWinTools`）

- **全仓质量门禁（最终代码态）**：
  - `cargo --offline fmt --check`：退出码 `0`
  - `cargo clippy --offline --workspace --all-targets -- -D warnings`：退出码 `0`
  - `cargo test --offline --workspace`：**45/45** 非忽略单元测试通过（`xz-bridges` 9、`xz-core` 20、`xz-plugins` 2、`xz-render` 13 + 1 ignored、`xz-settings` 1、`xz-app` 0）
  - 宿主机渲染集成测试 `composition_window_presents_handles_clicks_and_returns_to_idle`：在真实桌面通过（Dormant `0.000%` 单核 / `0.000%` 32 核）
  - Release 编译与 CLI 冒烟：`target\release\xz-island.exe` 体积 **`12,174,336 bytes` (`11.61 MB`)**（内含 `wgpu` + `tiny-skia` 双引擎），`--check-config` 与 `--print-prompt mcp` 均退出码 `0`
- **真机实测（`cua-driver` 桌面验收）**：
  - `wgpu GPU 加速` 实测 `WorkingSet64 = 18.27–38.4 MB`（`Private ~306.9 MB`，UI 角标与任务管理器工作集一致维持 `24.8–38.4 MB < 100 MB`）；`tiny-skia` 轻量模式 `WorkingSet64 ≈ 9.95 MB`（`Private 20.25 MB`）。
  - 实机截屏核验无边框一体化顶栏、预览区 `展开大窗 ↔ 待机细边` 切换零残影零溢出、性能页两行自适应多显卡选择栏（`AMD Radeon(TM) 610M` / `NVIDIA GeForce RTX 5070 Laptop GPU`）与浏览器防误触面板。

---

## 历史记录：v2.3 设置中心全面居中、第一层模块化硬件遥测、第二层彩色极简矢量图标与仿 iOS 长按拖拽（归档）

- **核心升级与交付清单（v2.3）**：
  1. **设置中心全局文字与图标居中校准（`crates/xz-settings/src/{window.rs, ui/widgets.rs}`）**：
     - 修复侧栏 6 枚导航按钮文字与图标贴顶偏移，外层显式包裹 `height(Length::Fill)` + `align_y(Vertical::Center)` 与对称 `Padding`，使其与 `FluentMica` `3×16px` 天蓝指示条精准同轴；统一修正 `secondary_button`、`compact_icon_button`、`primary_button` 与 `segmented_control` 的 CJK 行盒居中。
  2. **第一层悬停胶囊高度模块化 + 全量硬件遥测（`crates/xz-core/`, `crates/xz-bridges/`, `crates/xz-render/`）**：
     - 统一三态宽度上限由 `760px` 放宽至 **`960px`**（默认 `560px`），新增 `PeekBarConfig` 支持 11 类微模块自由开关、排序与溢出优雅省略：`MiniMedia`、`Waveform`、`Microphone`、`Battery`（无电池台式机自动隐藏）、`Cpu`（% + GHz）、`Gpu`（% + VRAM G）、`Memory`（% + used G）、`Network`（↑↓ B/s–MB/s）、`DiskIo`（R/W）、`Clock`、`PluginRings`。
     - `xz-bridges/src/system.rs` 与 `system/pdh.rs` 纯 Rust 离线集成 `sysinfo`、DXGI 显存、动态 `pdh.dll`（GPU 引擎占用 + 磁盘读写）与 CoreAudio 麦克风检测，并在 Dormant 待机态跳过重度采集维持 `0.000%` 功耗。
  3. **第二层 iOS 26/27 Liquid Glass 多彩极简矢量重构（`crates/xz-render/src/{panel_icons.rs, renderer.rs, dcomp.rs}`）**：
     - 遵循 `ui-ux-pro-max`、`frontend-ui-engineering` 与 Stitch 生成稿（[stitch-v23-island.png](design-refs/stitch-v23-island.png) / `docs/DESIGN.md` 第 6 章）：顶栏 5 导航 + 右侧固定/设置全面改用预烘焙纯矢量彩色图标与语义发光高亮胶囊，悬停时浮现极简暗玻璃中文微气泡提示；`2×2` 控制磁贴改用居中大号彩色图标 + 状态指示；二级「系统」页与主页时钟卡同步升级硬件圆环视觉（亮/暗对比均经单元测试验证 >= 4.5:1）。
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

- **设置中心弹簧调参入口**：[crates/xz-settings/src/ui/motion.rs](crates/xz-settings/src/ui/motion.rs)（可调 `PRESS_TACTILE`、`LIQUID_PILL`、`TOGGLE_JELLY`、`PAGE_SETTLE` 的 `damping` 与 `response`）。
- **主灵动岛弹簧调参入口**：[crates/xz-core/src/state.rs](crates/xz-core/src/state.rs)。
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


- 2.4 状态：已归档于上文；v2.5 已上线双端独立 iOS 27 液态玻璃主题。
