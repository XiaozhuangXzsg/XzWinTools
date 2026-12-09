package com.xzisland.companion.transport

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.ContextCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.util.UUID

data class BondedBtDevice(
    val name: String,
    val address: String,
)

interface BluetoothTransport {
    suspend fun sendSms(
        pcBluetoothAddress: String?,
        token: String,
        sender: String,
        body: String,
    ): Result<Unit>
}

/**
 * 通道 2：蓝牙 RFCOMM SPP 直连客户端。
 * 完全不走手机网络协议栈，彻底免疫 Clash / v2rayNG / Sing-box 等全局 TUN 代理。
 */
class BluetoothRelayClient(private val context: Context) : BluetoothTransport {

    fun hasConnectPermission(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.BLUETOOTH_CONNECT,
        ) == PackageManager.PERMISSION_GRANTED
    }

    @SuppressLint("MissingPermission")
    fun listBondedDevices(): List<BondedBtDevice> {
        if (!hasConnectPermission()) return emptyList()
        val adapter = context.getSystemService(BluetoothManager::class.java)?.adapter ?: return emptyList()
        if (!adapter.isEnabled) return emptyList()
        return runCatching {
            adapter.bondedDevices.orEmpty()
                .map { BondedBtDevice(name = it.name?.takeIf { n -> n.isNotBlank() } ?: it.address, address = it.address) }
                .sortedBy { it.name.lowercase() }
        }.getOrDefault(emptyList())
    }

    @SuppressLint("MissingPermission")
    override suspend fun sendSms(
        pcBluetoothAddress: String?,
        token: String,
        sender: String,
        body: String,
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            require(hasConnectPermission()) { "缺少蓝牙连接权限" }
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
                            .readLine()
                            .orEmpty()
                        if (ack.contains("\"ok\":true")) {
                            return@runCatching
                        }
                        error("PC 拒绝蓝牙消息: ${ack.ifBlank { "无响应" }}")
                    }
                } catch (t: Throwable) {
                    lastErr = t
                }
            }
            throw (lastErr ?: IllegalStateException("未找到运行中的 XzIsland 蓝牙服务"))
        }
    }

    companion object {
        val SERVICE_UUID: UUID = UUID.fromString("8A4F7C10-5B3E-4E2A-9D61-787A69736C61")
    }
}
