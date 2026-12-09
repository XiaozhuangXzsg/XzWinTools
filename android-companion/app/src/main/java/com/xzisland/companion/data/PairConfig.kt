package com.xzisland.companion.data

import java.net.URI
import java.net.URLDecoder

data class PairConfig(
    val lanIp: String = "",
    val port: Int = DEFAULT_PORT,
    val token: String = "",
    val pcHost: String = "",
    val pcBtMac: String = "",
    val pcBtName: String = "",
    val tailscaleIp: String = "",
    val relayUrl: String = "",
    val bluetoothEnabled: Boolean = true,
    val keepAliveEnabled: Boolean = true,
    val otpOnlyFilter: Boolean = false,
    val smsCaptureEnabled: Boolean = true,
    val notificationCaptureEnabled: Boolean = true,
    val whitelistedPackages: Set<String> = emptySet(),
) {
    val isPaired: Boolean
        get() = token.isNotBlank() && (
            lanIp.isNotBlank() ||
                (bluetoothEnabled && pcBtMac.isNotBlank()) ||
                tailscaleIp.isNotBlank() ||
                relayUrl.isNotBlank()
            )

    companion object {
        const val DEFAULT_PORT = 37921
    }
}

data class ParsedPairingQr(
    val host: String,
    val port: Int,
    val token: String,
)

object PairingQrParser {
    /**
     * 解析 PC 端「通知与接力」二维码：
     * - IPv4: `http://192.168.8.3:37921/pair#token=<TOKEN>`
     * - IPv6: `http://[fd7a:115c:a1e0::1]:37921/pair#token=<TOKEN>`
     * - 兼容旧版 query 参数 `?token=<TOKEN>`
     */
    fun parse(rawInput: String): ParsedPairingQr? {
        val trimmed = rawInput.trim()
        if (trimmed.isEmpty()) return null
        val uri = runCatching { URI(trimmed) }.getOrNull() ?: return null
        val scheme = uri.scheme?.lowercase() ?: return null
        if (scheme != "http" && scheme != "https") return null

        val rawHost = uri.host?.trim().orEmpty()
        if (rawHost.isEmpty()) return null
        val host = rawHost.removePrefix("[").removeSuffix("]")
        val port = if (uri.port in 1..65535) uri.port else PairConfig.DEFAULT_PORT

        val token = extractParam(uri.rawFragment, "token")
            ?: extractParam(uri.rawQuery, "token")
            ?: return null
        if (token.isBlank()) return null

        return ParsedPairingQr(host = host, port = port, token = token)
    }

    private fun extractParam(raw: String?, key: String): String? {
        if (raw.isNullOrBlank()) return null
        val prefix = "$key="
        for (part in raw.split('&')) {
            if (part.startsWith(prefix)) {
                val encoded = part.removePrefix(prefix)
                return runCatching { URLDecoder.decode(encoded, "UTF-8") }
                    .getOrDefault(encoded)
                    .trim()
                    .takeIf { it.isNotEmpty() }
            }
        }
        return null
    }
}
