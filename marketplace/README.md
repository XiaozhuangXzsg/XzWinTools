# XzIsland Native 开源插件市场 (`marketplace/`)

欢迎任何人（人类开发者或 AI Coding Agent）为 **XzIsland Native** 制作并上传插件到本开源插件市场！所有上线插件经 GitHub PR 自动校验后，全球用户都可在软件 **设置中心 → 插件中心 → 开源插件市场** 一键安装并拉起独立液态玻璃悬浮窗。

---

## 目录结构

```text
marketplace/
├── registry.json                      # 插件市场索引（含文件清单与精确 SHA-256 校验值）
├── README.md                          # 本投稿指南
└── plugins/
    └── <plugin-slug>/                 # 仅允许小写字母、数字、-、_
        └── manifest.toml              # 符合 api_version = "1" 规范的插件清单（及附属文件）
```

---

## 投稿新插件的 4 个步骤（支持 Fork + PR）

1. **在 `marketplace/plugins/<plugin-slug>/` 创建插件目录**：
   - `id` 必须为小写反向域名格式（如 `com.yourname.my_widget`）；
   - 如需支持桌面独立悬浮窗，声明 `[surfaces.floating_widget]`（`enabled = true`，可指定 `width` / `height`）；
   - 严禁包含 Emoji、硬编码密钥、内网/非 HTTPS 地址或 `..` 路径穿越。
2. **计算每个文件的 SHA-256（小写 64 位十六进制）**：
   ```powershell
   (Get-FileHash .\marketplace\plugins\<plugin-slug>\manifest.toml -Algorithm SHA256).Hash.ToLowerInvariant()
   ```
3. **注册到 `marketplace/registry.json`**：
   - 按既有条目补充 `id`、`slug`、`name`、`version`、`author`、`description`、`kind`、`permissions`、`supports_floating_widget`、`tags` 与 `files`（每个文件的相对 `path` 和 `sha256`）。
4. **提交 Pull Request**：
   - `.github/workflows/marketplace-validate.yml` 会自动核验 JSON/TOML 合法性、目录白名单、SHA-256 一致性以及安全规则，合并后客户端通过 **GitHub Raw + jsDelivr CDN** 双通道即时拉取可见。
