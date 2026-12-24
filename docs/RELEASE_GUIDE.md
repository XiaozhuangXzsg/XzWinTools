# XzIsland Native 打包与发版指南 (`docs/RELEASE_GUIDE.md`)

无论由开发者本人还是 AI Agent 接手发布新版本，请严格按照以下流水线执行，确保版本号、二进制产物、安装包、`CHANGELOG.md` 与 GitHub Release 完全一致。

---

## 1. 一键自动化发版（推荐）

确认已在 `CHANGELOG.md` 写好新版本（例如 `## [2.9.1] - YYYY-MM-DD`）后，在仓库根目录运行：

```powershell
# 完整执行：同步版本号 -> 校验 CHANGELOG -> fmt/clippy/test -> 编译打包 .exe/.zip/SHA256
# （若系统默认禁用本地 .ps1 脚本，可改用：powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\release.ps1 -Version 2.9.1）
.\scripts\release.ps1 -Version 2.9.1
```

如果工作区已有 Cargo 离线缓存（或无网环境），附加 `-Offline`：

```powershell
.\scripts\release.ps1 -Version 2.9.1 -Offline
```

脚本会在 `dist/` 目录产出：
- `dist/XzIsland-v2.9.1-x64/`（自包含完整目录）
- `dist/XzIsland-Setup-v2.9.1-x64.exe`（Inno Setup 中文安装向导）
- `dist/XzIsland-Portable-v2.9.1-x64.zip`（绿色免安装压缩包）
- `dist/SHA256SUMS.txt`（产物 SHA-256 校验清单）

---

## 2. 推送至 GitHub 与自动生成 GitHub Release

确认本地安装包与测试全部无误后，创建并推送语义化版本标签（GitHub Actions `.github/workflows/release.yml` 会自动完成云端构建与 Release 上传）：

```powershell
git add -A
git commit -m "chore(release): v2.9.1"
git tag -a v2.9.1 -m "Release v2.9.1"
git push origin main --tags
```

如需手动通过本地产物直接创建或补充 Release（需已安装并登录 `gh`）：

```powershell
gh release create v2.9.1 `
  dist/XzIsland-Setup-v2.9.1-x64.exe `
  dist/XzIsland-Portable-v2.9.1-x64.zip `
  dist/SHA256SUMS.txt `
  --title "XzIsland Native v2.9.1" `
  --notes-file <extracted-notes.md>
```

---

## 3. 版本升级核心检查点

1. `Cargo.toml` 中 `[workspace.package].version` 与 `packaging/installer.iss` 中 `#define MyAppVersion` 必须严格一致；
2. `CHANGELOG.md` 必须存在 `## [X.Y.Z]` 段落，CI 会自动提取该段文字作为 GitHub Release 正文；
3. **每次版本发布必含安装包（Hard Gate）**：`scripts/build-release.ps1` 与 `.github/workflows/release.yml` 均强制校验 `XzIsland-Setup-vX.Y.Z-x64.exe` 存在且体积大于 1 MB，绝不允许发布缺失安装包的正式版本；
4. **统一用户数据与无损升级**：用户全部个性化配置、悬浮窗开关与位置、时区、天气、速记、歌词偏移及插件数据均统一存放于 `%APPDATA%\XzIsland\`，覆盖安装或并存安装均自动无损继承并按需备份升级配置格式；卸载向导会明确询问是否删除用户数据（默认保留）；
5. 若新增了配置项或插件 Schema，请同步更新 `packaging/bundle/ai/` 下的引导文件，确保随安装包下发的新版 `ai/` 说明书与程序行为完全同步。
