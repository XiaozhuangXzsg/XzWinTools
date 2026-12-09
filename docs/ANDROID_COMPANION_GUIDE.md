# XzIsland Android 伴侣 App 自研开发指南（替代 SmsForwarder）

> 本文档面向希望**彻底告别 SmsForwarder 繁琐转发规则配置**、在**手机全程开启代理（Clash / v2rayNG / Sing-box 等）不关闭**的情况下依然秒级同步短信验证码与重要通知到电脑的开发者，提供完整的架构方案、与 XzIsland PC 端严格对齐的协议契约以及可直接复制到 Android Studio 编译的核心 Kotlin 代码。

---

## 1. 为什么自研极简伴侣 App 优于 SmsForwarder？

| 对比维度 | 传统 SmsForwarder | 自研 XzIsland 伴侣 App |
| :--- | :--- | :--- |
| **配对体验** | 手动建 Webhook 通道 + 填 URL/Header/JSON 模板 + 配正则规则 | **扫一次电脑端二维码自动配对**，零手动填表 |
| **手机开着代理连不上 `192.168.x.x`** | 直接超时失败，必须手动改代理或关代理 | **三通道自动容灾**：物理 Wi-Fi 网卡绑定 → **蓝牙 RFCOMM 直连（彻底免疫代理）** → Tailscale / 自定义 HTTPS 中继 |
| **路由器 DHCP 换 IP** | 需要重新改 Webhook 地址 | UDP 局域网广播（`XZISLAND_DISCOVER_V1`）自动重寻 PC 最新 IP |
| **ROM 拦截原始短信广播** | 部分国产 ROM（HyperOS/ColorOS）验证码静默拦截 | **双引擎监听**（`SMS_RECEIVED` 广播 + `NotificationListenerService` 通知栏兜底），自动去重 |
| **安全性与隐私** | 通用多平台工具，权限面广 | 仅与您自己的电脑通信，Token 常量时间鉴权，常驻透明前台状态通知 |

---

## 2. 总体架构与三通道容灾状态机

```mermaid
flowchart TD
    Trigger["消息捕获层<br/>SmsReceiver (SMS_RECEIVED)<br/>+ IslandNotificationListener (通知栏兜底)"]
    Dedup["5 秒滑动窗口去重器<br/>(避免短信广播与通知栏重复推送)"]
    Dispatcher["三通道智能调度器 RelayDispatcher"]
    C1["通道 1: 物理 Wi-Fi 局域网 HTTP<br/>绑定 TRANSPORT_WIFI SocketFactory<br/>POST http://LAN_IP:PORT/v1/sms<br/>失败时触发 UDP XZISLAND_DISCOVER_V1 刷新 IP"]
    C2["通道 2: 蓝牙 RFCOMM 直连<br/>UUID: 8A4F7C10-5B3E-4E2A-9D61-787A69736C61<br/>彻底绕过手机 VPN/TUN 全局代理"]
    C3["通道 3: 跨网兜底<br/>Tailscale 100.64.x.x直连<br/>或自定义 Cloudflare Worker HTTPS 中继"]
    Queue["本地失败重试队列 (3 次指数退避)"]

    Trigger --> Dedup --> Dispatcher
    Dispatcher -->|"1. 优先 (超时 1.2s)"| C1
    C1 -. "被全局代理拦截 / 不在同一 Wi-Fi" .-> C2
    C2 -. "超出蓝牙范围 / 未配对" .-> C3
    C3 -. "无网络" .-> Queue
```

---

## 3. 与 XzIsland PC 端对齐的协议契约

### 3.1 二维码扫码配对格式
电脑端「通知与接力」页二维码内容为：
```text
http://<LAN_IP>:<PORT>/pair#token=<BASE64URL_TOKEN>
```
App 扫码解析出三个字段持久化到 `EncryptedSharedPreferences`：
- `lanIp`：例如 `192.168.8.3`
- `port`：默认 `37921`
- `token`：Fragment 中的 `token` 参数（仅本地保存，不上传任何第三方）

### 3.2 通道 1：局域网 HTTP + UDP 自动发现
- **HTTP 投递**：
  - `POST http://<ip>:<port>/v1/sms`
  - Header：`X-XzIsland-Token: <token>`、`Content-Type: application/json`
  - Body：`{"sender":"招商银行","body":"您的验证码是 426815，5分钟内有效","timestamp_ms":1733700000000}`
- **UDP 自动发现**（局域网 IP 变化时调用）：
  - 向 `255.255.255.255:<port>` 发送纯文本 `XZISLAND_DISCOVER_V1`
  - PC 端回复 JSON（**不含 Token**）：
    ```json
    {
      "service": "xzisland-sms",
      "version": 1,
      "host": "DESKTOP-PC",
      "ip": "192.168.8.3",
      "tailscale_ip": "100.88.12.34",
      "port": 37921,
      "bt_uuid": "8A4F7C10-5B3E-4E2A-9D61-787A69736C61"
    }
    ```

### 3.3 通道 2：蓝牙 RFCOMM SPP 直连（免疫任何全局代理）
- **固定服务 UUID**：`8A4F7C10-5B3E-4E2A-9D61-787A69736C61`
- **前置条件**：手机与电脑先在系统蓝牙设置中完成一次配对。
- **帧格式**：UTF-8 单行 JSON + 换行符 `\n`（上限 16 KB）：
  ```json
  {"token":"<TOKEN>","sender":"发件人","body":"短信全文","timestamp_ms":1733700000000}
  ```
- **PC 端回复**：`{"ok":true}\n` 或 `{"error":"invalid_token"}\n`。

### 3.4 通道 3：Tailscale / 自定义 HTTPS 中继
- **Tailscale 直连**：PC 端已原生放行 `100.64.0.0/10` 网段，直接向 `http://<tailscale_ip>:<port>/v1/sms` 发同一套 HTTP 请求即可。
- **自定义 HTTPS 中继**：使用仓内附带的 [cloudflare-worker-relay.js](file:///d:/Project/XzWinTools/docs/cloudflare-worker-relay.js) 部署到您自己的 Cloudflare Workers 后，App 向 `POST https://<your-worker>/v1/sms`（携带 `X-XzIsland-Token`）投递，PC 端自动轮询 `GET /v1/pull` 拉取。

---

## 4. Android Studio 工程结构与依赖建议

在 Android Studio 中新建 **Empty Activity (Jetpack Compose, Kotlin, Min SDK 26 / Android 8.0, Target SDK 35)** 工程，推荐目录结构：

```text
app/src/main/java/com/xzisland/companion/
├── MainActivity.kt                  # 单屏仪表盘 + 扫码配对 + 三通道状态灯 + 测试按钮
├── data/
│   ├── PairConfigStore.kt           # 配置存储（LAN IP / Port / Token / BT MAC / Relay URL）
│   └── SmsDeduplicator.kt           # 5 秒滑动窗口去重，防止广播+通知栏双发
├── transport/
│   ├── WifiDirectClient.kt          # 绑定物理 Wi-Fi Network 的 OkHttp + UDP 自动发现
│   ├── BluetoothRelayClient.kt      # 蓝牙 RFCOMM SPP 直连客户端
│   ├── HttpsRelayClient.kt          # Tailscale / Cloudflare Worker HTTPS 中继客户端
│   └── RelayDispatcher.kt           # 三通道自动降级与重试调度器
└── capture/
    ├── SmsReceiver.kt               # BroadcastReceiver (SMS_RECEIVED，支持长短信拼接)
    ├── IslandNotificationListener.kt# NotificationListenerService (通知栏兜底 + 选定 App)
    └── RelayForegroundService.kt    # 透明前台保活服务（防系统杀后台）
```

### `app/build.gradle.kts` 核心依赖
```kotlin
dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.10.0")
    implementation(platform("androidx.compose:compose-bom:2025.02.00"))
    implementation("androidx.compose.material3:material3")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    // 轻量扫码（二选一：ZXing Android Embedded 或 Google Code Scanner）
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
}
```

### `AndroidManifest.xml` 权限声明
```xml
<uses-permission android:name="android.permission.INTERNET" />
<uses-permission android:name="android.permission.ACCESS_NETWORK_STATE" />
<uses-permission android:name="android.permission.CHANGE_NETWORK_STATE" />
<uses-permission android:name="android.permission.RECEIVE_SMS" />
<uses-permission android:name="android.permission.BLUETOOTH_CONNECT" />
<uses-permission android:name="android.permission.FOREGROUND_SERVICE" />
<uses-permission android:name="android.permission.FOREGROUND_SERVICE_DATA_SYNC" />
<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
<uses-permission android:name="android.permission.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS" />
```

---

## 5. 核心 Kotlin 源码模块

### 5.1 绑定物理 Wi-Fi 绕过支持 Bypass 的代理 + UDP 自动发现（`WifiDirectClient.kt`）
```kotlin
package com.xzisland.companion.transport

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume

data class DiscoveredHost(
    val host: String,
    val ip: String,
    val tailscaleIp: String?,
    val port: Int,
    val btUuid: String,
)

class WifiDirectClient(private val context: Context) {

    /**
     * 显式获取底层物理 Wi-Fi Network（排除 VPN Transport），
     * 在代理 App 开启 allowBypass 时可直接穿透 TUN 发送局域网流量。
     */
    private suspend fun findPhysicalWifiNetwork(): Network? {
        val cm = context.getSystemService(ConnectivityManager::class.java) ?: return null
        // 先检查已存在的物理 Wi-Fi 网络
        cm.allNetworks.firstOrNull { net ->
            val caps = cm.getNetworkCapabilities(net) ?: return@firstOrNull false
            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                !caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)
        }?.let { return it }

        // 兜底异步申请一次物理 Wi-Fi 句柄（最长等 600ms）
        return withTimeoutOrNull(600L) {
            suspendCancellableCoroutine { cont ->
                val req = NetworkRequest.Builder()
                    .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                    .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                    .build()
                val cb = object : ConnectivityManager.NetworkCallback() {
                    override fun onAvailable(network: Network) {
                        if (cont.isActive) cont.resume(network)
                        runCatching { cm.unregisterNetworkCallback(this) }
                    }
                }
                cm.requestNetwork(req, cb)
                cont.invokeOnCancellation { runCatching { cm.unregisterNetworkCallback(cb) } }
            }
        }
    }

    suspend fun sendSms(ip: String, port: Int, token: String, sender: String, body: String): Result<Unit> =
        withContext(Dispatchers.IO) {
            runCatching {
                val wifiNet = findPhysicalWifiNetwork()
                val builder = OkHttpClient.Builder()
                    .connectTimeout(1200, TimeUnit.MILLISECONDS)
                    .readTimeout(1500, TimeUnit.MILLISECONDS)
                    .writeTimeout(1500, TimeUnit.MILLISECONDS)
                    .proxy(java.net.Proxy.NO_PROXY) // 明确禁用系统 HTTP 代理

                if (wifiNet != null) {
                    builder.socketFactory(wifiNet.socketFactory)
                }

                val payload = JSONObject().apply {
                    put("sender", sender)
                    put("body", body)
                    put("timestamp_ms", System.currentTimeMillis())
                }.toString()

                val req = Request.Builder()
                    .url("http://$ip:$port/v1/sms")
                    .header("X-XzIsland-Token", token)
                    .post(payload.toRequestBody("application/json; charset=utf-8".toMediaType()))
                    .build()

                builder.build().newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) {
                        error("LAN HTTP ${resp.code}")
                    }
                }
            }
        }

    /** UDP 广播自动发现电脑端最新物理局域网 IP（不暴露 Token） */
    suspend fun discoverPc(port: Int): DiscoveredHost? = withContext(Dispatchers.IO) {
        runCatching {
            val wifiNet = findPhysicalWifiNetwork()
            DatagramSocket().use { sock ->
                wifiNet?.bindSocket(sock)
                sock.broadcast = true
                sock.soTimeout = 900
                val probe = "XZISLAND_DISCOVER_V1".toByteArray(Charsets.UTF_8)
                sock.send(DatagramPacket(probe, probe.size, InetAddress.getByName("255.255.255.255"), port))
                val buf = ByteArray(1024)
                val reply = DatagramPacket(buf, buf.size)
                sock.receive(reply)
                val obj = JSONObject(String(reply.data, 0, reply.length, Charsets.UTF_8))
                if (obj.optString("service") != "xzisland-sms") return@runCatching null
                DiscoveredHost(
                    host = obj.optString("host"),
                    ip = obj.getString("ip"),
                    tailscaleIp = obj.optString("tailscale_ip").takeIf { it.isNotBlank() },
                    port = obj.optInt("port", port),
                    btUuid = obj.optString("bt_uuid"),
                )
            }
        }.getOrNull()
    }
}
```

### 5.2 蓝牙 RFCOMM SPP 直连兜底（`BluetoothRelayClient.kt`）
> 当手机开启强全局 TUN 代理拦截所有 `192.168.x.x` 时，蓝牙 RFCOMM 完全不经过网络协议栈，100% 穿透直达电脑！

```kotlin
package com.xzisland.companion.transport

import android.annotation.SuppressLint
import android.bluetooth.BluetoothManager
import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.util.UUID

class BluetoothRelayClient(private val context: Context) {

    companion object {
        val SERVICE_UUID: UUID = UUID.fromString("8A4F7C10-5B3E-4E2A-9D61-787A69736C61")
    }

    @SuppressLint("MissingPermission")
    suspend fun sendSms(
        pcBluetoothAddress: String?,
        token: String,
        sender: String,
        body: String,
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val adapter = context.getSystemService(BluetoothManager::class.java)?.adapter
                ?: error("设备不支持蓝牙")
            require(adapter.isEnabled) { "手机蓝牙未开启" }

            val bonded = adapter.bondedDevices.orEmpty()
            val candidates = if (!pcBluetoothAddress.isNullOrBlank()) {
                bonded.sortedByDescending { it.address.equals(pcBluetoothAddress, ignoreCase = true) }
            } else {
                bonded.toList()
            }
            require(candidates.isNotEmpty()) { "请先在系统蓝牙设置中配对电脑" }

            val line = JSONObject().apply {
                put("token", token)
                put("sender", sender)
                put("body", body)
                put("timestamp_ms", System.currentTimeMillis())
            }.toString() + "\n"

            var lastErr: Throwable? = null
            for (device in candidates) {
                try {
                    device.createRfcommSocketToServiceRecord(SERVICE_UUID).use { socket ->
                        socket.connect()
                        socket.outputStream.write(line.toByteArray(Charsets.UTF_8))
                        socket.outputStream.flush()
                        val ack = BufferedReader(InputStreamReader(socket.inputStream, Charsets.UTF_8))
                            .readLine().orEmpty()
                        if (ack.contains("\"ok\":true")) {
                            return@runCatching
                        }
                        error("PC 拒绝蓝牙消息: $ack")
                    }
                } catch (t: Throwable) {
                    lastErr = t
                }
            }
            throw (lastErr ?: IllegalStateException("未找到运行中的 XzIsland 蓝牙服务"))
        }
    }
}
```

### 5.3 三通道智能调度器（`RelayDispatcher.kt`）
```kotlin
package com.xzisland.companion.transport

enum class DeliveryChannel { WIFI_LAN, BLUETOOTH, TAILSCALE, HTTPS_RELAY }

class RelayDispatcher(
    private val wifi: WifiDirectClient,
    private val bt: BluetoothRelayClient,
    private val httpsRelay: HttpsRelayClient,
) {
    suspend fun dispatch(
        cfg: PairConfig,
        sender: String,
        body: String,
        onIpRefreshed: (String) -> Unit,
    ): Result<DeliveryChannel> {
        // 1. 优先尝试当前已保存的局域网地址（绑定物理 Wi-Fi）
        if (cfg.lanIp.isNotBlank()) {
            if (wifi.sendSms(cfg.lanIp, cfg.port, cfg.token, sender, body).isSuccess) {
                return Result.success(DeliveryChannel.WIFI_LAN)
            }
            // IP 可能变化，尝试一次 UDP 广播刷新
            val discovered = wifi.discoverPc(cfg.port)
            if (discovered != null && discovered.ip != cfg.lanIp) {
                onIpRefreshed(discovered.ip)
                if (wifi.sendSms(discovered.ip, discovered.port, cfg.token, sender, body).isSuccess) {
                    return Result.success(DeliveryChannel.WIFI_LAN)
                }
            }
        }

        // 2. 自动无缝降级到蓝牙 RFCOMM（免疫任何全局代理）
        if (cfg.bluetoothEnabled) {
            if (bt.sendSms(cfg.pcBtMac, cfg.token, sender, body).isSuccess) {
                return Result.success(DeliveryChannel.BLUETOOTH)
            }
        }

        // 3. 尝试 Tailscale 100.64.x.x 直连
        if (!cfg.tailscaleIp.isNullOrBlank()) {
            if (httpsRelay.sendDirectUrl("http://${cfg.tailscaleIp}:${cfg.port}/v1/sms", cfg.token, sender, body).isSuccess) {
                return Result.success(DeliveryChannel.TAILSCALE)
            }
        }

        // 4. 最终兜底：自定义 Cloudflare Worker HTTPS 中继（支持 5G 流量）
        if (!cfg.relayUrl.isNullOrBlank()) {
            val url = cfg.relayUrl.trimEnd('/') + "/v1/sms"
            if (httpsRelay.sendDirectUrl(url, cfg.token, sender, body).isSuccess) {
                return Result.success(DeliveryChannel.HTTPS_RELAY)
            }
        }

        return Result.failure(IllegalStateException("所有可用通道均投递失败，已进入待重试队列"))
    }
}
```

### 5.4 双引擎监听：`SmsReceiver.kt` + `IslandNotificationListener.kt`
```kotlin
package com.xzisland.companion.capture

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** 引擎 1：标准短信广播接收（支持多段长短信拼接） */
class SmsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Telephony.Sms.Intents.SMS_RECEIVED_ACTION) return
        val messages = Telephony.Sms.Intents.getMessagesFromIntent(intent)
        if (messages.isEmpty()) return

        val sender = messages.first().displayOriginatingAddress ?: "短信"
        val fullBody = messages.joinToString(separator = "") { it.displayMessageBody.orEmpty() }
        val pending = goAsync()
        CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
            try {
                RelayEntrypoint.submit(context.applicationContext, sender, fullBody)
            } finally {
                pending.finish()
            }
        }
    }
}

/** 引擎 2：通知栏兜底（解决国产 ROM 限制短信广播，同时支持转发微信/QQ/银行等验证码通知） */
class IslandNotificationListener : NotificationListenerService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val smsPackages = setOf(
        "com.android.mms",
        "com.google.android.apps.messaging",
        "com.samsung.android.messaging",
        "com.miui.mms",
        "com.coloros.mms",
        "com.vivo.mms",
    )

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        val pkg = sbn.packageName ?: return
        val allowApp = pkg in smsPackages || RelayEntrypoint.isPackageWhitelisted(applicationContext, pkg)
        if (!allowApp) return

        val extras = sbn.notification.extras ?: return
        val title = extras.getCharSequence("android.title")?.toString().orEmpty().trim()
        val text = (extras.getCharSequence("android.bigText")
            ?: extras.getCharSequence("android.text"))?.toString().orEmpty().trim()
        if (text.isBlank()) return

        scope.launch {
            RelayEntrypoint.submit(applicationContext, title.ifBlank { pkg }, text)
        }
    }
}
```

### 5.5 扫码解析配对二维码（零手动填写）
```kotlin
fun parsePairingQr(rawUrl: String): Triple<String, Int, String>? {
    val uri = android.net.Uri.parse(rawUrl.trim())
    val host = uri.host?.takeIf { it.isNotBlank() } ?: return null
    val port = if (uri.port > 0) uri.port else 37921
    val fragment = uri.fragment.orEmpty()
    val token = fragment.split('&')
        .firstOrNull { it.startsWith("token=") }
        ?.removePrefix("token=")
        ?.let { android.net.Uri.decode(it) }
        ?.takeIf { it.isNotBlank() }
        ?: return null
    return Triple(host, port, token)
}
```

---

## 6. 手机开代理 & 国产 ROM 后台防杀配置清单

### 6.1 手机开代理时让局域网通道直接生效（可选增强）
即使不改任何代理配置，**通道 2（蓝牙 RFCOMM）** 与 **通道 3（HTTPS 中继）** 也已 100% 可用；若希望通道 1（局域网毫秒级直连）也直接生效：
- **Clash Meta / FlClash / Mihomo**：打开「设置 → 覆写/路由 → **绕过私有网络 / Bypass Private Networks**」，或在「分应用代理」中将 `XzIsland Companion` 加入绕过名单；
- **v2rayNG**：设置 → 开启「**绕过局域网地址**」+ 分应用代理勾选绕过本 App；
- **Sing-box / NekoBox**：开启「**绕过局域网**」或配置 `ip_is_private: true -> direct`。

### 6.2 国产手机后台保活与验证码短信权限
1. **小米 / 红米（HyperOS / MIUI）**：
   - 应用信息 → 权限管理 → 开启「短信」+ 务必开启「**通知类短信**」（MIUI 默认隐藏验证码短信给三方 App，此开关必须开）；
   - 开启「自启动」+ 省电策略设为「无限制」+ 最近任务卡片下拉加锁。
2. **OPPO / 一加 / 真我（ColorOS）**：
   - 权限管理开启「短信」与「通知使用权」；
   - 电池 → 耗电管理 → 允许完全后台行为 + 允许自启动。
3. **vivo / iQOO（OriginOS）**：
   - 权限管理开启「短信」与「通知使用权」；
   - 电池 → 后台耗电管理 → 允许后台高耗电。
4. **原生 Android / 三星 OneUI**：
   - 授予短信权限、`BLUETOOTH_CONNECT` 权限与「通知访问权限」，电池设为「不受限制」。

---

## 7. 快速编译与调试步骤
1. 在 Android Studio 中新建 Kotlin Compose 项目并按第 4–5 节粘贴核心文件；
2. 电脑打开 **XzIsland 设置中心 → 通知与接力**，开启「局域网短信接收」与「蓝牙 RFCOMM 直连」（可选配置 Cloudflare Worker 中继）；
3. 手机安装 Debug APK → 授予短信 / 通知访问 / 蓝牙权限 → 点击「扫码配对」扫描电脑设置页二维码；
4. 点击 App 内「发送测试验证码」→ 观察电脑顶部微刘海自动弹出 20 秒验证码条并验证一键复制回缩！
