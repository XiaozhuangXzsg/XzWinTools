package com.xzisland.companion.transport

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.net.URI
import java.util.concurrent.TimeUnit

interface RelayHttpTransport {
    suspend fun sendTailscale(
        tailscaleIp: String,
        port: Int,
        token: String,
        sender: String,
        body: String,
    ): Result<Unit>

    suspend fun sendHttpsRelay(
        baseUrl: String,
        token: String,
        sender: String,
        body: String,
    ): Result<Unit>

    suspend fun checkHttpsRelayHealth(baseUrl: String, token: String): Result<Unit>
}

class HttpsRelayClient : RelayHttpTransport {
    private val client = OkHttpClient.Builder()
        .connectTimeout(4000, TimeUnit.MILLISECONDS)
        .readTimeout(5000, TimeUnit.MILLISECONDS)
        .writeTimeout(5000, TimeUnit.MILLISECONDS)
        .build()

    override suspend fun sendTailscale(
        tailscaleIp: String,
        port: Int,
        token: String,
        sender: String,
        body: String,
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val url = WifiDirectClient.formatHttpBase(tailscaleIp, port) + "/v1/sms"
            postSms(url, token, sender, body)
        }
    }

    override suspend fun sendHttpsRelay(
        baseUrl: String,
        token: String,
        sender: String,
        body: String,
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val normalized = validatePublicHttpsUrl(baseUrl)
            postSms("$normalized/v1/sms", token, sender, body)
        }
    }

    override suspend fun checkHttpsRelayHealth(baseUrl: String, token: String): Result<Unit> =
        withContext(Dispatchers.IO) {
            runCatching {
                val normalized = validatePublicHttpsUrl(baseUrl)
                val req = Request.Builder()
                    .url("$normalized/v1/health")
                    .header("X-XzIsland-Token", token)
                    .get()
                    .build()
                client.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) {
                        error("HTTP ${resp.code}")
                    }
                }
            }
        }

    private fun postSms(url: String, token: String, sender: String, body: String) {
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
        client.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) {
                error("HTTP ${resp.code}")
            }
        }
    }

    companion object {
        private val JSON_MEDIA_TYPE = "application/json; charset=utf-8".toMediaType()

        /** 公网中继强制要求 HTTPS，防止令牌在公网明文传输 */
        fun validatePublicHttpsUrl(raw: String): String {
            val clean = raw.trim().trimEnd('/')
            val uri = URI(clean)
            require(uri.scheme.equals("https", ignoreCase = true)) {
                "自定义中继地址必须使用 https://"
            }
            require(!uri.host.isNullOrBlank()) { "中继地址缺少域名" }
            return clean
        }
    }
}
