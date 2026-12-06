# Changelog

本文档遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 与语义化版本规范，供用户查阅与 GitHub Actions 自动生成 Release 说明使用。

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
