# MCP 工具桥接插件生成 Prompt

请阅读当前软件目录下的 `ai/plugin-manifest.schema.json`，在：
`<软件目录>/plugins/<mcp-slug>/manifest.toml`
生成 XzIsland Native 的 MCP 桥接插件清单（`kind = "mcp-bridge"`）。

要求：
1. `id = "com.mcp.<slug>"`，`api_version = "1"`，`entry = "manifest.toml"`，`permissions = ["mcp.invoke"]`。
2. `[mcp]` 段选择 `transport = "stdio"` 或 `"https"`（禁止写死私钥/Token）。
3. 提供 `[card]` 与 `[[card.nodes]]` 默认视图，严禁 Emoji，写完后提示点击设置中心「热重载插件」。

我的需求：<填写要接入的 MCP Server 与能力>
