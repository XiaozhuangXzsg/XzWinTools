# GitHub Copilot Instructions for XzIsland Native (`XzWinTools`)

XzIsland Native is a 100% pure Rust Windows 10/11 Dynamic Island & plugin platform built with Win32, DirectComposition, Direct2D/DirectWrite (`crates/xz-render`), `iced`/wgpu (`crates/xz-settings`), and declarative TOML/MCP/WASM plugins (`crates/xz-plugins`).

Read `AGENTS.md` and `docs/AI_ONBOARDING.md` for architecture details.

## Non-Negotiable Rules
- Never add WebView2, Node.js, or HTML runtime dependencies. Keep external crate additions minimal and justify any dependency change.
- Runtime files belong under the portable app root: `plugins/` (standalone plugin directory), `data/` (`config.toml`, `shelf.toml`, `notes.toml`, `lyrics/`), and `ai/` (bundled AI quickstart/schemas). Respect `XZISLAND_HOME` and `XZISLAND_PLUGINS_DIR`.
- Font safety on Windows: `iced 0.13` cannot rasterize CJK glyphs from OpenType CFF2 variable fonts (`NotoSansSC-VF.ttf`); keep static `Microsoft YaHei UI` / `DengXian` fallbacks in `xz-settings`. DirectWrite in `xz-render` must target `"Segoe UI Variable Text"` with `IDWriteFactory2` fallback chains.
- Keep dormant notch windows at `0 FPS` event sleep (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`) and degrade gracefully when WinRT APIs lack Package Identity.
- Verify every change with:
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
- For releases, align `Cargo.toml` (`[workspace.package].version`), `packaging/installer.iss` (`MyAppVersion`), and `CHANGELOG.md`.
