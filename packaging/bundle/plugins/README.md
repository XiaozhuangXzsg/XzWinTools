# XzIsland Native 独立插件目录 (`plugins/`)

本目录存放所有外部扩展插件（已完全脱离 C 盘 `%APPDATA%`）。软件每次覆盖升级安装时都会保留你在本目录下的全部插件。

## 快速上手

1. 复制 `_example-status-card/` 为新目录，例如 `plugins/my-github-card/`；
2. 编辑其中的 `manifest.toml`（修改 `id`、`name`、节点内容，并将 `[surfaces.hover_peek]` / `[surfaces.expanded]` 的 `enabled` 设为 `true`）；
3. 打开 **XzIsland 设置中心 → 插件中心 → 热重载插件** 即刻生效。

详细 Schema 与 AI 自动生成 Prompt 请查看同级 `../ai/` 目录，或运行 `..\xz-island.exe --print-prompt toml`。
