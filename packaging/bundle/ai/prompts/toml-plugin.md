# TOML / HTTP 卡片插件生成 Prompt

请阅读当前软件目录下的 `ai/plugin-manifest.schema.json` 与 `plugins/_example-status-card/manifest.toml`，然后为我在：
`<软件目录>/plugins/<plugin-slug>/manifest.toml`
编写一个零编译 TOML 插件（`kind = "toml-card"`）。

要求：
1. `id` 使用反向域名（如 `com.custom.<slug>`），`api_version = "1"`，`entry = "manifest.toml"`。
2. 所有展示通过 `[card]` 与 `[[card.nodes]]` 原语（`text` / `metric` / `progress` / `action`）描述，严禁 Emoji，数字紧凑清晰。
3. 如使用 `[card.http_source]`，仅允许公开 `https://` 地址，禁止内网 IP 和硬编码密钥。
4. 写入完成后，告知我在 XzIsland 设置中心点击「热重载插件」，或运行 `.\xz-island.exe --ai-context` 验证加载成功。

我的需求：<填写你想要的插件功能>
