# XzIsland Native (`XzWinTools`)

100% 纯 Rust 原生极简液态玻璃 Windows 10/11 灵动岛与开放插件平台（零 WebView2 / Node.js / HTML 依赖）。

- **底层栈**：Win32 + DirectComposition + Direct2D / DirectWrite（灵动岛主渲染）+ `iced` / `wgpu`（按需启动的独立设置中心）+ TOML / MCP / WASM 插件协议
- **开源仓库**：`https://github.com/XiaozhuangXzsg/XzWinTools`
- **当前版本**：`v3.0.0`（MIT License）

![XzIsland Native v3.0 Liquid Glass & Marketplace](docs/design-refs/stitch-v30-liquid-settings.png)
![XzIsland Temp & DNS Cleaner Widget](docs/design-refs/stitch-v30-cleaner-widget.png)

---

## 核心特性

1. **三态双形态灵动岛**：支持「贴顶内凹耳翼刘海 (`Notch`)」与「悬空全圆角胶囊 (`Capsule`)」实时拖拽撕离/吸附变形；空闲贴顶细边维持 **0 FPS 事件阻塞休眠**，交互/律动时动态升频至原生高刷（最高 240Hz）。
2. **无缝融腔媒体中枢（「声枢」MediaDeck）**：通过 Windows SMTC + CoreAudio 识别 QQ 音乐、网易云音乐、Spotify 等播放器，支持 6 种音乐动效（专辑轮廓光晕、极光波浪、频谱律动、同心声波、丝绸光带、极简纯净）、Apple 风格 7 行弹性同步歌词与沉浸听歌胶囊。
3. **无感增强与效率工作台（全部可开关定制）**：
   - 无感增强：音量变化 1.6s 瞬态 HUD、`ConsentStore` 麦摄隐私指示微点、低频蓝牙电量探测、剪贴板 2FA 验证码 5s 识别直达；
   - 效率工作台（`Workbench`）：专注番茄钟、支持桌面拖入 (`WM_DROPFILES`) 的文件中转架、快捷速记便签；
   - 连续惯性剪贴板：支持滚轮与鼠标左键拖拽滑动。
4. **真 · Apple 液态玻璃独立设置中心**：按 iOS 26 / macOS Tahoe 折射光学重塑，彻底去除刺眼亮白硬框，选中胶囊采用银蓝折射渐变与 240Hz 果冻动效；内置 5 套视觉风格（含 **「磨砂分体」**）。
5. **独立插件悬浮窗 & GitHub 开源插件市场**：已安装插件可一键另起独立液态玻璃悬浮窗（`xz-island.exe --widget <id>`，双态折叠变形、5 主题独立持久化）；支持 GitHub Raw + jsDelivr CDN 双源下载、SHA-256 校验、本地文件夹导入及投稿插件 PR；随包预装首个官方插件 **「极净清道夫」（免手动管理员清理 `%TEMP%` 与刷新 DNS）**。
6. **全 AI Agent 开放友好的独立目录结构**：不把插件藏在隐蔽的 `%APPDATA%` 目录下，软件文件夹内开箱即带 `plugins/`、`data/`、`ai/` 与 `--ai-context` CLI。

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
