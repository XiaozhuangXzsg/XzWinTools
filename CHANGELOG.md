# Changelog

本文档遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 与语义化版本规范，供用户查阅与 GitHub Actions 自动生成 Release 说明使用。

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
