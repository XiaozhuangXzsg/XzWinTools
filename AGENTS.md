# XzWinTools (`XzIsland`) — 双 AI 协同开发规范

本项目是一个面向 Windows 10/11 的 **macOS / iOS 极简液态玻璃（Liquid Glass）灵动岛与桌面小组件插件平台**，采用 **Tauri v2（Rust 后端）+ React / TypeScript / Tailwind CSS / Motion（前端与插件）**。

本文件是 **Antigravity** 与 **Codex** 共同遵守的单一事实来源。

---

## 1. 目录所有权矩阵（严格隔离，防冲突）

| 目录 | 职责 | 写入主导方 | 协同约束 |
| :--- | :--- | :--- | :--- |
| `AGENTS.md`, `docs/` | 工程规范、产品规格、视觉规范、交接单 | Antigravity 主维护，双方更新 `docs/HANDOFF.md` | 里程碑结束必更新 `HANDOFF.md` |
| `packages/contract/` | 前后端 IPC Commands、事件、PluginManifest 类型与校验 | 共同遵守 | Phase 0 由 Antigravity 定初版；Phase 1 由 Codex 通过 `tauri-specta` 自动对齐 |
| `packages/plugin-sdk/` | `IslandSDK` 客户端上下文、`definePlugin` 与 `@xz-island/ui` 液态玻璃原语 | Antigravity | Codex 负责权限边界与沙箱安全审计 |
| `apps/shell/` | 灵动岛主外壳、独立悬浮窗宿主、设置中心与浏览器原型舞台 | Antigravity | 必须保留 `HostBridge` 抽象，保证纯浏览器 Mock 模式与 Tauri 模式均可运行 |
| `plugins/` | 4 大官方标杆 L1 插件 | Antigravity（UI）+ Codex（Rust 底层能力） | 与第三方插件同构 |
| `src-tauri/` | Tauri v2 核心、Win32/WinRT 桥接、多窗口调度、插件运行时 | **Codex 独占** | Antigravity 在并行阶段严禁直接改写 `src-tauri/`；需要新能力时写入契约与 `HANDOFF.md` |

---

## 2. 视觉审美与设计流水线约束（Mandatory）

- **Antigravity UI 开发流水线**：所有前端界面、插件 UI 与视觉改动必须遵循 `taste-design` + `impeccable` + `ui-ux-pro-max` + Stitch MCP（`enhance-prompt` -> `stitch::manage-design-system` -> `stitch::generate-design` -> `stitch::react-components`），并在真实浏览器渲染截图中核验通过后方可交付。
- **Codex 视觉边界**：Codex **禁止**擅自修改 `docs/DESIGN.md`、`apps/shell/src/styles/liquid-glass.css` 或前端布局与视觉 Token；`docs/DESIGN.md` 是唯一视觉权威。
- **硬性审美红线**：禁用 `Inter` 字体、禁用通用衬线体、禁用纯黑 `#000000`、禁用廉价紫粉霓虹渐变与外部光晕、禁用 UI 中的 Emoji、数字展示统一使用 `tabular-nums`。

---

## 3. Pebrel + Codex 联动与 ChatGPT Plus 省额度规则

本项目采用 **Git Worktree 并行 + Pebrel 终端联动 Codex** 模式：
- 主目录 `d:\Project\XzWinTools`：`feat/ui` 分支（Antigravity 主导）。
- 核心 Worktree `d:\Project\XzWinTools-core`：`feat/core` 分支（Codex 主导，运行 `scripts/setup-worktrees.ps1` 创建）。

### 3.1 Pebrel 派单标准命令
```powershell
pebrel agent list
pebrel agent paste codex --from-file docs/HANDOFF.md --wait
pebrel agent read codex --lines 120
```

### 3.2 Plus 订阅三级选模策略（严禁开 `Fast` / `service_tier = "priority"`）
- **轻量级（脚手架、单测、clippy 修复、样板代码）**：
  `codex -m gpt-6-luna -c model_reasoning_effort="low"`（或 `"medium"`）
- **主力级（约 80% 任务：Tauri Commands、SMTC/sysinfo/clipboard 桥接、Manifest 解析）**：
  `codex -m gpt-6.2-sol -c model_reasoning_effort="medium"`（简单模块可用 `"low"`）
- **攻坚级（仅 5–10% 硬核 Win32 问题：WorkerW 贴桌面抗 Win+D、穿透竞态、Sparse Package）**：
  `codex -m gpt-6.2-sol -c model_reasoning_effort="high"` 或 `codex -m gpt-6.2-astra -c model_reasoning_effort="medium"`

> 上下文卫生：单次只派一个边界清晰的原子任务，避免让 Codex 反复探索前端代码或长对话滚雪球。

---

## 4. 常用命令（Windows PowerShell 必读）

> [!CAUTION]
> 本机 PowerShell 执行策略禁止直接运行 `npm.ps1` / `npx.ps1`。**所有终端命令必须使用 `npm.cmd` 与 `npx.cmd`**。

```powershell
# 安装全仓依赖
npm.cmd install

# 启动浏览器可交互视觉原型
npm.cmd run dev

# 全仓 TypeScript 类型检查
npm.cmd run typecheck

# 运行 Vitest 单元测试
npm.cmd run test

# 前端生产构建
npm.cmd run build

# Phase 1 Rust 门禁（在 src-tauri/ 或 core worktree 下运行）
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

---

## 5. Windows 已知底层陷阱（Gotchas）

1. **无焦点置顶防打扰**：主灵动岛窗口必须同时设置 `WS_EX_NOACTIVATE` 与 `WS_EX_TOOLWINDOW`，避免点击媒体暂停或切换按钮时抢走当前编辑器/游戏焦点，同时不出现在 `Alt+Tab` 与任务栏。
2. **精准点击穿透（Hit-Testing）**：由于胶囊展开/收起尺寸变化，推荐固定透明宿主安全包围盒，由前端通过 IPC 上报当前可见胶囊的精确 `Rect`，Rust 侧结合鼠标指针轮询或 `WM_NCHITTEST` 动态切换 `WS_EX_TRANSPARENT`，确保胶囊外空白区 100% 穿透到底层浏览器标签页。
3. **全屏自动隐身**：通过 Win32 `SHQueryUserNotificationState`（检测 `QUNS_BUSY` / `QUNS_RUNNING_D3D_FULL_SCREEN` / `QUNS_PRESENTATION_MODE`）结合前台窗口矩形与屏幕尺寸比对，检测到全屏游戏或全屏视频时平滑隐身。
4. **Windows Toast 通知监听权限**：WinRT `UserNotificationListener` 必须具备 **Package Identity**（MSIX 或 Sparse Package 外部位置清单）。无 Identity 时必须优雅降级至内部通知总线 + Webhook/UIA 兜底，绝不允许 panic。
5. **独立悬浮窗「贴桌面层」抗 `Win+D`**：挂载贴桌面层时需谨慎处理桌面 `Progman` / `WorkerW` 层级与 `WM_WINDOWPOSCHANGING` 拦截，避免按下 `Win+D` 显示桌面时悬浮小组件被最小化。
