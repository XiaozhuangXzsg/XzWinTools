# CLAUDE.md

本文件为 **Claude Code** 与兼容 `CLAUDE.md` 的 AI 编码助手提供项目入口；完整通用规范以仓库根目录 [AGENTS.md](AGENTS.md) 与 [docs/AI_ONBOARDING.md](docs/AI_ONBOARDING.md) 为单一事实来源。

## 项目概览

- **项目名称**：XzIsland Native（`XiaozhuangXzsg/XzWinTools`）
- **定位**：100% 纯 Rust 原生 Windows 10/11 灵动岛与插件平台（无 WebView2 / Node / HTML）
- **安装目录自包含约定**：程序运行根目录下的 `plugins/`（独立插件目录）、`data/`（配置/中转架/速记/歌词）与 `ai/`（内置 AI 引导包）；可通过 `XZISLAND_HOME` 与 `XZISLAND_PLUGINS_DIR` 覆盖。

## 常用开发与验证命令（Windows PowerShell）

```powershell
# 如果 Cargo 不在默认 PATH
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 离线环境下统一追加 --offline
cargo build --release -p xz-app
.\target\release\xz-island.exe --version
.\target\release\xz-island.exe --ai-context
.\target\release\xz-island.exe --check-config
```

## 修改代码时的关键红线

1. **禁止引入 WebView / Node / Electron / `iced`**：全栈 UI（主岛、悬浮窗、独立设置中心）统一通过 `crates/xz-render` 与 `crates/xz-settings` 的纯原生 Win32 + DirectComposition + Direct2D/DirectWrite + HLSL 渲染。
2. **中文字体防方框（Tofu）**：DirectWrite 中 Win11 字体族名必须写 `"Segoe UI Variable Text"` 并配合 `IDWriteFactory2` 回退链（`Noto Sans SC` + `Cascadia Mono`）；设置中心复用同一套 DirectWrite 管线，弹窗文本输入使用 Win32 原生 `EDIT` 控件。
3. **无焦点置顶 & 0 FPS 休眠**：主岛必须保持 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`，静止贴顶细边不空转刷新。
4. **发版规范**：使用 `.\scripts\release.ps1` 或阅读 [docs/RELEASE_GUIDE.md](docs/RELEASE_GUIDE.md)，每次发版需同步更新 `Cargo.toml`、`packaging/installer.iss` 与 `CHANGELOG.md`。
