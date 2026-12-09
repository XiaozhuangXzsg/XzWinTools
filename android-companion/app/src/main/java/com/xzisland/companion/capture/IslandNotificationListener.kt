package com.xzisland.companion.capture

import android.app.Notification
import android.content.ComponentName
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import com.xzisland.companion.CompanionApp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/**
 * 引擎 2：通知栏监听兜底服务。
 * 专门兼容 ColorOS (OPPO / 一加 / 真我) 等国产 ROM 对原始短信广播的限制，
 * 并支持将用户勾选的白名单 App（微信 / QQ / 银行 / 邮箱等）通知同步至 XzIsland 电脑端。
 */
class IslandNotificationListener : NotificationListenerService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        val status = sbn ?: return
        val pkg = status.packageName ?: return
        if (pkg == applicationContext.packageName) return

        val notif = status.notification ?: return
        if ((notif.flags and Notification.FLAG_ONGOING_EVENT) != 0) return
        if ((notif.flags and Notification.FLAG_GROUP_SUMMARY) != 0) return

        val app = CompanionApp.from(applicationContext)
        val cfg = app.configStore.current()
        if (!cfg.notificationCaptureEnabled) return

        val isSmsPkg = pkg in SMS_PACKAGES
        val isWhitelisted = pkg in cfg.whitelistedPackages
        if (!isSmsPkg && !isWhitelisted) return

        val extras = notif.extras ?: return
        val title = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty().trim()
        val body = (
            extras.getCharSequence(Notification.EXTRA_BIG_TEXT)
                ?: extras.getCharSequence(Notification.EXTRA_TEXT)
            )?.toString().orEmpty().trim()
        if (body.isBlank()) return

        val appLabel = runCatching {
            val ai = packageManager.getApplicationInfo(pkg, 0)
            packageManager.getApplicationLabel(ai).toString().trim()
        }.getOrDefault(pkg)

        val sender = when {
            isSmsPkg && title.isNotBlank() -> title
            title.isNotBlank() && !title.equals(appLabel, ignoreCase = true) -> "$appLabel · $title"
            else -> title.ifBlank { appLabel }
        }

        scope.launch {
            RelayEntrypoint.submitCaptured(
                context = applicationContext,
                sender = sender,
                body = body,
                sourceTag = appLabel,
            )
        }
    }

    override fun onListenerDisconnected() {
        super.onListenerDisconnected()
        runCatching {
            requestRebind(ComponentName(this, IslandNotificationListener::class.java))
        }
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        val SMS_PACKAGES = setOf(
            "com.android.mms",
            "com.oplus.mms",
            "com.coloros.mms",
            "com.google.android.apps.messaging",
            "com.samsung.android.messaging",
            "com.miui.mms",
            "com.vivo.mms",
            "com.hihonor.mms",
        )
    }
}
