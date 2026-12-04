# XzIsland 产品规格说明书 (`docs/SPEC.md`)

## 1. 产品定位

**XzIsland** 是一款面向 Windows 10/11 的高审美、轻量化、插件化桌面增强软件：
- **核心中枢**：屏幕顶部中央的 **液态玻璃（Liquid Glass）灵动岛**。
- **多宿主延伸**：插件不仅驻留顶部灵动岛，还可按需以 **独立液态玻璃悬浮窗** 停留在桌面任意位置。
- **核心技术栈**：Tauri v2（Rust 后端 + Win32/WinRT 桥接）+ React 19 / TypeScript / Tailwind CSS v4 / Motion。

---

## 2. 已确认的 V1 核心行为与边界

### 2.1 顶部灵动岛几何与防打扰
- **双形态切换**：
  - `floating-pill`（默认）：悬浮液态玻璃胶囊，距屏幕上缘 `10px` 呼吸间隙，空闲极简微态可收拢。
  - `docked-notch`（可选）：紧贴屏幕上缘 `top: 0` 的伪刘海形态，底部圆角 `22px` + 顶部左右 SVG 反向凹弧耳翼。
- **零打扰原则**：
  - 点击灵动岛不抢占当前办公软件或游戏焦点（`WS_EX_NOACTIVATE`）。
  - 胶囊外空白透明区域完全鼠标穿透，不误触最大化浏览器顶部标签页。
  - 检测到全屏游戏或全屏视频时自动平滑退场隐身，退出全屏后恢复。
- **多屏策略**：默认仅在主显示器显示；设置支持切换为「跟随当前鼠标/活跃窗口所在显示器」。

### 2.2 多宿主渲染面（Multi-Surface）与独立悬浮窗
每个 L1 插件通过 `manifest.json` 声明支持以下一个或多个渲染面：
1. `islandCompact`：灵动岛收起态微视图（主岛统一做优先级仲裁：通知 > 手动展开 > 正在播放媒体 > 系统提醒 > 空闲微态）。
2. `islandExpanded`：灵动岛悬停/点击展开的交互控制面板。
3. `floatingWidget`：从灵动岛拆出或直接开启的**桌面独立液态玻璃悬浮窗**。
   - 每个独立悬浮窗实例拥有独立的坐标 `(x, y)`、尺寸 `(width, height)`、折叠状态与层级模式 `layerMode`。
   - **单窗层级切换**：
     - `desktop`（贴桌面层）：置于普通办公窗口之下，类似 macOS 桌面小组件，绝不遮挡工作内容。
     - `always-on-top`（始终置顶）：悬浮于普通窗口之上，适合实时歌词/网速/AI 快捷卡。

### 2.3 L1 沙箱插件体系与权限模型
- **V1 定位**：标准 Web/ESM 插件包（`manifest.json` + 前端视图 + 受控 `IslandSDK`），热扫描加载并注入统一 Design Token 与 `@xz-island/ui` 原语库。
- **V1 权限白名单（声明式授权）**：
  - `media.read` / `media.control`
  - `system.stats` / `audio.control`
  - `notifications.read`
  - `clipboard.read` / `clipboard.write`
  - `web.embed`
  - `storage.local`
- **V2 延后项（Non-Goals for V1）**：本地任意脚本/EXE Sidecar 桥接、系统任务栏替换、云端账号同步。

---

## 3. V1 四大标杆内置插件

| 插件 ID | 名称 | `islandCompact` | `islandExpanded` | `floatingWidget`（独立悬浮窗） |
| :--- | :--- | :--- | :--- | :--- |
| `com.xzisland.media` | 媒体灵动岛 | 迷你专辑封面 + 实时音轨波形 | 封面卡 + 歌名/歌手 + 进度条 + 切歌/播放 + 动态封面流光 | 桌面迷你玻璃音乐播放器 |
| `com.xzisland.system` | 系统状态与快捷控制 | 极简 CPU % + 下行网速微数字 | CPU/RAM/网速三联指标 + 音量滑块 + 静音/专注模式开关 | 桌面轻量系统状态与音量条 |
| `com.xzisland.notifications` | Windows 通知胶囊 | 新通知到来时平滑撑开 4 秒预览（悬停暂停倒计时） | 完整通知正文 + 标为已读 / 静音应用 / 清空队列 | 桌面实时通知历史流卡片 |
| `com.xzisland.quick-deck` | 快捷剪贴板 / 通用网页卡片 | 剪贴板/网页入口徽章与最近复制反馈 | 「剪贴板历史」与「网页卡片预设」双标签快速切换 | **核心桌面卡片**：独立剪贴板面板或可嵌入自定义 URL / 天气 / 番茄钟的通用网页小组件 |
