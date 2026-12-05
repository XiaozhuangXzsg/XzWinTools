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
