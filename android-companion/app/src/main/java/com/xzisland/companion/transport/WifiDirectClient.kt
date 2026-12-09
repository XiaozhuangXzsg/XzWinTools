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
import java.net.Proxy
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume

data class DiscoveredHost(
    val host: String,
    val ip: String,
    val tailscaleIp: String?,
    val port: Int,
    val btUuid: String,
)

interface WifiTransport {
    suspend fun sendSms(ip: String, port: Int, token: String, sender: String, body: String): Result<Unit>
    suspend fun discoverPc(port: Int): DiscoveredHost?
    suspend fun checkHealth(ip: String, port: Int, token: String): Result<Unit>
}

class WifiDirectClient(private val context: Context) : WifiTransport {

    /**
     * 显式寻找物理 Wi-Fi Network（排除 VPN 虚拟网卡），
     * 配合 Proxy.NO_PROXY，在代理开启 allowBypass 时直接走底层物理 Wi-Fi 网卡。
     */
    @Suppress("DEPRECATION")
    private suspend fun findPhysicalWifiNetwork(): Network? {
        val cm = context.getSystemService(ConnectivityManager::class.java) ?: return null
        cm.allNetworks.firstOrNull { net ->
            val caps = cm.getNetworkCapabilities(net) ?: return@firstOrNull false
            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                !caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)
        }?.let { return it }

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
                runCatching { cm.requestNetwork(req, cb) }
                    .onFailure { if (cont.isActive) cont.resume(null) }
                cont.invokeOnCancellation { runCatching { cm.unregisterNetworkCallback(cb) } }
            }
        }
    }

    private suspend fun buildClient(): OkHttpClient {
        val wifiNet = findPhysicalWifiNetwork()
        val builder = OkHttpClient.Builder()
            .connectTimeout(1200, TimeUnit.MILLISECONDS)
            .readTimeout(1500, TimeUnit.MILLISECONDS)
            .writeTimeout(1500, TimeUnit.MILLISECONDS)
            .proxy(Proxy.NO_PROXY)
        if (wifiNet != null) {
            builder.socketFactory(wifiNet.socketFactory)
        }
        return builder.build()
    }

    override suspend fun sendSms(
        ip: String,
        port: Int,
        token: String,
        sender: String,
        body: String,
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val url = formatHttpBase(ip, port) + "/v1/sms"
            val payload = JSONObject().apply {
                put("sender", sender)
                put("body", body)
                put("timestamp_ms", System.currentTimeMillis())
            }.toString()
            val req = Request.Builder()
                .url(url)
                .header("X-XzIsland-Token", token)
                .post(payload.toRequestBody(JSON_MEDIA_TYPE))
                .build()
            buildClient().newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) {
                    error("HTTP ${resp.code}")
                }
            }
        }
    }

    override suspend fun checkHealth(ip: String, port: Int, token: String): Result<Unit> =
        withContext(Dispatchers.IO) {
            runCatching {
                val url = formatHttpBase(ip, port) + "/v1/health"
                val req = Request.Builder()
                    .url(url)
                    .header("X-XzIsland-Token", token)
                    .get()
                    .build()
                buildClient().newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) {
                        error("HTTP ${resp.code}")
                    }
                }
            }
        }

    /** UDP 广播自动发现同局域网 PC 最新物理 IP（协议包与 PC 端 lan_sms.rs 对齐） */
    override suspend fun discoverPc(port: Int): DiscoveredHost? = withContext(Dispatchers.IO) {
        runCatching {
            val wifiNet = findPhysicalWifiNetwork()
            DatagramSocket().use { sock ->
                if (wifiNet != null) {
                    runCatching { wifiNet.bindSocket(sock) }
                }
                sock.broadcast = true
                sock.soTimeout = 950
                val probe = DISCOVERY_PROBE.toByteArray(Charsets.UTF_8)
                sock.send(
                    DatagramPacket(
                        probe,
                        probe.size,
                        InetAddress.getByName("255.255.255.255"),
                        port,
                    ),
                )
                val buf = ByteArray(1024)
                val reply = DatagramPacket(buf, buf.size)
                sock.receive(reply)
                val raw = String(reply.data, 0, reply.length, Charsets.UTF_8)
                parseDiscoveryReply(raw, port)
            }
        }.getOrNull()
    }

    companion object {
        const val DISCOVERY_PROBE = "XZISLAND_DISCOVER_V1"
        private val JSON_MEDIA_TYPE = "application/json; charset=utf-8".toMediaType()

        fun formatHttpBase(host: String, port: Int): String {
            val clean = host.trim().removePrefix("[").removeSuffix("]")
            return if (clean.contains(':')) {
                "http://[$clean]:$port"
            } else {
                "http://$clean:$port"
            }
        }

        fun parseDiscoveryReply(rawJson: String, fallbackPort: Int): DiscoveredHost? {
            val obj = runCatching { JSONObject(rawJson) }.getOrNull() ?: return null
            if (obj.optString("service") != "xzisland-sms") return null
            val ip = obj.optString("ip").trim()
            if (ip.isEmpty()) return null
            return DiscoveredHost(
                host = obj.optString("host").trim(),
                ip = ip,
                tailscaleIp = obj.optString("tailscale_ip").trim().takeIf { it.isNotEmpty() },
                port = obj.optInt("port", fallbackPort).coerceIn(1, 65535),
                btUuid = obj.optString("bt_uuid").trim(),
            )
        }
    }
}
