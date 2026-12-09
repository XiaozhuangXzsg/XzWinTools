package com.xzisland.companion

import com.xzisland.companion.data.PairConfig
import com.xzisland.companion.transport.BluetoothTransport
import com.xzisland.companion.transport.DeliveryChannel
import com.xzisland.companion.transport.DiscoveredHost
import com.xzisland.companion.transport.HttpsRelayClient
import com.xzisland.companion.transport.RelayDispatcher
import com.xzisland.companion.transport.RelayHttpTransport
import com.xzisland.companion.transport.WifiDirectClient
import com.xzisland.companion.transport.WifiTransport
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RelayDispatcherTest {
    private class FakeWifi(
        private val sendBehavior: (String, Int) -> Result<Unit>,
        private val discovery: DiscoveredHost? = null,
    ) : WifiTransport {
        val attemptedIps = mutableListOf<String>()
        override suspend fun sendSms(ip: String, port: Int, token: String, sender: String, body: String): Result<Unit> {
            attemptedIps += ip
            return sendBehavior(ip, port)
        }

        override suspend fun discoverPc(port: Int): DiscoveredHost? = discovery
        override suspend fun checkHealth(ip: String, port: Int, token: String): Result<Unit> = Result.success(Unit)
    }

    private class FakeBt(private val result: Result<Unit>) : BluetoothTransport {
        var calls = 0
        override suspend fun sendSms(pcBluetoothAddress: String?, token: String, sender: String, body: String): Result<Unit> {
            calls += 1
            return result
        }
    }

    private class FakeRelay(
        private val tsResult: Result<Unit> = Result.failure(IllegalStateException("ts down")),
        private val httpsResult: Result<Unit> = Result.failure(IllegalStateException("relay down")),
    ) : RelayHttpTransport {
        var tsCalls = 0
        var httpsCalls = 0
        override suspend fun sendTailscale(tailscaleIp: String, port: Int, token: String, sender: String, body: String): Result<Unit> {
            tsCalls += 1
            return tsResult
        }

        override suspend fun sendHttpsRelay(baseUrl: String, token: String, sender: String, body: String): Result<Unit> {
            httpsCalls += 1
            return httpsResult
        }

        override suspend fun checkHttpsRelayHealth(baseUrl: String, token: String): Result<Unit> = httpsResult
    }

    @Test
    fun refreshesLanIpViaUdpWhenInitialIpFails() = runTest {
        val wifi = FakeWifi(
            sendBehavior = { ip, _ ->
                if (ip == "192.168.8.99") Result.success(Unit) else Result.failure(RuntimeException("timeout"))
            },
            discovery = DiscoveredHost("MY-PC", "192.168.8.99", "100.88.1.2", 37921, "8A4F7C10-5B3E-4E2A-9D61-787A69736C61"),
        )
        val bt = FakeBt(Result.success(Unit))
        val relay = FakeRelay()
        val dispatcher = RelayDispatcher(wifi, bt, relay, retryDelaysMs = listOf(0L))

        val cfg = PairConfig(lanIp = "192.168.8.3", token = "secret")
        var refreshed: DiscoveredHost? = null
        val outcome = dispatcher.dispatchWithRetry(cfg, "Bank", "Code 123456") { refreshed = it }

        assertTrue(outcome.success)
        assertEquals(DeliveryChannel.WIFI_LAN, outcome.channel)
        assertEquals(listOf("192.168.8.3", "192.168.8.99"), wifi.attemptedIps)
        assertEquals("192.168.8.99", refreshed?.ip)
        assertEquals(0, bt.calls)
    }

    @Test
    fun fallsBackToBluetoothWhenProxyBlocksLan() = runTest {
        val wifi = FakeWifi(sendBehavior = { _, _ -> Result.failure(RuntimeException("blocked by VPN")) })
        val bt = FakeBt(Result.success(Unit))
        val relay = FakeRelay()
        val dispatcher = RelayDispatcher(wifi, bt, relay, retryDelaysMs = listOf(0L))

        val cfg = PairConfig(lanIp = "192.168.8.3", token = "secret", bluetoothEnabled = true)
        val outcome = dispatcher.dispatchWithRetry(cfg, "Bank", "Code 654321")

        assertTrue(outcome.success)
        assertEquals(DeliveryChannel.BLUETOOTH, outcome.channel)
        assertEquals(1, bt.calls)
    }

    @Test
    fun fallsBackToTailscaleAndHttpsRelayWhenLocalChannelsFail() = runTest {
        val wifi = FakeWifi(sendBehavior = { _, _ -> Result.failure(RuntimeException("offline")) })
        val bt = FakeBt(Result.failure(RuntimeException("out of range")))
        val relay = FakeRelay(tsResult = Result.failure(RuntimeException("no ts")), httpsResult = Result.success(Unit))
        val dispatcher = RelayDispatcher(wifi, bt, relay, retryDelaysMs = listOf(0L))

        val cfg = PairConfig(
            lanIp = "192.168.8.3",
            token = "secret",
            tailscaleIp = "100.88.1.9",
            relayUrl = "https://relay.example.com",
        )
        val outcome = dispatcher.dispatchWithRetry(cfg, "Bank", "Code 999888")

        assertTrue(outcome.success)
        assertEquals(DeliveryChannel.HTTPS_RELAY, outcome.channel)
        assertEquals(1, relay.tsCalls)
        assertEquals(1, relay.httpsCalls)
    }

    @Test
    fun parsesDiscoveryJsonAndEnforcesHttpsRelay() {
        val host = WifiDirectClient.parseDiscoveryReply(
            """{"service":"xzisland-sms","version":1,"host":"DESKTOP","ip":"192.168.8.3","tailscale_ip":"100.64.1.2","port":37921,"bt_uuid":"8A4F7C10-5B3E-4E2A-9D61-787A69736C61"}""",
            37921,
        )
        assertNotNull(host)
        assertEquals("192.168.8.3", host!!.ip)
        assertEquals("100.64.1.2", host.tailscaleIp)
        assertEquals("http://[fd7a::1]:37921", WifiDirectClient.formatHttpBase("fd7a::1", 37921))

        assertEquals("https://relay.example.com", HttpsRelayClient.validatePublicHttpsUrl("https://relay.example.com/"))
        val httpRejected = runCatching { HttpsRelayClient.validatePublicHttpsUrl("http://relay.example.com") }.isFailure
        assertTrue(httpRejected)
    }

    @Test
    fun failsFastWhenUnpaired() = runTest {
        val dispatcher = RelayDispatcher(
            FakeWifi({ _, _ -> Result.success(Unit) }),
            FakeBt(Result.success(Unit)),
            FakeRelay(),
        )
        val outcome = dispatcher.dispatchWithRetry(PairConfig(), "Test", "Hello")
        assertFalse(outcome.success)
        assertEquals(DeliveryChannel.NONE, outcome.channel)
    }
}
