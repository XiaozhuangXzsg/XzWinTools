# XzIsland Native（`XzWinTools`）— T3 Code 接手交接单 (`HANDOFF.md`)

> **适用对象**：T3 Code 接任工程师 / Agent  
> **当前代码基线**：Batch 1 核心提交 `326bb26` + v2.9 全量交付提交（见 `git log -1`；`feat/ui`、`main`、`feat/core` 三分支已同步；双工作区干净；尚未配置 `git remote`，未执行过 `git push`）  
> **协同与设计前置文档**：[AGENTS.md](file:///d:/Project/XzWinTools/AGENTS.md) · [docs/SPEC.md](file:///d:/Project/XzWinTools/docs/SPEC.md) · [docs/DESIGN.md](file:///d:/Project/XzWinTools/docs/DESIGN.md) · [docs/HANDOFF.md](file:///d:/Project/XzWinTools/docs/HANDOFF.md)（历史迭代流水）

---

## 1. 当前目标与尚未完成的具体功能清单

### 1.1 当前阶段目标
1. 完成 **v2.9 物理桌面实机目视与交互微调**（补齐 `WDA_EXCLUDEFROMCAPTURE` 下自动化截屏无法覆盖的主岛实机画面、真实音乐软件与桌面拖放链路）；
2. 推进 **插件真实运行时执行**（`TomlCard` HTTPS 轮询、`McpBridge` 调用、`Wasm` 沙箱）与后续独立悬浮小组件。

### 1.2 尚未完成的具体清单（按优先级 P0–P3）

| 优先级 | 任务项 | 当前状态 | 说明 / 对应文件 |
| :--- | :--- | :--- | :--- |
| **P0** | 物理桌面验证 v2.9 主岛视觉（无色块融腔 MediaDeck / 去圆极简图标 / 混排字体 / 胶囊与工作台） | 代码、单测与 4 张设置中心截图已通过 | 因 `WDA_EXCLUDEFROMCAPTURE` 防截屏属性，[renderer.rs](file:///d:/Project/XzWinTools/crates/xz-render/src/renderer.rs) 与 [dcomp.rs](file:///d:/Project/XzWinTools/crates/xz-render/src/dcomp.rs) 的物理像素表现（以及 `Segoe UI Variable Text` + `Noto Sans SC` + `Cascadia Mono` 混排、剪贴板滚轮/拖拽滚动条、番茄钟/速记/文件架、胶囊左上/右上角圆弧裁剪）需在物理屏幕 100%/125%/150% DPI 下目视核验 |
| **P0** | QQ 音乐 / 网易云实机播放、麦摄隐私灯、蓝牙电量与桌面文件拖放 `WM_DROPFILES` | 仅单测通过 | 需实机播放 QQ 音乐 / 网易云（`is_music_player_source`、Apple 7 行弹簧歌词、沉浸胶囊），在桌面拖放真实文件至文件架（`WM_DROPFILES` → `shelf.toml`），并接入实机蓝牙耳机/摄像头核验状态触发 |
| **P0** | 交互手势 & 托盘联动退出实机手感核验 | 仅单测 + 设置页 `Alt+F4` 验证 | 实机测试 `wheel_resize_island` 滚轮展开/缩回、空白处右键逐级回退（音频设备→歌词→首页→`HoverPeek`）、中键/右端微图钉 `peek_pinned`，以及托盘右键退出联动关闭已打开的「XzIsland 设置中心」 |
| **P2** | 插件真实运行时：`TomlCard` HTTPS 轮询与 `McpBridge` | 仅静态扫描/安全校验 | [loader.rs](file:///d:/Project/XzWinTools/crates/xz-plugins/src/loader.rs) 仅扫描解析与校验路径/HTTPS URL，尚无 HTTP 轮询刷新 `UiNode` 与 stdio/HTTPS MCP 真实执行 |
| **P2** | 插件 `Wasm` 沙箱与热重载链路收口 | 未接入运行时 | `docs/SPEC.md` Phase N3 规划接入 `wasmtime`（fuel + 内存隔离）；需打通 [main.rs](file:///d:/Project/XzWinTools/crates/xz-app/src/main.rs#L111) 空 `on_reload_plugins` 回调并与 `RenderWakeup::ReloadPlugins` 联通 |
| **P3** | 独立桌面悬浮窗（Floating Widgets）与远端发布 | 仅状态模型预留 | V1.5 将插件卡片拆出为独立桌面悬浮窗；配置 Git remote 并按用户确认后推送 |

---

## 2. 本会话已敲定的 UI / 交互 / 架构决策（含 `.stitch/` 引用）

### 2.1 架构与进程拆分决策
- **100% 纯 Rust 原生双进程模型（零 WebView2 / Node / HTML）**：
  - **主守护进程（`xz-island.exe`）**：常驻系统托盘（`SpawnTrayThread`）+ Win32 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` 置顶无焦点主岛（DirectComposition + Direct2D/DirectWrite）+ 专属 `252×344` Direct2D Acrylic 原生托盘右键弹窗（[tray_popup.rs](file:///d:/Project/XzWinTools/crates/xz-render/src/tray_popup.rs)）。
  - **设置中心子进程（`xz-island.exe --settings`）**：按需启动独立 `iced`/wgpu 窗口（标题固定为 `"XzIsland 设置中心"`），关闭即彻底释放设置页内存与显存；主守护退出或托盘退出时通过 `close_window_by_title` 投递 `WM_CLOSE` 联动关闭。

### 2.2 视觉审美与材质规范（不可违背红线）
- **字体与排版（v2.9 混排预设 + 防方框修复）**：支持 `FontPreset::{ModernMix, NotoSans, SystemClassic, Custom}` 与 `custom_font_family` 自由定制；主岛 DirectWrite 通过 `IDWriteFactory2::CreateFontFallbackBuilder` 构建 `Segoe UI Variable Text` + `Noto Sans SC` + `Cascadia Mono` 回退链；设置中心（`iced`）避开 CFF2 可变字体 `NotoSansSC-VF.ttf`，优先绑定静态 `Microsoft YaHei UI` / `DengXian`，彻底消除中文 Tofu。**严禁** `Inter`、通用衬线体、紫粉霓虹渐变、UI Emoji。
- **纯黑 `#000000` 边界**：`#000000` **仅允许**用于 `PureBlack`（纯黑物理刘海）与 `PureBlackGlass`（暗夜纯黑毛玻璃）主题；其余主题卡片与文字保持低噪磨砂与层次对比（注：`.stitch/DESIGN.md` 早期版本写有全禁 `#000000`，冲突时以 [AGENTS.md](file:///d:/Project/XzWinTools/AGENTS.md) 与 [docs/DESIGN.md](file:///d:/Project/XzWinTools/docs/DESIGN.md) 第 9–12 节为准）。
- **设置中心视觉（含 v2.9 `磨砂分体`主题）**：5 套界面风格新增 `SettingsUiTheme::FrostedSplit`（左侧 `214px` 真实 Win11 DWM Acrylic 半透明磨砂 + 右侧 100% 不透明实体工作区与卡片，复用 `深邃极光`/`澄澈瓷白`极性色调与穿透度滑块）；去竖向条纹、保留全站可水平拖动分段条与「效率工作台与无感增强能力」全量可配置开关组。

### 2.3 灵动岛核心交互、无感能力与效率工作台（v2.7–v2.9 经 `/grill-me` 敲定）
- **无缝融腔与去圆极简设计（v2.9）**：彻底移除主岛主页内部 `home_surface()` 矩形衬底色块，媒体中枢与主控共享同一玻璃腔体，仅以专辑封面径向羽化光晕（`media_contour_glow`）与极细分割线区分层次；播控键与快捷图标回归常态无边框极简线条，悬停/激活时展现 6–9px 微圆角底光与弹簧缩放。
- **零拥挤效率工作台与无感增强（`ToolboxConfig`，零新增三方依赖且支持独立开关定制）**：
  - **无感增强**：系统音量变化 `1.6s` 瞬态胶囊 HUD、剪贴板 `2FA` 验证码识别与 `5s` 一键直达拷贝、`ConsentStore` 摄像头/麦克风隐私指示微点、低频蓝牙设备电量探测，全部直接融入现有胶囊与系统页；
  - **效率工作台（`NotchTab::Workbench`）**：聚合专注番茄钟（`5/15/25/45` 分钟预设 + 胶囊微模块实时倒计时）、文件中转架（支持系统 `WM_DROPFILES` 拖入并持久化至 `shelf.toml` 最多 32 条）、快捷速记便签（剪贴板一键摘录并持久化至 `notes.toml` 最多 50 条），工作台内支持横向拖拽/点击切页；
  - **连续惯性剪贴板**：淘汰 4 条硬分页，改为 `clipboard_scroll` 连续平滑滚动，支持滚轮与鼠标左键拖拽滑动（`>5px` 判定拖拽不误触复制）及右侧自适应比例滚动条。
- **双形态无缝变形与动态帧率**：`IslandStyle::Notch`（贴顶凹弧耳翼）↔ `IslandStyle::Capsule`（悬空 `10dp` 全圆角胶囊，支持自由配置包含 `Pomodoro`/`BluetoothBattery`/`Privacy` 在内的 14 类 `peek_bar` 模块）。真隐藏贴顶细边维持 `0 FPS` 阻塞休眠（叠加 v2.9 D2D 路径/渐变画刷缓存与 `window.rs` 脏帧跳过）；可见悬浮胶囊与 `peek_pinned` 空闲保持 `1 Hz` 刷新，音乐/动画活跃时升频至 `15–60 Hz`。
- **MediaDeck（「声枢」）与 Apple 风格歌词**：
  - 左侧栏自适应 `split = (width * 0.48).clamp(256., 340.)`，拆为居中 3 键极简播控行 + 独立 4 图标工具条；
  - 仅通过 `is_music_player_source` 判定的专业音乐播放器（QQ 音乐、网易云、酷狗、酷我、汽水音乐、Spotify、Apple Music、`lx-music`、`foobar2000`、`musicbee` 等）才展示歌手并自动启用沉浸听歌态；
  - 进度条支持横向拖拽预览 + 松手 Seek；音频输出设备支持垂直拖拽/滚轮切换；**6 档媒体动效**：`AlbumContour`、`AuroraWave`、`SpectrumBars`、`PulseRings`、`SilkRibbon`、`Minimal`；歌词页 7 行弹簧滚动 + 单击 Seek。
- **沉浸听歌胶囊 & 防冲突手势矩阵**：
  - 沉浸听歌态在普通胶囊/微预览展示 `26×26` 封面 + 居中实时歌词 + 右侧 3 枚极简播控图标；
  - 悬停普通态右端淡入微图钉 + 中键切换 `peek_pinned`；展开顶栏空白处右键退回可见普通态 `HoverPeek`；子视图空白区右键逐级回退；`wheel_resize_island` 支持悬停滚轮展开/缩回（列表区优先滚动列表）。

### 2.4 `.stitch/` 与设计稿参考索引
- **Design System 与基础 Token**：[.stitch/DESIGN.md](file:///d:/Project/XzWinTools/.stitch/DESIGN.md)（Project `16362539813304980644`，Design System `assets/6566062164326310017`）
- **历史 Stitch 屏幕索引**：[.stitch/metadata.json](file:///d:/Project/XzWinTools/.stitch/metadata.json)
  - Screen `51a6f029e0954321b92201a749e522a0` → [stitch-3state-showcase.png](file:///d:/Project/XzWinTools/docs/design-refs/stitch-3state-showcase.png)
  - Screen `20922f5e89f04eec9196615f914923a6` → [stitch-settings-center.png](file:///d:/Project/XzWinTools/docs/design-refs/stitch-settings-center.png)
  - Screen `cc15594d176640e0b21c047c1d404375` → [stitch-settings-v2.png](file:///d:/Project/XzWinTools/docs/design-refs/stitch-settings-v2.png)
  - Screen `4c532123c3614920b6520543b757da1c`（v2.8）→ [stitch-v28-showcase.png](file:///d:/Project/XzWinTools/docs/design-refs/stitch-v28-showcase.png)
  - **Screen `36e40607e04847d2a88fe1f89e368111`（v2.9 最新）** → [stitch-v29-showcase.png](file:///d:/Project/XzWinTools/docs/design-refs/stitch-v29-showcase.png)（规格已沉淀于 [docs/DESIGN.md](file:///d:/Project/XzWinTools/docs/DESIGN.md) 第 12 节）。

---

## 3. 双 Worktree 分工边界与已实测通过的命令

### 3.1 `feat/ui` 与 `D:\Project\XzWinTools-core` (`feat/core`) 分工边界
| 工作区 / 分支 | 负责目录 | 职责与协作约束 |
| :--- | :--- | :--- |
| `d:\Project\XzWinTools`（`feat/ui`） | `AGENTS.md`、`docs/`、`crates/xz-core/`、`crates/xz-plugins/`、`crates/xz-settings/`、`crates/xz-app/` | 状态机与配置契约、设置中心（`iced`）、托盘集成、文档与交付验收 |
| `D:\Project\XzWinTools-core`（`feat/core`） | `crates/xz-render/`（原 Codex 独占）、`crates/xz-bridges/`、`crates/xz-plugins/`（安全审计） | DirectComposition / Direct2D 主岛与原生托盘渲染、Win32/WinRT 桥接、命中测试 |

> **协作注意**：两处目录为同一仓库的 `git worktree`。若由 T3 Code 单代理接管，建议主攻 `d:\Project\XzWinTools` 并保持 `D:\Project\XzWinTools-core`（`feat/core`）与 `main` 通过 `git merge --ff-only` 同步，切勿在两个 worktree 同时改动同一文件。

### 3.2 已实测通过的构建 / 检查 / 冒烟命令（Windows PowerShell 5.1，离线可用）
> 宿主机 Cargo 依赖已缓存，无网或沙箱环境统一带 `--offline` 并前置 Cargo PATH：

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

# 1. 格式与静态检查（0 警告通过）
cargo --offline fmt --check
cargo clippy --offline --workspace --all-targets -- -D warnings

# 2. 全仓单元测试（92 passed, 0 failed, 1 ignored）
# 分包明细：xz-bridges 19 | xz-core 33 | xz-plugins 2 | xz-render 34 (+1 ignored) | xz-settings 4 | xz-app 0
cargo test --workspace --offline

# 3. 宿主机 DirectComposition 实机呈现 & 待机 CPU 回归（通过）
# 实测基线：Notch dormant 0.000% | Capsule dormant 0.000% (单逻辑核与 32 逻辑核均值均为 0.000%)
cargo test --offline -p xz-render --lib composition_window_presents_handles_clicks_and_returns_to_idle -- --ignored --nocapture

# 4. 单文件 Release 构建与 CLI 冒烟（产物：target\release\xz-island.exe，12,732,416 bytes / 12.14 MB）
cargo build --offline --release -p xz-app
.\target\release\xz-island.exe --check-config
.\target\release\xz-island.exe --print-prompt mcp | Out-Null
```

- **真机 UI 与资源基线（`cua-driver` + `iced/wgpu`）**：设置中心实测 `WorkingSetMB = 39.17 MB`；完成 `磨砂分体`（深邃极光 & 澄澈瓷白双色调）、滚动检查「效率工作台与无感增强能力」全套开关、字体预设栏（`现代混排`/`思源黑体`/`系统雅黑`/`自定义`）视觉核验及 `Alt+F4` 关闭验证（零方框乱码）。

---

## 4. 已知坑点（Gotchas）与接下来第 1 步要改的文件

### 4.1 已知坑点（Gotchas）
1. **中文字体 Tofu（方框）与 Windows 11 注册族名陷阱**：
   - DirectWrite 必须显式匹配 Windows 11 的真实家族名 **`"Segoe UI Variable Text"`**（系统内并非 `"Segoe UI Variable"`，切勿错拼），并配合 `IDWriteFactory2::CreateFontFallbackBuilder` 回退至 `Noto Sans SC` / `Microsoft YaHei UI`；
   - `iced 0.13` / `cosmic-text 0.12` 无法光栅化 OpenType CFF2 可变字体 `NotoSansSC-VF.ttf` 的 CJK 字形（会渲染出 `□□□`），因此 `resolve_settings_font` 对 `现代混排`/`思源黑体` 主动映射至系统静态字体 `Microsoft YaHei UI` / `DengXian`，若后续替换字体切勿直接把 VF 字体名喂给 `iced`。
2. **自定义凹弧与胶囊上角缺口**：`DwmSetWindowAttribute` 无法裁剪顶边左右内凹耳翼；主岛窗口使用 `SetWindowRgn` 时，胶囊顶部圆弧离散行必须通过 `region_row_span` 取相邻扫描线并集，否则左右上角会出现直角切口。
3. **主岛 `WDA_EXCLUDEFROMCAPTURE` (`0x11`)**：主岛启用防截屏隐藏，普通截图工具与桌面录屏抓不到主岛图层，验收主岛画面必须在物理屏幕目视（或仅在本地临时关闭调试后还原）。
4. **`iced_winit` 丢弃后台输入**：自动化工具对设置中心投递后台 `PostMessage` 点击/拖动/`Alt+F4` 会被忽略，必须使用前台 `SendInput`。
5. **非交互桌面的 `FindWindowW` 盲区**：自动化子 Shell 若与用户桌面不同步，直接调用 `FindWindowW` 看不到 `WinSta0\Default` 上的窗口；主进程与设置中心同桌面运行时 `close_window_by_title("XzIsland 设置中心")` 才有效。
6. **WinRT Toast 权限降级**：未打包（无 Package Identity）运行 `UserNotificationListener` 会报错，必须保留降级到内部通知队列的逻辑，严禁 panic。
7. **休眠 vs 胶囊实时刷新**：改省电逻辑时只能让「隐藏贴顶微刘海（`Notch + Dormant + !peek_pinned`）」保持 `0 FPS` 休眠，不可停掉胶囊态与 `peek_pinned` 的 `1 Hz` 刷新与 `system.rs` 采样，否则鼠标离开后信息静止不动。
8. **PowerShell 5.1 语法陷阱**：不要在脚本中使用 `&&` 或 `||`，请用 `;` 并显式检查 `$LASTEXITCODE`。

### 4.2 接下来第 1 步要改的文件（两条明确起点）
- **路线 A — 先完成 P0 物理桌面验收，若发现视觉/交互微瑕，第 1 步直接改这里**：
  1. 先启动 `.\target\release\xz-island.exe`（打开 QQ 音乐 / 网易云音乐，测试桌面拖放文件进工作台、剪贴板滚动条、多 DPI 胶囊与 `磨砂分体` 设置窗透明效果）；
  2. 胶囊裁剪 / `WM_DROPFILES` / 剪贴板拖拽 / 滚轮 / 右键 / 中键手感微调 → [crates/xz-render/src/window.rs](file:///d:/Project/XzWinTools/crates/xz-render/src/window.rs)；
  3. 融腔排版 / 去圆按钮 / 效率工作台（番茄钟、文件架、速记） / 6 档动效 / Apple 歌词行距与字号微调 → [crates/xz-render/src/renderer.rs](file:///d:/Project/XzWinTools/crates/xz-render/src/renderer.rs) 与 [crates/xz-render/src/dcomp.rs](file:///d:/Project/XzWinTools/crates/xz-render/src/dcomp.rs)；
  4. 蓝牙电量注册表 / 麦摄隐私探测 / 2FA OTP 正则 / 音乐播放器清洗规则 → [crates/xz-bridges/src/bluetooth.rs](file:///d:/Project/XzWinTools/crates/xz-bridges/src/bluetooth.rs)、[crates/xz-bridges/src/privacy.rs](file:///d:/Project/XzWinTools/crates/xz-bridges/src/privacy.rs)、[crates/xz-core/src/state.rs](file:///d:/Project/XzWinTools/crates/xz-core/src/state.rs) 与 [crates/xz-bridges/src/lyrics.rs](file:///d:/Project/XzWinTools/crates/xz-bridges/src/lyrics.rs)。
- **路线 B — 若 v2.9 实机验收直接通过，第 1 步直接推进 P2 插件真实运行时**：
  1. 先改 [crates/xz-plugins/src/loader.rs](file:///d:/Project/XzWinTools/crates/xz-plugins/src/loader.rs) 并拆出插件调度与执行模块（如 `crates/xz-plugins/src/runtime.rs`），优先打通 `TomlCard` HTTPS 定时拉取与 `McpBridge`（stdio / HTTPS），再按需引入 `wasmtime`；
  2. 同步修改 [crates/xz-app/src/main.rs](file:///d:/Project/XzWinTools/crates/xz-app/src/main.rs)（启动插件后台更新 worker，补全第 111 行空 `on_reload_plugins` 回调并与 `RenderWakeup::ReloadPlugins` 联通）。
