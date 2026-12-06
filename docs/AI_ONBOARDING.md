# XzIsland Native AI Onboarding & Architecture Guide (`docs/AI_ONBOARDING.md`)

本指南面向所有接手本项目的 AI Coding Agent（Claude Code、Codex、Antigravity、Cursor、Copilot、T3 Code 等）及人类开发者，帮助你在 2 分钟内看懂目录、跑通编译、定位改动点并安全发布新版本。

---

## 1. 五秒钟全局图景

- **语言与定位**：100% 纯 Rust（Edition 2021）Windows 10/11 原生灵动岛与插件扩展平台。
- **双渲染进程模型**：
  1. 主守护进程（`xz-island.exe`）：系统托盘 + Win32/DirectComposition + Direct2D/DirectWrite 主灵动岛与托盘右键弹窗；
  2. 设置中心子进程（`xz-island.exe --settings`）：按需启动独立 `iced`/`wgpu` 窗口，关闭即释放 GPU/CPU 资源。
- **自包含安装布局**（彻底脱离 `%APPDATA%`）：
  - `<软件根目录>/xz-island.exe`
  - `<软件根目录>/plugins/`（外部插件根目录，支持热重载）
  - `<软件根目录>/data/`（`config.toml`、`shelf.toml`、`notes.toml`、`lyrics/`）
  - `<软件根目录>/ai/`（发行包内置给 AI 阅读的引导包与 JSON Schema）
  - 可用环境变量 `XZISLAND_HOME`、`XZISLAND_PLUGINS_DIR` 覆盖，只读目录自动回退到 `%LOCALAPPDATA%\XzIsland`。

---

## 2. Crate 分层与关键文件索引

| Crate | 核心文件 | 职责说明 |
| :--- | :--- | :--- |
| `crates/xz-core` | `config.rs` | `AppConfig`、自包含路径解析（`app_root_dir`/`plugins_dir`/`app_data_dir`/`ai_dir`）、旧 AppData 无损迁移、文件架/速记持久化 |
| `crates/xz-core` | `state.rs` | `RuntimeSnapshot`、三态状态机（`Dormant`/`HoverPeek`/`ExpandedPanel`）、`NotchTab`、媒体会话清洗与播放器白名单 |
| `crates/xz-core` | `frame_pacer.rs` | 动态/手动刷新率预算与 `0 FPS` 事件休眠判定 |
| `crates/xz-core` | `ui_ast.rs` | 插件声明式渲染原语 `UiNode`、权限与 HTTPS 安全校验 |
| `crates/xz-bridges` | `media.rs` / `lyrics.rs` | WinRT SMTC 媒体采集、LRC 缓存（`data/lyrics`）与 WinHTTP 在线歌词检索 |
| `crates/xz-bridges` | `updater.rs` | 零新增依赖 WinHTTP GitHub Releases 最新版本检查与版本号比对 |
| `crates/xz-bridges` | `system.rs` / `clipboard.rs` / `audio_devices.rs` / `privacy.rs` / `bluetooth.rs` / `notifications.rs` | CPU/内存/网络/音量、剪贴板与 2FA OTP 识别、音频设备切换、麦摄 `ConsentStore`、蓝牙电量、Toast 探测 |
| `crates/xz-plugins` | `loader.rs` / `prompt_templates.rs` | `plugins/` 目录扫描、路径防穿越校验、给 AI Agent 提供的插件/源码维护 Prompt 模板 |
| `crates/xz-render` | `dcomp.rs` / `renderer.rs` / `window.rs` / `panel_icons.rs` / `tray_popup.rs` | DirectComposition 裁剪、Direct2D/DirectWrite 绘制、动画弹簧、命中测试与托盘弹窗 |
| `crates/xz-settings` | `window.rs` / `ui/theme.rs` / `ui/widgets.rs` / `tray.rs` | 系统托盘菜单与 `iced` 设置中心 6 大页签（含「磨砂分体」主题、工作台开关、字体预设与关于页更新检查） |
| `crates/xz-app` | `main.rs` | 启动入口、单实例互斥、CLI（`--version` / `--check-config` / `--ai-context` / `--print-prompt` / `--settings`） |

---

## 3. 常见二次开发任务修改路径速查

1. **给用户新增一个可配置开关或滑块**：
   - 在 `crates/xz-core/src/config.rs` 对应结构体加字段（务必带 `#[serde(default = "...")]` 和 `sanitize()` 边界约束）；
   - 若影响主岛显示，在 `crates/xz-render/src/renderer.rs` / `window.rs` 消费；
   - 在 `crates/xz-settings/src/window.rs` 添加设置控件（自动调用 `persist_and_broadcast()` 同步主岛）。
2. **新增悬停胶囊微模块或工作台工具**：
   - 在 `crates/xz-core/src/config.rs` 扩展 `PeekModuleKind` 或 `ToolboxConfig`；
   - 同步补齐 `crates/xz-settings/src/ui/widgets.rs`、 `crates/xz-settings/src/window.rs` 与 `crates/xz-render/src/renderer.rs` 的穷尽匹配。
3. **开发新插件（无需重新编译主程序）**：
   - 直接在 `plugins/<slug>/manifest.toml` 创建清单（可参照 `packaging/bundle/ai/plugin-manifest.schema.json` 或安装后的 `ai/` 目录）；
   - 在设置中心「插件中心」点击「热重载插件」，或向主窗口广播重载信号。
4. **打包与发布新版本**：
   - 详见 [docs/RELEASE_GUIDE.md](RELEASE_GUIDE.md) 或直接执行 `.\scripts\release.ps1 -Version <X.Y.Z>`。

---

## 4. 关键技术陷阱（动手前必看）

1. **中文方框乱码（Tofu）**：`iced 0.13` 无法光栅化 CFF2 可变字体 `NotoSansSC-VF.ttf`，修改 `xz-settings` 字体回退必须保留静态 `Microsoft YaHei UI` / `DengXian`；`dcomp.rs` 调用 DirectWrite 时 Win11 字体族名是 `"Segoe UI Variable Text"`，不能简写为 `"Segoe UI Variable"`。
2. **Caps / 胶囊圆弧裁剪**：修改胶囊窗口区域需保持 `region_row_span` 扫描线并集逻辑，避免左右上角出现切口。
3. **`WDA_EXCLUDEFROMCAPTURE`**：主岛默认开启防截屏隐藏，自动化截图抓不到主岛浮层，UI 验收需在物理桌面查看。
4. **Shell 兼容性**：项目内打包与维护脚本主要面向 Windows PowerShell（兼容 PowerShell 5.1 与 PowerShell 7+），编写脚本请使用 `;` 与 `$LASTEXITCODE` 检查，不要假定 Bash 特性。
