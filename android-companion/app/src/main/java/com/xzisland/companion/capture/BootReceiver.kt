package com.xzisland.companion.capture

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.xzisland.companion.CompanionApp

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action ?: return
        if (action != Intent.ACTION_BOOT_COMPLETED && action != Intent.ACTION_LOCKED_BOOT_COMPLETED) {
            return
        }
        val cfg = CompanionApp.from(context).configStore.current()
        if (cfg.isPaired && cfg.keepAliveEnabled) {
            RelayForegroundService.syncState(context, true)
        }
    }
}
