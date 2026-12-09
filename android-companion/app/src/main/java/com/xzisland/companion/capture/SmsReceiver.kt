package com.xzisland.companion.capture

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.provider.Telephony
import com.xzisland.companion.CompanionApp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * 引擎 1：标准短信广播接收器（支持多段长短信拼接与 goAsync 异步防超时）。
 */
class SmsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Telephony.Sms.Intents.SMS_RECEIVED_ACTION) return
        val app = CompanionApp.from(context)
        if (!app.configStore.current().smsCaptureEnabled) return

        val messages = Telephony.Sms.Intents.getMessagesFromIntent(intent)
        if (messages.isEmpty()) return

        val sender = messages.firstOrNull()?.displayOriginatingAddress?.trim().orEmpty()
            .ifBlank { "短信" }
        val fullBody = messages.joinToString(separator = "") { it.displayMessageBody.orEmpty() }
        if (fullBody.isBlank()) return

        val pending = goAsync()
        CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
            try {
                RelayEntrypoint.submitCaptured(
                    context = context.applicationContext,
                    sender = sender,
                    body = fullBody,
                    sourceTag = "短信",
                )
            } finally {
                pending.finish()
            }
        }
    }
}
