# XzWinTools (`XzIsland Native`) — 纯 Rust 工程与 AI 协同总规范

本项目是面向 Windows 10/11 的 **100% 纯 Rust 原生极简液态玻璃灵动岛与开放插件平台**（彻底无 WebView2 / Node.js / HTML / `iced` 依赖）。设计灵感源于 `AsamiAkito/wisland`，全栈统一采用 **Win32 + DirectComposition (`WS_EX_NOREDIRECTIONBITMAP`) + Direct2D/DirectWrite + D3D11 HLSL（灵动岛主渲染、桌面悬浮窗与按需独立设置中心）+ TOML/MCP/WASM 插件体系**。

仓库：`https://github.com/XiaozhuangXzsg/XzWinTools`

---

## 1. 目录职责矩阵

| 路径 | 职责 | 说明 |
| :--- | :--- | :--- |
| `AGENTS.md`, `CLAUDE.md`, `.cursor/`, `.github/` | 工程总规范、AI Onboarding 与 CI/Release 工作流 | 保持多 AI 入口一致，单一事实来源 |
| `docs/` | 产品规格 `SPEC.md`、视觉规范 `DESIGN.md`、AI 上手指南 `AI_ONBOARDING.md`、发版指南 `RELEASE_GUIDE.md` | 里程碑迭代建议同步更新 `CHANGELOG.md` 与 `docs/HANDOFF.md` |
| `crates/xz-core/` | 三态状态机、物理弹簧、`FramePacer`、自包含路径/迁移、TOML 配置、`UiNode` AST | 配置结构变动需保证旧 TOML 反序列化向后兼容 |
| `crates/xz-bridges/` | 纯 Rust Win32/WinRT 原生能力（SMTC、CoreAudio、歌词、`updater`、`sysinfo`、剪贴板、隐私、蓝牙与 2.4G HID 外设电量、通知） | 未打包无 Package Identity 时绝不允许 panic |
| `crates/xz-plugins/` | 独立 `plugins/` 扫描、防穿越校验、AI Prompt 模板 | 严禁路径穿越、内网/非 HTTPS 外联与硬编码密钥 |
| `crates/xz-render/` | Win32 + DirectComposition 凹弧毛玻璃 + D3D11 HLSL 液态玻璃 + Direct2D/DirectWrite 高刷主岛、悬浮窗与托盘弹窗 | 严格还原 `docs/DESIGN.md` 与 `.stitch/designs/` 定义比例与字体回退链 |
| `crates/xz-settings/`, `crates/xz-app/` | 后台系统托盘 + 按需独立纯原生 Win32/DComp 设置中心（左 208px 实时磨砂/液态折射 · 右直切纯实体）+ 可执行入口与 AI CLI | `--settings` 关闭即释放内存；`--ai-context` 提供运行时自省 |
| `packaging/`, `scripts/` | 软件内置 `ai/` 引导包、默认禁用示例插件、Inno Setup 脚本与构建发版脚本 | 打包时直接输出自包含目录结构 |

---

## 2. 视觉审美与设计红线（Mandatory）

- **设计流水线**：界面与交互大改优先通过 Stitch 生成视觉基准并归档至 `.stitch/designs/` 与 `docs/DESIGN.md`。
- **硬性审美红线**：
  - 禁用 `Inter` 字体、禁用通用衬线体、禁用廉价紫粉霓虹渐变、禁用 UI Emoji；
  - 数字展示统一使用等宽数字（`Cascadia Mono` / `tabular-nums`）；
  - **`#000000` 仅允许用于「纯黑物理刘海 (`PureBlack`)」与「暗夜纯黑毛玻璃 (`PureBlackGlass`)」主题**，常规卡片与文本禁止退化为死黑堆砌。

---

## 3. 自包含运行目录约定

软件安装/解压运行后，默认以程序所在可写目录作为根目录（支持环境变量 `XZISLAND_HOME` 与 `XZISLAND_PLUGINS_DIR` 覆盖，若运行于只读系统目录则自动回退到 `%LOCALAPPDATA%\XzIsland`）：

- `<root>/plugins/`：独立外部插件目录（彻底脱离 `%APPDATA%`）
- `<root>/data/`：`config.toml`、`shelf.toml`、`notes.toml`、`lyrics/`（首次运行自动无损迁移旧 `%APPDATA%\XzIsland`）
- `<root>/ai/`：给人类与 AI Agent 随包携带的 `AI_QUICKSTART.md`、`*.schema.json` 与 Prompt 模板

---

## 4. 常用命令（Windows PowerShell）

```powershell
# 若新终端找不到 Cargo
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

# 格式、静态检查与全仓测试（离线环境可追加 --offline）
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 编译单文件桌面程序
cargo build --release -p xz-app

# CLI 快速冒烟
.\target\release\xz-island.exe --version
.\target\release\xz-island.exe --check-config
.\target\release\xz-island.exe --ai-context
.\target\release\xz-island.exe --print-prompt repo

# 本地一键构建安装包 (.exe) + 便携包 (.zip) + SHA256SUMS.txt
.\scripts\build-release.ps1
```

---

## 5. Windows 原生底层已知陷阱（Gotchas）

1. **中文字体方框（Tofu）**：
   - DirectWrite 中 Windows 11 现代黑体注册族名为 `"Segoe UI Variable Text"`（并非 `"Segoe UI Variable"`），并配合 `IDWriteFactory2::CreateFontFallbackBuilder` 串联 `Noto Sans SC` 与 `Cascadia Mono`；
   - 设置中心已彻底移除 `iced`/wgpu，直接复用 `xz-render::dcomp::Graphics` 的 DirectWrite 混排回退链（零中文方框），弹窗输入框采用原生 Win32 `EDIT` 控件支持中文 IME。
2. **自定义凹弧与胶囊上角裁剪**：`DwmSetWindowAttribute` 无法裁剪顶边内凹耳翼；主岛使用 `SetWindowRgn` 时，胶囊顶部离散扫描线需用相邻行并集防止左上/右上角出现缺口。
3. **无焦点置顶防打扰与 OLE 拖放**：主岛窗口必须携带 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`，微刘海空白外区动态开启 `WS_EX_TRANSPARENT`；主岛线程使用 STA `OleInitialize` 注册 `IDropTarget`，仅在外部文件拖至顶边时临时抬起穿透。
4. **0 FPS 事件休眠与动态时钟精度**：隐藏态贴顶微刘海（`Dormant + !peek_pinned`）与静止悬浮窗/设置窗必须进入 `MsgWaitForMultipleObjectsEx` 事件阻塞休眠；`timeBeginPeriod(1)` 仅在动画、拖拽或 450ms 动态背景活跃窗口内启用，静止立即调用 `timeEndPeriod(1)` 归还系统时钟精度。
5. **Windows Toast 通知权限**：未打包无 Package Identity 时调用 `UserNotificationListener` 会失败，必须优雅降级至内部队列，禁止 panic。
6. **PowerShell 5.1 语法**：编写/运行宿主机脚本时避免依赖仅 PowerShell 7+ 才有的 `&&`/`||`，统一使用 `;` 与 `$LASTEXITCODE` 检查。
