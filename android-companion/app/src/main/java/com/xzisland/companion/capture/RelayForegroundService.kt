package com.xzisland.companion.capture

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import com.xzisland.companion.CompanionApp
import com.xzisland.companion.MainActivity
import com.xzisland.companion.R

/**
 * 低干扰常驻前台保活服务：防止 ColorOS 锁屏或后台长时间静置后清理接力进程。
 */
class RelayForegroundService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        ensureChannel()
        val notification = buildNotification()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
        return START_STICKY
    }

    private fun ensureChannel() {
        val nm = getSystemService(NotificationManager::class.java) ?: return
        if (nm.getNotificationChannel(CHANNEL_ID) != null) return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "XzIsland 后台接力保活",
            NotificationManager.IMPORTANCE_MIN,
        ).apply {
            description = "保持短信验证码与通知秒级同步至电脑灵动岛（静默低干扰）"
            setShowBadge(false)
            enableLights(false)
            enableVibration(false)
        }
        nm.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val cfg = CompanionApp.from(this).configStore.current()
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val channels = buildList {
            if (cfg.lanIp.isNotBlank()) add("Wi-Fi")
            if (cfg.bluetoothEnabled) add("蓝牙")
            if (cfg.tailscaleIp.isNotBlank()) add("Tailscale")
            if (cfg.relayUrl.isNotBlank()) add("中继")
        }.joinToString(" · ").ifBlank { "等待配对" }

        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_xz)
            .setContentTitle("XzIsland 接力待命中")
            .setContentText("活跃通道：$channels")
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setContentIntent(openIntent)
            .build()
    }

    companion object {
        private const val CHANNEL_ID = "xzisland_relay_keepalive"
        private const val NOTIFICATION_ID = 37921

        fun syncState(context: Context, enabled: Boolean) {
            val intent = Intent(context, RelayForegroundService::class.java)
            runCatching {
                if (enabled) {
                    ContextCompat.startForegroundService(context, intent)
                } else {
                    context.stopService(intent)
                }
            }
        }
    }
}
