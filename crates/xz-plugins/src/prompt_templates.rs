#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentPromptKind {
    TomlCard,
    McpBridge,
    WasmPlugin,
}

impl AgentPromptKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::TomlCard => "TOML 卡片",
            Self::McpBridge => "MCP 工具接入",
            Self::WasmPlugin => "WASM 插件",
        }
    }

    pub fn from_cli_arg(arg: &str) -> Option<Self> {
        match arg.trim().to_ascii_lowercase().as_str() {
            "toml" | "toml-card" => Some(Self::TomlCard),
            "mcp" | "mcp-bridge" => Some(Self::McpBridge),
            "wasm" | "wasm-plugin" => Some(Self::WasmPlugin),
            _ => None,
        }
    }
}

pub fn render_agent_prompt(kind: AgentPromptKind) -> &'static str {
    match kind {
        AgentPromptKind::TomlCard => TOML_CARD_PROMPT,
        AgentPromptKind::McpBridge => MCP_BRIDGE_PROMPT,
        AgentPromptKind::WasmPlugin => WASM_PLUGIN_PROMPT,
    }
}

const TOML_CARD_PROMPT: &str = r#"请为我的 Windows 纯 Rust 灵动岛软件 XzIsland Native 开发一个零编译 TOML 插件，并直接写入：
%APPDATA%\XzIsland\plugins\<plugin-slug>\manifest.toml

规范要求：
1. 基础字段：
   id = "com.custom.<slug>"
   name = "<中文插件名称>"
   description = "<一句话功能描述>"
   version = "0.1.0"
   api_version = "1"
   kind = "toml-card"
   entry = "manifest.toml"
   permissions = [] # 可选: "network.https", "system.stats", "media.read", "clipboard.read"

   [surfaces.hover_peek]
   enabled = true
   priority = 60

   [surfaces.expanded]
   enabled = true
   priority = 60

2. 卡片声明式视图（由宿主 Direct2D 高刷渲染，风格统一）：
   [card]
   badge_text = "<悬停右侧标签>"
   summary_text = "<悬停单行摘要，20字内>"

   [[card.nodes]]
   type = "metric" # 可选 text / metric / progress / action
   label = "示例指标"
   value = "42"
   unit = "%"

   [[card.nodes]]
   type = "action"
   label = "打开面板"
   command = "open_url" # 支持 open_url / copy_text
   payload = "https://example.com"

3. 严禁出现 Emoji；数字保持简洁适配等宽字体展示；写完后提示我在 XzIsland 设置中心点击「热重载插件」。

我的需求：<在此填入你想要的插件功能>"#;

const MCP_BRIDGE_PROMPT: &str = r#"请为我的 Windows 纯 Rust 灵动岛软件 XzIsland Native 配置一个 MCP 桥接插件，生成文件：
%APPDATA%\XzIsland\plugins\<mcp-slug>\manifest.toml

规范要求：
1. 基础字段：
   id = "com.mcp.<slug>"
   name = "<插件名称>"
   description = "<MCP 工具说明>"
   version = "0.1.0"
   api_version = "1"
   kind = "mcp-bridge"
   entry = "manifest.toml"
   permissions = ["mcp.invoke"]

   [surfaces.hover_peek]
   enabled = true
   priority = 70

   [surfaces.expanded]
   enabled = true
   priority = 70

2. MCP Server 连接段（支持本地 stdio 或远端公开 https）：
   [mcp]
   transport = "stdio" # 或 "https"
   command = "npx.cmd"
   args = ["-y", "<your-mcp-server-pkg>"]
   tool_name = "<target_tool_name>"
   arguments_json = "{}"
   refresh_sec = 30

3. 卡片默认渲染树（宿主 Direct2D 渲染）：
   [card]
   badge_text = "MCP"
   summary_text = "<默认状态摘要>"

   [[card.nodes]]
   type = "text"
   text = "<MCP 工具结果说明>"
   role = "body"

4. 注意：不要硬编码任何 API Key 或密码，敏感环境变量留作注释提示填写。

我的需求：<在此填入你想挂载到灵动岛的 MCP Server 与工具功能>"#;

const WASM_PLUGIN_PROMPT: &str = r#"请为我的 Windows 纯 Rust 灵动岛软件 XzIsland Native 编写一个 WASM 沙箱插件，目录：
%APPDATA%\XzIsland\plugins\<wasm-slug>\

规范要求：
1. manifest.toml：
   id = "com.wasm.<slug>"
   name = "<插件名称>"
   version = "0.1.0"
   api_version = "1"
   kind = "wasm"
   entry = "dist/plugin.wasm" # 必须是相对路径，严禁 .. 越权
   permissions = ["storage.local"]

   [surfaces.hover_peek]
   enabled = true
   priority = 65

   [surfaces.expanded]
   enabled = true
   priority = 65

2. 模块约束：
   - 导出 `xz_plugin_render(ptr: i32, len: i32) -> i64`，返回符合 XzIsland `UiNode` JSON Schema 的渲染树（text / metric / progress / action）。
   - 禁止自带 HTML/CSS/Emoji；全部视觉由宿主 Direct2D 液态玻璃管线渲染。

我的需求：<在此填入你的高阶交互插件需求>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three_prompt_templates_include_plugins_path_and_schema() {
        for kind in [
            AgentPromptKind::TomlCard,
            AgentPromptKind::McpBridge,
            AgentPromptKind::WasmPlugin,
        ] {
            let text = render_agent_prompt(kind);
            assert!(text.contains(r"%APPDATA%\XzIsland\plugins\"));
            assert!(text.contains("api_version = \"1\""));
        }
        assert_eq!(
            AgentPromptKind::from_cli_arg("mcp"),
            Some(AgentPromptKind::McpBridge)
        );
    }
}
