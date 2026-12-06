# 参与贡献 XzIsland Native (`CONTRIBUTING.md`)

欢迎人类开发者与各类 AI Coding Agent 参与贡献！

## 1. 本地开发环境准备

1. 安装 Windows 10/11 与 Rust stable MSVC 工具链（`rustup`）。
2. 如需在本地构建 `.exe` 安装包，额外安装 Inno Setup 6：
   ```powershell
   winget install --id JRSoftware.InnoSetup -e
   ```
3. 克隆仓库并验证构建：
   ```powershell
   git clone https://github.com/XiaozhuangXzsg/XzWinTools.git
   cd XzWinTools
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```

## 2. Crate 分层职责

| Crate | 职责 |
| :--- | :--- |
| `crates/xz-core` | 状态机、物理弹簧、`FramePacer`、自包含路径与配置管理、`UiNode` AST |
| `crates/xz-bridges` | 纯 Rust Win32/WinRT 原生采集（SMTC、CoreAudio、歌词、更新检查、`sysinfo`、剪贴板、隐私灯、蓝牙、通知） |
| `crates/xz-plugins` | 独立 `plugins/` 扫描、权限/路径安全校验、AI Agent Prompt 模板 |
| `crates/xz-render` | Win32 + DirectComposition 凹弧毛玻璃与 Direct2D/DirectWrite 主岛渲染 |
| `crates/xz-settings` | 系统托盘 + 按需独立 `iced/wgpu` 设置中心 |
| `crates/xz-app` | 主入口、CLI（`--settings` / `--check-config` / `--ai-context` / `--print-prompt` / `--version`） |

## 3. 提交前检查清单

- 修改代码后必须通过 `cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings` 与 `cargo test --workspace`。
- UI 与样式变动需遵守 [AGENTS.md](AGENTS.md) 中的极简审美红线与中文字体防方框要求（禁止向 `iced` 传入 CFF2 可变字体；DirectWrite 必须使用 `"Segoe UI Variable Text"` 等真实注册族名）。
- 若涉及版本号或对外行为变化，请同步更新 [CHANGELOG.md](CHANGELOG.md) 与内置 `packaging/bundle/ai/` 文档。
