package com.xzisland.companion

import android.app.Application
import android.content.Context
import com.xzisland.companion.capture.RelayForegroundService
import com.xzisland.companion.data.DeliveryHistoryStore
import com.xzisland.companion.data.PairConfigStore
import com.xzisland.companion.data.SmsDeduplicator
import com.xzisland.companion.transport.BluetoothRelayClient
import com.xzisland.companion.transport.HttpsRelayClient
import com.xzisland.companion.transport.RelayDispatcher
import com.xzisland.companion.transport.WifiDirectClient

class CompanionApp : Application() {
    lateinit var configStore: PairConfigStore
        private set
    lateinit var historyStore: DeliveryHistoryStore
        private set
    lateinit var wifiClient: WifiDirectClient
        private set
    lateinit var bluetoothClient: BluetoothRelayClient
        private set
    lateinit var httpsRelayClient: HttpsRelayClient
        private set
    lateinit var dispatcher: RelayDispatcher
        private set
    lateinit var deduplicator: SmsDeduplicator
        private set

    override fun onCreate() {
        super.onCreate()
        configStore = PairConfigStore(this)
        historyStore = DeliveryHistoryStore(this)
        wifiClient = WifiDirectClient(this)
        bluetoothClient = BluetoothRelayClient(this)
        httpsRelayClient = HttpsRelayClient()
        dispatcher = RelayDispatcher(wifiClient, bluetoothClient, httpsRelayClient)
        deduplicator = SmsDeduplicator(windowMs = 5_000L)

        val cfg = configStore.current()
        if (cfg.isPaired && cfg.keepAliveEnabled) {
            RelayForegroundService.syncState(this, true)
        }
    }

    companion object {
        fun from(context: Context): CompanionApp =
            context.applicationContext as CompanionApp
    }
}
