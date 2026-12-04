### 工程审查

- **IPC 与 Win32**：`HostBridge` 的同步快照、订阅回调和 `void` 写操作需要适配异步 IPC。`Partial<HostSettings>` 未定义缺省与 `null` 的语义，`timestampMs` 需明确 JS 安全整数范围，`artworkSvgDataUri` 与交接单的原生封面格式也未对齐。交接单要求的命中矩形上报和 `fullscreen-state` 未进入类型契约。`primary | active` 仅表达选屏策略，悬浮窗坐标缺少单位、显示器标识和尺寸更新命令。
- **L1 与 iframe**：Manifest 白名单只检查声明，`entry` 仅检查非空。Quick Deck 可读含原文的剪贴板快照，并将前端 Manifest 传给 `spawnWidget`。若第三方 L1 与宿主共享 JS 上下文，SDK 权限检查可被绕过。iframe 允许 HTTP、脚本、保留来源及表单提交，存在内网访问和数据外传风险。同源嵌入时，脚本与 `allow-same-origin` 组合还可能解除沙箱。

### Phase 1 前优先修改

1. **冻结 IPC DTO**。由 Rust/Serde 定义并通过 tauri-specta 生成命令和事件类型，约定枚举名称、字段可空性、数值范围和封面格式。保留 `HostBridge` 适配层，原生写操作返回可判别错误，模拟命令留在 Mock。
2. **补齐窗口契约**。新增命中区域上报、显示器变更及全屏事件、悬浮窗位置与尺寸更新。明确 WebView 局部 CSS 像素和虚拟桌面物理像素的转换，携带显示器标识与几何版本，覆盖负坐标和跨屏 DPI 切换。
3. **建立宿主授权边界**。由宿主校验插件入口位于安装根内，绑定实例身份并逐调用验权。`spawnWidget` 由宿主查询已注册 Manifest，快照按权限裁剪。第三方 L1 使用隔离上下文和受控消息，网页嵌入仅允许获准的 HTTPS 来源，默认关闭同源权限和表单提交。