# WASM 沙箱插件生成 Prompt

请在 `<软件目录>/plugins/<wasm-slug>/` 为 XzIsland Native 生成 WASM 插件项目与清单（`kind = "wasm"`）：

1. `manifest.toml` 中设置 `entry = "dist/plugin.wasm"`（严格相对路径，禁止 `..`）、最小化 `permissions` 与 `api_version = "1"`；
2. 导出 `xz_plugin_render(ptr: i32, len: i32) -> i64`，返回符合 `ai/plugin-manifest.schema.json` 中 `uiNode` 结构的 JSON；
3. 严禁 HTML/CSS/Emoji，所有渲染由宿主 Direct2D 管线统一完成。

我的需求：<填写插件逻辑与交互>
