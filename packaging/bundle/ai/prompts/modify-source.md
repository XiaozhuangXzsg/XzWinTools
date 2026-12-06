# XzIsland Native 源码修改与发版 Prompt

请帮我维护和更新开源项目 **XzIsland Native**（仓库：`https://github.com/XiaozhuangXzsg/XzWinTools`）。

请先依次阅读仓库根目录文档：
1. `AGENTS.md`（总规范与审美/字体/休眠红线）
2. `docs/AI_ONBOARDING.md`（Crate 分层与常见修改配方）
3. `docs/RELEASE_GUIDE.md`（打包与 GitHub Release 发版流程）

工作要求：
- 严格保持 100% 纯 Rust 原生技术栈（Win32 + DirectComposition + Direct2D + iced），不引入 WebView/Node。
- 完成后运行 `cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`。
- 如需发布更新，同步修改 `Cargo.toml` 版本、`packaging/installer.iss` 版本与 `CHANGELOG.md`，并运行 `.\scripts\release.ps1 -Version <X.Y.Z>` 产出新安装包与便携包。

本次改动需求：<填写你要新增或优化的功能>
