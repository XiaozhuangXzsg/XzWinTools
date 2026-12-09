# XzIsland Android 伴侣 App（`android-companion`）

面向 XzIsland PC 端（Windows 10/11）的自研极简短信验证码与通知免代理接力客户端（Kotlin + Jetpack Compose + Material 3，Min SDK 26 / Target SDK 35）。

## 核心特性
- **扫码零配置配对**：扫描 PC 端「通知与接力」二维码自动保存 IP/端口，令牌经 Android KeyStore AES-256-GCM 加密存储；
- **三通道免代理容灾**：物理 Wi-Fi 绑定（+ UDP `XZISLAND_DISCOVER_V1` 自动刷新 IP）→ **蓝牙 RFCOMM SPP 直连（彻底免疫手机全局代理）** → Tailscale / 自定义 Cloudflare Worker HTTPS 中继；
- **双引擎监听与隐私过滤**：`SMS_RECEIVED` 短信广播 + `NotificationListenerService`（原生覆盖 ColorOS `com.oplus.mms`/`com.coloros.mms`）+ 5 秒滑动窗口去重 + 可选「仅转发含验证码/验证链接」开关与第三方 App 白名单；
- **ColorOS（OPPO / 一加 / 真我）专属引导**：内置 Android 13+ 侧载「允许受限设置」指引、通知使用权、忽略电池优化与自启动管理一键直达。

## 本地命令行构建
```powershell
cd android-companion
.\gradlew.bat testDebugUnitTest assembleDebug
# 输出 APK：app\build\outputs\apk\debug\app-debug.apk
```
