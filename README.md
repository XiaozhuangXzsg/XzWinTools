# XzIsland Native (`XzWinTools`)

100% 纯 Rust 原生极简液态玻璃 Windows 10/11 灵动岛与开放插件平台（零 WebView2 / Node.js / HTML 依赖）。

- **底层栈**：Win32 + DirectComposition + Direct2D / DirectWrite（灵动岛主渲染）+ `iced` / `wgpu`（按需启动的独立设置中心）+ TOML / MCP / WASM 插件协议
- **开源仓库**：`https://github.com/XiaozhuangXzsg/XzWinTools`
- **当前版本**：`v5.0.0`（MIT License）

![XzIsland v4.0 Redesign](docs/design-refs/stitch-v40-island-redesign.png)
![XzIsland v4.0 DeskBox Modular Widgets](docs/design-refs/stitch-v40-deskbox-widgets.png)

---

## 核心特性

1. **三态双形态灵动岛**：支持「贴顶内凹耳翼刘海 (`Notch`)」与「悬空全圆角胶囊 (`Capsule`)」实时拖拽撕离/吸附变形；空闲贴顶细边维持 **0 FPS 事件阻塞休眠**，交互/律动时动态升频至原生高刷（最高 240Hz）。
2. **低延迟高实体感简体中文歌词与桌面歌词条**：优先拉取网易云 / QQ 音乐简体中文歌词（内置纯 Rust 繁转简与 `lrclib.net` 回退），采用 60Hz 单调时钟进度插值 + `±100ms` 微调消除歌词滞后；可选开启独立桌面歌词悬浮条（`builtin.desktop_lyrics`）与鼠标穿透锁定。
3. **三路桌面通知聚合 & 局域网手机短信验证码网关**：零新增外部依赖，原生整合 Windows 通知中心只读快照（`wpndatabase.db`）、传统 QQ/微信气泡 UIA 兜底、可选 DPAPI 加密本地 IMAPS 邮箱与局域网手机短信 Webhook（纯 Rust 二维码配对 iOS 快捷指令 / Android `SmsForwarder`），精准筛选验证码一键复制与公开 HTTPS 验证链接。
4. **模块化多悬浮窗桌面平台（DeskBox 风格纯 Rust 实现）**：统一 `WS_EX_NOREDIRECTIONBITMAP` DirectComposition 引擎，支持 16dp 桌面网格吸附与 12dp 边缘磁吸，内置真实文件夹收纳盒（支持多实例 `builtin.file_box:work` 与 `WM_DROPFILES` 拖入）、便签待办、硬件性能环、极简音乐卡片与 `XzClean` 清理胶囊。
5. **三区贴边窄态 + 双层 iOS 编辑态 + 展开页内联插件设置**：悬停窄态引入 `左 / 中 / 右` 三区锚定（组件可自由拖至最右侧、零右侧空白），展开页插件卡可直接展开调整主题、透明度、置顶、自启与默认尺寸。
6. **开源插件市场 & 全 AI Agent 开放目录**：支持代理 / TUN Fake-IP 环境下稳定直连 GitHub Raw 与 jsDelivr CDN 下载安装插件，软件目录开箱自带 `plugins/`、`data/`、`ai/` 与 `--ai-context` CLI。

---

## 软件文件夹结构（自包含、零 C 盘散落）

无论是安装包版还是绿色便携版，打开安装目录即可一目了然：

```text
XzIsland/
├── xz-island.exe                  # 纯 Rust 单文件主程序
├── plugins/                       # 独立插件目录（彻底脱离 AppData，AI 与用户可直接写入）
│   ├── README.md                  # 插件规范速查
│   └── _example-status-card/      # 默认禁用的参考示例插件
│       └── manifest.toml
├── data/                          # 用户数据与配置（覆盖升级安装时自动保留）
│   ├── config.toml                # 主配置（首次运行自动从旧 %APPDATA%\XzIsland 无损迁移）
│   ├── shelf.toml                 # 文件中转架持久化列表
│   ├── notes.toml                 # 快捷速记便签持久化列表
│   └── lyrics/                    # 本地 LRC 歌词缓存
├── ai/                            # 软件内置 AI 上手引导包
│   ├── AI_QUICKSTART.md           # 给任意 AI Agent 的零门槛开发/插件上手手册
│   ├── plugin-manifest.schema.json# 插件 manifest.toml JSON Schema
│   ├── config.schema.json         # config.toml 结构说明
│   └── prompts/                   # TOML / MCP / WASM / 源码维护 Prompt 模板
└── docs/                          # LICENSE / README.md / CHANGELOG.md
```

> 支持环境变量覆盖：`XZISLAND_HOME`（指定整个数据/插件/AI 根目录）、`XZISLAND_PLUGINS_DIR`（单独指定插件目录）。若软件被安装到只读系统目录（如 `Program Files`），将自动安全回退至 `%LOCALAPPDATA%\XzIsland`。

---

## 安装与使用

### 方式一：安装包（推荐，支持自由选盘符与保留配置覆盖升级）
前往 [GitHub Releases](https://github.com/XiaozhuangXzsg/XzWinTools/releases) 下载最新 `XzIsland-Setup-v*-x64.exe`，默认安装到 `%LOCALAPPDATA%\Programs\XzIsland`（免管理员权限，可自定义路径，覆盖升级自动保留 `plugins/` 与 `data/`）。

### 方式二：绿色便携版
下载 `XzIsland-Portable-v*-x64.zip` 解压到任意文件夹，直接运行 `xz-island.exe`。

### 常用命令行

```powershell
# 查看版本与自检配置/插件
.\xz-island.exe --version
.\xz-island.exe --check-config

# 直接打开独立原生设置中心
.\xz-island.exe --settings

# 输出结构化 JSON 供任意 AI Agent 快速理解当前安装状态与真实路径
.\xz-island.exe --ai-context

# 打印内置 AI 开发 Prompt（支持 toml / mcp / wasm / repo）
.\xz-island.exe --print-prompt toml
.\xz-island.exe --print-prompt repo
```

---

## 给开发者与 AI Agent 的快速入口

- **通用开发规范**：[AGENTS.md](AGENTS.md)
- **AI 快速上手与架构总览**：[docs/AI_ONBOARDING.md](docs/AI_ONBOARDING.md)
- **不同 AI 工具入口**：[CLAUDE.md](CLAUDE.md) · `.cursor/rules/xzisland.mdc` · `.github/copilot-instructions.md`
- **产品与视觉规格**：[docs/SPEC.md](docs/SPEC.md) · [docs/DESIGN.md](docs/DESIGN.md)
- **插件 Agent 指南**：[docs/PLUGIN_AGENT_PROMPT.md](docs/PLUGIN_AGENT_PROMPT.md)
- **新版本打包与 GitHub Release 发版流程**：[docs/RELEASE_GUIDE.md](docs/RELEASE_GUIDE.md)

---

## 本地从源码构建与打包

前置需求：Windows 10/11 + Rust stable MSVC 工具链；如需本地打包 `.exe` 安装包，额外安装 Inno Setup 6（`winget install JRSoftware.InnoSetup`）。

```powershell
# 1. 静态检查与全仓测试
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 2. 编译 Release 并产出安装包 + 便携 Zip + SHA256SUMS.txt
# 若宿主机 PowerShell 禁用了本地脚本执行，可改用 -ExecutionPolicy Bypass 启动
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```

产物位于 `dist/`：
- `dist/XzIsland-Setup-v<version>-x64.exe`（Inno Setup 中文安装程序）
- `dist/XzIsland-Portable-v<version>-x64.zip`（绿色便携包）
- `dist/SHA256SUMS.txt`

---

## 许可协议

本项目采用 [MIT License](LICENSE) 开源。
