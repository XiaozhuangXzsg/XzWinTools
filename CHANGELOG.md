# Changelog

本文档遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 与语义化版本规范，供用户查阅与 GitHub Actions 自动生成 Release 说明使用。

## [6.8.0] - 2026-12-24

### macOS 活动监视器双视图、Apple HIG 设置重塑与流体弹簧、超透凸镜玻璃、零卡顿拖动与底层全面省电治理 (Added, Changed & Fixed)
- **灵动岛 macOS 活动监视器双视图系统监控 & 真实硬件遥测（`xz-core::state`、`xz-bridges::system`、`pdh`、`xz-render::renderer`、`window`）**：
  - 全新 macOS 风格顶栏 Segmented Control 弹簧滑块切换「**硬件概览**」与按需采样的「**进程排行**」双视图：
    - **硬件概览**：CPU / GPU 双面积平滑历史曲线（32 点 1Hz 同拍采样）、实时动态睿频（`\Processor Information(_Total)\% Processor Performance`）、整机真实 PDH Dedicated VRAM 占比（按 LUID 关联 DXGI 主卡，不再叠加双卡或误报进程内存）、macOS 绿/琥珀/红三段 **内存压力条（Memory Pressure）**、过滤 Clash/Tailscale/WSL/Hyper-V/Loopback 的真实净网速与磁盘 I/O 微型曲线，以及经 DirectWrite 真实测宽截断的无线外设电量行（中文长名永不穿透 `2.4G`/`BT` 胶囊）；
    - **进程排行**：仅在处于该视图且岛体展开时每 2 秒增量采集 CPU / 内存占用 Top 4 进程双栏排行与系统运行时长（`uptime`）摘要，折叠即零后台枚举开销；
  - 切入系统监控立即通过 `Condvar` 唤醒工作线程消除 3s 首帧盲区；同步打磨胶囊紧凑态 `Battery`/`Network`/`DiskIo` 槽位与主页窄态 2×2 `SystemRings` 卡片。
- **设置中心 Apple HIG 视觉重塑、流体弹簧全家桶与纯净右栏缓存（`xz-settings::native_ui`、`window`）**：
  - 右侧工作区采用高锐度不透明三层阶梯、居中最大可读列宽（`max 700dp`）、WCAG AA 分层 Apple 语义蓝、动态滚动浮现发丝分割线、自适应宽胶囊滚动条及全套键盘导航；
  - 全面接入 Apple 物理流体弹簧（Segmented 连续滑动药丸、方向感知切页入场、画廊展开抽屉、滑块拖拽拇指微放大 + 光环 + 悬浮等宽数值微胶囊、状态横幅滑入/收起、缩略图按压微缩），统一受 `enable_liquid_motion`（减少动态效果）控制；
  - 严格拆分 `right_dirty` 与 `backdrop_dirty`，左栏壁纸刷新、窗口平移拖动、左栏悬停与 `nav_pill_y` 动效绝不失效右栏离屏位图缓存，失焦静止 CPU 占用趋近 `0%`。
- **可开关「超透凸镜折射玻璃 (`AquaCapsule`)」实验模式（`xz-core::config`、`xz-render::liquid_shader`、`xz-settings`）**：
  - 在「外观与主题 → 光学质感与折射」新增一键开关（`personalization.ultra_clear_lens_glass`，默认关闭，关闭即恢复原选光学引擎）；
  - 全新 `CompositeAquaCapsule` HLSL 着色器提供零雾度全分辨率清晰核心、宽厚球面凸透镜弧边强折射包裹、零彩虹色散膜、纯黑底零发白保护与 ~0.92dp 锐利银白镜面细边，全端实时联动灵动岛、桌面悬浮窗、Mac 程序坞与设置左栏。
- **桌面悬浮窗零卡顿拖动 & 灵动岛模块删除/添加动画（`xz-render::desktop_widgets`、`floating_widget`、`gpu_backdrop`、`renderer`、`window`）**：
  - **悬浮窗拖动丝滑度彻底优化**：消除拖动期每像素同步调用 `EnumDisplaySettingsW`、真正排空并合并高回报率鼠标 `WM_MOUSEMOVE`、将 `move_window_pos_only()` 与 GPU 折射绘制锁在同一帧原子提交、纯平移拖动启用 UI 离屏位图缓存 (`content_layer`) 跳过 D2D 重排，并降低拖动期冗余整屏纹理拷贝频率；
  - **灵动岛编辑模式增删动画**：长按编辑态删除刘海/胶囊微模块或展开态主页模块时，被删模块中心弹性微缩 + 上浮微旋淡出消散，邻居模块经 `SlotMotion` 弹簧平滑重排补位；重新添加模块同步弹性浮入。
- **媒体体验、歌词校准、统一数据目录与底层省电深度优化**：
  - **媒体与歌词升级**：新增歌词时间偏移微调与手动调节、媒体中枢歌词自动换行、随音乐律动的柔和无矩形光圈及光圈大小滑块（`fluid_glow_scale`）、优先显示 QQ 音乐等原生音乐源、Bilibili / YouTube 官方矢量图标、媒体悬浮窗标题与进度条防重叠及进度条可拖拽；天气预报地点切换支持平滑动画；
  - **统一持久化数据目录 & 安装包规范**：所有版本与副本统一读写 `%APPDATA%\XzIsland\`（自动无损迁移与升级格式，卸载向导默认保留用户数据并可选清理）；每版正式发版标配 Inno Setup 安装包（`.exe`）与绿色便携包（`.zip`）；
  - **独显底层深度省电与全量 Bug 清零**：修复偶发主岛后台消失、左侧 `MiniMedia` 音频模块偶发消失、GPU 动态帧率/休眠回收与显存治理；`dcomp.rs` 文本布局缓存扩至 512 槽半量淘汰、`glow_clip_geom` 扩至 4 槽；修复天气搜索非 ASCII 语言码 panic 并加 180ms 防抖；Mac Dock 隐藏态释放 WGC + 回收站移后台线程 + 唤出提速至 60ms；桌面歌词锁定配对拦截 `WM_MBUTTONUP` 且非透明动效遵循颜色预设；媒体波纹按真实 `dt` 推进且音频设备枚举异步化；相框读图加 24 MB 上限且空图清封面；浏览器字幕桥接瞬态容错 + 收紧 CORS 防隐私探测 + token 热轮换；通知进程检测改 `CreateToolhelp32Snapshot` + 电话通道改事件唤醒。

## [6.7.0] - 2026-12-20

### 灵动岛与桌面歌词 9+1 动效引擎、iOS 天气城市列表、规范网格比例与极速跟手拖动 (Added & Fixed)
- **灵动岛 & 桌面歌词 9+1 转场动效与逐字时间轴引擎（`xz-bridges::lyrics`、`xz-render::lyrics_fx`、`desktop_widgets_lyrics`、`renderer`、`xz-settings`）**：
  - 新增 **9+1 套歌词转场动效**：随机（覆盖全部 9 套转场）+ 模糊淡变、滑动、渐隐渐现、翻牌、打字机、粒子、墨水、雪花、樱花瓣，设置中心下拉框完整联动；
  - 接入网易云原生逐字 YRC（`&yv=1`）与增强型 LRC `<mm:ss.xx>` 逐字时间轴解析及偏移校准：有逐字时间轴时，模糊淡变/滑动/渐隐渐现呈现卡拉 OK 唱词进度，翻牌/打字机/粒子/墨水/雪花/樱花瓣按真实字词时间逐字播放；
  - 翻牌、打字机、墨水与粒子支持跟随专辑封面「流体环境辉光」动态取色，关闭辉光时自动切换克制灰阶；桌面歌词悬浮窗全面同步全部 9+1 特效并保留暂停/静止 0 FPS 事件休眠。
- **天气预报 iOS 风格城市列表编辑与极速城市搜索（`xz-bridges::weather`、`winhttp`、`xz-render::liuli_dialog`、`desktop_widgets*`）**：
  - 全新无边框液态玻璃「天气城市列表」面板：顶部提供 iOS 风格「编辑 / 完成」切换与内置防抖搜索框，列表置顶「我的位置（自动定位）」并展示全部已保存城市卡片（实时温度、天气描述、最高/最低温及多城缓存瞬显）；编辑态左侧滑出红色圆形 `−` 删除按钮、右侧支持按住三线把手 `≡` 直接上下拖拽重排及上下微调，自动保持当前选中城市一致；
  - 天气卡片（2×2 / 4×2 / 4×4）新增顶部城市列表按钮、右键「城市列表与编辑…」、底部 iOS 风格分页圆点与滚轮快速切城；
  - 彻底根治城市搜索卡顿：内置 `<1ms` 中国省市/重点县区与全球热门城市本地索引，`Open-Meteo` 与 `Nominatim` 改为双线程并行竞速 + `2.2s/3.5s` 短超时渐进推送，新增 10 分钟内存查询缓存、多城磁盘缓存 `weather_cities_cache.json`、240ms 输入防抖与 `PostMessageW` 零延迟 UI 唤醒。
- **精致紧凑 iOS 悬浮窗规范网格比例体系（`xz-core::config`、`xz-render::desktop_widgets`）**：
  - 确立 `U = 64dp / G = 16dp` 的 `1/2/3/4 × 1/2/3/4` 网格标准（`64 / 144 / 224 / 304 dp`），统一全部常规悬浮窗默认宽度为规范 2 格或 4 格，并通过 `size_schema_version = 1` 无损迁移旧脏尺寸；修复 `WidgetInstanceConfig::sanitize()` 360×220 截断，右键菜单新增精选尺寸比例、一键「恢复默认大小」与「悬浮窗设置…」直达。
- **悬浮窗拖动零滞后跟手与多窗并发死锁根治（`xz-render::desktop_widgets`、`gpu_backdrop`、`dcomp`、`widget_snap`、`floating_widget`）**：
  - **彻底修复悬浮窗打开后集体未响应的 AB-BA 死锁**：建立 `FrameRuntimeSnapshot` 帧级预采集与 `current_thread_holds_gpu_lock()` 锁序守卫，将 `runtime.lock()` 与 `GpuLock` 100% 解耦，杜绝 6+ 悬浮窗并发互锁；
  - **彻底修复悬浮窗拖动不跟手**：修复 `Event::Move` 重置 `last_step` 导致高回报率鼠标下弹簧停滞的 Bug；自由拖动及脱离对齐线严格 1:1 零延迟直跟鼠标；拆出零 GPU 锁纯平移 `move_window_pos_only()`（`SWP_NOSIZE | SWP_NOREDRAW`）；新增拖拽期 GPU 壁纸快速复用路径（跳过阻塞式 WGC 等待）并收紧磁吸阈值（10/6/18dp）。
- **光学细节与交互缺陷集中修复**：
  - **深色底层液态玻璃边框柔化**：全 4 套 HLSL 引擎接入基于底层真实亮度的 `darkRimScale`，纯黑/深色底层呈现克制暗玻璃微光细线；
  - **桌面歌词中键真穿透与一键解锁**：锁定态成对启用 `WS_EX_LAYERED | WS_EX_TRANSPARENT` + `HTTRANSPARENT` 实现左/右键与滚轮真穿透，切换 `WM_MBUTTONDOWN` 并加 220ms 防抖，实现中键单击锁/解；
  - **日出日落及进场右边框缺口修复**：窗口创建后即刻校准每显示器 DPI，限制进场缩放 `<= 1.0` 并内缩 `0.5px` 抗锯齿边界；
  - **主灵动岛交互打磨**：系统监控 CPU/GPU 行重构防截断；打开悬浮窗开关弹窗期间彻底隔离底层通知「点击打开对应软件」提示；窄刘海/胶囊长按编辑置顶删除减号并按下即关，一点即生效。

## [6.6.0] - 2026-12-17

### 全量深度体检与系统性修复（稳定 · 并发安全 · 渲染 · 交互 · 性能）(Fixed & Changed)
- **配置与共享存储并发安全、插件安全加固（`xz-core`、`xz-plugins`）**：
  - `xz-core::config` 新增跨进程排他文件锁 `lock_store_file`、`atomic_write_bytes` 与 `update_config` 原子读改写，损坏 `config.toml` 自动备份为 `config.toml.corrupt.bak`；`StagedStore::replace` 针对 Windows 共享锁冲突（`os error 5/32/33`）增加 5 次指数退避重试；所有 `sanitize` 改为检查 `!is_finite()` 防 `NaN`/`Infinity` 穿透；
  - 统一导出 5 项滑块范围常量（`HOVER_HEIGHT_RANGE`、`EXPANDED_HEIGHT_RANGE`、`COLLAPSE_DELAY_MS_RANGE`、`MAX_TRIGGER_SPEED_RANGE`、`MEDIA_BEAT_INTENSITY_RANGE`）消除前后端脱节；通知存储、配对窗口、天气缓存、勿扰/免打扰状态统一原子落盘；
  - `xz-core::ui_ast` 收紧插件 ID 分段校验防连续点穿越；`xz-plugins` 将 `mcp.transport` 收紧为 `"https"`/`"stdio"` 白名单、强制校验 `open_url` 公网 HTTPS，并给本地插件目录导入补齐 512 文件数与总容量上限。
- **Win32/WinRT 原生桥接防死锁与防阻塞（`xz-bridges`）**：
  - 剪贴板读取先关闭全局 `OpenClipboard` 锁再以 `SendMessageTimeoutW(100ms)` 查标题，彻底消除挂死窗口卡死全局剪贴板；共享剪贴板与共享通知改用跨进程文件锁增量合并写入，不再冲掉悬浮窗已读/删除状态；
  - Logitech HID++ 探测改用 `FILE_FLAG_OVERLAPPED` + `220ms` 超时 + `CancelIo`，并拆至防重入独立后台线程，彻底消除系统指标工作线程卡顿；CoreAudio RPC 移出 `runtime.lock()`，并修复 `--widgets-host` 下音频设备与频谱恒空的问题；
  - `wpn_db` 临时快照改 `SQLITE_OPEN_READWRITE` 正确恢复 `-wal`；`uia_notify` 接入 `IUIAutomation2` `400ms` 超时；`media` 给所有 WinRT 异步操作增加限时等待与超时取消并在连续 3 次失败后自动重连 SMTC；`dock` 改用 `SendMessageTimeoutW(50ms)`；`toast_suppressor` 排除 `tencent.qqmusic`；`relay_sms` 允许 TUN Fake-IP 并放宽流式超时至 45s；补齐单实例/父进程句柄释放与目录写共享兼容。
- **GPU / DirectComposition / HLSL / WGC 底层并发安全与 `widget_host` IPC（`xz-render`）**：
  - 新增专用单 MTA 线程 `WgcWallpaperActor` 独占全部共享 `WgcWallpaperSession` 与 `Direct3D11CaptureFrame` 生命周期，彻底消灭 STA `FileBox` 与 MTA 悬浮窗跨套间并发访问 WinRT 捕获对象；补齐 HDR 格式校验、staging 亮度 250ms 超时复位、切换设备重置与壁纸单调代际防 ABA；
  - `BlurTargets` 引入 `has_clean_blur_for_params` 严格校验原点/裁剪/容量，根治冻结态 resize 灰屏黑边；`Graphics` 补齐 `Drop` 与 `detach_composition_target()`、全 GPU/缓存清理纳入 `gpu_lock`、文字光晕复用单次 `CreateTextLayout`（降 3–6× 排版开销）；
  - 修复 `widget_host::find_host_hwnd` 必须传入 `HWND_MESSAGE` 才能发现隐藏消息窗的 P0 缺陷，并引入可原子重建的 `SharedGpuSlot` 支持全部悬浮窗与 Mac 程序坞 TDR 自动恢复；Mac 程序坞同步修复副屏底边误唤醒与超宽溢出。
- **主灵动岛、托盘弹窗与输入框修复（`xz-render::window`、`renderer`、`tray_popup`、`liuli_dialog`、`ime_input`）**：
  - 修复主页速记克隆、保留 `media.source_app`、悬停条点击字幕白名单、OTP 专注/全屏门控与统一去重键、Gemini 独立代际取消与结束贴底、主循环 `dirty` 帧率节流、TDR 3×150ms 退避恢复与高分 WaitableTimer 避免多余 `timeBeginPeriod(1)`；
  - 修复通知时间戳与系统监控电池重叠、AI 气泡按真实宽折行至 64 行并提升底色透明度防浅色反转、底部 Tooltip 上翻、`tray_popup::fit` 极窄屏 clamp 防 panic、弹窗 DPI 变化同步缩放及剪贴板 `GlobalSize` 越界防护。
- **24 个桌面悬浮窗、Smart Stack、磁吸对齐与插件窗修复（`xz-render::desktop_widgets*`、`widget_snap`、`floating_widget`）**：
  - 所有内置悬浮窗统一尊重各自的 `always_on_top`（开启置顶即走 `CompositedScreen` 实时穿透下层窗口，关闭回归桌面层）；
  - 顶边居中微药丸升级为「仅光标进入卡片顶边 28dp 且横向临近微药丸时浮现」，Smart Stack 取消底部遮挡子组件的「编辑堆叠」条并并入顶边微药丸第 3 钮（且单帧去重居中不双绘），补齐倒数日/剪贴板/便签/日历时钟微药丸与折叠态防溢出；
  - 修复世界时钟跨日时差公式（北京 vs 纽约 `-13h`）、媒体进度/音量条首次点击精确命中、跨屏拖拽松手工作区与 DPI 变更重锚、Smart Stack 内 `FileBox`/`AppLauncher`/`MiniMedia` 交互、AI/天气后台唤醒、照片页码越界、倒数日日期合法性校验、磁吸对齐排除 `Mac 程序坞` 及插件窗 TDR 3×150ms 退避。
- **设置中心缓存、后台异步化与交互修复（`xz-settings`）**：
  - 在 `NativeSettingsApp` 缓存 `widgets.toml`、`weather_cache`、`browser_cc`、配对倒计时、密钥状态与通知页 QR 矩阵，彻底消除 240Hz 每帧 24 次读盘与重复编解码；
  - 滑块拖动期仅改内存，在 `WM_LBUTTONUP` 或 150ms 防抖后统一落盘，且仅字体签名变化时重建 DirectWrite 字体；5 项滑块范围与 `xz-core` 单一事实来源对齐；
  - 将 Gemini 测试、中继测试、局域网测试短信、防火墙放行、IMAP 测试与本地插件导入 6 项耗时操作迁至后台线程；修复 `ToggleDesktopLyrics` 联动悬浮窗、下拉框悬停高亮、补齐开关弹簧键、动态帧率文案、渲染帧率节流、RAII 先释放 `Graphics` 再销毁 `HWND`，以及内联编辑器移除 `Ctrl+A` 清空与抽屉裁剪保护。
- **体验打磨、光学质感与跨屏/字幕深度修复（Added & Fixed）**：
  - **桌面悬浮窗默认贴底桌面层**：将新建悬浮窗 `always_on_top` 默认改为 `false`（仅桌面歌词默认置顶），并新增 `WidgetStore.layer_schema_version = 1` 一次性无损迁移，让全部桌面悬浮窗默认位于所有应用窗口最底层、壁纸上层；
  - **设置窗口跨不同缩放比屏幕拖动修复**：`WM_DPICHANGED` 前置同步 `WIN_METRICS` 并以 `IN_DPI_RESIZE` 守卫配合 `compute_dpi_change_rect` 保持逻辑尺寸守恒，渲染前实时对齐客户端物理尺寸与 DPI，彻底消除跨屏拖动后的透明空白区与往返尺寸漂移；
  - **液态玻璃深黑防发白 & 一级不透明度/折射度滑块**：移除 `CompositeCrystal` 暗部白雾、全 5 套光学引擎统一接入 `applyLiquidTint` 逐像素暗部保护并清理 4 处调用侧残余白膜；新增 `liquid_glass_opacity`（`0%–85%`，默认 `12%`）与 `glass_refraction`（`0%–100%`，默认 `75%`）一级直显实时滑块并全端打通；
  - **4×4 × 2×2 实时 RGB 色度防撞色文字与图标引擎**：采样间隔提速至静态 `85ms` / 拖拽 `40ms` 并输出三通道 `rgb_grid`，线性合成玻璃自身底膜后按 WCAG 2.2 相对亮度对比度与 Redmean 感知色差消解浅黄/天蓝/浅粉底误出白字与同色相撞色，升级 7-tap 精细光学轮廓并全端覆盖主岛、24 悬浮窗、插件窗、矢量图标及设置中心左栏；
  - **系统监控 CPU 恒 100% 修复（`xz-bridges::system`）**：Windows 端改用原生 `kernel32::GetSystemTimes` 差值采样替代 `sysinfo` 连续刷新导致的 PDH 除零回退（`100.0 - 0.0`），彻底恢复真实 CPU 占用率波动；
  - **贴顶左右凹弧耳翼填满（`xz-render::dcomp`、`renderer`）**：`glass_layered` 改用 `ID2D1PathGeometry::GetBounds` 精确计算含耳翼的 D2D 图层裁剪边界，修复琉璃磨砂、暗夜纯黑毛玻璃、贴顶微刘海及液态玻璃 CPU 回退路径左右上角耳翼漏空，并同步外扩 GPU 区域采集框；
  - **浏览器伴侣扩展 `v2.2.0`（`packaging/browser-companion/`）**：`timeline.js` + `content.js` 提前至 `document_start`，`page_hook.js` 新增内存缓存回放（`SYNC_CACHE`）、全 `responseType` XHR 兼容及基于 `PerformanceResourceTiming` 携带有效 `pot` 签名的 4 级恢复链，`content.js` 防止 SPA 切视频误清时间轴并在切标签页与窗口失焦时稳定持续同步 YouTube / Bilibili 双语字幕。

## [6.5.15] - 2026-12-17

### 按 Apple HIG 重塑媒体悬浮窗与全悬浮窗通用交互底座 (Added & Changed)
- **媒体悬浮窗三形态全面重塑（`xz-render::desktop_widgets_media`）**：
  - 统一同心圆角几何（外卡 `24dp` - 内边距 `14dp` = `10dp`、`4×4` 封面 `12dp`）与合规控件热区（工具钮 `>= 26dp`、主播放键 `34~44dp`）；
  - `2×2`（`196×196dp`）释放右上角冲突、保留唯一 `28×28dp` 音频路由纯矢量按钮与封面下侧极细 3 柱频谱；`4×2`（`372×116dp`）去除右上拥挤字符按钮、最多保留 2 枚 `26×26dp` 矢量按钮并扩展宽进度条与等宽实时预览时间戳；`4×4`（`356×336dp`）新增底部原位纤细音量滑条（含静音矢量钮、可拖拽滑轨与等宽百分比）；
  - 全形态支持**双击空白区循环切换 `2×2 ↔ 4×2 ↔ 4×4`**、**按住进度条连续拖拽（Scrub）+ 悬停光学圆点与目标时间气泡**、**滚轮原位半透明液态玻璃音量 HUD 胶囊**（取代旧底部黑底 toast）、以及优雅无媒体空闲引导态；音频输出抽屉全面矢量图标化。
- **全悬浮窗通用 HIG 底座升级（`xz-render::desktop_widgets`、`desktop_widgets_macos`、`panel_icons`）**：
  - 新增 9 枚 `1.55dp` 圆角笔触纯矢量图标（`Lock`、`Moon`、`Sun`、`Reset`、`AudioRoute`、`SwapSource`、`MusicNote`、`CollapsePill`、`VolumeMuted`），彻底消灭悬浮窗中的 `"L"`、`☾`、`⤢`、`⇄`、`↻` 生硬字符；
  - 将全员通用的右上角悬停折叠/换主题控件重构为**顶边居中极简玻璃微药丸**（单个按钮热区 `30×24dp` 达标且与所有组件右上业务按钮零重叠）；
  - 新增全悬浮窗统一的按钮独立按下态（`pressed_hit` 背景深化 + `0.92x` 图标微缩反馈）与自适应宽度轻透玻璃 Tooltip 胶囊，覆盖媒体、快捷控制、通知中心与专注计时全核心控件。
- **高频组件高优 HIG 缺陷修复（`desktop_widgets_macos`、`desktop_widgets_notifications`、`desktop_widgets_extras`）**：
  - **快捷控制**：全换纯矢量图标，亮度瓦片支持悬停滚轮直接 `±10%` 调光、单击智能循环档位并实时显示当前亮度百分比；
  - **通知中心**：移除悬停时「清空」按钮向左瞬移 `48dp` 的布局跳动，放大至 `h=24dp` 固定右上角，空态补齐柔和矢量图标锚点；
  - **专注计时**：底部 `5m/15m/25m/45m` 预设与重置按钮统一增高至 `26dp`，重置钮改用纯矢量 `Icon::Reset`。

## [6.5.14] - 2026-12-16

### 新增「Crystal · 水晶透镜」液态玻璃引擎 & 无蓝线隐形弹性粘滞对齐 (Added & Changed)
- **新增第 5 套液态玻璃光学引擎 `Crystal`（`Crystal · 水晶透镜（高透折射）`）**：
  - `xz-render::liquid_shader` 扩展合成 Pass 直连全分辨率背景源（`t1`/`t2`）与半分辨率柔光源（`t0`），彻底避免 2×2 降采样导致背后文字发糊；
  - 完整建模厚水滴球冠凸透镜曲边折射（中心 1:1 极清透零畸变、圆弧与上下边缘强弯曲包裹）、边缘清晰 RGB 棱镜色散、纯黑背景自适应轻盈水晶微银透亮膜，以及双层抛光亮白水晶高光外环；
  - `xz-core::config` 设为新默认并一次性迁移旧 `Liquid`/`Glisse` 配置至 `Crystal`，设置中心下拉菜单同步提供 `Crystal / Liquid / Glisse / Lens / Classic` 5 套实时切换，新增 WARP GPU 像素断言测试。
- **悬浮窗升级「无蓝线 · 隐形弹性粘滞对齐」（`widget_snap.rs`、`desktop_widgets.rs`、`floating_widget/native.rs`）**：
  - 彻底移除蓝色对齐引导线全屏窗口（`SnapGuideOverlay`），零蓝线遮挡与零额外分层窗口开销；
  - 新增双轴滞回粘滞状态机 `MagneticSnapState`：靠近兄弟悬浮窗或屏幕边缘/中线 `12dp`（屏幕外边 `14dp`）内由高刚度物理弹簧弹性吸合；继续拉动产生 `0.22x` 橡皮筋粘滞阻力微移；拉动超过 `22dp` 识别限度立即脱锁并平滑追上鼠标；
  - 松手时仅对仍处于吸合态的轴弹性精准落位，超出识别限度松手严格保留鼠标释放像素（取消旧版 16dp 隐藏网格强拉）。

## [6.5.13] - 2026-12-15

### 媒体悬浮窗通透一致性修复 & 根治多悬浮窗拖动/交互全员闪烁 (Fixed)
- **修复媒体悬浮窗内部局部矩形无液态玻璃效果（`xz-render::desktop_widgets_media` & `dcomp`）**：
  - 移除 `draw_media_large_4x4` 歌词/频谱中区 `stage` 的灰白实底矩形填充，使中间区域与整卡液态玻璃完全一体；
  - 移除 `draw_mini_media` 中未做 24dp 圆角裁剪的高浓度 `media_contour_glow` 全卡染色雾膜，消除画面发蒙与四角矩形外溢；
  - 新增 `Graphics::album_clean`，媒体悬浮窗 2×2 / 4×2 / 4×4 三种形态统一去除封面四周 52dp 无裁剪 `ambient` 光斑与多余灰底，保留纯净圆角封面与全卡统一液态玻璃质感。
- **彻底根治拖动或操作任意悬浮窗引发全员悬浮窗异常闪烁（`xz-render::dcomp`、`desktop_widgets`、`mac_dock`）**：
  - `SharedGpuCore::new()` 显式以 `D2D1_THREADING_MODE_MULTI_THREADED` 创建共享 `ID2D1Device`（修复此前传入 `None` 退化为单线程 `ID2D1Device` 导致 `--widgets-host` 多线程并发踩踏内部状态的问题）；
  - 新增拥有型 RAII 原子帧锁 `GpuFrameGuard`（`Graphics::lock_gpu_frame()`）与锁外壁纸预解码（`prepare_gpu_wallpaper()`），在桌面悬浮窗与 Mac 程序坞中把整帧 `render_gpu_liquid_glass → begin_over_gpu/begin → D2D → present()` 纳入同一原子临界区，杜绝共享 `ID3D11DeviceContext` 管线状态跨线程互相覆盖，并补齐封面渐变画刷创建加锁；
  - 桌面悬浮窗点击/拖动按压微弹改由硬件 DirectComposition 变换 `set_visual_presence_offset` 直接合成，彻底消除 `begin_content_layer` 每帧 3 次离屏靶面切换；
  - 移除 `Graphics::resize()` 在空 backbuffer 上提前触发的 `Commit()`，并在共享 GPU 模式下禁止单个空闲悬浮窗对共享设备执行 `dxgi3.Trim()` 干扰活跃兄弟窗口；新增 4 线程并发 `SharedGpuCore` 帧渲染回归测试。

## [6.5.12] - 2026-12-15

### 彻底修复天气国内区县搜索、新增多天气预报平台切换 & 天气悬浮窗双击切换形态 (Added & Fixed)
- **双引擎地理编码彻底修复国内区县/乡镇搜索无返回（`xz-bridges::weather` & `winhttp`）**：
  - `winhttp.rs` 新增 `get_public_https_with_headers`（保留既有公网 IP 防护并携带合规 `User-Agent` 与 `Accept: application/json`）；
  - `search_weather_locations` 与 `resolve_location` 升级为 **OpenStreetMap Nominatim + Open-Meteo 合并去重双引擎**，内置中文省/市/区/县层级后缀回退解析与「榆中县 · 兰州市 · 甘肃省」规范展示，彻底解决搜「榆中县」「甘肃省兰州市榆中县」等国内区县无返回的问题；
  - 城市搜索弹窗（`liuli_dialog.rs`）同步升级区县搜索提示与空态指引。
- **支持自由切换多天气预报平台（零 API Key + 自动故障切换）**：
  - `xz-core::config` 新增向下兼容 `WeatherProvider` 枚举：**自动择优（国内优先 CMA）**、**中国气象局 CMA**（GRAPES 数值预报）、**Open-Meteo 国际综合**、**挪威气象局 MET Norway (Yr.no)** 与 **Wttr.in**；任一平台异常自动无感切换备选源，缓存键与平台绑定杜绝旧源串台；
  - 天气悬浮窗右键菜单新增「天气预报平台」即时切换组，卡片同步展示当前来源平台；设置中心「桌面悬浮窗」页同步提供全局默认天气平台下拉框。
- **天气预报悬浮窗支持双击循环切换 3 种 macOS 形态（`desktop_widgets.rs` & `desktop_widgets_macos.rs`）**：
  - 双击天气悬浮窗主体或标题区任意非按钮区域，平滑循环切换 **4×4 5 日预报大卡（332×296）** → **4×2 横向逐小时中卡（332×152）** → **2×2 方形详情小卡（184×184）**（在智能堆叠窗内双击同样原地切形态且不破坏堆叠外框），右键菜单同步提供 3 形态直接勾选。

## [6.5.11] - 2026-12-14

### 液态玻璃鼠标大光圈清理 & 灵动岛消息平滑弹性滚轮翻阅 (Changed & Fixed)
- **消除液态玻璃下灵动岛与悬浮窗的鼠标大圆白光圈（`xz-render::liquid_shader` & `dcomp`）**：
  - 彻底移除 `CompositeLiquid`（`44dp`）、`CompositeGlisse`（`32dp`）、`CompositeLens`（`140dp`）及 CPU 降级 `glass_layered`（`128×96dp`）铺在玻璃内部的大面积圆形白斑，仅保留真实苹果液态玻璃的边棱高光角度随动与严格限定在 `<= 1.55dp..3.6dp` 边棱唇边的贴边微光（玻璃内部严格零光圈污染）；补充 WARP GPU 纯黑中心无光圈断言。
- **灵动岛通知消息升级像素级弹簧平滑弹性滚轮翻阅（`xz-render::renderer` & `window`）**：
  - 淘汰每 4 条离散整页跳转与底部「上一页/下一页」分页按钮，接入高刷物理弹簧 `notifications_scroll`（`step_tuned(dt, 235.0, 0.78)`）；
  - 滚轮同时支持普通机械滚轮与 Precision Touchpad 细腻增量、滑行惯性动量、触顶/触底渐近橡皮筋越界拉伸与柔和回弹（`rubber_band_scroll`，最大 `22dp` 弹性行程）、列表上下边缘柔和渐变淡出（`with_vertical_fade_clip`）与随弹压缩的右侧细滚动条。

## [6.5.10] - 2026-12-14

### 灵动岛与全部 24 个桌面悬浮窗升级「4×4 空间分区局部亮度自适应护字引擎」(Added & Fixed)
- **零额外 GPU 开销的 `4×4` 空间亮度场（`xz-render::gpu_backdrop`）**：
  - 直接复用 DXGI 实时 GPU 读回与 RegionalCapture 已有的 16 点 BGRA 采样，经 `BackdropSample` 与 `GpuLiquidFeedback` 透传行主序 `luma_grid: [f32; 16]`（同步支持静态壁纸 4×4 缩略图回退与休眠唤醒瞬时对齐）。
- **逐元素空间光学反色 + 跨界 5 点柔径向光晕 + 实体控件自动避让（`xz-render::dcomp` & `panel_icons`）**：
  - 在 `dcomp::Graphics` 渲染漏斗层自动按每个文字/图标正下方经过 `GetTransform` 映射的实时局部亮度（`LocalLuma { mean, min, max }`）智能决断：
    - 落在高亮浅色区域（如壁纸白发/白色网页）→ 自动切换高对比深炭墨 `#0F172A` / `#1E293B` + 轻柔白微晕；
    - 落在纯黑/暗紫区域 → 保持冰白 `#F8FAFC` / `#DCE4F0` + 轻柔暗影；
    - 横跨黑→白高对比边界（如长歌名）→ 保持整行字色统一防割裂，同时自动开启电影级 5 点软径向光学光晕，零黑框、亮暗两端皆锐利；
    - 亮彩色语义/强调字在浅底自动压深明度保色相清晰；
  - `fill_rect` / `rounded` / `fill_circle` 自动记录当帧 `alpha >= 0.65` 的实心控件遮挡栈，确保日历当日蓝球、选中红球、深色提示气泡与实心主按钮内的白字绝不受背后浅色壁纸误导翻黑。
- **全量接入灵动岛、24 个桌面悬浮窗与插件悬浮窗（`renderer.rs` / `desktop_widgets.rs` / `floating_widget`）**：
  - 一次性覆盖灵动岛全部 7 个标签页、悬停胶囊与全部 24 个桌面悬浮窗（含所有原裸 `.text()` 调用与单色图标）；
  - 修复桌面悬浮窗 `adaptive_luma_light` 滞后 1 帧更新问题，并同步校准 `LiquidGlassLight` 桌面悬浮窗线性空间白底膜上限，消除亮主题悬浮窗在暗壁纸上的发白雾化。

## [6.5.9] - 2026-12-14

### 彻底修复桌面呼出液态玻璃灵动岛瞬间变灰白雾化（图 1 → 图 2）(Fixed)
- **消除浅色自适应在线性光空间的 33% 灰白雾膜伽马放大（`xz-render::renderer`）**：
  - 由于 HLSL `CompositeLiquid` / `Glisse` / `Lens` / `Classic` 在线性光空间执行 `lerp(body, linearize(tint.rgb), tint.a)` 后再经 `encodeSrgb` 输出，原浅色模式线性白底膜 `0.04..0.095`（及 `0.035` 硬钳位下限）叠加在纯黑壁纸上会被伽马放大为 `RGB(84, 85, 88)`（等效 33% 不透明灰白雾膜）；现将浅色自适应与显式 `Light` 液态玻璃底膜按线性空间重新校准至 `0.005..0.011`（sRGB 仅 ~6%–8% 水晶微泽），纯黑与深色区域在任何模式下都保持通透深邃。
- **混合高对比壁纸下三分位亮度防误翻（`xz-render::gpu_backdrop` & `renderer`）**：
  - 将 DXGI GPU 读回与 RegionalCapture 的 4×4（16 点）采样统一升级为 `effective_grid_luma = 0.50 * mean + 0.50 * p35`（结合均值与第 6 暗采样点），并配合 `0.56 / 0.45` 滞回阈值：左黑+中亮+右暗紫等高对比混合桌面壁纸不再被局部亮发色误判为整片浅色背景而强翻黑字，同时白色网页、浅色资源管理器与整片浅色壁纸仍秒切深岩墨黑字。
- **休眠唤醒零延迟与亮部发丝白字锐利化（`xz-render::gpu_backdrop` / `window` / `dcomp`）**：
  - `GpuBackdrop::release_live()` 同步清空 `luminance` 平滑缓存、`window.rs` 休眠重置 `island_liquid_luma_ready`、DXGI 首帧无壁纸时不再回退 `0.5`，根除呼出前 200ms 正常、随后突兀变色的跳变；
  - 暗底白字 `text_crisp` / `text_right_crisp` / `text_scaled_crisp` 升级为紧贴双向柔和暗光晕，让落在高亮动漫发丝上的歌名与日期无需任何灰膜即可清晰锐利。

## [6.5.8] - 2026-12-14

### YouTube / Bilibili 浏览器最小化与后台切标签页持续字幕同步 (Added & Fixed)
- **浏览器伴侣扩展升级至 `v2.1.0`（`packaging/browser-companion/`，零新增扩展权限）**：
  - 新增 MV3 主世界轻量拦截器 `page_hook.js`（`world: "MAIN"`, `run_at: "document_start"`）：无侵入克隆拦截 YouTube `/api/timedtext`（`json3` / `srv3` XML / `vtt`，按 `tlang` 自动区分原文与翻译双语轨）与 Bilibili `aisubtitle.hdslb.com` / `bfs/subtitle` / `x/player/wbi/v2` 字幕轨，并支持对扩展重载前已打开页面主动补拉当前字幕轨；
  - 新增纯函数时间轴解析与 $O(\log n)$ 二分查表模块 `timeline.js`；
  - 升级 `content.js`：监听 `<video>` 音频播放管线的 `timeupdate` / `play` / `pause` / `seeked` / `ended` 与 `visibilitychange` 事件——一旦浏览器最小化或切换到其他标签页（`document.hidden === true`），**无条件忽略已僵死的网页 DOM 字幕节点**，直接按实时 `video.currentTime` 从本地时间轴查表推送主/副双语字幕，彻底根治“卡死在上一句”问题；对确无时间轴的页面增加 `6s` 僵死 DOM 熔断清空保护；
  - 升级 `background.js` 与 `popup.js`：透传 `mode: "timeline"` 状态并在扩展弹窗实时展示「后台时间轴已就绪（句数 · 双语）」。
- **Rust 原生桥接与灵动岛/歌词窗后台容错加固（`xz-bridges::browser_cc` & `xz-render`）**：
  - `parse_cc_payload` 向下兼容 `mode: "timeline"` 并识别为高优先级 `extension_timeline` 通道；灵动岛新增「后台时间轴 / Timeline」渠道标识；
  - 将后台容错窗口与渲染新鲜度对齐至 `8s` / `8.5s`，吸收 Chromium 后台节流抖动，防止长台词闪断。

## [6.5.7] - 2026-12-14

### 修复桌面呼出液态玻璃灵动岛退化为“类似琉璃磨砂”样式 (Fixed)
- **消除休眠唤醒瞬间从纯灰块淡入的磨砂化退化（`gpu_backdrop.rs` & `liquid_shader.rs`）**：
  - 置顶窗口（灵动岛、设置中心左栏、程序坞、置顶歌词，无壁纸底图 `allow_wallpaper_fallback == false`）在 DXGI 实时采集就绪时直接锁定 `fade = 1.0`，不再在休眠 `trim_gpu_memory()` 后从 `0.0` 缓慢淡入；
  - HLSL `backdrop()` 同步加固物理兜底：当存在实时纹理（`sources.y > 0.5`）且无壁纸纹理（`sources.x < 0.5`）时直接输出实时桌面，彻底杜绝混入 `lighting.z` 纯灰板。
- **收敛浅底自适应线性白雾并拉开液态玻璃与琉璃磨砂的清晰材质区分（`renderer.rs` & `liquid_shader.rs`）**：
  - 保留浅底深岩墨文字/图标（`#0F172A` / `#1E293B`）与柔和对比微光晕的高可读性，同时将浅底自适应传给 HLSL 线性光空间的底膜透明度从 `0.13..0.27` 收敛至清透量级 `0.04..0.095`（暗底收敛至 `0.055..0.135`），避免线性白膜经 sRGB 编码后把浅色壁纸暗部抬白为 50% 乳灰琉璃雾；
  - 优化 `Liquid` 光学引擎模糊映射曲线（默认 `14..18 px` 对应 `blur_sigma ≈ 0.85..1.27`），呈现通透锐利的 `shuding` 风格液态玻璃质感。
- **消除 `Dormant` 唤醒首帧误拉 CPU 琉璃磨砂线程（`window.rs`）**：
  - 将 `gpu_liquid_active` 改为显式错误标记 `gpu_liquid_failed`，避免灵动岛在休眠态清零标记导致下次桌面呼出首帧短暂拉起旧 CPU 盒子模糊管线。

## [6.5.6] - 2026-12-14

### 灵动岛浅色底层零滞后自适应护字 & 新增「Liquid · 边缘膨胀高透」HLSL 光学引擎 (Added & Fixed)
- **灵动岛液态玻璃实时自适应反色护字（`xz-render::window` / `renderer` / `dcomp` / `panel_icons`）**：
  - 解除「外观设为深色」时对液态玻璃灵动岛底层亮度检测的锁死，并摆脱旧 `LuminanceTracker` 的 `300ms` 休眠重置与 `3s` 连续切换死等限制；
  - 在 `renderer::draw` 中落地与设置中心左栏同源的**同帧零滞后亮度回写**：依据 `gpu_backdrop` 实时 4×4 采样亮度与 EMA 滞回极性（`> 0.54` 切深墨字 / `< 0.43` 切冰白字），亮底瞬间切换为深岩墨文字/图标（`#0F172A` / `#1E293B`）+ 清透浅雾底膜，暗底切换为冰白文字/图标 + 暗雾底膜，并复用模糊缓存同帧刷新玻璃底膜（`dt = 0.0`）；
  - 新增 `text_right_crisp`、`symbol_crisp`、`playback_icon_crisp` 并强化 `text_crisp` 柔和对比微光晕，使顶部导航标签、工具按钮、媒体播放控制、时钟与快捷速记在高对比浅色动漫壁纸与纯白网页上均清晰锐利、绝不融底。
- **新增默认「Liquid · 边缘膨胀高透」HLSL 光学引擎（参考掘金 7514618352829448244：`shuding/liquid-glass` + `rdev/liquid-glass-react`）**：
  - `xz-render::liquid_shader` 新增 `CompositeLiquid` 原生 D3D11 HLSL 管线（完整兼容圆角卡片与顶边凹弧耳翼灵动岛）：采用 `shuding/liquid-glass` 双 `smoothStep` 局部边缘液态膨胀折射与 **100% 零畸变高清中心**、柔和光学对比提鲜与底部内阴影立体厚度，并结合 `rdev/liquid-glass-react` 边缘遮罩 RGB 三通道色散、双层 `Screen + Overlay` 指针随动斜角高光描边与 `overLight` 亮底折射细边保护；
  - 将亮底折射细边清晰化反哺升级至 `Glisse` 与 `Lens` 引擎；统一 `resolve_liquid_optics` 将「琉璃模糊强度（可低至近似无模糊高透）」与「液态玻璃折射与高光」滑块真实贯通至灵动岛、桌面悬浮窗、程序坞与设置中心；
  - `xz-core::config` 将 `LiquidGlassEngine::Liquid` 设为默认并附带一次性旧 `glisse -> liquid` 平滑迁移（之后用户在设置中心自由切换 `Liquid / Glisse / Lens / Classic` 均永久保留）。

## [6.5.5] - 2026-12-13

### 通知中心零冻屏、零多开原生托盘唤醒微信 4.x 与托盘应用 (Fixed)
- **彻底解决从通知中心/灵动岛打开微信 4.x（Qt 5.15）与 QQ 等托盘应用卡死、需点任务栏图标才恢复的问题（`xz-bridges::app_launcher`）**：
  - 新增 `app_launcher/tray_activate.rs`：借助 `windows 0.58` 内置 `Win32_UI_Accessibility`（零新外部 crate），对处于系统托盘隐藏态（`WS_VISIBLE == 0`）的应用通过 Windows Shell 官方 UI Automation（`IUIAutomationInvokePattern::Invoke()`）直接触发任务栏 `NotifyItemIcon`（支持 Level 1 可见托盘区零闪烁直达 + Level 2 `^` 折叠溢出面板自动展开唤醒与未命中自动收起，并复用 `match_app` 优先级杜绝“微信/企业微信”“QQ/QQ音乐”串台）；
  - 由 `explorer.exe` 合法派发原生托盘点击回调并解锁 Windows 前台焦点，使微信 4.x / QQNT 在自身主线程内完整映射 Qt/Electron 渲染与输入管线，彻底消除外部强行 `ShowWindow` 造成的界面冻屏；同时严守“进程已在运行绝不重开 `.exe`”红线，彻底杜绝打开第二个未登录微信；
  - 仅在托盘隐藏态触发托盘点击（避免对已可见窗口误触发反向隐藏），并为 `activate_visible_window` 新增无跨进程钩子的瞬态置顶抬升（`HWND_TOPMOST -> HWND_NOTOPMOST`），解决 `WS_EX_NOACTIVATE` 通知中心/灵动岛唤醒已可见窗口被浏览器压在底层的问题。

## [6.5.4] - 2026-12-13

### 纯净桌面壁纸 WGC 通道 & 悬浮窗全主题实时拖拽透景 (Fixed)
- **从物理根源彻底消除贴附桌面悬浮窗吸入上层窗口画面（无黄框 WGC `Progman`/`WorkerW` 纯壁纸捕获）**：
  - `xz-render::gpu_backdrop` 新增进程级共享 `SharedWallpaperCapture` 与 `BackdropSourceMode::{CompositedScreen, DesktopWallpaperOnly}`，利用 `windows 0.58` 内置 Windows Graphics Capture（`IGraphicsCaptureItemInterop::CreateForWindow(Progman/WorkerW)` + `SetIsCursorCaptureEnabled(false)` + 强校验 `SetIsBorderRequired(false)`）直接从 DWM 独立采集覆盖全多屏虚拟桌面的纯净壁纸 GPU 纹理（零新外部 crate、零黄色边框、跨多屏接缝拖拽无需重建会话）；
  - 浏览器、微信、设置中心、开始菜单、右键菜单、最小化动画与兄弟悬浮窗在 DWM 源纹理阶段即物理隔离，半遮挡与滑过时可见区域依然 60 FPS 实时折射纯净动态/静态壁纸。
- **彻底修复桌面悬浮窗拖拽移动时背景冻结/无法实时透景，统一全主题 GPU HLSL 管线**：
  - 修复 `desktop_widgets.rs` 与 `floating_widget/native.rs` 将历史 `widgets.toml` 中 `always_on_top = true` 误判为置顶窗口而跳过全部桌面隔离逻辑的语义错位，统一收敛为单一事实来源 `is_desktop_locked()`；
  - 将 **`PureBlackGlass`（暗夜纯黑毛玻璃）全量迁入 GPU HLSL 管线**（保留 `#000000` 暗夜底膜与柔和微折射，移除旧 CPU `BackdropWorker` 拖拽冻结 `if !is_dragging`），使全部 4 套主题在拖拽移动时均以显示器原生高刷（60–240Hz）实时透景；
  - 同步加固老旧 Windows 10（不支持无黄框 WGC）降级安全网：`environment.rs` 豁免自带 `WDA_EXCLUDEFROMCAPTURE` 的同进程兄弟悬浮窗与磁吸辅助线，避免 64dp 间距互锁冻结；`widget_snap.rs` 为磁吸线施加 `WDA_EXCLUDEFROMCAPTURE`；`liquid_shader.rs` + `dcomp.rs` 新增 `clean_origin_px` 位移校验，拖拽位移时立即失效旧坐标冻结快照防止旧图粘滞。

## [6.5.3] - 2026-12-13

### 微信通话乱码根治 & 贴附桌面悬浮窗双缓冲纯净壁纸隔离 (Fixed)
- **彻底杜绝贴附桌面悬浮窗吸收上层窗口画面（完整保留 Wallpaper Engine 60 FPS 动态折射）**：
  - `xz-bridges::environment` 新增 `is_desktop_rect_occluded_padded`：将遮挡检测向外扩展覆盖完整着色器折射/模糊采样带（`64dp`），取 `DWMWA_EXTENDED_FRAME_BOUNDS` 与 `GetWindowRect` 并集，并取消豁免 Z-Order 更高的设置中心/灵动岛/其他悬浮窗，仅豁免穿透覆盖层与动态壁纸宿主；
  - `LiquidGlassPipeline` 落地 **Lag-1 双缓冲纯净动态壁纸快照（`clean_vertical`）**：无遮挡稳定满 `160ms` 后，每次覆盖模糊缓冲前自动备份上一帧经验证无污染的动态壁纸；一旦 0ms 抓前或抓后复检发现上层窗口进入折射带（含半遮挡/滑过/窗口切换），立即零延迟切回 `clean_vertical`（冷启动尚未抓到干净动态壁纸时，`GpuBackdrop` 立即归零 `live_blend` 切至纯静态壁纸，杜绝 220ms 淡出偷用共享屏幕纹理），最小化/移走后等待 `350ms` 动画稳定窗再恢复实时 60 FPS 动态折射；同步覆盖所有内置与插件桌面悬浮窗。
- **彻底修复微信 4.x 语音/视频通话乱码与通知链路隐患（`xz-core` & `xz-bridges` & `xz-render`）**：
  - `uia_notify.rs` 建立严格的 Qt/Chromium 内部控件名与乱码过滤（彻底拦截 `MMUIRenderSubWindowHW`、`Weixin`、`Chrome_RenderWidgetHostHWND` 等伪正文与越界 `WM_GETTEXT` NUL 尾随脏数据），引入原生 `IUIAutomation` 轻量弹窗文本读取并规范化微信/QQ 语音、视频通话提示；
  - `toast_suppressor.rs` 显式豁免微信/QQ 语音视频通话来电窗，防止误隐藏接听界面；
  - `otp_filter.rs` 与 `notifications.rs` 补全 `com.tencent.mm` Phone Link 微信归类、全通道文本 BOM/控制字符清洗与 `next_shared_notif_rev()` 磁盘版本号单调同步，`dcomp.rs` 补充通知正文符号/Emoji 字体回退防止方框。

## [6.5.2] - 2026-12-13

### 动态背景真帧同步 & 微信/全应用原生安全唤醒 (Fixed)
- **根治动态背景（Wallpaper Engine / 视频 / 动画）下悬浮窗“卡一下变一下”（`xz-render` & `xz-settings`）**：
  - 修复 `GpuBackdrop::poll_live_update()` 与 `acquire()` 之间提前消费新帧标志导致 `LiquidGlassPipeline` 跳过 Pass 1/2 高斯模糊的结构性缺陷：引入单调递增 `live_generation` 与 `pending_live_frame`，写入 `BackdropSample` 和 `BlurCacheKey`，从数据源保证任何新抓到的桌面帧都不会被误跳过模糊；
  - 将共享 DXGI 捕获最小节流从 `14ms` 调优至 `8ms`（消除与 60Hz/120Hz/144Hz 之间的拍频抖动），统一双档刷新策略：交互拖拽与弹簧动画保持显示器满刷（60–240Hz），静态停留下的动态背景平滑跟随出帧并封顶 60 FPS，静默巡检由 `180ms` 优化至 `65ms`，背景静止 450ms 后自动回落省电；
  - 缓存桌面悬浮窗与 Mac Dock 显示器刷新率（每 2 秒或位移时刷新），消除每帧调用 `EnumDisplaySettingsW` 的内核开销。
- **修复从灵动岛或悬浮窗打开微信卡住（需点任务栏图标恢复）并全面加固全软件唤醒链路（`xz-bridges` & `xz-render`）**：
  - 彻底移除跨进程 `AttachThreadInput` 与错误 `SW_SHOW` + `SW_RESTORE` 双连发：对任务栏可见/最小化窗口统一采用原生任务栏等价链路（`AllowSetForegroundWindow` + `SwitchToThisWindow`，仅必要时兜底 `PostMessageW(WM_SYSCOMMAND, SC_RESTORE)`），消除微信 4.x（`Weixin.exe` / Qt5）界面冻屏且不再破坏已最大化窗口；
  - 托盘隐藏态防多开与防冻屏：排除 `Qt51514WxTrayIconMessageWindowClass`、`Chrome_WidgetWin_0`、`Electron_NotifyIconHostWindow` 等辅助/消息窗，**严禁对已运行进程重入 `.exe`**（彻底杜绝微信 4.x / QQ 弹出第二个未登录程序），改用 `SW_SHOWMINNOACTIVE` → `SwitchToThisWindow` + `SC_RESTORE` + `SWP_FRAMECHANGED` + `RedrawWindow` 完整还原状态机唤醒托盘主窗；快捷启动台与 Mac Dock 点击微信/QQ 等已运行应用时同样优先唤醒已登录主窗；
  - 修复非 `MAIN_CLASSES` 应用最小化后因离屏 `107x19` 尺寸被误判 `tiny` 无法唤醒的全软件通病（改用 `GetWindowPlacement.rcNormalPosition` 判定）；
  - 将灵动岛通知打开应用改为后台线程异步执行（`xz-island-notif-launch`），Mac Dock 统一复用安全唤醒函数，`shell_launch` 显式设置 `STARTF_USESHOWWINDOW + SW_SHOWNORMAL`。

## [6.5.1] - 2026-12-13

### 核心修复与桌面悬浮窗体验升级 (Added & Fixed)
- **彻底拦截 Windows 11 Phone Link 与已接管应用双弹通知（`xz-bridges::toast_suppressor`）**：
  - 落地双层防重弹架构：Layer 1 通过可逆管理 `HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings` 下 Phone Link 全部子项（`Microsoft.YourPhone_8wekyb3d8bbwe!*`、`TubaWinUi3.PhoneLink`）及已接管应用（QQ / 微信 / 邮件）设置 `ShowBanner = 0` + `ShowInActionCenter = 1`（彻底零闪现且 `wpndatabase.db` 照常完整入库，每 8 秒动态覆盖新手机 App 子项，关闭拦截、退出或卸载时按 `toast_banner_restore.toml` 无损还原原值）；
  - Layer 2 升级 `SetWinEventHook` 窗口拦截，正式适配 Windows 11 Build `26300` 迁移后的 **`ShellHost.exe`** 宿主（同时兼容 `ShellExperienceHost.exe`），新增 `EVENT_OBJECT_UNCLOAKED` 与 `EVENT_OBJECT_LOCATIONCHANGE` 捕获并放宽滑入动画区间。
- **桌面悬浮窗拖拽磁吸对齐与 1px 实时参考线（`xz-render::widget_snap`）**：
  - 新增 Figma / macOS 风格磁吸引擎：拖拽任意内置或插件悬浮窗时，自动吸附至其他可见悬浮窗的左/右/上/下边、水平/垂直中线、`12dp` 标准槽距及屏幕工作区四边/中线，按住 `Alt` 临时关闭磁吸进行像素级自由微调；
  - 新增按需创建的极轻量 `UpdateLayeredWindow` 透明穿透覆盖层，吸附时实时浮现 1px 极光蓝精准对齐参考线与间距端帽，松手或取消捕获即刻销毁零常驻内存，松手持久化严格保留磁吸精确坐标。
- **根治全屏窗口最小化时贴附桌面悬浮窗闪现前台软件光影（完整保留 Wallpaper Engine 动态壁纸）**：
  - 新增 `environment::is_desktop_rect_occluded` Z-Order 遮挡检测（自动豁免 `Wallpaper Engine` / `Lively` 动态壁纸进程、系统桌面层与穿透层）；
  - `LiquidGlassPipeline` 新增 `freeze_blur` 快速冻结路径，贴附桌面悬浮窗被前台/全屏窗口遮挡及最小化后 `280ms` DWM 缩放动画稳定窗内，暂停 DXGI 抓取并直接复用自身独享的最后一张干净动态壁纸模糊缓冲（绝不被共享纹理污染），稳定窗结束后立即恢复 Wallpaper Engine 实时折射。

## [6.5.0] - 2026-12-13

### 灵动岛 YouTube / Bilibili 三通道实时字幕捕捉系统 (Added)
- **三通道自动融合字幕引擎（`xz-bridges::browser_cc`）**：
  - **通道 A（首选·升级版 MV3 伴侣扩展 v2.0）**：新增 `background.js` Service Worker 代理 `http://127.0.0.1:37925` 请求彻底解决 HTTPS 页面 Mixed Content / PNA 拦截；新增 `popup.html` + `popup.js` 支持 60 秒受限安全窗口「一键自动配对」（仅放行 `chrome-extension://` / `edge-extension://` Origin）、同步开关、双语主副轨开关与隐藏网页原字幕；全面支持 YouTube / B站全站 SPA 切换、B站 Shadow DOM 双语轨与 `video.textTracks` 后台抓取；
  - **通道 B（免扩展兜底·增强版原生 UIA）**：突破前台焦点限制，自动按 Z-order 扫描非最小化可见浏览器窗口（Chrome / Edge / Brave / Arc / Firefox / Vivaldi / Opera），强化 Chromium 字幕带识别与时间码/播放器控件过滤；
  - **通道 C（无 CC 视频兜底·Win11 系统实时字幕）**：可选自动抓取系统 `LiveCaptions.exe`（`Win+Ctrl+L`），让完全没有 CC 字幕的生肉视频与直播也能实时上岛。
- **灵动岛全态无缝字幕展示（`xz-render`）**：
  - 胶囊态 / 悬停窄岛 / 固定微刘海自动切换为实时字幕条（左侧极简 `YT` / `BILI` / `LIVE` 品牌徽标 + 高对比居中字幕 + 平滑自动展宽至 436dp），未固定微刘海默认不打扰（提供可选「自动展开」开关）；
  - 展开态沉浸歌词页优先接管活跃视频字幕，支持主副双语高亮 + 最近 6 条历史上下文渐隐回看，与音乐歌词零冲突；点击窄岛字幕条一键直达展开双语视图；
  - 独立桌面歌词悬浮窗继续自动共享三通道实时字幕流。
- **设置中心与随包分发闭环（`xz-settings` & `scripts/`）**：
  - 「灵动岛与交互」新增独立「YouTube / B站实时字幕捕捉」卡片：展示活跃通道与字幕预览、全部三通道/防打扰/隐藏原字幕开关、「开启 60 秒配对」按钮、「打开扩展目录」按钮及手动令牌复制回退；
  - 发版脚本 `build-release.ps1` 自动随包携带 `browser-companion/` 目录。

## [6.4.5] - 2026-12-13

### 用户反馈修复与进程树隔离 (Fixed)
- **修复灵动岛弹出消息通知文字偏靠下边缘**：
  - 修复 `renderer.rs` 在 `HoverPeek` 弹出双行消息通知（`HudKind::Notice`）扩展岛高时 `canvas_h` 仍硬编码 `42.0` 导致整张画布向下平移 `+6px` 的根因；
  - 将双行消息通知岛高微调至 `56px` 并以画布纵轴中线对称排布标题与正文（上下对称留白 ~10px），同步优化单行及展开态底部通知横幅居中对齐。
- **彻底解决微信等外部软件被任务管理器归入 `XzIsland Native` 进程组**：
  - 新增纯 Rust Win32 脱离启动模块 `xz_bridges::shell_launch`（零新增依赖）与 `--detached-open` 极速脱离入口：`.exe` 目标通过 `CreateProcessW` + `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` 直接以 `explorer.exe` 为父进程启动；`.lnk`/URL/URI/文档通过挂在 `explorer.exe` 下的瞬时脱离器执行 `ShellExecuteW` 后立即退出；
  - 统一接入通知跳转（微信/QQ 等）、Mac Dock、快捷启动台、文件暂存框、主岛链接/文件打开与悬浮窗链接；灵动岛自身设置中心与悬浮窗宿主保持归属 `XzIsland Native`，任务管理器清晰反映真实内存。

### 防崩溃、内存瘦身与渲染画质效率深度优化 (Performance & Stability)
- **防崩溃与稳定性加固**：
  - 修复 `xz-settings/src/window.rs` 中 `WM_TIMER (TIMER_LIVE_SIZEMOVE)` 回调的重入 `&mut` 别名 UB / `RefCell` Panic 风险，并补齐设置中心 GPU Device Lost（`D2DERR_RECREATE_TARGET` / `DXGI_ERROR_DEVICE_REMOVED`）有界退避自愈；
  - 为设置中心、Mac Dock、桌面悬浮窗统一补齐 `WM_CAPTURECHANGED` / `WM_CANCELMODE` 拖拽与高刷清理；消灭 `desktop_widgets.rs`、`context_menu.rs`、`floating_widget/native.rs` 剩余 3 处 `backdrop.frame.lock().unwrap()`；为 `mac_dock.rs` 与 `desktop_widgets.rs` 设备丢失恢复增加退避重试上限；修复 `audio_spectrum.rs` 零帧未调 `ReleaseBuffer(0)`。
- **内存与显存深度瘦身**：
  - 修复主进程重复启动两条剪贴板轮询线程的 Bug（`clipboard.rs` 增加 `AtomicBool` 幂等守卫并移除 `window.rs` 重复调用）；
  - `dcomp.rs` 新增 `trim_gpu_memory()` 接入 `IDXGIDevice3::Trim()` 并清理空闲 `content_layer`、`BlurTargets` 与未使用壁纸纹理，在主岛休眠、设置中心最小化/闲置与桌面挂件闲置时自动回收；
  - 修复 `gpu_backdrop.rs::acquire()` 绕过 `allow_wallpaper_fallback == false` 在首帧同步解码并常驻 15–33MB 全屏壁纸的问题；用 `(artwork_hash, artwork_len)` 替代常驻内存的 `artwork_bytes`；`desktop_widgets.rs` 改为按需懒创建 `BackdropWorker` 线程；修复 `mac_dock.rs` `icon_inflight` 失败泄漏并按槽位收紧初始 SwapChain 宽度。
- **渲染效率与视觉质量跃升**：
  - 打通 `DrawOutputs.gpu_liquid_luminance`，主岛 `LiquidGlass + Auto` 模式下彻底关停每 40–180ms 空转的 CPU GDI 截屏与模糊线程；
  - 修复 `liquid_shader.rs` 中 `CompositeGlass` 与 `CompositeLens` 在非一致控制流之后调用 `fwidth`/`ddx`/`ddy` 的导数 UB（消除边缘闪烁锯齿），Pass 3 启用 D3D11 `ScissorEnable` 裁剪砍掉 70%–85% 空白像素着色，新增模糊 Pass 脏键缓存并补足 `Glisse`/`Lens` 折射边缘 padding 消除边缘拉丝；
  - 修复 `gpu_backdrop.rs` 单缓冲 `DO_NOT_WAIT` 亮度回读每帧重复提交 16 次 `CopySubresourceRegion` 的空转；`dcomp.rs` 在 `icon_cache` 中直接缓存 `ID2D1BitmapBrush1` 并全面切换 `mask_bounded`；`mac_dock.rs` 缓存系统明暗主题避免每帧读注册表；设置中心右侧纯实体面板开启 `ClearType` 提升低 DPI 文字锐度（左侧玻璃栏保持 `Grayscale`），最小化时进入真正无限期事件休眠。

## [6.4.4] - 2026-12-13

### 紧急底层修复 (Fixed)
- **彻底根除打开后一点击即永久无响应（P0 自死锁）**：
  - 修复 `dcomp.rs::Graphics::begin_content_layer()` 中对非重入 `gpu_lock` 发生同线程嵌套二次 `.lock()` 的致命自死锁（此前静态打开不进入离屏弹性层，点击触发按压回弹瞬间死锁主岛及悬浮窗 UI 线程），拆分 `CreateBitmap` 与 `EndDraw` 为互不重叠的两个短临界区；
  - 新增底层 `GpuLock` / `GpuLockGuard` 替换裸 `Arc<Mutex<()>>`：跨线程严格互斥，调试/测试期一旦发现同线程重入立即 `debug_assert!` 曝光，发布版按重入深度安全计数放行，从底层杜绝同类 UI 线程自死锁；
  - 补充真实隐藏窗口与 `SharedGpuCore` 下的 `begin() -> begin_content_layer() -> composite_content_layer() -> present()` 带超时回归测试，防止死锁回退。

## [6.4.3] - 2026-12-13

### 底层渲染与显存深度调优 (Rendering & Performance)
- **消灭 GDI/DXGI 句柄与 4K 显存泄漏（P0）**：
  - 修复 `gpu_backdrop.rs::RegionalCapture` 未恢复 `old_bitmap` 导致 `DeleteObject` 静默失败的 GDI `HBITMAP` + DIBSection 永久泄漏；
  - 重构 `SharedDesktopCapture`：增加订阅引用计数与 15s 空闲回收机制，无活跃悬浮窗时自动释放 `IDXGIOutputDuplication` 与全屏 4K 纹理（约 33MB/屏）；单帧脏区升级为 16 帧环形历史消除多窗永久丢帧，并补全 `GetFrameMoveRects` 收集；
  - 拖拽/动画期亮度回读加 120ms 节流并启用 `D3D11_MAP_FLAG_DO_NOT_WAIT`，WIC 壁纸解码移出 `gpu_lock` 临界区，彻底消除跨窗口 GPU 管线停顿。
- **大幅削减 GPU 3D 渲染开销与 0-FPS 真休眠补齐**：
  - `dcomp.rs::draw_cached_icon` 改用 `ID2D1BitmapBrush` + `FillRoundedRectangle`（零 `PushLayer` / 零几何体分配），新增 `mask_bounded` 替代全画布无限边界 Layer；
  - `mac_dock.rs` 接入宿主共享 `SharedGpuCore` 并改用 `resize_at_least` 消除悬停放大每帧 `SwapChain::ResizeBuffers`；
  - 主岛 `LiquidGlass` GPU 成功路径暂停冗余 CPU `BackdropWorker`（不再每 180ms 跑 GDI 截屏 + 3-pass CPU 盒模糊与无用纹理上传）；
  - 修复 `NotchAnimator::step()` 漏推进 `width` 导致窄岛 OTP/Notice 锁死满刷 20s 的缺陷；补齐主岛 `hidden/paused`、固定微刘海休眠态与 AI 光标闪烁相位去重；
  - 消灭热路径同步磁盘 I/O 与 DPAPI RPC：`secrets::has_gemini_api_key`、`renderer::plugin_detail` 与 `desktop_widgets` 配置重载均改为文件 `mtime + len` 缓存；`DesktopLyrics` / `MiniMedia` 静止态自动降频停绘；`wallpaper.rs` 修复无壁纸/解码失败 30Hz 伪变更风暴与 `legible_accent` 迭代上限；设置中心以单次 `EnumWindows` 替代 48 次枚举；托盘线程改为事件阻塞等待。

### 稳定性、多进程宿主与交互闭环修复 (Fixed)
- **彻底恢复岛内 Gemini AI 原生键盘输入 & UTF-8 防崩溃（P0）**：
  - `window.rs::pump()` 补齐 `TranslateMessage(&message)`，彻底修复岛内 AI 原生输入框无法键入普通字母/数字/标点的问题；
  - 修复 `i18n.rs::UiLang::from_code()` 对多字节中文配置值触发的 UTF-8 边界切片 panic。
- **根治悬浮窗宿主生命周期与设备丢失漏洞（P0）**：
  - 修复退出主程序发 `SHUTDOWN` 时反向拉起永久僵尸 `--widgets-host` 进程的问题，并新增 `forward_command_to_existing_host` 彻底掐断冷启动并发递归进程风暴；
  - 为宿主 `launching` 集合补全 `pending_close` 机制防关闭丢失，补齐 `desktop_widgets` / `mac_dock` / `floating_widget` 的 `DXGI_ERROR_DEVICE_REMOVED` / `D2DERR_RECREATE_TARGET` 自动重建恢复；
  - 修复宿主中 `SysMonitor` / `CompactStats` 的 GPU%、VRAM、磁盘 I/O 与音频峰值恒为 0 的缺陷；修复跨进程剪贴板清空复活与通知/AI Revision 回退；修复背景锁中毒 panic。
- **精细化交互与视觉修复**：
  - 修复通知中心小组件「复制验证码」「打开链接」按钮被整卡命中区吞掉的问题，双击打开应用移至后台线程并清理失效状态；
  - 修复主岛非展开态通知横幅直达通知页、展开态底部 OTP/Notice 横幅命中优先级、全幅歌词行裁剪、插件列表缩放与视口裁剪、AI/悬浮窗弹层回滚死区、歌词顶栏避让、通知筛选分页与多媒体 >5 会话点居中；
  - 修复悬浮窗停靠丢层、关动效时歌词 `×` 失效、中键解锁 `WH_MOUSE_LL` 钩子退出竞态、关闭 AI 取消流式 SSE、图标缓存半量淘汰同步刷新、Smart Stack 尺寸持久化与切页失焦、照片异步读取；
  - 修复设置中心左栏极性翻转残影与 `LIVE_SIZEMOVE_CB` RAII 守卫；修复 `liuli_dialog.rs` 转发 `WM_QUIT`、前景聚焦、`WM_DPICHANGED`、城市搜索命中/滚轮/方向键清空及 `ime_input.rs` 多行真实光标定位。

## [6.4.2] - 2026-12-12

### 紧急缺陷修复 (Fixed)
- **修复点击灵动岛「悬浮窗管理」直接闪退（P0）**：消除 `dcomp.rs` 中 `with_vertical_fade_clip` 渐变画刷缓存链式 `RefCell::borrow().or_else(|| ... borrow_mut())` 引发的运行时双重借用 panic（同步消除通知中心等全部渐变滚动列表的潜在闪退）。
- **彻底修复灵动岛顶栏「选中工作台却显示 AI 界面」**：移除 `window.rs` 主渲染循环每帧遗留的 `s.active_tab as u8 * 100.` 覆盖，全面改为 `renderer::tab_index(...)` 与 `visible_tabs` 唯一索引映射；同步修正歌词顶栏页签指示点范围并提高 `TabScrub` 防手抖阈值。
- **彻底修复灵动岛与桌面 Gemini 输入框无法打字**：新增 `ime_input::force_focus_window_for_ime`（`AttachThreadInput` 突破 Windows 前台锁）与 `WM_MOUSEACTIVATE` 输入槽命中同步返回 `MA_ACTIVATE` 双保险，按下输入框瞬间合法获得系统真实键盘焦点与中文 IME 上下文，点击外部或按 `Esc` 立即恢复 `WS_EX_NOACTIVATE` 无打扰态。

## [6.4.1] - 2026-12-12

### 关键稳定性与性能修复 (Stability & Performance)
- **P0 根治多悬浮窗打开卡死并导致全部悬浮窗消失**：
  - 重构 `--widgets-host` GPU 并发模型：每窗口线程独立持有专属 `IDCompositionDevice`（彻底消除跨线程 `Commit`/`CreateTargetForHwnd` COM 竞态）；`SharedGpuCore` 新增 `gpu_lock` 临界区串行化 D3D11 Immediate Context 与 D2D `EndDraw` 提交；
  - 新增进程级共享桌面采集器 `SharedDesktopCapture`（每物理显示器最多 1 个 `IDXGIOutputDuplication` 会话 + 共享全屏纹理 + 脏矩形按窗过滤），彻底杜绝多悬浮窗抢占 DXGI 会话上限导致卡死；
  - 宿主内单悬浮窗线程包裹 `catch_unwind` Panic 隔离，主岛增加 `check_and_recover_widget_host` 轻量 Watchdog，宿主异常退出时自动按 `data/open_widgets.toml` 恢复全部已开悬浮窗。
- **通知中心悬浮窗极速流畅优化**：
  - `xz-bridges::app_launcher` 新增 60s TTL 进程级正负图标路径缓存；
  - 彻底移除 `draw_notifications_widget` 绘制热路径上的同步进程快照/注册表/磁盘调用，改为后台 `xz-shell-icons` 线程异步解析并缓存；
  - `dcomp::with_vertical_fade_clip` 缓存线性渐变遮罩画刷，消除滚动动画期间每帧重建 GPU COM 资源的开销。

### 界面与交互升级 (UI & UX)
- **修复灵动岛顶栏页签高亮胶囊与文字错位**：统一 `tab_metrics` 几何公式并改为由真实 `rects` 直接插值胶囊位置，修正 `NotchTab` 枚举值与 `visible_tabs` 下标错配问题，5/6/7 页签下误差 `< 0.01px`。
- **Gemini 灵动岛与桌面悬浮窗双端原地原生中文 IME 输入 + 总开关**：
  - 新增纯 Rust `ime_input.rs`（直连 `imm32.dll` 锚定系统中文输入法选词框与实时组合串预览，支持 `Enter` 发送、`Esc` 退出聚焦恢复 `WS_EX_NOACTIVATE` 无打扰态及 `Ctrl+A/C/V/X`）；
  - 设置中心 Gemini AI 卡片新增「启用 Gemini AI 对话助手」总开关，关闭时自动隐藏灵动岛 AI 页签、关闭已开 AI 悬浮窗并从快捷开关与画廊隐藏。
- **全仓老旧 Win32 灰框弹窗清零，统一为纯原生 DComp 琉璃/液态玻璃浮层 (`liuli_dialog.rs`)**：
  - 替换全部悬浮窗文本输入、天气城市搜索、灵动岛 AI 提问与设置中心 `prompt_text_dialog` 为圆角无边框毛玻璃弹性浮层（支持完整中文 IME、异步天气地理编码搜索列表与键盘导航）。

## [6.4.0] - 2026-12-11

### 底层架构与性能飞跃 (Performance & Architecture)
- **统一内置悬浮窗宿主进程 (`--widgets-host`) 与 GPU/内存深度瘦身**：
  - 将全部 24 款内置桌面悬浮窗合入单一轻量级宿主进程，通过 `SharedGpuCore` 共享唯一一套 `ID3D11Device`（含 `ID3D11Multithread` 保护）+ `ID2D1Device` + `IDWriteFactory` + `IDCompositionDevice`，并共享按需懒启动的 `system`/`media`/`lyrics`/`audio_spectrum` 单例 worker；外部第三方插件仍保留独立进程隔离；
  - 悬浮窗初始 `IDXGISwapChain1` 改为按当前实际尺寸分配（不再按 `max_w × max_h` 过度预分配显存）；
  - `gpu_backdrop.rs` 新增 DXGI `GetFrameDirtyRects` 脏矩形相交过滤 + 自适应 180ms 静止轮询，桌面无关区域变动零拷贝、零 HLSL 重绘。

### 重磅新增 (Added)
- **原生 Gemini AI 流式对话（灵动岛 AI 页签 + `builtin.gemini_chat` 桌面悬浮窗）**：
  - 纯 Rust WinHTTP HTTPS POST + SSE 流式增量读取，支持官方端点与自定义反代 Base URL、系统代理继承、多轮上下文记忆、模型一键切换（`gemini-2.5-flash` / `gemini-2.5-pro` / `gemini-2.0-flash`）、点击气泡复制与连通性测试；API Key 经 Windows DPAPI 加密存于 `data/secrets.toml`。
- **桌面歌词悬浮窗 B站 / YouTube 双通道 CC 字幕抓取 + 中键一键穿透还原**：
  - 内置免插件原生 Windows UI Automation 通道抓取前台 Chrome/Edge 的 B站/YouTube 字幕，并随包附带极简 Manifest V3 伴侣扩展（`packaging/browser-companion/`）通过 `127.0.0.1` 本地认证桥接支持后台/最小化双语 CC 字幕；
  - 非锁定态中键点击即固定并穿透左右键，锁定态挂载轻量 `WH_MOUSE_LL` 钩子拦截同区域再次中键瞬间还原解锁。
- **三层协同 Windows 系统通知彻底拦截（`toast_suppressor.rs` + `dnd.rs`）**：
  - WNF 勿扰模式 + `SetWinEventHook` `<5ms` 瞬时隐藏右下角 Windows 原生 Toast 横幅（严格排除开始菜单/搜索/控制中心）与 QQ/微信小弹窗，完整保留 `wpndatabase.db` 记录且退出自动摘钩还原；灵动岛弹出通知升级为双行展示完整应用图标、标题与具体正文。
- **Phone Link 智能路由插件（`com.xzisland.phone_link_smart_router`）**：
  - 已同步生成至 `marketplace/plugins/phone-link-smart-router/` 与 `packaging/bundle/plugins/phone-link-smart-router/`，并更新两处 `registry.json`（含 SHA-256 校验）；启用后点击 Phone Link 手机通知绝不打开远程手机桌面，而是智能识别 15+ 主流桌面软件（支持 `rules.toml` 自定义规则）直达已登录 Windows 本地端。

### 交互与缺陷修复 (Fixed & Improved)
- **堆叠悬浮窗统一尺寸 + 消除拖动冲突 + 右侧圆点滚轮切页**：切换组件保持统一自适应画布尺寸不跳变，删除主体拖动切页冲突，仅在右侧垂直圆点区悬停滚轮丝滑切页。
- **通知中心全面焕新**：改为单击平滑展开（高度弹簧）、双击三阶单实例唤醒已登录微信/QQ 等软件（彻底解决托盘最小化微信被重开新实例）并播放向右滑出坍缩移除动画；优先加载本机已安装程序高清图标并内建微信/QQ/钉钉/飞书/邮件等精雕品牌矢量图标。
- **全局滚动边缘渐变淡化**：通知中心、剪贴板、灵动岛浮窗弹层、歌词页与 AI 对话等滚动视口全面启用 GPU LinearGradient Alpha 羽化边缘。
- **灵动岛悬浮窗开关全量对齐**：基于 `BUILTIN_WIDGET_IDS`（24 款）与宿主权威状态表 `open_widgets.toml` + `XzIsland.WidgetsChanged` 广播实时同步，弹层支持滚轮平滑浏览全部悬浮窗。
- **媒体封面精准纠偏**：`MediaSnapshot.artwork_hash` + `update_artwork_for_track` 按曲目签名与内容哈希更新，修复独立窗与堆叠内切歌/切会话封面错乱。
- **日期悬浮窗切月平滑滚动动画**：滚轮与回今日切换月份新增物理弹簧滑入淡化动效。
- **修复胶囊退回刘海 & 删除微模块异常变宽**：设置中心实时监听外部配置变更并热合并 `island_style`；重写 `solve_peek_slots` 按自然宽度与 `Left`/`Center`/`Right` 三区锚定排版，新增拖动趋势方向智能归区。
- **快捷启动台彻底修复与图标 UI 重设计**：改用专用 `launch_shortcut` 支持 URI 协议、系统命令与本地程序，内置 8 套精致矢量图标并支持拖入自定义程序提取真实图标。

## [6.3.0] - 2026-12-11

### 核心修复 (Fixed)
- **根治灵动岛文件暂存架 & 桌面文件收纳盒原生 OLE 文件拖出**：
  - 修复 `window.rs` 中 `SurfaceDrag::ShelfDragOut` 在鼠标微移 `< 6dp` 时未写回拖拽态导致拖出立即中断的核心 Bug；
  - 升级 `ole_dnd.rs` 为 `FileDropDataObject` 实现完整 COM `IEnumFORMATETC`（枚举 `CF_HDROP` 与 `CFSTR_PREFERREDDROPEFFECT`），彻底解决资源管理器/微信/QQ/浏览器因 `E_NOTIMPL` 拒收文件的问题；
  - 调用 `DoDragDrop` 前先释放鼠标捕获（`ReleaseCapture`）并屏蔽自身 `IDropTarget` 防止误回落，默认复制（按住 `Shift` 为移动），支持配置「拖出后自动移出暂存架」；
  - 桌面「文件收纳盒（`builtin.file_box`）」升级为 STA `OleInitialize`，拖出文件图标即原生拖往外部应用。

### 重磅新增 (Added)
- **灵动岛通知合成音效与 Windows 勿扰接管拦截（`sound.rs` + `dnd.rs`）**：
  - 纯 Rust 44.1kHz 16-bit PCM WAV 内存合成器，提供「清脆三音 / 液态水滴 / 极简轻敲 / 自定义 WAV / 静音」预设，支持按「验证码 / 聊天 / 普通通知 / 专注完成」区分音调、独立音量滑块与设置页一键试听；
  - 运行时通过 Windows 原生 WNF 专注助手接口接管系统通知，压制右下角原生弹窗与系统提示音的同时保留 `wpndatabase.db` 通知落盘，退出或崩溃重启后自动依据 `data/dnd_restore.toml` 还原原始状态；可选隐藏 QQ/微信原生右下角小弹窗。
- **媒体悬浮窗全面对齐 macOS 27（`desktop_widgets_media.rs`）**：
  - 支持 `2×2` 方形封面卡 / `4×2` 横向标准卡 / `4×4` 大号展开卡三档形态，内置封面主色液态流光、6 频段实时音谱、内联音频输出设备切换、多播放源切换、滚轮调音量、进度条精确拖拽与等宽时间戳、点击封面激活原播放器，以及大卡多行实时歌词与睡眠定时。
- **桌面歌词悬浮窗全面对齐 QQ 音乐（`desktop_widgets_lyrics.rs`）**：
  - 默认全透明无边框（可一键切回液态玻璃胶囊），8 方向高对比描边投影 + 卡拉 OK 逐字扫色 + 5 套配色预设；
  - 悬停自动呼出迷你控制条（播控/字号±/偏移±0.5s/单双行/译文/透明切玻璃/配色/锁定穿透/关闭）；锁定鼠标穿透后支持 **全局热键 `Ctrl+Alt+L` / 托盘菜单 / 灵动岛 / 设置中心** 4 路解锁。
- **全量悬浮窗交互升级 + 新增 6 款 macOS 27 悬浮窗（全套 23 款，全量接入智能堆叠与设置画廊预览）**：
  - 新增 `builtin.focus_timer`（专注计时器）、`builtin.storage`（磁盘存储空间）、`builtin.countdown`（倒数日日程，联动日历红球）、`builtin.clipboard`（剪贴板胶囊）、`builtin.sticky_note`（5 色液态便签，支持多行中文编辑）、`builtin.app_launcher`（快捷应用启动台，支持拖入固定）；
  - 增强既有组件：快捷控制新增系统勿扰/锁屏/亮度调节、提醒事项支持原生中文输入与清理已完成、世界时钟支持模拟小表盘切换、照片精选新增悬停前后切换/暂停/双击看图、紧凑性能/波形监控支持一键打开任务管理器。

## [6.2.0] - 2026-12-10

### 核心修复 (Fixed)
- **全语言歌词引擎 + 全软件中英文双语切换**：
  - 彻底修复英语/日语/韩语歌曲歌词加载失败：网易云与 QQ 音乐升级为去噪评分模糊匹配（去除 `(feat.)` / `(TV Size)` / `- Single` 等后缀并保留防翻唱过滤），新增 `LRCLIB /api/search` 模糊降级，支持解析合并网易云 `tlyric` 与 QQ `trans` 双语翻译轨；
  - 保护日语汉字不被简繁转换误改（自动检测平/片假名），并在 DirectWrite 回退链显式补齐日语 `Yu Gothic UI`/`Meiryo UI` 与韩语 `Malgun Gothic` 字体；
  - 新增 `xz_core::i18n` 零依赖双语系统，支持在设置中心顶栏与「系统与关于」一键切换 `简体中文` / `English`，实时同步至灵动岛、设置中心、桌面悬浮窗与托盘弹窗。
- **彻底修复 SMTC 音频封面偶发无法加载**：
  - 切歌后播放器异步晚写封面时（200ms–3s），`media.rs` 最多自动重试 10 轮抓取，不再永久缓存空字节；
  - 封面读取上限从 1MB 提升至 8MB，改用循环分块 `DataReader::LoadAsync` 完整读流，`dcomp.rs` WIC 解码放宽至 8MB/8192px 并增加 `WICDecodeMetadataCacheOnLoad` 回退。
- **全悬浮窗统一打开/关闭硬件弹簧动画**：
  - `dcomp.rs` 升级 `IDCompositionMatrixTransform` + `IDCompositionEffectGroup` 硬件组合动效（`scale 0.88 → 1.00` + 垂直位移 + 透明度），修复右键关闭桌面悬浮窗绕过退场动画的问题，实现所有内置悬浮窗、堆叠窗、通知窗、Mac Dock 与外部插件窗的丝滑进退场。

### 重磅新增 (Added)
- **手机消息双通道模式（自制 Android 接力 App + Windows Phone Link）**：
  - 支持 `双通道自动择优` / `仅自制手机软件` / `仅 Phone Link` 三模式；双通道并行启用时谁先到达即立即上岛，30 秒内跨通道语义与验证码指纹自动去重绝不冲突；
  - 新增可配置周期（默认 20 秒）后台健康检查线程，动态监测通道连通性与延迟并自动容灾切换。
- **灵动岛优先通知弹窗 + 智能电脑软件启动器 (`app_launcher.rs`)**：
  - 收到验证码（20s）或 QQ/微信/手机重要通知（8s）时优先在灵动岛弹出紧凑横幅；停留期点击横幅直达灵动岛通知页；
  - 通知页与通知悬浮窗点击条目自动拉起已运行窗口或搜索注册表启动电脑端 QQ / 微信 / Phone Link (`ms-phone:`) / 邮件客户端并标记已读，无对应 Windows 软件时弹出清晰轻提示。
- **iOS 27 自适应堆叠悬浮窗 (`builtin.widget_stack`)**：
  - 支持在悬浮窗内或设置中心自由勾选并排序多个子组件；切换子组件时以苹果弹簧平滑自适应变形外框尺寸；
  - 智能防滚轮冲突：普通组件支持滚轮与鼠标拖动切换，带内部滚轮交互的组件（通知/日历/待办/文件）保留滚轮给内部交互、仅通过鼠标拖动切换堆叠页。
- **iOS 液态玻璃通知悬浮窗 (`builtin.notifications`)**：
  - 通过 `data/notifications.toml` + Win32 广播与灵动岛实时双向同步；采用独立圆角半透明液态玻璃卡片堆叠，展示 App 图标、来源角标、粗体标题、完整具体正文、双语相对时间、展开全文、验证码/链接胶囊按钮与点击启动软件。
- **天气多城市实时搜索 + 日历红球多日标记与滚轮切月**：
  - 天气悬浮窗显示省/市/区县精确位置，支持实时搜索 Open-Meteo Geocoding 添加多城市并一键切换；
  - 日历悬浮窗支持鼠标滚轮平滑切换月份（非当月数字置灰，提供一键回“今”），点击任意日期切换持久化红色圆球标记（当天始终保持蓝色圆球）。

## [6.1.0] - 2026-12-10

### 核心修复 (Fixed)
- **彻底修复置顶悬浮窗穿透当前打开窗口直接显示桌面壁纸**：在 `gpu_backdrop.rs` 新增带 `WDA_EXCLUDEFROMCAPTURE` 的轻量区域实时采集回退 `RegionalCapture` 与 `allow_wallpaper_fallback` 策略；多悬浮窗触及 DXGI 会话上限或双显卡跨适配器时，所有置顶窗、Mac Dock、桌面歌词与设置中心均实时折射底层真实打开的应用窗口，绝不再静默回退静态桌面壁纸。
- **彻底修复深色画面下设置页面左侧栏异常发白**：升级 `gpu_backdrop.rs` 直接通过 16 点 GPU `CopySubresourceRegion` / `RegionalCapture` 实时采样窗口背后真实屏幕像素亮度（不再误用静态壁纸亮度），并校准 `theme.rs` 深色背景雾度上限，浅壁纸 + 深色窗口场景下左栏保持清澈深色玻璃与冰白高对比文字。
- **跨屏高 DPI 热迁移**：桌面悬浮窗与 Mac Dock 原生响应 `WM_DPICHANGED`，跨不同缩放比例显示器拖动当帧无损重设尺寸与 DPI。

### 重磅新增与视觉升级 (Added & Improved)
- **Stitch 高保真设计驱动 — 全套 7 款 macOS 26/27 液态玻璃旗舰桌面小组件**：
  - 新增零 Key 纯 Rust HTTPS `Open-Meteo` 天气与日出日落桥接（自动 IP 定位 + 手动指定城市 + 30 分钟本地缓存 + 离线降级）；
  - 全量小组件升级 `24dp` 连续液态玻璃圆角，新增 **天气预报 (`builtin.weather`，6 小时/5 日温差条大卡与方形详情双态)**、**日出日落太阳弧线 (`builtin.sun_arc`)**、**设备电量清单 (`builtin.batteries`，本机 + 2.4G/蓝牙外设)**、**世界时钟 (`builtin.world_clock`)**、**紧凑四色系统胶囊 (`builtin.compact_stats`)**、**快捷控制方砖 (`builtin.quick_controls`)** 与 **照片精选相框 (`builtin.photos`)**；
  - 同步升级 **时钟日历** 圆形日期微格与 **音乐微件** 方形封面卡片模式。
- **设置中心「桌面悬浮窗」重构为 macOS Widget Gallery 双栏图标预览画廊**：
  - 为全部 15 款内置悬浮窗与插件悬浮窗绘制专属几何矢量图标，并在卡片上半区直接用 Direct2D 渲染高保真实时微缩预览（响应真实时间、缓存天气、材质主题与通透度）；
  - 顶部新增 4 枚分类筛选胶囊与 **macOS 27 液态玻璃通透度连续滑块**，支持点击卡片原地平滑向下展开材质主题、置顶、自启、城市与映射目录设置（零额外弹窗）。

## [6.0.0] - 2026-12-10

### 重磅新增 (Added)
- **双光学物理液态玻璃引擎（纯 Rust + D3D11 HLSL `ps_5_0` 原生重写）**：
  - 完整引入并移植 **`Glisse`**（源自 `0kzh/glisse`：Squircle 法线、Snell 精确边缘弯曲、12% RGB 色散与实测 iOS 26.1 `.glassEffect()` 1.22dp 对角高光）与 **`Lens`**（源自 `ruiqichenbiec/design-systems/lens`：凸透镜折射、中央微凸 `faceNormal`、IOR 1.45、`edge^2.8` 色散、Fresnel 反射与内焦散），并保留 **`Classic`** 经典管线；
  - 设置中心「外观与主题 → 材质与排版 → 液态玻璃光学引擎」支持三套独立无分支着色器全局实时秒切，覆盖灵动岛、全部桌面悬浮窗、设置左侧栏与 Mac Dock。
- **MyDockFinder 级纯 Rust `Mac 程序坞` 插件（`builtin.mac_dock` / `packaging/bundle/plugins/mac-dock/`）**：
  - 共享全局 Glisse/Lens 实时液态玻璃折射引擎，支持 60–240Hz 抛物线悬停放大、启动弹性跳动、顶部即时悬停气泡、48×48 高清系统图标异步提取、实时窗口分组追踪与底部运行/前台指示点、点击激活/最小化切换、拖拽重排固定顺序、`WM_DROPFILES` 拖入 `.exe`/`.lnk`/文件夹固定；
  - 内置发丝分隔线与动态空/满废纸篓（点击打开、右键清倒）、全屏自动隐藏、贴底自动隐藏唤出，以及可选隐藏 Windows 原生任务栏（默认关闭，RAII `TaskbarVisibilityGuard` 退出 100% 自动恢复）。
- **macOS 桌面小组件全面重塑与全新「时钟日历 (`builtin.clock_calendar`)」小组件**：
  - 融入 `emilkowalski/skills`（`apple-design` / `emil-design-eng` / `animate`）设计工程准则：22dp 连续圆角、悬停渐显静谧顶栏、临界阻尼弹簧、`scale(0.97)` 即时按压回弹、`0.94→1.0` 实体浮现与双极性背景亮度自适应文字；
  - 新增经典 macOS 双栏「时钟日历」小组件（左栏瑞士模拟表盘/点击切数字时钟，右栏极简月历与今日高亮胶囊）；全面升级提醒事项（无边框分割线清单）、音乐微件与桌面歌词。

### 核心修复 (Fixed)
- **彻底修复桌面悬浮窗在液态玻璃/琉璃磨砂下错位渲染其他屏幕区域背景**：进程级启用 `PER_MONITOR_AWARE_V2` DPI 感知，`gpu_backdrop.rs` 对齐 `IDXGIOutput::GetDesc().DesktopCoordinates`，全部内置与插件悬浮窗改用实时 `GetWindowRect` + `GetDpiForWindow` 采样真实物理桌面像素。
- **灵动岛时钟模块彻底移除系统性能显示**：移除宽态右侧硬件仪表与标准/窄态底部 CPU/RAM/电量行，改为纯粹瑞士风格时间、日期与星期双栏排版，并将标签由「时钟遥测」简化为「时钟」。

## [5.5.0] - 2026-12-09

### 重磅新增 (Added)
- **全新极简流体波形「系统监控」UI（灵动岛 + 桌面悬浮窗同步升级）**：
  - 彻底淘汰旧版多色圆弧仪表盘与多层嵌套圆角盒，落地 Direct2D Catmull-Rom 三次贝塞尔平滑双线实时波形（CPU 主波形 + GPU 次波形 + 一体化 RAM 细胶囊条）与无边框等宽网络/磁盘/无线外设电量列；
  - 采用极致中性单色阶调，仅在低电量（≤20%）、充电中与高负载（≥85%）时浮现克制语义色，零堆分配 32 点历史缓冲且严格不打破 0 FPS 休眠。
- **自研 `XzIsland Android 伴侣` App（`android-companion/`，随本 Release 一并附带 APK）**：
  - 扫码零配置配对电脑端二维码（Android KeyStore AES-256-GCM 加密保存令牌），彻底告别繁琐转发规则；
  - **三通道防代理容灾链路**：物理 Wi-Fi 绑定（+ UDP `XZISLAND_DISCOVER_V1` 自动刷新 PC IP）→ **蓝牙 RFCOMM SPP 直连（100% 穿透手机全局 VPN/TUN 代理）** → Tailscale / 自定义 Cloudflare Worker HTTPS 中继；
  - 双引擎监听（`SMS_RECEIVED` + `NotificationListenerService`）+ 5 秒跨引擎去重 + 可选「仅转发含验证码/验证链接」过滤开关 + 第三方 App 白名单 + **ColorOS（OPPO / 一加 / 真我）专属权限与「允许受限设置」一键引导**。
- **纯原生 Win32/DirectComposition 设置中心与全局新视觉**：
  - 左侧 208px 实时磨砂 / HLSL 液态玻璃折射 + 右侧直切纯实体画布，拖动中实时刷新窗后背景；
  - 跨版本独立配置（`%APPDATA%\XzIsland\` 自动迁移 + 配置包一键导入导出 + 卸载可选保留数据）、全新几何折叠 `XZ` 应用图标与设置任务栏图标、Windows 正式软件注册表与开始菜单登记；
  - 验证码与验证链接智能识别自动弹出 20s 微刘海交互条（一键复制/打开链接/忽略并保留至通知中心），以及主流邮箱（QQ/163/Gmail/Outlook/iCloud/Proton 等）IMAP 一键预设与原地展开编辑。

### 核心修复与体验优化 (Fixed & Improved)
- **彻底修复微刘海与全屏/最大化浏览器下「标签页能悬停高亮但点击无效」**：修复顶边直接按下左键被 `external_file_drag_at_top` 误判为拖文件而取消穿透的问题，补齐顶边入界瞬时浏览器检测与 `WM_NCHITTEST` / `SWP_FRAMECHANGED` 双保险。
- **修复纯白 / 亮色背景下设置左栏文字看不清**：将左栏亮度采集精准收窄至左侧 208px 物理区域，为「液态玻璃」与「琉璃磨砂」统一启用带滞回的当帧双向智能反色自适应，并在左栏底部常驻极简可点击版本号 `XzIsland v5.5.0`。
- **修复英菲克 IN9 2.4G 鼠标电量显示**：支持 `VID_249A/248A:PID_5C2F` 33 字节重叠异步 HID 协议及休眠态电量保持。
- **修复桌面悬浮窗开关闪烁与液态玻璃文字对比度**，新增设置面板与悬浮窗 DirectComposition 弹簧开合动效。

## [5.1.0] - 2026-12-07

### 渲染架构升级与重磅新增 (Architecture & Added)
- **纯 Rust 原生 D3D11 + HLSL 物理液态玻璃着色器与双路 GPU 实时流光（零新增依赖，安装包仅 ~5.6 MB）**：
  - 经对比 Skia D3D12（+10–15 MB 膨胀且破坏离线编译），采用 **100% MIT 净室纯 Rust 原生 D3D11 + HLSL `ps_5_0`（系统内置 `d3dcompiler_47.dll` 编译）+ Direct2D/DirectComposition** 架构；
  - 新增 `gpu_backdrop.rs` 双路 GPU 背景引擎：优先使用 `IDXGIOutput1::DuplicateOutput` 零拷贝 D3D11 桌面纹理，辅以 WIC GPU 常驻壁纸纹理回退与 220ms 平滑交叉淡入淡出，彻底解决桌面悬浮窗拖动时窗后光线定格不动的问题；按当前显示器真实物理坐标与刷新率（60–240Hz）实时流动折射，静止自动降频释放捕获近 0% GPU；
  - 新增 `liquid_shader.rs` 3-Pass 物理液态玻璃管线：Pass 1–2 为 GPU 半分辨率可分离高斯模糊 + 饱和度增强，Pass 3 基于圆角/凹弧 SDF + `fwidth` 抗锯齿实现**真实 Snell 折射定律 + 边缘 RGB 色散 + 融合 Gitee「纯CSS液态玻璃」5 层立体光学（高通透低雾底、45° 双对角白金锐利/柔和内棱高光、缩进 4.5dp 内环折射壁、内凹微暗厚度边与柔和底影）**，全通道严格遵循 DirectComposition Premultiplied Alpha 规范并内置平滑迟滞自适应护字对比度；
  - 全仓所有窗口（主岛、内置桌面悬浮窗、插件悬浮窗、自研右键菜单、托盘弹窗）100% 启用 `WDA_EXCLUDEFROMCAPTURE`，彻底杜绝 DXGI 自采样套娃鬼影。
- **灵动岛「插件」页重构为像素级平滑上下滑动列表 + 二级详情设置页**：
  - 废弃旧版分页模式，一级列表以紧凑液态玻璃卡片展示所有已启用插件（灵动岛模块 + 双栖 + 桌面悬浮窗插件），支持像素级弹簧阻尼滚轮与拖拽上下滑动；
  - 点击任意插件行平滑滑入二级详情设置页（顶部固定 `← 返回` 与快捷弹出悬浮窗，下方上下滑动呈现完整实时节点与拓展插件材质主题、不透明度、自启、重置尺寸设置），右键优先退回一级列表；滚轮在灵动岛内 100% 拦截消费不穿透底层软件。

### 核心修复 (Fixed)
- **彻底修复浏览器全屏/最大化时左键依旧误展开微刘海**：主岛 `Host::passthrough` 配对启用 `WS_EX_LAYERED | WS_EX_TRANSPARENT` 实现真正的 Win32 跨进程点击穿透，并在事件循环中对浏览器穿透态与全屏态施加双重防御守卫。
- **彻底加固「显示桌面 (Win+D)」防桌面悬浮窗隐藏与多屏任务栏保护**：`desktop_layer.rs` 新增稳定常驻 `Progman` Owner 挂靠（失败优雅回退，不调用 `SetParent`）、6 类 `SetWinEventHook` 实时监听与 `WM_WINDOWPOSCHANGING`/`WM_SHOWWINDOW` 被动隐藏和 `-32000` 最小化坐标拦截，同步保护多屏主/副任务栏。

## [5.0.2] - 2026-12-06

### 交互体验优化 (Improved)
- **贴顶浏览器刘海模式点击穿透 + 滚轮唤出**：
  - 在「贴顶刘海 (`IslandStyle::Notch`) + 待机微刘海态 (`Dormant`, 未固定 `peek_pinned`)」下，当最前台为贴顶或与刘海水平重合的浏览器窗口（支持最大化及左右半屏贴顶分屏，覆盖 20 款主流浏览器）时，微刘海自动保持 `WS_EX_TRANSPARENT` 点击穿透并禁用悬停误唤出与顶边磁吸晃动，点击、中键关闭或拖拽浏览器顶部标签页 100% 零延迟直达；
  - 穿透态下按需挂载无锁 `WH_MOUSE_LL` 低级滚轮钩子（RAII 自动卸载，平时零钩子开销）：鼠标位于顶部刘海热区**向下滚轮**即可拦截消费该次滚轮（不滚到底层网页）并瞬间唤出窄条（`HoverPeek`）恢复正常交互，继续向下滚展开大面板（`ExpandedPanel`），向上滚逐级收回后自动恢复点击穿透；手动固定窄条与胶囊模式保持原有直接点击交互；
  - 同步升级设置中心「浏览器换标签页智能防误触」开关说明文案（TOML 保留旧字段完全向后兼容）。
- **彻底修复「显示桌面 (Win+D)」后桌面悬浮窗与副屏任务栏消失**：
  - 新增纯 Rust 桌面层安全锚定模块 `desktop_layer.rs`，彻底移除 `WM_WINDOWPOSCHANGING` 中强塞 `HWND_BOTTOM` 并吞掉 `DefWindowProcW` 的旧实现以及插件悬浮窗拖拽时的 `SetForegroundWindow` 抢焦点调用；
  - 只读识别 Win10 / Win11 23H2 / Win11 24H2 的桌面宿主（`Progman` 或携带 `SHELLDLL_DefView` 的 `WorkerW`），结合 `EVENT_SYSTEM_FOREGROUND` 实时钩子与 `SWP_NOOWNERZORDER` 精准将所有非置顶桌面悬浮窗锚定在桌面宿主正上方、所有普通软件窗口与主/副屏任务栏（`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`）正下方，点击「显示桌面」后悬浮窗与副屏任务栏均稳如磐石。

## [5.0.1] - 2026-12-06

### 交互修复与体验优化 (Fixed & Improved)
- **灵动岛右侧固定图标智能显隐**：仅在「贴顶刘海 (`Notch`) 且未固定」状态下鼠标移至最右侧才显示固定图标与热区；刘海已固定后以及「悬浮胶囊 (`Capsule`)」模式下右侧彻底不显示固定图标且不占热区，避免遮挡最右侧网速/模块（取消固定仍可通过中键点击窄态或设置中心开关随时切换）。
- **彻底修复桌面/插件悬浮窗自研右键菜单交互 Bug**：
  - `LiuliContextMenu` 引入 `SetCapture` + 全局物理鼠标键边沿检测 + `MenuOutcome::{Selected, Dismissed, ReopenAt}`：点击菜单外任意位置（桌面、任务栏、其他软件或本悬浮窗任意区域）瞬间关闭；
  - 展开右键菜单后第一次左键点击悬浮窗内其他可交互按钮仅关闭菜单、绝不误触任何按钮交互；
  - 展开右键菜单后右键点击悬浮窗内另一部位（如另一文件或空白处），立即销毁前一个菜单并针对新部位无缝弹出新菜单。
- **全软件人性化交互升级**：
  - 禁用桌面/插件悬浮窗按 `Esc` 误关闭整个窗口（改为取消选中 / 子目录返回上级，仅右键「关闭悬浮窗」才真正关闭）；
  - 桌面悬浮窗 `Event::Up` 严格要求与本窗 `Event::Down` 配对防误触，且右键菜单打开期间暂停贴边自动收起；
  - 文件收纳箱右键未选中文件时自动同步高亮该文件、悬停截断的长文件名或顶栏按钮时底部显示清晰完整提示，并支持 `Backspace` / 鼠标侧键返回上级目录；
  - 同步加固系统托盘弹窗与灵动岛大面板外部左/右键点击瞬间干脆收起。

## [5.0.0] - 2026-12-06

### 架构与新增 (Architecture & Added)
- **插件三类自动识别与双向路由架构**：
  - 引入 `PluginCategory::{DesktopWidget, IslandModule, Hybrid}`（桌面悬浮窗 / 灵动岛模块 / 双栖插件），支持 `manifest.toml` 可选显式声明并在缺省时根据 `[surfaces]` 能力自动推导分类（已安装插件、新导入本地插件与开源市场插件均自动识别）；
  - 设置中心「插件中心」与「开源插件市场」新增 `全部分类 / 桌面悬浮窗 / 灵动岛模块 / 双栖插件` 四枚筛选胶囊；桌面悬浮窗管理页自动纳管所有已安装的桌面悬浮窗与双栖外部插件；灵动岛展开插件栏自动过滤纯桌面悬浮窗插件，不再占栏位。
- **全仓清零 Windows 原生菜单 — 自研丝滑琉璃动态浮层菜单 (`LiuliContextMenu`)**：
  - 彻底移除全仓全部 `CreatePopupMenu` / `TrackPopupMenu` 原生菜单，新建纯 Rust DirectComposition + Direct2D 自研琉璃右键菜单（实时 3-pass 高清模糊 + `open_spring` Q 弹缩放滑入 + `hover_y` 水银平滑追踪高亮胶囊 + 多显示器防出界），并同步为系统托盘右键弹窗补齐 Q 弹展开动效。
- **灵动岛音乐律动条升级为真实 WASAPI Loopback 实时 6 频段频谱**：
  - 零新增依赖新增 `xz-bridges::audio_spectrum` 后台引擎，实时采集系统播放混音并经 6 频段对数 Goertzel 频谱与自适应 AGC 包络驱动灵动岛律动条（受「WASAPI 音频律动响应强度」设置实时调制），暂停/静音自动释放采集流保持 0 CPU 休眠。
- **MIT 净室纯 Rust 高度还原 `DeskBox` 文件收纳箱体验**：
  - 零新增依赖新增 `xz-bridges::shell_icons` 后台异步图标与缩略图提取器（`SHGetFileInfoW` / `SHIL_EXTRALARGE` 48×48 超清系统图标 + WIC 64×64 图片缩略图 + GPU 位图缓存池），彻底告别文字方框图标；
  - 新增网格 / 紧凑列表一键切换、点击子目录直接进入与顶部 `←` 面包屑返回上级、按名称 / 修改时间 / 文件类型排序，以及贴屏幕左/右/上边缘自动收起为 12dp 晶透琉璃贴边胶囊。

### 修复与优化 (Fixed & Changed)
- **彻底去除桌面悬浮窗上半部分偏粉色块**：移除 `draw_liuli_rounded_card` 顶部 44% 硬截断 `top_band` 壁纸主色矩形，恢复全局纯净均匀丝滑磨砂玻璃质感。
- **彻底修复桌面悬浮窗拖动跳跃停顿与闪烁**：合并连续 `WM_MOUSEMOVE`、拖动中 100% 像素级平滑跟手不跳格、松手后由 `pos_spring` 平滑磁吸对齐，且拖动期间复用已缓存模糊位图绝不闪回不透明实底。
- **桌面悬浮窗严格锁死桌面底层（绝不遮挡其他应用窗口）**：所有内置桌面卡片与全部插件悬浮窗（含 `XzClean`）取消 `WS_EX_TOPMOST` 并拦截 `WM_WINDOWPOSCHANGING` 强锁 `HWND_BOTTOM | SWP_NOACTIVATE`；仅「独立桌面歌词条 (`builtin.desktop_lyrics`)」默认置顶且支持通过自研琉璃右键菜单随时切换桌面层/置顶。

## [4.2.0] - 2026-12-06

### 优化与新增 (Changed & Added)
- **纯净丝滑琉璃磨砂光学（彻底告别粗糙颗粒感）**：
  - 彻底移除 128×128 `xorshift32` 程序化静态噪点叠层与 `NEAREST_NEIGHBOR` 颗粒笔刷（对齐 `qqnt-liuli-theme` 纯净琉璃主流风格）；
  - `BackdropWorker` 窗后背景模糊降采样倍率由 `4–14×`（默认 `8×`）精细化至 **`2–5×`（默认 `3×`，像素密度提升 >7×）**，升级为 **3 遍大半径 `O(W·H)` 滑动窗口分离盒式模糊**（精准逼近连续高斯核；`187×92` 3 遍中位数 `0.24 ms`，`374×184` 中位数 `0.98 ms`）；
  - Direct2D 模糊背景上采样与液态折射层全面升级为 **`D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC`**（GPU 高品质双三次插值），主岛与全部桌面悬浮窗均呈现奶油般柔润平滑的磨砂琉璃质感。
- **全局 Q 弹物理动效与 GPU 离屏中英文无割裂合成**：
  - 灵动岛全态（含 `ExpandedPanel`）全面恢复点击弹性压弹（`press_recoil`，调优 `velocity = 92.0 / stiffness = 460 / damping = 0.62`）、切页脉冲（`pulse`）与 Tab 内容切换柔和上浮淡入（`tab_enter`）；
  - `dcomp.rs` 新增按需懒初始化 GPU 离屏 `content_layer`（`ID2D1Bitmap1`）：弹性缩放动画帧先以 `1:1` 绝对清晰比例绘制全部中英文界面，再以 `HIGH_QUALITY_CUBIC` 整体弹性合成进玻璃遮罩，彻底消除 DirectWrite 变量英文字体与静态中文字体的割裂错位抖动；静态帧零额外拷贝；
  - 全部 6 大内置桌面悬浮微件（文件收纳箱、便签待办、性能监控、音乐微件、独立桌面歌词条等）全面接入 `SpringChannel`（`fold_spring` 折叠/展开平滑伸缩与内容淡入、`press_spring` 整卡 GPU 离屏 Q 弹点击回弹、`hover_spring` 琉璃高光描边与顶光呼吸），动效帧率最高 120Hz，收敛后自动回落 240ms 低功耗等待。

## [4.1.0] - 2026-12-06

### 新增 (Added)
- **全局「琉璃 Liuli」磨砂玻璃光学引擎（灵动岛 + 全部桌面悬浮窗 + 设置中心全局生效）**：
  - 净室采纳 MIT 协议 `qqnt-liuli-theme` 的琉璃视觉语言与单层玻璃原则：所有独立悬浮窗（文件收纳箱、性能监控、便签待办、音乐微件、独立桌面歌词条及 `XzClean` 插件胶囊）与灵动岛主岛统一接入实时窗后背景采样模糊（2–3 遍平滑分离模糊 + 默认 `1.6×` 饱和度提鲜 + 细颗粒光学噪点 + 1px 晶透边缘高光与柔和环境阴影）；
  - 新增纯 Rust + Win32 原生壁纸取色引擎（`SPI_GETDESKWALLPAPER` + Windows WIC `64×64` 缩放 + MCU 风格色相彩度评分），零新增外部依赖自动派生暗/亮双模式琉璃色阶；
  - 设置中心「个性化」页新增「全局琉璃磨砂质感」面板，支持壁纸色块预览、「重新取色」、动态取色总开关，以及模糊度（`4–36 px`）、不透明度（`18%–88%`）、提鲜倍率（`1.0×–2.2×`）与高光强度（`0%–150%`）实时无级滑块调节。
- **通知中心交互补强**：在修复全部交互键的基础上，新增单条通知点击标为已读、右侧「清空全部」按钮与点击顶部应用分组卡片按应用筛选通知。

### 优化与修复 (Changed & Fixed)
- **全面修复消息通知中心与全岛交互键失效问题**：修复通知行验证码按钮误发剪贴板 ID Action 导致无法复制的问题（改为 `Action::CopyOtp`）、修复悬停态漏放行 `Action::OpenVerifyUrl` 导致点击验证链接直接展开岛体的问题、修复 `MarkAllRead` 未清理命中缓存与同步详情表的问题，并修复非槽位普通按钮按住超过 `360ms` 被长按门槛误吞及微手抖触发 `MorphDrag` 吞掉点击的问题。
- **灵动岛歌词彻底去除色块背景**：移除悬停沉浸歌词条与展开全幅歌词当前行的药丸底板与边框，改用纯字体大小、字重与深浅透明度梯度自然融入琉璃玻璃；独立桌面歌词悬浮条（`builtin.desktop_lyrics`）升级为常驻微透琉璃磨砂胶囊底板。
- **灵动岛模块设置页 Q 弹肉感动画**：为模块唤出的设置浮层与 `+` 添加抽屉接入锚定于目标模块的阻尼弹簧动效（`stiffness = 380 / damping = 0.66`，带轻微超调缩放与浮起），关闭平滑缩回并回归 0 FPS 休眠。
- **根治灵动岛内点击中英文异常抖动并补齐局部弹性回弹**：DirectWrite 文本渲染在缩放/位移/抖动变换下自动启用 `D2D1_DRAW_TEXT_OPTIONS_NO_SNAP` + `GRAYSCALE` 抗锯齿，消除英文 `Segoe UI Variable Text` 与中文 `Noto Sans SC` / `Microsoft YaHei UI` 在不同帧各自吸附整像素网格造成的错位跳动；去除粗糙整画布脉冲缩放，为全岛可点交互按钮补齐统一的局部 Q 弹微压回弹。

## [4.0.0] - 2026-12-06

### 新增 (Added)
- **模块化多悬浮窗桌面平台（DeskBox 风格纯 Rust MIT 净室实现）**：基于统一 `WS_EX_NOREDIRECTIONBITMAP` DirectComposition 引擎实现 5 大桌面悬浮模块 + 独立桌面歌词条，支持 16dp 桌面网格吸附、12dp 屏幕边缘磁吸、右下角拖拽缩放、顶栏双态折叠、5 套液态玻璃独立主题与随岛自启恢复：
  - `builtin.file_box`（含多实例 `builtin.file_box:work`）：真实本地目录文件收纳盒，支持桌面 `WM_DROPFILES` 拖入复制收纳、双击系统打开、右键资源管理器定位/移入回收站；
  - `builtin.notes_todo`：便签与待办清单（共享 `data/todos.toml`，支持勾选完成与剪贴板一键新建）；
  - `builtin.sys_monitor`：硬件性能监控卡片（CPU/GPU/RAM 圆环仪表 + 实时网速 + 24 点趋势折线）；
  - `builtin.mini_media`：极简音乐悬浮卡片（专辑封面 + 简体中文同步歌词 + 三键播控 + 进度条点击拖拽）；
  - `builtin.desktop_lyrics`：居中实体底板大号加粗简体中文桌面歌词条（支持鼠标穿透锁定）；
  - `com.xzisland.temp_dns_cleaner`（`XzClean` 液态清理胶囊）。
- **低延迟高实体感简体中文歌词引擎**：新增网易云音乐 / QQ 音乐中文优先歌词源（`lrclib.net` 自动回退）、内置纯 Rust 繁转简引擎、LRC `[offset:]` 解析、60Hz 单调时钟播放进度插值、`±100ms` 歌词时间轴微调按钮，以及 `15.5px SemiBold` / `19.5px Bold` 实体背板与柔阴影歌词排版。
- **全岛字体清晰度跃升与 3-Zone 窄态右缘贴边排版**：DirectWrite 升级 `EnhancedContrast = 1.0` + 文本接地阴影 + 更高对比度二级文字色阶；悬停窄态引入 `PeekZone::{Left, Center, Right}` 三区锚定算法，彻底消除右侧大片空白，支持跨区拖拽（例如将网速模块拖至最右）与编辑浮层 `左区 / 居中 / 右区` 快捷切换。
- **展开页「插件」内联常用设置抽屉**：在灵动岛展开页 `NotchTab::Plugins` 直接展开各插件的常用设置（5 套主题色块、3 档透明度、`置顶`、`自启`、`恢复默认尺寸`、`弹出悬浮窗`）。
- **三路桌面通知聚合 + 局域网手机短信验证码网关**：
  - 原生动态加载 `winsqlite3.dll` 只读快照监听 `wpndatabase.db`（覆盖 NTQQ、微信、邮件/浏览器 Toast 与 Windows Phone Link，免 MSIX 签名）；
  - Win32 UIA 兜底捕获传统桌面版 QQ / 微信独立消息气泡；
  - 可选本地直连 IMAPS 993（Windows `secur32.dll` Schannel TLS + `crypt32.dll` DPAPI 加密授权码）；
  - 纯 Rust 局域网 HTTP 短信网关（`POST /v1/sms`，私有网段拦截 + 常量时间随机配对 Token + 纯 Rust 二维码矩阵供 iOS 快捷指令 / Android `SmsForwarder` 扫码配对），精准筛选验证码与公开 HTTPS 验证链接入岛一键复制/直达。
- **设置中心升级**：新增「桌面悬浮窗」与「通知与短信」两大一级分页，并同步集成 v4.0 歌词设置。

### 修复 (Fixed)
- **代理 / TUN Fake-IP 环境下插件市场下载报错**：放行官方市场主机（`raw.githubusercontent.com` / `cdn.jsdelivr.net` / `fastly.jsdelivr.net` / `gcore.jsdelivr.net`）及 `198.18.0.0/15` TUN Fake-IP，彻底解决 Clash/Mihomo 等代理环境下提示「市场主机未解析为公网地址」导致无法安装插件的问题。

## [3.1.0] - 2026-12-06

### 新增 (Added)
- **`XzClean` 极简全圆角胶囊插件**：由「极净清道夫」升级更名为 `XzClean`（保留插件 ID `com.xzisland.temp_dns_cleaner` 平滑兼容升级），常态收拢为 `116×46 dp` 纯图标零文字全圆角液态玻璃胶囊，点击后流体展开滚动播报清理体积与 DNS 状态并自动回缩；右下角支持鼠标拖动自由缩放与内容等比自适应；右键弹出原生亚克力菜单（5 主题切换 / 置顶 / 深度提权清理 / 恢复默认尺寸 / 关闭）。
- **灵动岛双层 iOS 长按编辑态与宽态自适应**：悬停胶囊条与展开大窗主页均支持长按进入轻摆编辑态，支持删除/添加模块、拖动分隔手把或边缘调节模块宽度比例、点击模块打开内联设置浮层（窄/标准/宽态切换与时钟全球多时区预设/自定义 UTC 偏移/12-24h/秒数开关），空出较大空间时模块自动晋升宽态并按实际像素宽度自适应显示。
- **纯 Rust 零依赖多时区引擎 (`xz-core::clock`)**：内置全球 11 项常用城市时区预设及 `UTC-12:00..UTC+14:00` 步进自定义偏移。

## [3.0.0] - 2026-12-06

### 新增 (Added)
- **独立插件悬浮窗引擎 (`xz-island.exe --widget <id>`)**：纯 Rust Win32 + DirectComposition + Direct2D + Win11 DWM Acrylic 实现独立桌面悬浮窗，支持 `300×176 dp` 微卡片 ↔ 双击顶缘/右键果冻折叠为 `188×44 dp` 迷你胶囊、自由拖动与边缘磁吸、5 套独立主题（与主岛解耦）、置顶切换及 `data/widgets.toml` 持久化，托盘退出主程序时联动关闭全部悬浮窗。
- **GitHub 开源插件市场（`marketplace/`）**：设置中心「插件中心」升级为「已安装插件 / 开源插件市场 / AI Prompt 工作室」三栏，内置 GitHub Raw + jsDelivr CDN 双源自动故障回退、本地兜底清单、自定义加速源 URL、SHA-256 校验、防路径穿越及「从本地文件夹导入」；新增 `.github/workflows/marketplace-validate.yml` 自动校验社区 PR 插件投稿。
- **首发官方插件「极净清道夫」(`com.xzisland.temp_dns_cleaner`)**：同时预装于 `plugins/` 并上架插件市场。打开即异步扫描 `%TEMP%` 体积，点击「一键极净」全程零 UAC 弹窗清理当前用户 `%TEMP%`（严格拦截盘符根目录误删并保留目录本身）并静默调用 `dnsapi.dll::DnsFlushResolverCache()` 刷新 DNS，配合果冻按压回弹、液态扫光、数字弹簧归零与翡翠完成光晕；角落另提供可选「深度提权清理」开关。
- **真实热重载链路**：补全主守护 `on_reload_plugins` 回调，在设置中心安装、导入、卸载或启停插件后主岛即时同步。

### 优化与修复 (Changed & Fixed)
- **真 Apple Liquid Glass 重构与全 UI 去硬框美化**：参考 iOS 26 / macOS Tahoe 液态玻璃规范重写主题令牌与组件，将 `FrostedSplit` 右侧工作区与 `is_liquid` 解耦，移除全站内嵌槽与卡片的刺眼亮白硬边框，选中胶囊全面改用银蓝垂直折射渐变、极克制边缘高光与悬浮投影。
- **修复多显卡重复枚举 Bug**：`enumerate_gpu_adapters()` 追加型号/显存/厂商去重，彻底解决同一块独显（如 RTX 5070）在设置中心重复出现两次的问题。

## [2.9.0] - 2026-12-06

### 新增 (Added)
- **自包含软件目录与独立 `plugins/`**：将运行根目录切换为软件所在目录下的 `plugins/`、`data/`（`config.toml`、`shelf.toml`、`notes.toml`、`lyrics/`）与 `ai/`，彻底脱离对 C 盘 `%APPDATA%` 的强绑定；支持 `XZISLAND_HOME` 与 `XZISLAND_PLUGINS_DIR` 环境变量覆盖，并内置从旧 `%APPDATA%\XzIsland` 一次性无损平滑迁移。
- **跨 AI Agent 开放体系**：仓库内置 `AGENTS.md`、`CLAUDE.md`、`.cursor/rules/xzisland.mdc`、`.github/copilot-instructions.md` 与 `docs/AI_ONBOARDING.md`；安装包随附 `ai/` 上手指南、JSON Schema、Prompt 模板及默认禁用的 `_example-status-card` 示例插件；主程序新增 `--version`、`--ai-context` 与 `--print-prompt repo`。
- **安装包、发版脚本与 CI/CD**：新增 `packaging/installer.iss`（Inno Setup 6 中文向导，保留 `data/` 与 `plugins/` 升级）、`scripts/build-release.ps1`、`scripts/release.ps1` 以及 `.github/workflows/{ci,release}.yml`。
- **手动 GitHub Release 检查更新**：零新增第三方依赖复用 `WinHTTP`，在设置中心「关于」页提供版本号比对、更新摘要展示与直达下载链接，同时提供「打开 AI 引导目录」与「一键复制 AI 接手上下文」。
- **零拥挤效率工作台 (`NotchTab::Workbench`) 与无感增强**：新增全量可独立开关/定制的 `ToolboxConfig`（音量 1.6s 瞬态胶囊 HUD、2FA 验证码 5s 识别、`ConsentStore` 麦摄隐私微点、蓝牙电量低频探测、番茄钟、支持 `WM_DROPFILES` 的文件中转架、快捷速记便签）。
- **设置中心「磨砂分体」主题与混排字体体系**：新增第 5 套主题 `SettingsUiTheme::FrostedSplit`（Win11 DWM Acrylic 左半透明磨砂 + 右侧 100% 不透明实体工作区）以及 `FontPreset::{ModernMix, NotoSans, SystemClassic, Custom}` 字体预设。

### 优化与修复 (Changed & Fixed)
- **无缝融腔媒体中枢与去圆极简图标**：移除主岛内部矩形衬底色块，改为封面径向羽化光晕（`media_contour_glow`）；播控键与快捷瓦片取消常态圆形背景，悬停呈微圆角轻光与弹簧缩放。
- **剪贴板连续滑动**：淘汰 4 条硬分页，改为 `clipboard_scroll` 连续平滑滚动（支持滚轮与鼠标左键拖拽 + 右侧自适应滚动条）。
- **字体与休眠性能专项修复**：修复 Win11 字体族名 `"Segoe UI Variable Text"` 与 `IDWriteFactory2` 混排回退链，规避 `iced` 渲染 CFF2 可变字体造成的中文方框乱码；增加 Direct2D 主壳路径与画刷缓存及静态帧跳过，`Notch` 与 `Capsule` 待机 CPU 均降至 `0.000%`。
