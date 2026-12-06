use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentPromptKind {
    TomlCard,
    McpBridge,
    WasmPlugin,
    RepoMaintenance,
}

impl AgentPromptKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::TomlCard => "TOML 卡片",
            Self::McpBridge => "MCP 工具接入",
            Self::WasmPlugin => "WASM 插件",
            Self::RepoMaintenance => "源码维护 / 发版",
        }
    }

    pub fn from_cli_arg(arg: &str) -> Option<Self> {
        match arg.trim().to_ascii_lowercase().as_str() {
            "toml" | "toml-card" => Some(Self::TomlCard),
            "mcp" | "mcp-bridge" => Some(Self::McpBridge),
            "wasm" | "wasm-plugin" => Some(Self::WasmPlugin),
            "repo" | "source" | "maintain" | "maintenance" => Some(Self::RepoMaintenance),
            _ => None,
        }
    }
}

pub fn render_agent_prompt(kind: AgentPromptKind) -> String {
    render_agent_prompt_with_dir(kind, &xz_core::plugins_dir())
}

pub fn render_agent_prompt_with_dir(kind: AgentPromptKind, plugins_root: &Path) -> String {
    let template = match kind {
        AgentPromptKind::TomlCard => TOML_CARD_PROMPT,
        AgentPromptKind::McpBridge => MCP_BRIDGE_PROMPT,
        AgentPromptKind::WasmPlugin => WASM_PLUGIN_PROMPT,
        AgentPromptKind::RepoMaintenance => REPO_MAINTENANCE_PROMPT,
    };
    template.replace("{plugins_root}", &plugins_root.to_string_lossy())
}

const TOML_CARD_PROMPT: &str = r#"请为我的 Windows 纯 Rust 灵动岛软件 XzIsland Native 开发一个零编译 TOML 插件，并直接写入：
{plugins_root}\<plugin-slug>\manifest.toml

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
{plugins_root}\<mcp-slug>\manifest.toml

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
{plugins_root}\<wasm-slug>\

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

const REPO_MAINTENANCE_PROMPT: &str = r#"请维护 XzIsland Native（XiaozhuangXzsg/XzWinTools），Windows 10/11 纯 Rust 原生灵动岛与插件平台。

1. 开工前运行 git status，核对所在 worktree、目标分支和已有修改。阅读 AGENTS.md、docs/HANDOFF.md 与对应规格；打包、设置中心和渲染按各自目录所有权协作。当前运行实例的插件目录为 {plugins_root}，源码修改应在仓库中完成。
2. PowerShell 编译前设置 $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"。使用 cargo --offline fmt --check、cargo clippy --offline --workspace --all-targets -- -D warnings、cargo test --workspace --offline。用 cargo build --offline --release -p xz-app 生成 target\release\xz-island.exe；在隔离目录验证 --version、--check-config、--ai-context 和 --print-prompt repo。升级验证要覆盖保留 data/ 和 plugins/。
3. 在拥有打包文件的 worktree 阅读 docs/RELEASE_GUIDE.md。同步 Cargo.toml、Cargo.lock、packaging/installer.iss 的版本及 CHANGELOG.md 对应版本段；配置或插件契约变化时同步 packaging/bundle/ai/。安装机使用 Inno Setup 6 的 ISCC.exe 编译；在离线缓存就绪时运行 .\scripts\release.ps1 -Version X.Y.Z -Offline，核对 dist/ 中的 XzIsland-Setup-vX.Y.Z-x64.exe、XzIsland-Portable-vX.Y.Z-x64.zip 和 SHA256SUMS.txt。
4. 在获准发布后，为已验证的发布提交创建 vX.Y.Z 标签并按仓库发布流程推送。核对 GitHub Actions 产物，或用 gh release create vX.Y.Z <installer.exe> <portable.zip> <SHA256SUMS.txt> --notes-file <notes.md> 手动发布。确认 https://github.com/XiaozhuangXzsg/XzWinTools/releases 页面上的版本、说明、下载资产和校验和匹配。

我的需求：<填写需要维护的功能或目标版本>"#;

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
            let plugins = Path::new(r"D:\Custom Plugins");
            let text = render_agent_prompt_with_dir(kind, plugins);
            assert!(text.contains(r"D:\Custom Plugins\"));
            assert!(!text.contains("%APPDATA%"));
            assert!(text.contains("api_version = \"1\""));
        }
        assert_eq!(
            AgentPromptKind::from_cli_arg("mcp"),
            Some(AgentPromptKind::McpBridge)
        );
    }

    #[test]
    fn repo_prompt_covers_build_package_and_publish() {
        let kind = AgentPromptKind::RepoMaintenance;
        for arg in ["repo", "source", "maintain", "maintenance"] {
            assert_eq!(AgentPromptKind::from_cli_arg(arg), Some(kind));
        }
        assert_eq!(kind.label(), "源码维护 / 发版");
        let text = render_agent_prompt_with_dir(kind, Path::new(r"C:\Portable\plugins"));
        for value in [
            r"C:\Portable\plugins",
            "cargo build --offline --release -p xz-app",
            "Inno Setup",
            "gh release create",
        ] {
            assert!(text.contains(value));
        }
    }
}
