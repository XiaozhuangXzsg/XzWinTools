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
