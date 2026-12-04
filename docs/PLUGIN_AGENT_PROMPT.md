# XzIsland Native 插件开发指南 & AI Agent 通用 Prompt 模板 (`docs/PLUGIN_AGENT_PROMPT.md`)

把下方对应模板整段复制给任意 AI Agent（Antigravity / Codex / Claude Code），只需把最后一行「我的需求」改成你想要的小功能，AI 就能直接为 XzIsland Native 生成可热加载的插件目录。

插件安装目录：`%APPDATA%\XzIsland\plugins\<你的插件目录名>\`

---

## 模板一：零编译 TOML / HTTP 卡片插件（最简单，改文本即生效）

```text
请为我的 Windows 灵动岛软件 XzIsland Native 开发一个零编译 TOML 插件，并直接写入：
`%APPDATA%\XzIsland\plugins\<plugin-slug>\manifest.toml`

插件规范要求：
1. manifest.toml 必须包含以下合法字段：
   - id = "com.custom.<slug>"（反向域名格式）
   - name = "<中文插件名称>"
   - version = "0.1.0"
   - api_version = "1"
   - kind = "toml-card"
   - entry = "manifest.toml"
   - permissions = [] # 可选: "network.https", "system.stats", "media.read", "clipboard.read"
   - [surfaces.hover_peek]
     enabled = true
     priority = 60
   - [surfaces.expanded]
     enabled = true

2. 在 [card] 与 [[card.nodes]] 中使用 XzIsland 声明式液态玻璃原语（宿主 Direct2D 统一渲染）：
   - badge_text = "<悬停胶囊右侧短标签>"
   - summary_text = "<悬停单行摘要>"
   - 如需拉取公开 HTTPS JSON 接口，可配置：
     [card.http_source]
     url = "https://..." # 强制 https://，禁止 localhost 或内网 IP
     refresh_sec = 60
     json_pointer = "/data/value"
   - [[card.nodes]] 支持类型：
     - { type = "text", text = "...", role = "title" | "body" | "mono" }
     - { type = "metric", label = "指标名", value = "数值", unit = "%" }
     - { type = "progress", label = "进度", percent = 65.0 }
     - { type = "action", label = "按钮文案", command = "open_url" | "copy_text", payload = "https://..." }

3. 视觉红线：禁止 Emoji 表情，文案精简克制，数字适合等宽展示。
4. 创建完成后，校验 TOML 语法无误，并告诉我如何在 XzIsland 设置中心点击「热重载插件」启用。

我的需求：<在这里描述你想要的插件功能，例如：监控 GitHub 某仓库今日 Star 数 / 显示汇率卡片 / 一键打开常用开发网页>
```

---

## 模板二：MCP 工具 / Server 接入插件（把现有 MCP 能力挂进灵动岛）

```text
请为我的 Windows 灵动岛软件 XzIsland Native 配置一个 MCP 桥接插件，直接生成：
`%APPDATA%\XzIsland\plugins\<mcp-slug>\manifest.toml`

规范要求：
1. manifest.toml 基础字段：
   - id = "com.mcp.<slug>"
   - name = "<插件显示名称>"
   - version = "0.1.0"
   - api_version = "1"
   - kind = "mcp-bridge"
   - entry = "manifest.toml"
   - permissions = ["mcp.invoke"]

2. 在 [mcp] 节配置标准 MCP Server 连接信息（二选一）：
   - 本地 stdio MCP Server：
     transport = "stdio"
     command = "<可执行文件，例如 npx.cmd / uvx / node>"
     args = ["-y", "<mcp-package-or-script>"]
     tool_name = "<要调用的 MCP Tool 名称>"
     arguments_json = "{}"
     refresh_sec = 30
   - 或远端 HTTPS MCP 端点：
     transport = "https"
     url = "https://..." # 禁止本地或私网地址
     tool_name = "<tool_name>"
     arguments_json = "{}"

3. 在 [card] 中定义默认占位与结果映射字段：
   - summary_template = "{{title}} · {{value}}"
   - [[card.nodes]] 使用 { type = "metric" / "text" / "action" } 展示 MCP 工具返回摘要。

4. 请检查命令路径在 Windows PowerShell 下可执行，不要写死任何 API Key（敏感环境变量留作占位并提示用户在 [mcp.env] 自填）。

我的需求：<在这里描述你要接入的 MCP Server 与想在灵动岛展示/触发的功能>
```

---

## 模板三：WASM 沙箱高阶插件（Rust / AssemblyScript 编译为 `.wasm`）

```text
请为我的 Windows 灵动岛软件 XzIsland Native 编写一个 WASM 沙箱插件，输出目录：
`%APPDATA%\XzIsland\plugins\<wasm-slug>\`

项目结构：
1. `manifest.toml`：
   - id = "com.wasm.<slug>"
   - name = "<插件名称>"
   - version = "0.1.0"
   - api_version = "1"
   - kind = "wasm"
   - entry = "dist/plugin.wasm" # 必须是相对路径，严禁 .. 越权
   - permissions = ["storage.local"] # 仅声明最小必需权限
   - [surfaces.hover_peek] / [surfaces.expanded] enabled = true

2. WASM 模块协议（供宿主 `crates/xz-plugins` 加载并交由 Direct2D 渲染）：
   - 导出函数 `xz_plugin_render(snapshot_ptr: i32, snapshot_len: i32) -> i64`（返回打包后的 `(ptr, len)` 指针，指向符合 XzIsland `UiNode` JSON Schema 的渲染树）。
   - 禁止在插件中自带 HTML/CSS 或自定义字体；所有组件必须使用标准 `UiNode`（`Text` / `Metric` / `Progress` / `Row` / `Column` / `ActionButton`）。
   - 严禁出现 Emoji；单行摘要控制在 24 字以内以契合灵动岛悬停胶囊宽度。

3. 提供完整构建脚本，编译产出 `dist/plugin.wasm` 后校验 `manifest.toml` 与路径合规性。

我的需求：<在这里描述你的高阶交互插件需求>
```
