# Design System: XzIsland Native Liquid Glass (`docs/DESIGN.md`)

> 本文件由 `taste-design` + `impeccable`（Operate 模式）制定，作为 Stitch 设计稿、`crates/xz-render`（Direct2D/DirectComposition）与 `crates/xz-settings`（Iced 设置中心）的唯一视觉权威。

## 1. Visual Theme & Atmosphere
- **风格定位**：借鉴 `AsamiAkito/wisland` 的贴顶流体凹弧形态，融合 macOS / iOS 极简深曜液态玻璃精密感。
- **几何关键特征（严格对齐参考图）**：
  - 灵动岛不是漂浮在空中的矩形框，而是**从显示器物理顶边（`y = 0`）自然垂落并向左右平滑过渡的流体内凹结构**。
  - 左右上角采用 **三阶贝塞尔内凹耳翼（Inverted Concave Fillet）**，在 `y = 0` 处与屏幕顶边切线平齐；左右下角采用圆润外凸圆角（Hover 态约 `16px`，Expanded 态约 `24px`）。

---

## 2. 三态精确几何尺寸基准（逻辑像素 dp）

| 状态 | 默认宽度 × 高度 | 上凹耳翼半径 `r_ear` | 下圆角 `r_bottom` | 核心内容结构 |
| :--- | :--- | :--- | :--- | :--- |
| **Dormant（默认微刘海）** | `96 × 6` | `8` | `6` | 极简贴顶微条 + 极克制的 `2px` 播放/通知微光指示线 |
| **HoverPeek（悬停图 1）** | `356 × 38` | `14` | `18` | `24×24` 圆角封面 + 单行标题/艺术家 + 4 条动态波形 + 3 枚状态圆点 |
| **ExpandedPanel（点击图 2）** | `640 × 308` | `18` | `24` | 顶部图标栏（主页胶囊 + 4 功能图标 + 图钉/设置）+ 三栏主体（媒体 / 中央时钟 / `2×2` 快捷开关）+ 底部扩展插件条 |

---

## 3. Color Palette & Adaptive Luminance

### Dark Obsidian Glass（默认深曜玻璃）
- **Glass Base Fill**：`#141720`（不透明度可调，默认 `0.78`，配合 DirectComposition 背景模糊/磨砂混合）
- **Inner Card Well**：`#202533` at `0.62`（顶部胶囊选中态、`2×2` 快捷开关底板、设置页卡片）
- **Hairline Specular Border**：`rgba(255, 255, 255, 0.14)`（整体 `1px` 轮廓）+ 底部微弱内高光 `rgba(255, 255, 255, 0.08)`
- **Primary Ink**：`#F4F6FA`
- **Secondary Ink**：`#A1A9B8`
- **Muted Steel**：`#727B8E`

### Light Frost Mist（浅色雾白玻璃，可选）
- **Glass Base Fill**：`#F4F7FC` at `0.82`
- **Inner Card Well**：`#FFFFFF` at `0.68`
- **Hairline Border**：`rgba(15, 23, 42, 0.12)`
- **Primary Ink**：`#14171F`
- **Secondary Ink**：`#4B5565`

### Single Accent & Status Indicators
- **Ocean Blue Accent**：`#3B82F6`（高亮开关、进度条激活段、设置页当前栏与主按钮）
- **Status Dots（仅用于精简指示，克制使用）**：播放蓝 `#38BDF8`、通知绿 `#22C55E`、警示琥珀 `#F59E0B`

---

## 4. Typography（原生 Windows 字体栈，防中文豆腐块）
- **Primary UI & CJK**：`Microsoft YaHei UI`（DirectWrite & Iced 显式主加载，辅以 Segoe UI 英文对齐）
- **Numeric / Telemetry**：`Cascadia Mono` 回退 `Consolas`（所有时间 `0:46 / 3:18`、FPS、CPU%、内存、网速强制等宽对齐）
- **Explicitly Banned**：`Inter`、通用衬线体、纯黑 `#000000`、紫粉霓虹渐变、Emoji 表情符号。

---

## 5. Physics & Frame Rate Targets
- **Spring Constants**：宽度/高度/圆角联动弹簧 `stiffness = 380.0`, `damping = 30.0`（跟手且无多余过冲抖动）。
- **Frame Pacing**：动效期同步显示器原生刷新率（最高 `240Hz`）；静态展开降至 `24 FPS`；Dormant 静止态 **0 FPS 阻塞休眠**。
