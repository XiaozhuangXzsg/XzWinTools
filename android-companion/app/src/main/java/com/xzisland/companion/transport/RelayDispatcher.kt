package com.xzisland.companion.transport

import com.xzisland.companion.data.PairConfig
import kotlinx.coroutines.delay

enum class DeliveryChannel(val badge: String, val label: String) {
    WIFI_LAN("Wi-Fi", "局域网直连"),
    BLUETOOTH("BT", "蓝牙 RFCOMM"),
    TAILSCALE("TS", "Tailscale"),
    HTTPS_RELAY("Relay", "HTTPS 中继"),
    NONE("失败", "未送达"),
}

data class DispatchOutcome(
    val success: Boolean,
    val channel: DeliveryChannel,
    val detail: String,
    val refreshedIp: String? = null,
    val refreshedTailscaleIp: String? = null,
    val refreshedHost: String? = null,
)

/**
 * 三通道智能容灾调度器：
 * 1. 物理 Wi-Fi LAN HTTP（失败时触发一次 UDP 广播刷新 PC 最新 IP）
 * 2. 蓝牙 RFCOMM SPP 直连（100% 穿透手机全局代理）
 * 3. Tailscale 100.64.x.x 直连
 * 4. 自定义 Cloudflare Worker HTTPS 中继
 * 支持可注入指数退避策略（便于离线单元测试）。
 */
class RelayDispatcher(
    private val wifi: WifiTransport,
    private val bluetooth: BluetoothTransport,
    private val relayHttp: RelayHttpTransport,
    private val retryDelaysMs: List<Long> = listOf(0L, 2_000L, 6_000L),
) {
    suspend fun dispatchWithRetry(
        cfg: PairConfig,
        sender: String,
        body: String,
        onHostRefreshed: (DiscoveredHost) -> Unit = {},
    ): DispatchOutcome {
        if (cfg.token.isBlank()) {
            return DispatchOutcome(
                success = false,
                channel = DeliveryChannel.NONE,
                detail = "尚未配对，请先扫描电脑端二维码",
            )
        }
        var activeCfg = cfg
        var lastOutcome = DispatchOutcome(false, DeliveryChannel.NONE, "无可用传输通道")
        val attempts = retryDelaysMs.ifEmpty { listOf(0L) }

        for ((index, waitMs) in attempts.withIndex()) {
            if (index > 0 && waitMs > 0L) {
                delay(waitMs)
            }
            val outcome = dispatchOnce(activeCfg, sender, body) { discovered ->
                activeCfg = activeCfg.copy(
                    lanIp = discovered.ip,
                    port = discovered.port,
                    pcHost = discovered.host.ifBlank { activeCfg.pcHost },
                    tailscaleIp = discovered.tailscaleIp ?: activeCfg.tailscaleIp,
                )
                onHostRefreshed(discovered)
            }
            if (outcome.success) {
                return outcome
            }
            lastOutcome = outcome
        }
        return lastOutcome
    }

    suspend fun dispatchOnce(
        cfg: PairConfig,
        sender: String,
        body: String,
        onHostRefreshed: (DiscoveredHost) -> Unit = {},
    ): DispatchOutcome {
        val errors = mutableListOf<String>()
        var effectiveTailscale = cfg.tailscaleIp
        var refreshedIp: String? = null
        var refreshedHost: String? = null

        // 1. 物理 Wi-Fi 局域网 HTTP + UDP 刷新
        if (cfg.lanIp.isNotBlank()) {
            val lanRes = wifi.sendSms(cfg.lanIp, cfg.port, cfg.token, sender, body)
            if (lanRes.isSuccess) {
                return DispatchOutcome(true, DeliveryChannel.WIFI_LAN, "已通过物理 Wi-Fi 投递至 ${cfg.lanIp}")
            }
            errors += "Wi-Fi(${lanRes.exceptionOrNull()?.message ?: "超时"})"

            val discovered = wifi.discoverPc(cfg.port)
            if (discovered != null) {
                onHostRefreshed(discovered)
                refreshedHost = discovered.host.ifBlank { null }
                if (!discovered.tailscaleIp.isNullOrBlank()) {
                    effectiveTailscale = discovered.tailscaleIp
                }
                if (discovered.ip != cfg.lanIp) {
                    refreshedIp = discovered.ip
                    val retryLan = wifi.sendSms(discovered.ip, discovered.port, cfg.token, sender, body)
                    if (retryLan.isSuccess) {
                        return DispatchOutcome(
                            success = true,
                            channel = DeliveryChannel.WIFI_LAN,
                            detail = "UDP 自动刷新 IP 为 ${discovered.ip} 并送达",
                            refreshedIp = discovered.ip,
                            refreshedTailscaleIp = discovered.tailscaleIp,
                            refreshedHost = refreshedHost,
                        )
                    }
                    errors += "Wi-Fi刷新(${retryLan.exceptionOrNull()?.message ?: "失败"})"
                }
            }
        }

        // 2. 蓝牙 RFCOMM 直连（彻底免疫手机 VPN/TUN 代理）
        if (cfg.bluetoothEnabled) {
            val btRes = bluetooth.sendSms(
                pcBluetoothAddress = cfg.pcBtMac.takeIf { it.isNotBlank() },
                token = cfg.token,
                sender = sender,
                body = body,
            )
            if (btRes.isSuccess) {
                return DispatchOutcome(
                    success = true,
                    channel = DeliveryChannel.BLUETOOTH,
                    detail = "已通过蓝牙 RFCOMM 免代理直连送达",
                    refreshedIp = refreshedIp,
                    refreshedTailscaleIp = effectiveTailscale.takeIf { it != cfg.tailscaleIp },
                    refreshedHost = refreshedHost,
                )
            }
            errors += "蓝牙(${btRes.exceptionOrNull()?.message ?: "未连接"})"
        }

        // 3. Tailscale 100.64.x.x 直连
        if (effectiveTailscale.isNotBlank()) {
            val tsRes = relayHttp.sendTailscale(effectiveTailscale, cfg.port, cfg.token, sender, body)
            if (tsRes.isSuccess) {
                return DispatchOutcome(
                    success = true,
                    channel = DeliveryChannel.TAILSCALE,
                    detail = "已通过 Tailscale ($effectiveTailscale) 送达",
                    refreshedIp = refreshedIp,
                    refreshedTailscaleIp = effectiveTailscale.takeIf { it != cfg.tailscaleIp },
                    refreshedHost = refreshedHost,
                )
            }
            errors += "Tailscale(${tsRes.exceptionOrNull()?.message ?: "失败"})"
        }

        // 4. 自定义 Cloudflare Worker HTTPS 中继
        if (cfg.relayUrl.isNotBlank()) {
            val relayRes = relayHttp.sendHttpsRelay(cfg.relayUrl, cfg.token, sender, body)
            if (relayRes.isSuccess) {
                return DispatchOutcome(
                    success = true,
                    channel = DeliveryChannel.HTTPS_RELAY,
                    detail = "已通过自定义 HTTPS 中继送达",
                    refreshedIp = refreshedIp,
                    refreshedTailscaleIp = effectiveTailscale.takeIf { it != cfg.tailscaleIp },
                    refreshedHost = refreshedHost,
                )
            }
            errors += "HTTPS中继(${relayRes.exceptionOrNull()?.message ?: "失败"})"
        }

        return DispatchOutcome(
            success = false,
            channel = DeliveryChannel.NONE,
            detail = errors.joinToString(" · ").ifBlank { "无可用通道" },
            refreshedIp = refreshedIp,
            refreshedTailscaleIp = effectiveTailscale.takeIf { it != cfg.tailscaleIp },
            refreshedHost = refreshedHost,
        )
    }
}
