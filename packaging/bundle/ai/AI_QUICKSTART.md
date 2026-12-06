# XzIsland Native · AI Agent 随包极速上手指南 (`ai/AI_QUICKSTART.md`)

欢迎任何 AI Coding Agent（Claude Code / Codex / Antigravity / Cursor / Copilot 等）接手与扩展 **XzIsland Native**。本目录随安装包/便携包直接下发在软件根目录 `ai/` 下，无需联网也能立刻理解目录结构、修改配置、创建插件或基于源码发布更新。

---

## 1. 先跑一条自省命令（强烈建议第一步执行）

在当前软件根目录运行：

```powershell
.\xz-island.exe --ai-context
```

你将立刻拿到精确 JSON，包含：
- `version` 与开源仓库地址（`https://github.com/XiaozhuangXzsg/XzWinTools`）
- 当前进程实际生效的 `app_root`、`plugins_dir`、`data_dir`、`config_path`、`ai_dir`、`lyrics_dir`
- 当前已识别加载的外部插件列表及状态
- 可直接调用的 CLI 指令清单（`--settings` / `--widget <plugin-id>` / `--check-config` / `--print-prompt` / `--version`）

---

## 2. 本软件文件夹目录结构（100% 自包含）

```text
<软件根目录>/
├── xz-island.exe                   # 纯 Rust 单文件主程序（主岛 + 设置中心双进程模型）
├── plugins/                        # 独立插件目录（彻底脱离 C 盘 %APPDATA%）
│   ├── README.md
│   ├── _example-status-card/       # 现成的 TOML 插件示例模板（可复制一份直接修改）
│   │   └── manifest.toml
│   └── temp-dns-cleaner/           # 官方悬浮窗插件：极净清道夫 (%TEMP% + DNS)
│       └── manifest.toml
├── data/                           # 用户配置与运行数据（升级保留，支持手动/AI 编辑）
│   ├── config.toml                 # 主配置文件（修改后可在设置中心点「热重载」生效）
│   ├── widgets.toml                # 独立插件悬浮窗位置、折叠与 5 套独立主题配置
│   ├── shelf.toml                  # 效率工作台 · 文件中转架列表（最多 32 项）
│   ├── notes.toml                  # 效率工作台 · 快捷速记便签（最多 50 项）
│   └── lyrics/                     # LRC 同步歌词本地缓存
├── ai/                             # 你正在阅读的内置 AI 上手引导包
│   ├── AI_QUICKSTART.md            # 本文件
│   ├── plugin-manifest.schema.json # 插件 manifest.toml JSON Schema
│   ├── config.schema.json          # data/config.toml 结构说明 Schema
│   └── prompts/                    # 4 套结构化 Prompt（TOML / MCP / WASM / 源码发版）
└── docs/                           # LICENSE / README.md / CHANGELOG.md
```

环境变量覆盖（可选，方便多实例开发或测试）：
- `XZISLAND_HOME`：覆盖整个自包含根目录
- `XZISLAND_PLUGINS_DIR`：单独指定 `plugins/` 目录

---

## 3. 帮用户写插件的三步操作

1. 在同级 `plugins/<plugin-slug>/` 新建 `manifest.toml`（可先参考 `plugins/_example-status-card/manifest.toml` 和 `ai/plugin-manifest.schema.json`）；
2. 严守审美与安全边界：
   - **禁止使用 Emoji**，文案内敛简洁，数值适配等宽数字显示；
   - `id` 必须小写反向域名格式（如 `com.custom.github_stars`）；
   - `entry` 必须是插件目录内相对文件（如 `"manifest.toml"`），严禁 `..` 路径穿越；
   - 任何外链 URL 必须是公开 `https://`，严禁 `http://`、`localhost` 或内网 IP；
   - 严禁硬编码 API Key / Token；
3. 提醒用户在 **设置中心 → 插件中心 → 热重载插件**（或直接查看 `xz-island.exe --ai-context` 验证插件已被识别）。

---

## 4. 帮开发者修改源码与发布新版本

开源仓库地址：`https://github.com/XiaozhuangXzsg/XzWinTools`

1. 克隆/进入仓库，先阅读仓库内的 `AGENTS.md` 与 `docs/AI_ONBOARDING.md`；
2. 完成修改后务必验证：
   ```powershell
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
3. 编写 `CHANGELOG.md` 对应版本条目，运行 `.\scripts\release.ps1 -Version <X.Y.Z>` 自动产出 Inno Setup 安装包 `.exe`、便携 `.zip` 与 `SHA256SUMS.txt`；
4. 推送源码与 `v<X.Y.Z>` 标签后，GitHub Actions 会自动编译并发布对应 GitHub Release（用户可在软件设置中心「关于 → 检查 GitHub 更新」直接感知新版本）。
