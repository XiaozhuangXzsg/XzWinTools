# XzWinTools (`XzIsland Native`) — 纯 Rust 双 AI 协同规范

本项目是一款面向 Windows 10/11 的 **100% 纯 Rust 原生极简液态玻璃灵动岛与拓展插件平台**（彻底无 WebView / Node / HTML 依赖），借鉴 `AsamiAkito/wisland` 的三态贴顶平滑凹弧交互，底层采用 **Win32 + DirectComposition + Direct2D/DirectWrite（灵动岛主渲染）+ Iced/wgpu（按需独立原生设置中心）+ TOML/MCP/WASM 沙箱插件**。

本文件是 **Antigravity** 与 **Codex** 共同遵守的单一事实来源。

---

## 1. 目录所有权矩阵（严格隔离，防冲突）

| 目录 | 职责 | 写入主导方 | 协同约束 |
| :--- | :--- | :--- | :--- |
| `AGENTS.md`, `docs/` | 工程规范、产品规格、视觉规范、AI 插件 Prompt、交接单 | Antigravity 主维护，双方更新 `docs/HANDOFF.md` | 里程碑结束必更新 `docs/HANDOFF.md` |
| `crates/xz-core/` | 三态状态机、物理弹簧、智能/手动帧率引擎、TOML 配置、声明式 `UiNode` AST | Antigravity 主导 | Codex 只读消费，契约变动需写入 `HANDOFF.md` |
| `crates/xz-bridges/` | 纯 Rust Win32/WinRT 原生能力（SMTC、CoreAudio、`sysinfo`、剪贴板、通知探测、全屏与电源） | Codex / 双方维护 | 严禁在无 Package Identity 时 panic |
| `crates/xz-plugins/` | 插件扫描器、安全校验、TOML 配置卡、MCP 桥接、AI Agent Prompt 模板、WASM 沙箱 | Antigravity + Codex（安全审计） | 严格校验路径防穿越与 HTTPS/命令白名单 |
| `crates/xz-render/` | **Win32 + DirectComposition 凹弧毛玻璃 + Direct2D/DirectWrite 高刷主岛渲染与命中测试** | **Codex 独占** | Antigravity 在并行阶段严禁直接改写 `crates/xz-render/` |
| `crates/xz-settings/`, `crates/xz-app/` | **后台系统托盘 + 按需独立 `iced` 设置中心 + 可执行入口** | **Antigravity** | 必须显式加载 `Microsoft YaHei UI` 中文字体防方框乱码 |

---

## 2. 视觉审美与设计流水线约束（Mandatory）

- **Antigravity UI 流水线**：所有视觉方案与界面调整必须遵循 `taste-design` + `impeccable` + Stitch MCP（`enhance-prompt` -> `stitch::generate-design` -> `docs/DESIGN.md` / `docs/design-refs/`）。
- **Codex 视觉边界**：Codex 在编写 `xz-render` 时必须严格还原 `docs/DESIGN.md` 定义的三态几何比例、贝塞尔内凹耳翼曲线、Obsidian Glass 配色、`Microsoft YaHei UI` + `Cascadia Mono` 字体及弹簧参数。
- **硬性审美红线**：禁用 `Inter` 字体、禁用通用衬线体、禁用廉价紫粉霓虹渐变、禁用 UI 中的 Emoji、数字展示统一使用等宽数字；针对灵动岛与主题系统本身，**`#000000` 仅允许用于用户显式要求的「纯黑物理刘海（PureBlack）」与「暗夜纯黑毛玻璃（PureBlackGlass）」主题**，常规卡片与文本仍禁止退化为全黑死黑堆砌。

---

## 3. 双 Worktree + Codex 省额度协作规则

- 主目录 `d:\Project\XzWinTools`：`feat/ui` 分支（Antigravity 主导）。
- 核心 Worktree `D:\Project\XzWinTools-core`：`feat/core` 分支（Codex 主导）。
- **离线编译策略**：由于 Codex `workspace-write` 沙箱阻断联网，宿主提前运行 `cargo fetch` 缓存依赖，Codex 运行命令统一带 `--offline` 且前置 `$env:USERPROFILE\.cargo\bin` 到 `PATH`。
- **Plus 订阅省额度**：默认使用 `codex -m gpt-6.2-sol -c 'model_reasoning_effort="medium"'`（仅 DirectComposition COM 疑难排错临时用 `"high"`），严禁开启 `Fast`。
- **双模型分工比例**：为合理分配配额并缓解 Gemini 额度压力，由 **Codex（`gpt-6.2-sol` / `gpt-6.2-astra`）** 承担约 **65%–70%** 工作量（`crates/xz-core` 状态与弹簧物理、`crates/xz-bridges`、`crates/xz-render` 图形/毛玻璃/动画与并发审阅）；**Gemini 4 Neon** 聚焦设置中心 UI 精细还原、Stitch 设计联动与全仓集成验收。

---

## 4. 常用命令（Windows PowerShell 必读）

```powershell
# 前置 Cargo PATH（新开终端如找不到 cargo 请先执行）
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

# 格式、静态检查与全仓单元测试（离线可用）
cargo --offline fmt --check
cargo clippy --offline --workspace --all-targets -- -D warnings
cargo test --workspace --offline

# 编译独立单文件原生桌面程序
cargo build --offline --release -p xz-app
# 产物：target\release\xz-island.exe

# 快速冒烟命令
.\target\release\xz-island.exe --check-config
.\target\release\xz-island.exe --print-prompt mcp
```

---

## 5. Windows 原生底层已知陷阱（Gotchas）

1. **中文字体方框（Tofu）**：DirectWrite 与 `iced` 默认英文字体均不含完整 CJK 字形，必须显式绑定 `Microsoft YaHei UI`（`C:\Windows\Fonts\msyh.ttc`）。
2. **自定义凹弧裁剪**：`DwmSetWindowAttribute` 圆角仅支持矩形/胶囊，顶部左右内凹弧耳翼必须使用 DirectComposition `IDCompositionDevice` + `CreateSwapChainForComposition`（或高精度 D2D 分层绘制）精确裁剪。
3. **无焦点置顶防打扰与零抢占**：主岛窗口必须携带 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`，且在微刘海空白外区动态启用 `WS_EX_TRANSPARENT`。
4. **0 FPS 事件休眠**：默认微刘海静态无动画时必须进入 `MsgWaitForMultipleObjectsEx` / 事件阻塞休眠，不准空转定时刷新消耗 GPU/CPU。
5. **Windows Toast 通知权限**：WinRT `UserNotificationListener` 需要 Package Identity，未打包运行必须优雅降级至内部队列，禁止 panic。
