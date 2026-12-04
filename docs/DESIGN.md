# Design System: XzIsland Liquid Glass (`docs/DESIGN.md`)

> 本文件由 `taste-design` + `impeccable` 方法论生成，作为 Stitch MCP、Antigravity 前端实现与所有内置/第三方插件的唯一视觉权威。

## 1. Visual Theme & Atmosphere
- **风格定位**：macOS / iOS 极简液态玻璃（Liquid Glass），克制、通透、高精密桌面悬浮器具感。
- **氛围参数**：Density `5/10`（Daily App Balanced，信息密度克制留白）、Variance `4/10`（微不对称但结构对齐精准）、Motion `7/10`（物理弹簧流体形变）。
- **核心原则**：容器透明折射背景，文字高对比度清晰可辨，高光描边只做 1px 物理镜面边缘，杜绝廉价霓虹发光与 AI 模板套路。

---

## 2. Color Palette & Adaptive Luminance

界面根据当前桌面壁纸或系统主题自动在 **深色玻璃态（Obsidian Glass）** 与 **浅色雾白态（Frost Mist）** 之间平滑切换：

### Dark Wallpaper / Dark Mode（深色液态玻璃）
- **Obsidian Base**：`rgba(18, 20, 26, 0.64)`（配合 `backdrop-filter: blur(28px) saturate(180%)`）
- **Elevated Surface**：`rgba(26, 29, 38, 0.74)`（卡片内嵌槽位 / 控件底板）
- **Specular Top Highlight**：`rgba(255, 255, 255, 0.24)`（顶部 1px 物理高光内描边）
- **Hairline Border**：`rgba(255, 255, 255, 0.12)`
- **Primary Ink**：`#F4F6FA`（主标题、核心数字）
- **Secondary Ink**：`#A1A9B8`（副标题、歌手名、说明）
- **Muted Steel**：`#6E7687`（次要时间戳、单位）

### Light Wallpaper / Light Mode（浅色雾白玻璃）
- **Frost Mist Base**：`rgba(246, 248, 252, 0.72)`（配合 `backdrop-filter: blur(28px) saturate(175%)`）
- **Elevated Surface**：`rgba(255, 255, 255, 0.58)`
- **Specular Top Highlight**：`rgba(255, 255, 255, 0.85)`
- **Hairline Border**：`rgba(15, 23, 42, 0.10)`
- **Charcoal Ink**：`#14171F`（主文字）
- **Slate Secondary**：`#4B5565`（副文字）
- **Muted Slate**：`#7D8798`（辅助信息）

### Single Restrained Accent & Album Ambient Tint
- **Ocean Blue Accent**：`#3B82F6`（激活指示、焦点环、主开关；饱和度克制，禁止紫色/荧光渐变）
- **Dynamic Album Ambient Glow**：仅当媒体播放时提取封面主色，以低饱和度径向光晕（不透明度 `0.16–0.24`）漫射于玻璃内层，不可溢出成外发光霓虹。

---

## 3. Typography Rules
- **Display & UI Body**：`'Geist', 'SF Pro Display', 'Microsoft YaHei UI', system-ui, sans-serif` — 紧凑字距（`-0.015em`），依靠字重 `500/600` 与透明度区分层级，不靠超大字号吓人。
- **Monospace Telemetry**：`'JetBrains Mono', 'Cascadia Mono', monospace` — 强制 `font-variant-numeric: tabular-nums`，用于 CPU%、网速、进度时间、时钟，杜绝数字跳动闪烁。
- **Explicitly Banned**：`Inter`、通用衬线体（Times/Georgia）、纯黑 `#000000`。

---

## 4. Geometry & Component Stylings
- **Floating Pill（默认悬浮胶囊）**：`top: 10px`；空闲态 `132×30px`；紧凑态 `216×36px`；展开态 `384×168px`（随内容弹性自适应）；全圆角 `999px`（展开态 `28px`）。
- **Docked Notch（贴顶伪刘海）**：`top: 0`；顶部直角贴边，左右外接 `14×14px` SVG 反向凹弧耳翼，底部圆角 `22px`。
- **Floating Widget（独立桌面悬浮窗）**：圆角 `22px`，内边距 `14px`，1px 半透明高光描边；顶部预留极简拖拽把手区与「贴桌面层 / 始终置顶」微胶囊按钮（平时低存在感，悬停显形）。
- **Buttons**：零外发光；按压态 `scale(0.96)` 物理回弹；主按钮用 Ocean Blue 或反色半透填充，次按钮用 Hairline Ghost。

---

## 5. Motion & Interaction Physics
- **Island Morph Spring**：`{ type: "spring", stiffness: 420, damping: 32, mass: 0.85 }`
- **Toast Enter Spring**：`{ type: "spring", stiffness: 360, damping: 28, mass: 0.9 }`
- **Content Crossfade**：容器尺寸形变领先内容切换 `40ms` 淡入，防止文本在压缩空间内换行抖动。
- **Performance**：优先对 `transform`、`opacity` 与受控 Spring 布局动画做硬件加速。

---

## 6. Anti-Patterns（绝对禁止项）
- 禁止在 UI 中出现 Emoji 表情符号（全部使用 `lucide-react` 精简线性图标或专属矢量 SVG）。
- 禁止使用纯黑 `#000000` 或刺眼紫色/粉色双色渐变（AI Slop 禁用）。
- 禁止无意义“3 等分营销卡片”、“SYSTEM // 2026”之类假赛博标签、假指标占位。
- 禁止未做真实浏览器渲染核验即宣告视觉完成。
