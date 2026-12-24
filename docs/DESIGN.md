# Design System: XzIsland Native Liquid Glass (`docs/DESIGN.md`)

> 本文件由 `taste-design` + `impeccable`（Operate 模式）制定，作为 Stitch 设计稿、`crates/xz-render`（Direct2D/DirectComposition）与 `crates/xz-settings`（Iced 设置中心）的唯一视觉权威。

## 1. Visual Theme & Atmosphere
- **风格定位**：借鉴 `AsamiAkito/wisland` 的贴顶流体凹弧形态，融合 macOS / iOS 极简深曜液态玻璃精密感。
- **几何关键特征（严格对齐参考图）**：
  - 灵动岛不是漂浮在空中的矩形框，而是**从显示器物理顶边（`y = 0`）自然垂落并向左右平滑过渡的流体内凹结构**。
  - 左右上角采用 **三阶贝塞尔内凹耳翼（Inverted Concave Fillet）**，将填充路径顶边外延至 `y = -1.5` 隐藏顶边截断缝隙，并仅沿可见下轮廓（左耳 → 底边 → 右耳）绘制双层质感边（1px 外暗线 + 线性渐变内高光）；左右下角采用圆润外凸圆角（Hover 态约 `20px`，Expanded 态约 `24px`）。

---

## 2. 三态同宽精确几何基准（逻辑像素 dp）

> **三态严格同宽**：默认统一宽度 `560px`（支持 `360..=760px` 单滑块调节），从微刘海到悬停胶囊再到大窗全程 **零横向放大/抖动，仅做纯纵向液态延展弹出**。

| 状态 | 默认宽度 × 高度 | 上凹耳翼半径 `r_ear` | 下圆角 `r_bottom` | 核心内容结构 |
| :--- | :--- | :--- | :--- | :--- |
| **Dormant（默认微刘海）** | `560 × 6` | `8` | `6` | 极简贴顶微条 + 播放/通知呼吸微光指示线 |
| **HoverPeek（悬停胶囊）** | `560 × 42` | `14` | `20` | 圆角封面 + 标题/艺术家/系统/剪贴板 + 6 条阻尼频谱波形 + 3 枚状态圆点 |
| **ExpandedPanel（点击大窗）** | `560 × 308` | `18` | `24` | 顶部图标栏（主页胶囊 + 4 功能图标 + 图钉/设置）+ 三栏主体（媒体 / 中央时钟 / `2×2` 快捷开关）+ 底部扩展插件条 |

---

## 3. Color Palette & Adaptive Luminance（5 档主题）

### Pure Black OLED & Pure Black Glass（绝对纯黑双主题）
- **PureBlack（纯黑物理刘海）**：`#000000`（不透明度 `1.0`，关闭背景模糊与 GDI 采样零额外开销）+ 极克制暗微边（`rgba(255, 255, 255, 0.06 -> 0.02)`）
- **PureBlackGlass（暗夜纯黑毛玻璃）**：`#000000` 叠加 `glass_opacity` + `AsamiAkito/wisland` 实时降采样背景模糊
- **Inner Card Well**：`#161922` at `0.72` / **Primary Ink**：`#F4F6FA`

### Dark Obsidian Glass（深色毛玻璃，Wisland Dark）
- **Glass Base Fill**：`#1C1C22`（融合 `wisland` 后台降采样 3×3 模糊纹理）
- **Inner Card Well**：`rgba(255, 255, 255, 0.10)`（顶部胶囊选中态、`2×2` 快捷开关底板、设置页卡片）
- **Hairline Specular Rim**：可见下轮廓双层边——1px 外暗线 `rgba(0, 0, 0, 0.28)` + 内高光 `rgba(255, 255, 255, 0.24 -> 0.05)`
- **Primary Ink**：`#F4F6FA`
- **Secondary Ink**：`#A1A9B8`
- **Muted Steel**：`#727B8E`

### Light Frost Mist（浅色毛玻璃，Wisland Light）
- **Glass Base Fill**：`#EEF0F5`（默认较实，保障浅底可读性，叠加 `wisland` 模糊纹理）
- **Inner Card Well**：`#FFFFFF` at `0.62`
- **Hairline Border**：可见下轮廓双层边——1px 外暗线 `rgba(0, 0, 0, 0.16)` + 内高光 `rgba(255, 255, 255, 0.78 -> 0.24)`
- **Primary Ink**：`#101218`
- **Secondary Ink**：`#4B5565`

### Auto（自动亮度滞回）
- 基于实时背景采样感知亮度（指数平滑 `0.8 / 0.2`），持续超过 `0.64` 满 `3 秒`切浅色，持续低于 `0.42` 满 `3 秒`切深色，避免网页滚动闪烁。

### Single Accent & Status Indicators
- **Ocean Blue Accent**：`#3B82F6`（高亮开关、进度条激活段、设置页当前栏与主按钮）
- **Status Dots（仅用于精简指示，克制使用）**：播放蓝 `#38BDF8`、通知绿 `#22C55E`、警示琥珀 `#F59E0B`

---

## 4. Typography（原生 Windows 字体栈，防中文豆腐块）
- **Primary UI & CJK**：`Microsoft YaHei UI`（DirectWrite & Iced 显式主加载，辅以 Segoe UI 英文对齐）
- **Numeric / Telemetry**：`Cascadia Mono` 回退 `Consolas`（所有时间 `0:46 / 3:18`、FPS、CPU%、内存、网速强制等宽对齐）
- **Explicitly Banned**：`Inter`、通用衬线体、紫粉霓虹渐变、Emoji 表情符号（`#000000` 仅授权用于纯黑物理刘海与暗夜纯黑毛玻璃主题本身）。

---

## 5. Physics & Frame Rate Targets
- **240Hz 子步进错峰弹簧**：弹出期 `height` (`k=420, ratio=0.72`)、`bottom_radius` (`k=330, ratio=0.78`)、`ear_radius` (`k=360, ratio=0.80`) 带克制果冻回弹；收起期 (`k=480, ratio=0.88`) 干脆利落；辅以指针近边微牵引 (`pull_y` / `tilt_x`) 与点击按压回弹 (`press_recoil`)。
- **Frame Pacing**：动效期同步显示器原生刷新率（最高 `240Hz`）；静态展开降至 `24 FPS`；Dormant 静止态 **0 FPS 阻塞休眠**。

---

## 6. v2.3 模块化遥测、iOS 26/27 多彩语义与仿 iOS 长按拖拽规范

### 6.1 统一宽度范围与第一层微模块布局预算
- **三态同宽范围**：放宽至 `360..=960 px`（默认 `560 px`，设置中心可实时滑块微调并随微模块数量灵活扩展）。
- **第一层 HoverPeek 11 类可选微模块（按设置排序依次铺排，超出当前宽度优雅折叠）**：
  1. `MiniMedia`（~142px，弹性扩展至 190px）：圆角专辑微图 + 曲名单行截取
  2. `Waveform`（~38px）：6 柱脉冲律动频谱
  3. `Microphone`（~26px）：极简电容麦图标（录音激活琥珀/红点，静音带斜线珊瑚红）
  4. `Battery`（~34px）：环形电量进度环（无电池台式机自动隐藏，电量绿）
  5. `Cpu`（~64px）：`C` 字双层微环 + 双行等宽数值（负载% / 主频 `GHz`）
  6. `Gpu`（~64px）：`G` 字双层微环 + 双行等宽数值（占用% / 显存 `G`）
  7. `Memory`（~64px）：`M` 字双层微环 + 双行等宽数值（占用% / `used G`）
  8. `Network`（~78px）：`↑` 上传 / `↓` 下载实时速率（自适应 `B/s`, `KB/s`, `MB/s`）
  9. `DiskIo`（~76px）：`R` 读 / `W` 写物理磁盘实时速率
  10. `Clock`（~52px）：高可读等宽 `HH:MM`
  11. `PluginRings`（~48px）：最多 3 枚极简多彩插件状态环
- **默认启用组合**：`MiniMedia` + `Waveform` + `Cpu` + `Gpu` + `Memory` + `Network`。

### 6.2 iOS 26/27 Liquid Glass 多彩语义色表（亮/暗双模式均保证 >= 4.5:1 对比）

| 语义角色 | 暗底玻璃前景色 (`Dark`/`PureBlack`) | 浅底霜雾前景色 (`Light`) | 用途 |
| :--- | :--- | :--- | :--- |
| **Home / 主控蓝** | `#4F8BFF` | `#2563EB` | 主页胶囊、媒体主按钮、悬停微光 |
| **CPU 翡翠青** | `#38BDF8` | `#0284C7` | CPU 环、系统页图标与主指标 |
| **GPU 蓝紫** | `#818CF8` | `#4F46E5` | GPU 环、3D 引擎与显存数值 |
| **Memory 冰蓝** | `#60A5FA` | `#2563EB` | 内存环、插件紫靛区分 |
| **Battery 生机绿** | `#34D399` | `#059669` | 电量圆环、充电闪电、通知到达点 |
| **Network / Clipboard 琥珀** | `#FBBF24` | `#D97706` | 网速 `↑↓`、剪贴板图标、焦点状态 |
| **Disk / Pin 青碧** | `#2DD4BF` | `#0D9488` | 磁盘 `R/W`、顶栏图钉固定激活 |
| **Alert / Mute 珊瑚红** | `#FB7185` | `#E11D48` | 通知铃铛、麦克风静音、系统静音 |

### 6.3 第二层极简纯图标顶栏与无按键长按拖拽动效
- **取消「布局」按钮**：顶栏左侧为 5 枚纯极简矢量导航图标（主页、通知、系统、剪贴板、插件），右侧仅保留「固定」「设置」2 枚矢量图标；选中态以各自语义色胶囊染色发光，指针悬停图标时在其下方弹出 11px 暗玻璃微气泡中文提示。
- **`2×2` 控制磁贴**：大号居中彩色矢量图标 + 激活语义背光 + 底部 4px 状态微条/短标签，去除冗余长文本。
- **仿 iOS 360ms 长按浮起拖拽（同时作用于第一层微模块 & 第二层 Bento 3 栏 + `2×2` 磁贴）**：
  - `0–360ms` 蓄力态：目标微微收缩至 `0.965×`，边缘亮起微妙蓄力光晕；若 360ms 内松手且移动 `< 6dp` 按原点击触发（防误触）。
  - `>= 360ms` 浮起态：目标弹簧放大至 `1.045×` + 抬升阴影 + 随横向速度产生 `±2.5°` 微倾斜，同时锁定窗口不自动折叠；掠过同类相邻槽位中线时实时互换逻辑顺序，被挤开的邻居通过独立 240Hz `SpringChannel`（`stiffness=420, damping_ratio=0.78`）丝滑让位。
  - 松手落位：果冻回弹归 `1.0×`，立刻持久化至 `config.toml` 并广播同步设置中心。

---

## 7. v2.4 现代极简磨砂展开页、字体清晰度与无缝设置中心规范

### 7.1 展开页动态胶囊顶栏与 Lucide 线性图标语言
- **动态磨砂胶囊导航**：顶部 5 枚主导航图标（主页、消息、系统、剪贴板、插件）全部采用 `1.55px` 圆角描边 Lucide 风格线性图标；**仅当前激活 Tab 平滑展开为 `84×30px` 半透明磨砂胶囊**（含线性图标 + 中文短标签），其余未激活 Tab 保持轻盈纯图标形态，通过 `tab_slide` 实现横移弹性过渡。
- **通知页重构（聚合摘要卡 + 消息列表）**：当通知列表非空时，顶部以 3 等宽磨砂卡片聚合主要来源应用（蓝/绿/琥珀等语义圆形徽标 + 大号语义计数 + 最近时间戳），下方右对齐 `✓ 全部已读` 磨砂胶囊与紧凑单行彩色圆点消息流。
- **右侧快捷图标**：极简线性 `Pin`（置顶）与 `Settings`（设置），激活或悬停呈圆形磨砂背光与中文暗玻璃微气泡提示。

### 7.2 灵动岛字体清晰度与字号分层
- 中文字体绑定 `Microsoft YaHei UI`（加粗态触发 `msyhbd.ttc` 真粗体），数字与硬件指标采用 `Cascadia Mono SemiBold/Bold`，配合 DirectWrite `enhancedContrast = 0.85` 渲染参数。
- 基础字号按用户 `font_scale`（`0.90–1.25`，预设：标准 `1.0` / 偏大 `1.10` / 大号 `1.20`）缩放：`MicroMono 10.5pt`、`Small 11.5pt`、`Mono 12.5pt`、`Ui 13.5pt`、`Title 16pt`、`Clock 40pt`。

### 7.3 无边框无缝设置中心与双显卡 / GPU 策略
- **无边框一体化顶栏**：设置中心关闭原生 Win32 标题栏（`decorations: false`），顶部以 `38px` 无缝 Chrome 连接侧边栏与内容区（左侧品牌拖拽 + 中央双击最大化拖拽区 + 右侧自绘矢量 `─ / □ / ×` 按钮），配合 `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`。
- **预览舞台严格裁剪与零残影**：`PreviewStageQuad` 包裹在 `renderer.with_layer(bounds, ...)` 内并去除导致软件光栅化残影的高斯大半径阴影，确保三态快速切换零溢出、零拖影。
- **显卡与引擎协同**：支持 DXGI 枚举切换核显（`LowPower`）/ 独显（`HighPerformance`）/ 指定物理 LUID；设置中心支持 `wgpu` GPU 加速（随显卡偏好同步 `WGPU_POWER_PREFERENCE`）与轻量软件渲染（`tiny-skia`）双引擎切换。

### 7.4 浏览器换标签页智能防误触
- 结合 `hover_trigger_width_ratio`（默认 `45%` 核心窄热区）、`max_trigger_speed_px_s`（默认 `420 px/s` 横扫速度滤波）、左键拖拽屏蔽，以及前台最大化浏览器检测（触发时要求 `y <= 2.5px` 且居中驻留 ≥ `browser_dwell_ms` 默认 `360ms`）；单击待机微刘海仍可零延迟直接展开面板。


## 8. v2.5 iOS 27 Liquid Glass 双表面架构

- **灵动岛**通过 `theme_mode = "liquid-glass"` 或托盘「主题材质」菜单选择该材质。采样背景先做 vibrancy，边缘折射层采用 1.045× 放大，再叠加外缘镜面亮边与内侧焦散亮边。悬停与展开时，`.interactive()` 对应的径向镜面高光随指针移动，可由 `glass_specular_glint` 关闭。`glass_refraction` 以 0–100% 调节折射和高光强度。静止待机仍沿用 0 FPS 休眠。
- **设置中心**通过 `settings_ui_theme = "liquid-glass"` 独立启用。Windows 11 GPU 模式用透明 Iced 窗口与 DWM Acrylic（`DWMWA_SYSTEMBACKDROP_TYPE = 3`），侧栏和内容区分别覆盖一层带色玻璃。原生云母和液态暗夜玻璃的底色保持不透明。tiny-skia 采用独立的不透明玻璃底板，深色为 `#101728 / #0C1322`，浅色为 `#E8EFFA / #DFE9F7`。
- **双极性色板**由 `settings_liquid_tone` 选择「深邃液态」或「澄澈浅色」，`settings_glass_opacity` 在 45–92% 内调节侧栏与内容区的底色透明度。两套色板各自定义文字、控件与卡片颜色，以及上下镜面亮边。主题和色调通过弹簧插值过渡，通透度随滑块即时更新。

---

## 9. v2.6 无缝一体化状态岛、全幅歌词视图与无边框磨砂+实体分层规范

### 9.1 灵动岛交互与无缝表面重构（Tracel 风格借鉴）
- **顶栏鼠标左右拖拽切换（Scrub-to-Select）**：在展开大窗顶部导航区（常规 5 枚动态胶囊 Tab 或歌词模式居中 `━ · · · ·` 指示条）按下左键并水平滑动，无需等待 360ms 长按即可实时拖动 `tab_slide` 磁性预览并切换选中页；歌词模式下左右拖拽指示条可无缝退回对应功能页。
- **Tracel 式连续玻璃表面**：首页第二层展开主体去除生硬的三栏重框盒子，统一为整张无缝连续玻璃层（`home_surface`），仅以带上下留白的 `1px` 极细竖向发丝分隔线区分 `媒体 / 时钟与硬件 / 快捷磁贴`，保留 360ms 长按浮起拖拽换序。
- **全幅媒体 + 同步歌词分栏视图**：点击首页媒体区空白处（或右上歌词符号）触发 `lyrics_mode` 淡入分栏：顶栏左置 `HH:MM · M月D日 周X`，居中显示可拖拽 `━ · · · ·` 指示器，右置音频波形 / 麦克风状态 / 置顶 / 设置；下方以单根中央竖向发丝一分为二，左侧呈现大圆角封面、进度条、已播 / `-剩余` 时间与 5 键控制栏（点击空白处或激活态歌词图标可返回三栏主页），右侧垂直居中显示 LRC 多行同步歌词（前序暗淡、当前高亮加粗、后续柔和预告）或曲目元信息 + `纯音乐，请欣赏` 兜底态。
- **混合自动同步歌词管线（零新增第三方库）**：通过 `xz-bridges/src/lyrics.rs` 先读取 `<app_root>\data\lyrics\<hash>.lrc`（默认软件目录 `data\lyrics\`，兼容旧 `%APPDATA%` 首次迁移）本地缓存，未命中且开启 `enable_online_lyrics` 时经动态加载的 Win32 `winhttp.dll` 异步检索开源 LRCLIB 接口并本地落盘。

### 9.2 实体感系统硬件仪表（BrimDeck 风格借鉴）与全主题软羽化边缘
- **实体感仪表仓与分段能量条**：`xz-render/src/dcomp.rs` 新增 `tangible_pod`（内凹电泳炭黑仓 + 顶部微高光与内阴影）、`gauge_arc`（粗刻度发光弧与末端光晕）及 `segmented_bar`（8 段式物理能量条），提升首页紧凑硬件栏与「系统」页的数据立体读感。
- **全主题边缘平滑羽化**：所有 6 种灵动岛主题外围统一渲染 4 层柔和外扩阴影羽化（`2.5–16dp` 线性衰减），并借助 `D2D1_PRIMITIVE_BLEND_COPY` 清除壳体内部叠加区，保证纯黑物理刘海柔和融入桌面而不突兀，同时保持半透明液态玻璃内部清澈不泛脏。

### 9.3 设置中心「极夜纯黑」与无边框磨砂+实体分层
- **新增「极夜纯黑（PureBlack）」设置主题**：面向 OLED 与夜间场景，左栏保持半透明极暗磨砂透底（`rgba(7,9,14,0.70)` + Win11 Acrylic 渗透），主工作区采用 `#000000` 纯正黑实体画布与 `#0C0E14` / `#07090D` 无边框明度阶梯抬升。
- **彻底取消简单分隔线**：全仓设置页清除 13 处 `divider_line` 横线及默认卡片/侧栏硬边框（仅聚焦选定与液态玻璃上沿保留细腻光学描边），改用 `grouped_well` 内凹分组槽与清晰层阶分隔磨砂导航区与实体内容工作区。

---

## 10. v2.7 极简单色交互、双形态拖拽切换、MediaDeck 声枢、原生托盘与浮动设置中心

### 10.1 极简单色首页与无边框 2×2 现代线性图标
- **单色极简视觉约束**：灵动岛首页右侧 `2×2` 控制区彻底取消旧版 4 枚彩色大椭圆实体底座，重构为无边框纯单色超细线性矢量图标（1.55px 圆角描边），仅在图标下方保留轻盈短标签，激活态辅以微弱光学辉光与单色前景提亮；媒体进度条回归纯单色精细条与微圆点指示器。

### 10.2 贴顶刘海（Notch）↔ 悬浮胶囊（Capsule）双向拖拽变形
- **几何双形态统一引擎**：`xz-core::NotchGeometry` 统一驱动 `IslandStyle::Notch`（`y = 0`、`top_radius = 0`、左右内凹耳翼、待机静默进入 0 FPS 休眠）与 `IslandStyle::Capsule`（默认悬空 `y = 10dp`、四角等弧圆角、无耳翼、支持自由增删排序 `peek_bar` 的全部 11 类微模块）。
- **双向带肉感纵向撕离与归位**：自屏幕顶边刘海向下长按拖拽 `dy >= 38dp` 实时拉出弹簧弹性并撕离为悬浮胶囊；将悬浮胶囊长按向上拖近桌面顶边（`y <= 14dp` 或 `dy <= -28dp`）即刻吸附还原为贴顶刘海，状态即时持久化至 `config.toml`。

### 10.3 MediaDeck（「声枢」）纯 Rust 双层媒体中枢
- **零新增外部依赖**：基于已启用的 WinRT SMTC、CoreAudio / WASAPI `IPolicyConfig` 与 `IAudioMeterInformation`，构建全跨度双层媒体中枢：支持多音源会话 `< 1/N >` 实时切换、专辑封面取色驱动的 `AlbumContour` 轮廓光与 `AuroraWave` 极光波浪（响应实时峰值 × `media_beat_intensity`）、每会话睡眠定时（15m / 30m / 45m / 60m）及点击切换默认音频输出设备与蓝牙/耳机硬件标识。

### 10.4 纯 Rust Direct2D Acrylic 原生托盘弹窗
- **告别简陋 Win32 原生菜单**：托盘右键改由专属 `252×344` Win11 Acrylic + Direct2D/DirectWrite 零浏览器轻弹窗渲染，内置头部状态摘要、贴顶刘海/悬浮胶囊形态开关、主题快速切换与设置入口，内存 < 2 MB 且失焦 / `Esc` 自动收起。

### 10.5 设置中心无条纹浮动双层架构与 iOS 27 光学玻璃重设
- **彻底清除竖向条纹**：移除分条带渲染的 `TransitionSeamQuad`，重构为左栏 `214px` 半透明磨砂 Acrylic 导航区 + 右侧 `18px` 大圆角浮动工作区容器，外框自然留白包裹，完全消除垂直分割缝与离散色带。
- **iOS 27 液态玻璃光学重构与 5px 胶囊滚动条**：调低 `shell_bg` 与 `canvas_bg` 基础压暗与高透比例以透出真实 Win11 桌面模糊，配合高亮顶部光学切边与浅青内散焦边；主工作区改用 `5px` 悬浮圆角胶囊滚动条（无轨槽边框、响应悬停/拖拽态着色），并集成形态、媒体特效与律动强度设置项。

---

## 11. v2.8 沉浸听歌胶囊、苹果风层次歌词、交互手势矩阵与可拖动液态控件（Stitch Screen `4c532123c3614920b6520543b757da1c`）

### 11.1 胶囊无缺口外包络裁剪 & 常驻实时刷新节拍
- **彻底修复胶囊左右上角缺口**：`Host::region` 引入 `region_row_span`，对每一扫描行跨 `[row - pad, row, row + pad]` 取水平边界外包络并集，彻底消除 `SetWindowRgn` 对圆角顶弧左右边缘的误裁剪。
- **动态节能与常驻实时双模式**：真实隐藏贴顶细边（`Notch + Dormant + !peek_pinned`）保持 **`0 FPS`** 休眠；悬浮胶囊与固定普通态在静态时以 **`1 Hz`** 实时刷新时间与硬件指标，听歌或波形活跃自动升频至 **`30–60 Hz`**，确保离开鼠标数据依然鲜活。

### 11.2 媒体中枢两层舒展布局、6 档动感视觉 & 苹果风层次歌词
- **自适应两层排布与智能副标题**：左侧媒体列按窗口宽度自适应 `split = (width * 0.48).clamp(256, 340)`，主播控 3 键居中独占一行、4 枚工具图标均匀排布底行；内置可拖动进度条带发光圆点与实时时间戳；严格通过 `is_music_player_source` 过滤非音乐视频源，不再对浏览器/播放器强行显示「歌手」。
- **6 档音频律动特效**：保留 `AlbumContour`、`AuroraWave`、`Minimal`，新增 `SpectrumBars`（24 柱圆头极简频谱）、`PulseRings`（封面扩散声波环）与 `SilkRibbon`（流体丝绸光带）。
- **Apple Music 风格多层次弹性歌词**：基于连续弹簧偏移 `lyric_scroll` 渲染前后 7 行上下文，主行平滑放大（`1.0 → 1.095×`）并衬柔和背光，邻行分层淡出；支持单击任意歌词行直达 Seek 跳转。
- **音频输出设备上下拖动切换**：支持按住音频列表上下拖动滚动与磁性高亮瞄准，松手切换默认输出设备，并支持滚轮滚动。

### 11.3 QQ 音乐 / 网易云智能沉浸听歌胶囊、微图钉固定、右键多级返回与滚轮缩放
- **智能沉浸听歌胶囊**：识别 QQ 音乐、网易云音乐及主流纯音乐软件播放时（自动剥离 `" - QQ音乐"` 等后缀），胶囊/普通态自动切换为 Stitch 基准布局：**左 `26×26` 圆角封面（点击展开详情）· 中流畅推动的同步歌词 · 右 3 枚极简无框线描播控键（直接点击控制上/停/下）**；右端悬停淡入隐形微图钉，中键/图钉一键切换 `peek_pinned` 常驻，固定后底缘仅保留 `12×2px` 极淡微点。
- **零冲突右键 / 滚轮导航**：展开顶栏右键直接缩回可见普通态；子页面空白区右键按「音频设备 → 歌词页 → 首页 → 普通态」逐级返回；开启 `wheel_resize_island` 时，非列表区向下滚轮逐级展开、向上滚轮缩小，列表区优先滚动内容。

### 11.4 设置中心全站可拖动液态分段控件（`DraggableSegmented`） & 退出联动关闭
- **横向拖动灵动选择**：设置中心全站横向分段按钮统一升级为自定义 `DraggableSegmented` 组件，按住横向滑过选项即可实时拉伸液态胶囊追踪指针与高光，松手回弹锁定并兼顾单击触发。
- **托盘退出同步清理**：主守护退出时通过 `close_window_by_title` 向「XzIsland 设置中心」发送 `WM_CLOSE`，保证托盘退出后无残留窗口进程。

---

## 12. v2.9 无缝融合媒体中枢、极简去圆播控、现代混排字体、效率工作台与「磨砂分体」设置主题（Stitch Screen `36e40607e04847d2a88fe1f89e368111`）

### 12.1 无缝玻璃一体腔 & 全局去圆化极简播控
- **彻底消除媒体中枢割裂色块**：移除主页与全幅媒体中枢内部附加的硬边矩形透明底板（`home_surface` 不再叠放白色矩形块），所有内容直接生长在灵动岛主玻璃腔体内；6 种媒体动效采用软羽化径向/渐变衰减，与边缘自然消融。
- **零圆形底圈按钮**：播控 3 键与功能图标在静止态均为纯无底框矢量符号；悬停或激活时仅泛起微弱圆角方框（squircle `6–8px` 圆角柔光）与弹性微缩，彻底告别圆圈底垫的厚重感。

### 12.2 剪贴板连续滚轮/拖拽滚动 & 效率工作台五大能力融合
- **剪贴板平滑视口滚动**：取消 4 条静态硬翻页，改由 `clipboard_scroll` 连续弹簧与裁剪视口渲染，支持鼠标滚轮顺滑上下滚动及左键按住拖拽滑动（`>5px` 阈值区分拖拽滚动与单击复制）。
- **五大源自优质 Windows 灵动岛的原生融合能力（全部支持单独开关与定制）**：
  1. **效率工作台 Tab（可整项隐藏/开启）**：内嵌「专注番茄钟」「文件中转架（支持直接将桌面文件拖入灵动岛 `WM_DROPFILES`）」「快捷速记便签（独立持久化）」，顶栏可横向滑动切换子面板；
  2. **音量/亮度瞬态 HUD**：系统音量/亮度变化时胶囊内平滑呼出 `1.6s` 极简细条，无操作自动隐退；
  3. **麦/摄隐私指示微灯**：只读监测 Win10/11 原生 `ConsentStore` 活跃占用，边角亮起极细绿点（摄像头）/ 橙点（麦克风）；
  4. **剪贴板 2FA 验证码识别**：检测到一次性验证码自动在胶囊弹出 5 秒「`验证码 · 点击复制`」微胶囊；
  5. **蓝牙设备电量监测**：低频安全读取已连外设电量，可自由选入胶囊 `peek_bar` 与系统面板。

### 12.3 设置中心「磨砂分体（FrostedSplit）」主题 & 现代混排字体体系
- **磨砂分体（FrostedSplit）双色调主题**：强制开启真 Win11 DWM Acrylic 透底模糊，左侧 `214px` 导航侧栏维持高透半透明磨砂（清晰透出桌面与下层窗口流动色彩，受不透明度滑块自由微调），右侧 `18px` 大圆角主工作区为 **100% 不透明实体面板**（暗夜石墨 / 纯净瓷白），无硬分割线自然承接。
- **多语种现代混排与字重升级**：默认启用 `ModernMix`（西文/数字 `Segoe UI Variable` + 中文 `Noto Sans SC` 思源可变黑体，缺失自动回退 `Microsoft YaHei UI` + 等宽数据 `Cascadia Mono`），设置中心新增 `NotoSans` / `SystemClassic` / `Custom` 自定义字体名，热重载实时生效。

### 12.4 流畅性能架构级优化
- **几何路径与画刷缓存**：主壳 `ID2D1PathGeometry` 与媒体渐变画刷按签名复用，播放与静止期间每帧 0 几何重建；
- **零脏变跳过重绘 + 按需快照**：非交互完全静止帧跳过重复 `BeginDraw/Present`，非当前页零克隆裁剪；隐藏微刘海严格恪守 `0 FPS` 事件休眠。

---

## 13. v3.0.0 真液态玻璃重构、独立插件悬浮窗、开源插件市场与「极净清道夫」（Stitch Screens `465f3bd3846e491f9423a5a2340c4127` & `c4dc8417bf4f4e128ec7f62a2a8dbc76`）

### 13.1 真实 Apple iOS 26 / macOS Tahoe Liquid Glass 视觉重构
- **消除亮白线框与死灰胶囊**：严守 *Never stack glass borders on glass borders* 原则：`grouped_well` 内嵌槽彻底采用零边框微沉降凹槽；`FrostedSplit` 与 `is_liquid` 解耦，左侧维持 Acrylic 磨砂、右侧工作区恢复零白框纯实体；选中态胶囊统一升级为垂直光学折射渐变（`pill_grad_top -> pill_grad_bottom`）+ 克制 `0.75px` 边缘镜面微光 + 柔和悬浮投影。

### 13.2 独立插件悬浮窗与「极净清道夫」首发组件
- **双态肉感变形（`floating_widget.rs`）**：`300×176 dp` 精雕微卡片 ↔ 双击顶缘/右键果冻折叠为 `188×44 dp` 迷你胶囊（240Hz 弹簧物理 + 静态 `0 FPS` 休眠），支持自由拖动、边缘 16dp 磁吸、5 套独立主题与置顶切换持久化至 `data/widgets.toml`。
- **首发官方插件 `temp-dns-cleaner`**：零 UAC 一键静默扫描清理 `%TEMP%` + `DnsFlushResolverCache()`，配合扫光波纹、等宽体积数字弹性归零与翡翠微光完成反馈，兼备可选「深度提权清理」分支与开源插件市场同步上架。

---

## 14. v3.1.0 `XzClean` 极简胶囊与双层灵动岛 iOS 编辑态（Stitch Screens `a16e0878c8cd47b5920289853ff5eb50` & `c04992f26e8f4260961e676734ee7140`）

### 14.1 `XzClean` 极简全圆角零文字胶囊
- **全圆角与无文字常态**：默认 `116 × 46 dp`，采用自适应全圆角 `radius = min(min(w, h) / 2, 42.0)`（彻底消除四边方角）；闲置常态**零文字**，仅绘制烟熏折射玻璃胶囊、居中净水/扫尘极简矢量图标 + 柔和圆环进度弧与状态微光点（`>500 MB` 为暖琥珀，清爽为翡翠绿）。
- **点击流体播报**：左键轻按触发果冻按压并向两侧流体展开至 `+112 dp`，翡翠液态扫光配 `Cascadia Mono` 等宽数字实时滚动显示 `-312.4 MB · DNS`（或 `已清爽 · DNS`），约 `3.2s` 后自动回缩至极简胶囊进入 `0 FPS` 休眠。
- **右下角自由拖动调大小 & 右键原生菜单**：右下角 `18×18 dp` 微弧热区支持鼠标拖拽自由缩放（`76..=360 × 38..=220 dp`），内容等比例自适应并写入 `data/widgets.toml`；右键呼出独立原生 Acrylic 菜单（5 主题色点 / 置顶窗口 / 深度提权清理 / 恢复默认尺寸 / 关闭）。

### 14.2 灵动岛双层 iOS 编辑态与自适应宽态体系
- **全岛两层统一 iOS 长按编辑体验**：悬停胶囊条与展开大窗主页均支持长按进入微摆编辑态（`±1.1°`），左上角呈现磨砂 `−` 删除角标、模块间浮现竖向比例分隔手把、右上提供 `+` 添加抽屉与 `完成` 按钮。
- **比例拖拽、空余空间宽态自适应与时钟多时区**：
  - 拖动分隔手把或模块右侧边缘即可调节不同模块宽度比例；删去冗余模块空出空间后，剩余 `Auto` 模块自动晋升为 **宽态（Wide）**，按实际像素宽度动态切换细节密度（如时钟 `15:48` → `15:48:22` → `东京 · 15:48:22 · UTC+9`；大窗媒体横向铺展封面/声波/全宽进度条/去圆播控；时钟遥测展开世界大时钟+多环仪表）；
  - 编辑态点击模块弹出现场半透明液态玻璃浮层，支持一键切换 `自动 / 窄 / 标准 / 宽态` 与纯 Rust 全球多时区预设（跟随系统、上海/东京/首尔/新加坡/伦敦/巴黎/迪拜/纽约/洛杉矶/悉尼及 `±30m` 自定义 UTC 偏移 + 12/24h + 显示秒）。

---

## 15. v4.0.0 高清晰灵动岛重塑、三路智能通知中枢与 DeskBox 风格多悬浮窗桌面（Stitch Screens `4da194d8a8204452b98f03edb0b8bcee` & `33d2152374e6462790dbe026aa091aa5`）

### 15.1 高清晰排版与低延迟实体简体歌词
- **字号与对比度整体强化**：DirectWrite 渲染参数开启 `EnhancedContrast = 1.0` + `DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC`；基础字阶上调至 `Small 12.5px Medium`、`Ui 14px Medium`、`Title 17px Bold`、`MicroMono 11.5px SemiBold`，并新增 `LyricPeek 15.5px SemiBold` 与 `LyricHero 19.5px Bold`；核心主文统一带 `0.75px` 柔和实体微阴影，辅助文字最低不透明度提升至 `0.74`。
- **低延迟简体歌词 & 可选桌面歌词条**：优先拉取网易云/QQ 音乐中文源并经纯 Rust 繁转简表统一为简体中文，结合 60Hz 本地单调时钟插值与 `±100ms` 手动微调消除 SMTC 延迟；可选弹出独立置顶「桌面悬浮歌词条」（支持自由拖动与鼠标穿透锁）。

### 15.2 窄态三区磁吸贴最右 & 展开页插件内联设置 & 三路通知中枢
- **三区锚定（`Left / Center / Right`）**：窄态悬停条右区严格紧贴最右缘，彻底消除右侧死留白；编辑态拖拽网速等模块越过右区即可直达最右侧并持久化。
- **插件内联常用设置**：展开大窗「插件」页每张卡片支持就地展开快捷设置抽屉（5 色主题圆点、不透明度滑块/档位、置顶开关、开机自启与恢复默认尺寸）。
- **三路通知与局域网短信验证码**：`wpndatabase.db` + UIA + DPAPI 加密本地 IMAPS 邮件 + 局域网安全 Webhook（配对二维码兼容 iOS 快捷指令 / Android `SmsForwarder`），统一经验证码与验证链接筛选器推送灵动岛胶囊，支持一键复制与安全跳转。

### 15.3 DeskBox 风格模块化多悬浮窗桌面（MIT 纯 Rust 原生）
- 吸收 `DeskBox` 低噪烟熏磨砂卡片层级与 `XzIsland` 镜面顶缘高光，首发内置 5 大原生 DirectComposition 模块：**真实文件夹收纳箱**、**便签待办卡**、**性能监控卡**、**极简音乐迷你卡**与 **`XzClean` 胶囊**，支持 16dp 桌面网格对齐、多窗 12dp 磁吸、边缘贴边自动隐藏与设置中心「桌面悬浮窗」统一管理。


---

## 16. v4.1.0 全局琉璃磨砂光学（Liuli Glass）、无色块融腔歌词与交互防抖精修

- **全局琉璃光学基准（净室采纳 MIT `qqnt-liuli-theme` 视觉原则）**：
  - **单层玻璃不叠玻璃**：仅外层窗口承载实时窗后采样模糊（2–3 遍平滑分离模糊 + 默认 `1.6×` 饱和度提鲜）与 128×128 静态细颗粒噪点纹理（置于文字下方），内层子控件改用极低透明 `sub_surface`（`0.045–0.055`），杜绝嵌套发浑；
  - **1px 晶透琉璃高光边缘 + 分层环境深度投影**：顶部半幅高光亮于底缘，辅以微弱壁纸主色泛光；
  - **MCU 风格壁纸动态取色**：原生 Win32 `SPI_GETDESKWALLPAPER` + WIC 64×64 缩采样自动派生暗/亮双极性品牌色与低饱和琉璃基底，支持在设置中心实时无级调节模糊度（`4–36 px`）、不透明度（`18%–88%`）、提鲜度（`1.0×–2.2×`）与高光强度（`0%–150%`），并实时同步至灵动岛主岛、全部 6 大内置桌面悬浮窗与插件悬浮窗（如 `XzClean`）。
- **无色块融腔歌词**：灵动岛悬停沉浸歌词条与展开全幅歌词彻底移除药丸底板与边框，仅凭 `Font::LyricHero / Ui / Small` 字阶与透明度梯度自然浮于琉璃腔体；独立桌面歌词条（`builtin.desktop_lyrics`）保持常驻微透琉璃磨砂胶囊底板。
- **Q 弹设置浮层与中英文防抖**：编辑态唤出的模块设置浮层采用锚点阻尼弹簧（`stiffness = 380 / damping = 0.66`）；动画/缩放/抖动变换下自动为 DirectWrite 开启 `D2D1_DRAW_TEXT_OPTIONS_NO_SNAP` + `GRAYSCALE` 抗锯齿，消除英文与中文回退字体像素吸附错位跳动，并补齐所有交互按钮局部微压弹反馈。

---

## 17. v4.2.0 纯净丝滑琉璃柔化与全局 Q 弹无割裂动效

- **纯净零颗粒丝滑琉璃光学**：
  - 彻底移除 128×128 `xorshift32` 静态噪点叠层（与 `qqnt-liuli-theme` 主流方案对齐，杜绝粗糙颗粒感）；
  - 窗后模糊采样降采样倍率由 `4–14×`（默认 `8×`）精细化至 **`2–5×`（默认 `3×`）**，升级为 **3 遍大半径 `O(W·H)` 滑动窗口分离盒式模糊**（精准逼近连续高斯核），配合 Direct2D GPU **`D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC`** 双三次上采样，在全岛与全部桌面悬浮窗实现奶油般均匀柔润的高清磨砂玻璃质感。
- **全局 Q 弹物理动效与 GPU 离屏无割裂合成**：
  - 灵动岛全态（含 `ExpandedPanel`）全面恢复点击弹性压弹回弹（`press_recoil`）、切页脉冲（`pulse`）与 Tab 内容入场柔和上浮淡入（`tab_enter`）；
  - 全部全岛弹性缩放动画帧先在 `1:1` 清晰离屏 `ID2D1Bitmap1`（`content_layer`）中渲染完整中英文界面，再以 `HIGH_QUALITY_CUBIC` 整体弹性合成进玻璃遮罩，彻底消除 DirectWrite 变量英文字体与静态中文字体的割裂错位抖动；静态帧零额外拷贝；
  - 6 大内置桌面悬浮微件（文件收纳箱、便签待办、性能监控、音乐微件、独立桌面歌词条等）全面接入 `SpringChannel`（`fold_spring` 展开/折叠平滑伸缩 + 淡入、`press_spring` 整卡 GPU 离屏 Q 弹点击回弹、`hover_spring` 琉璃高光描边与顶光呼吸），动效帧率最高 120Hz，收敛后自动回落 240ms 低功耗等待。

---

## 18. v5.0.0 插件三类架构整改、全自研琉璃动态菜单、WASAPI 实时律动与 DeskBox 高度还原

- **插件三类自动识别与双向路由**：所有插件统一自动归类为 `PluginCategory::{DesktopWidget, IslandModule, Hybrid}`（显式 `category` 优先，缺省依据 `surfaces` 自动推导）；设置中心提供 4 枚分类筛选胶囊，桌面悬浮窗页自动纳管外部桌面/双栖插件，灵动岛展开插件栏仅承载灵动岛模块与双栖插件。
- **纯净零色块玻璃 + 丝滑零闪烁拖拽 + 严格桌面底层驻留**：
  - 彻底删除 `draw_liuli_rounded_card` 顶部 44% 硬截断 `top_band` 壁纸主色矩形（根除悬浮窗上半部偏粉色块）；
  - 拖动过程合并连续 `WM_MOUSEMOVE`、像素级跟手不跳格、复用已缓存模糊玻璃绝不闪回不透明实底、松手后再由 `pos_spring` 平滑磁吸；
  - 除「独立桌面歌词条（默认置顶且支持右键切换桌面层/置顶）」外，全部桌面悬浮窗与插件悬浮窗拦截 `WM_WINDOWPOSCHANGING` 强锁 `HWND_BOTTOM | SWP_NOACTIVATE`，永不遮挡其他软件窗口。
- **全仓清零 Windows 原生菜单 — 自研 `LiuliContextMenu`**：彻底删除全部 `CreatePopupMenu` / `TrackPopupMenu`，以 DirectComposition + Direct2D 丝滑琉璃动态浮层菜单（`open_spring` Q 弹缩放微浮 + `hover_y` 水银滑行高亮胶囊）接管全部桌面/插件悬浮窗右键，并同步升级系统托盘弹窗展开动效。
- **真实 WASAPI Loopback 6 频段频谱律动**：淘汰硬编码 `sin()` 循环动画，纯 Rust WASAPI Loopback 实时采集播放混音 + 6 频段对数 Goertzel 频谱 + AGC 包络驱动灵动岛律动条，静音/暂停自动释放采集流保持 0 CPU。
- **MIT 净室纯 Rust 高度还原 DeskBox 文件收纳箱**：后台异步通过 Windows `SHGetFileInfoW` + `IImageList`（48×48 超清系统图标）与 WIC（64×64 图片缩略图）渲染真实文件/文件夹图标，支持网格/紧凑列表视图切换、双击子目录进入 & 顶部 `←` 面包屑返回、按名称/时间/类型排序，以及贴屏幕左/右/上边缘自动收起为 12dp 晶透琉璃胶囊。

---

## 19. v5.0.1–v5.0.2 交互精修与贴顶浏览器刘海穿透滚轮唤出

- **贴顶浏览器刘海点击穿透 + 滚轮唤出（v5.0.2）**：
  - 在 `IslandStyle::Notch` 且处于未固定待机微刘海态（`NotchState::Dormant && !peek_pinned`），当检测到前台为贴顶或与刘海水平重合的浏览器窗口（含最大化与左右半屏贴顶分屏，覆盖 20 款主流浏览器）时，待机微刘海强制保持 `WS_EX_TRANSPARENT` 点击穿透并禁用悬停误唤出与顶边磁吸下探动画，确保点击/中键/拖拽浏览器标签页零延迟直达；
  - 穿透态下按需挂载无锁 `WH_MOUSE_LL` 低级滚轮钩子（RAII 自动卸载，非浏览器或展开态零开销）：鼠标位于顶部刘海滚轮热区向下滚动时拦截消费该次滚轮（不滚动底层网页）并瞬间唤醒至 `HoverPeek`（退出穿透、恢复正常交互），继续向下滚展开 `ExpandedPanel`，向上滚逐级收回至 `Dormant` 后自动恢复穿透；手动固定的窄条（`peek_pinned`）与胶囊模式不受影响。
- **右侧固定图标智能显隐与零误触右键菜单（v5.0.1）**：
  - 右侧固定图标仅在 `Notch && !peek_pinned` 显示，已固定与胶囊模式彻底隐藏且不占热区；
  - `LiuliContextMenu` 支持点击任意外部/桌面瞬间关闭、首次左键悬浮窗按钮不触发误交互、右键另一部位自动关旧开新。

---

## 20. v5.1.0 原生 D3D11 HLSL 物理液态玻璃、GPU 实时流光拖动与插件列表重构

- **纯 Rust 原生 D3D11 + HLSL 物理液态玻璃引擎（[gpu_backdrop.rs](crates/xz-render/src/gpu_backdrop.rs)、[liquid_shader.rs](crates/xz-render/src/liquid_shader.rs)、[dcomp.rs](crates/xz-render/src/dcomp.rs)）**：
  - 采用与现有 DirectComposition 共享同一 `ID3D11Device` 的 3-Pass HLSL `ps_5_0` 管线（`d3dcompiler_47` 编译，零新外部依赖）：Pass 1–2 GPU 可分离高斯模糊与饱和度增强；Pass 3 基于圆角/贴顶凹弧 SDF + `fwidth` 抗锯齿实现物理 Snell 折射 (`refract`)、边缘 RGB 色散，融合 Gitee「纯CSS液态玻璃」45° 双对角白金内棱高光、4.5dp 缩进内环折射壁、内凹微暗厚度边与柔和悬浮底影，严格输出 Premultiplied Alpha；
  - 双路 GPU 背景引擎（DXGI Desktop Duplication 零拷贝桌面纹理 + WIC 常驻壁纸纹理 220ms 平滑交叉淡入淡出）按物理显示器坐标与真实刷新率（60–240Hz）实时驱动拖动光变，静止自动降频近 0% GPU；全仓窗口统一启用 `WDA_EXCLUDEFROMCAPTURE` 防套娃。
- **灵动岛「插件」页上下平滑滚动列表 + 二级详情设置页（[renderer.rs](crates/xz-render/src/renderer.rs)、[window.rs](crates/xz-render/src/window.rs)）**：像素级弹簧阻尼滚动、内框裁剪不切外框高光与阴影、100% 拦截消费滚轮、点击滑入二级设置页、右键优先退回一级列表。
- **跨进程点击穿透与 Win+D 桌面层加固（[window.rs](crates/xz-render/src/window.rs)、[desktop_layer.rs](crates/xz-render/src/desktop_layer.rs)）**：主岛穿透配对 `WS_EX_LAYERED | WS_EX_TRANSPARENT` + 全屏/浏览器左键防御守卫；桌面悬浮窗挂靠常驻 `Progman` Owner + 6 类 `SetWinEventHook` + 拦截 `SWP_HIDEWINDOW`/`WM_SHOWWINDOW`/`-32000` 最小化。

---

## 21. v5.5.0 极简流体波形系统监控（Stitch Screen `a126d82dad2a47a9b75adabf5c667cc4`）

- **灵动岛「系统」页签与桌面系统监控悬浮窗统一视觉重塑（`.stitch/designs/stitch-v550-sysmonitor-waveform.png`）**：
  - **彻底去圆环去套盒**：淘汰旧版多色 `gauge_arc` 圆弧仪表盘与 6–10 个 `tangible_pod` 嵌套圆角盒，回归单层液态/琉璃玻璃开放式画布，仅以 `0.85px` 发丝分割线建立呼吸节奏；
  - **Direct2D Catmull-Rom 三次贝塞尔平滑波形**：`Graphics::sparkline_smooth_area` 基于 `ID2D1GeometrySink::AddBezier` 绘制平滑抗锯齿双线实时波形（CPU 主波形 + GPU 次波形）与柔滑垂直面积渐变，自适应量程避免低负载贴底，零堆分配 32 点固定数组缓冲且严格不打破 0 FPS 休眠；
  - **极致中性单色阶调**：常规指标统一采用与深/浅主题自适应的冰白/冷银（深色）与深岩墨/板岩（浅色），仅在低电量（≤20% 柔红）、充电中（柔绿）与高负载（≥85% 柔琥珀 / ≥94% 柔红）时浮现极克制语义色；
  - **无边框 I/O 与无线外设电量列**：右侧（灵动岛）与底栏（桌面悬浮窗 `builtin.sys_monitor`）统一精排等宽网络/磁盘吞吐速率及 `2.4G / BT / USB` 无线外设电量列表（支持 `Inphic IN9` 等 2.4G 鼠标与蓝牙耳机）。

---

## 22. v6.0.0 双光学液态玻璃引擎（Glisse & Lens）、macOS 桌面小组件重塑与纯 Rust Mac Dock

- **全进程 Per-Monitor DPI V2 + 真实物理矩形对齐**：
  - 进程启动第一时间在 `xz-app` 调用 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`，`gpu_backdrop.rs` 优先采用 `IDXGIOutput::GetDesc().DesktopCoordinates`，所有内置及插件桌面悬浮窗改用实时 `GetWindowRect` + `GetDpiForWindow`，根除高 DPI/多屏下悬浮窗背景采样错位问题。
- **三套零分支 D3D11 HLSL `ps_5_0` 光学引擎实时切换（`LiquidGlassEngine::{Glisse, Lens, Classic}`）**：
  - **`Glisse`（默认，移植自 `0kzh/glisse`）**：超椭圆 Squircle (`e=4`) 转角折射法线 + `0.30*min(w,h)`（上限 `36dp`）精确 Snell 边缘弯曲 + 12% 红蓝色散 + 实测 iOS 26.1 `.glassEffect()` `1.22dp` 对角边缘高光，同时外轮廓与 Direct2D 圆角零误差贴合；
  - **`Lens`（移植自 `ruiqichenbiec/design-systems/lens`）**：`bevel = min(min(b)*0.48, 19dp)` 凸透镜折射 + 中央微凸 `faceNormal` + IOR `1.45` 厚透镜偏移 + `edge^2.8` 边缘色散 + Fresnel 环境反射与内焦散光带；
  - **`Classic`**：保留原有经典 5 层琉璃液态玻璃管线；设置中心「材质与排版」提供实时下拉切换，全局同步灵动岛、全部悬浮窗、设置左栏与 Mac Dock。
- **macOS 原生桌面小组件与 `emilkowalski/skills` 微交互**：
  - 全量小组件采用 `22dp` macOS 连续圆角、悬停渐显静谧顶栏、临界阻尼弹簧（`damping ≈ 0.94–1.0`）、`scale(0.97)` 按压即时回弹、`0.94→1.0` 非零缩放浮现与双极性实时亮度自适应护眼文字；
  - 新增「时钟日历 (`builtin.clock_calendar`)」macOS 经典双栏小组件（左：模拟瑞士表盘/点击切大号数字时钟；右：当月极简月历 + 今日强调圆胶囊）；同步重塑提醒事项（无边框分割线清单）与音乐微件；灵动岛时钟模块彻底去除系统性能指标，专注纯粹时间与日期。
- **MyDockFinder 级纯 Rust `Mac 程序坞`（`builtin.mac_dock` / `packaging/bundle/plugins/mac-dock/`）**：
  - 独立 DirectComposition 底部悬浮 Dock，共享全局 Glisse/Lens 光学折射引擎；内置 60–240Hz 余弦抛物线悬停放大、应用启动弹性跳动、实时运行窗口追踪与底部指示点、悬浮气泡提示、拖拽排序、`WM_DROPFILES` 拖入固定、独立动态空/满废纸篓（右键清倒）、全屏/贴底自动隐藏，以及默认关闭、退出通过 RAII `TaskbarVisibilityGuard` 保证 100% 自动恢复的原生任务栏隐藏选项。

---

## 23. v6.1.0 实时区域折射防透壁纸、真实窗后亮度采样、macOS 26/27 小组件全家桶与设置预览画廊（Stitch Screens `f0995971e40c4e5fb37013485151f06c` & `c80ae34c6e144617b3203a7c6d8611f1`）

- **置顶悬浮窗绝不穿透显示壁纸（`gpu_backdrop.rs::RegionalCapture`）**：
  - 区分 `allow_wallpaper_fallback` 策略：桌面底层窗允许回退壁纸，而所有置顶窗（桌面歌词、Mac Dock、设置中心、主岛与用户开启置顶的小组件）在 DXGI `DuplicateOutput` 触及多进程会话上限或双显卡跨适配器不可用时，自动切换至带 `WDA_EXCLUDEFROMCAPTURE` 的轻量局部 `BitBlt` 区域实时纹理采集与 16 点指纹节流，100% 折射底层真实打开的软件窗口。
- **真实实屏亮度测量与深色背景防发白**：
  - 淘汰仅采样静态桌面壁纸亮度的旧逻辑，改由 16 点 GPU `CopySubresourceRegion`（64 字节超低开销）与 `RegionalCapture` 实时采样当前窗口背后真实屏幕像素亮度；收紧 `theme.rs::apply_adaptive_sidebar_legibility` 深色背景雾度校准，彻底根除浅壁纸 + 深色窗口场景下设置左栏异常发白问题；补齐全组件 `WM_DPICHANGED` 跨屏热迁移。
- **全套 7 款 macOS 26/27 液态玻璃旗舰小组件（`.stitch/designs/stitch-v610-macos27-widgets.png`）**：
  - 统一升级 `24dp` 连续液态玻璃圆角，新增纯 Rust 零 Key HTTPS `Open-Meteo` 天气与日照桥接（自动 IP 定位 + 手动城市 + 30 分钟缓存），落地 **天气预报（大卡 6 小时/5 日温差条 + 方形详情）**、**日出日落太阳弧线**、**设备电量（本机 + 2.4G/蓝牙外设）**、**世界时钟**、**紧凑四色系统胶囊**、**快捷控制方砖**与**照片精选相框**；同步升级时钟日历圆形日期微格与音乐微件方形封面模式。
- **设置中心 macOS Widget Gallery 双栏图标与直接实时预览画廊（`.stitch/designs/stitch-v610-settings-gallery.png`）**：
  - [widget_gallery.rs](crates/xz-settings/src/native_ui/widget_gallery.rs) 为全部 15 款内置悬浮窗与外部插件绘制专属定制几何矢量图标与高保真 Direct2D 直接实时微缩预览舞台，集成 4 类筛选胶囊、macOS 27 液态玻璃通透度连续滑块与原地向下平滑展开的内联精细配置抽屉。

---

## 24. 设置中心右栏 macOS Sequoia / Tahoe Apple HIG 视觉重塑（Stitch Screens `6479042d116e4ec0a65713580c9df7b2` & `6914426382e848d080683c09e2d82730`）

- **双层原则与居中可读列宽（`.stitch/designs/settings-apple-dark-appearance.png` & `.stitch/designs/settings-apple-light-island.png`）**：
  - 严格遵循 Apple HIG `liquid-glass.md`：左栏 `208px` 实时 GPU 磨砂/液态玻璃承担功能导航层，右侧工作区保持高锐度不透明纯实体三层阶梯（底板 `#14161B`/`#0F131C`/`#000000`/`#F3F4F7`/`#F1F5FB` → `12dp` 分组卡面 + 顶缘微高光 → 控件抬升），并引入居中可读最大列宽 `max 700dp`，解决 1920/2560px 宽屏下表单拉断问题；
  - 强调色全面对齐 Apple 语义蓝并按 WCAG AA（>= `4.5:1`）分层：`accent`（暗 `#0A84FF` / 亮 `#007AFF`）、`accent_fill`（暗 `#0974DF` / 亮 `#0071EC`，主按钮白字 >= `4.5:1`）、`link_blue`（暗 `#4DA3FF` / 亮 `#0062CE`）。
- **页头与流体交互**：
  - `dcomp.rs` 新增 `Font::PageTitle`（`21px Bold`）、`Font::Section`（`13px SemiBold`）与真实 DirectWrite `measure_text_width`、`soft_shadow_rounded`、`rounded_top_highlight`；
  - 页头静止无硬分割线，内容滚动滑入顶栏下方时柔和浮现发丝线；全页头空白区支持非阻塞拖拽；右侧胶囊滚动条悬停/拖动自动从 `4dp` 拓宽至 `7dp` 并支持 1:1 拖拽与点击轨道翻页；补齐按压瞬时反馈、下拉无穿透与全套桌面键盘导航（`Esc`、`Ctrl+1..6`、`PageUp/PageDown/Home/End`、下拉 `Up/Down/Enter`）。
- **Apple 原生质感控件与信息架构降噪**：
  - 新增 `Segmented Control` 凹槽白胶囊分段控件、带计数徽标的 `Disclosure Row` 渐进披露行与克制 Hero 摘要卡（外观实时微缩桌面预览卡 + 系统运行摘要卡）；重塑立体微影开关（按压微拉长）、同行右置滑块、自适应宽度双上下箭头 `⌃⌄` Pop-Up Button（弹窗启用 ClearType）及真实测宽 + `imm32` IME 候选框锚定的内联编辑器；长页拆匀为 3–5 项精致小卡并 100% 保留全部原有功能。

---

## 25. macOS 活动监视器双视图系统监控、设置中心流体弹簧与可开关超透凸镜玻璃（Stitch Screens `382bed69a8174cbb80f7090178961fcd` & `2bb9eec572044c709f74b5124573a5d7`）

- **灵动岛 macOS 活动监视器双视图（`.stitch/designs/sysmon-macos-overview-dark.png` & `.stitch/designs/sysmon-macos-processes-light.png`）**：
  - 顶栏集成 macOS Segmented Control 连续滑动药丸切换「**硬件概览**」与按需采样的「**进程排行**」双视图：
    - **硬件概览**：CPU / GPU 双面积曲线卡片（32 点 1Hz 同拍历史 + 实时睿频 + 整机真实 PDH Dedicated VRAM 占比，不再叠加双卡或误报进程内存）、macOS 绿/琥珀/红三段 **内存压力条（Memory Pressure）**、排除虚拟/回环网卡（Clash/Tailscale/WSL/Hyper-V）的真实净网速与磁盘 I/O 微型曲线、以及经 DirectWrite 真实测宽截断的无线外设电量行（中文长名永不穿透 `2.4G`/`BT` 胶囊）；
    - **进程排行**：仅在处于该视图且岛体展开时每 2 秒增量采集 CPU / 内存占用 Top 4 进程双栏排行与系统运行时间（`uptime`）摘要，折叠即 0 后台进程枚举开销；
  - 同步打磨紧凑胶囊槽位（`Battery`/`Network`/`DiskIo`）与主页窄态 `SystemRings` 2×2 卡片，切入系统监控即刻 `Condvar` 唤醒采集消除 3s 首帧盲区。
- **设置中心 Apple 流体弹簧全家桶与纯净右栏离屏缓存**：
  - 全量 Segmented Control 滑块药丸、方向感知切页入场位移、画廊卡片展开抽屉、滑块拖拽拇指微放大+光环+悬浮等宽数值微胶囊、状态横幅滑入/收起以及缩略图按压微缩全部接入物理弹簧，并统一受 `enable_liquid_motion`（Reduced Motion）控制；
  - 严格拆分 `right_dirty` 与 `backdrop_dirty`：左栏壁纸刷新、窗口平移拖动、左栏导航悬停与 `nav_pill_y` 动效绝不失效右栏离屏位图，同时 `dcomp.rs` 文本布局缓存扩至 `512` 槽半量淘汰、`glow_clip_geom` 扩至 `4` 槽防同帧互踢。
- **可开关「超透凸镜折射玻璃 (`AquaCapsule`)」实验模式**：
  - 在「外观与主题 → 光学质感与折射」新增独立开关（`personalization.ultra_clear_lens_glass`，默认关闭，关闭即无损恢复所选光学引擎）；
  - 开启后全局切换至 `CompositeAquaCapsule` HLSL 着色器：光学核心近乎零雾度全分辨率清透、宽厚球面凸透镜弧边强折射包裹（尤在左右半圆弧端）、零彩虹色散膜、深黑底自动叠柔和中性冷银灰透底、亮底晶莹纯透并配 ~1.05dp 锐利银白镜面细边。
