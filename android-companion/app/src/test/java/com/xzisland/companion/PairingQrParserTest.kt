package com.xzisland.companion

import com.xzisland.companion.data.PairConfig
import com.xzisland.companion.data.PairingQrParser
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class PairingQrParserTest {
    @Test
    fun parsesIpv4FragmentPairingQr() {
        val parsed = PairingQrParser.parse("http://192.168.8.3:37921/pair#token=abc_123-XYZ")
        assertNotNull(parsed)
        assertEquals("192.168.8.3", parsed!!.host)
        assertEquals(37921, parsed.port)
        assertEquals("abc_123-XYZ", parsed.token)
    }

    @Test
    fun parsesIpv6FragmentPairingQr() {
        val parsed = PairingQrParser.parse("http://[fd7a:115c:a1e0::1]:9123/pair#token=t0k%2B1")
        assertNotNull(parsed)
        assertEquals("fd7a:115c:a1e0::1", parsed!!.host)
        assertEquals(9123, parsed.port)
        assertEquals("t0k+1", parsed.token)
    }

    @Test
    fun supportsLegacyQueryTokenAndDefaultPort() {
        val parsed = PairingQrParser.parse("http://192.168.1.20/pair?token=legacyTok")
        assertNotNull(parsed)
        assertEquals("192.168.1.20", parsed!!.host)
        assertEquals(PairConfig.DEFAULT_PORT, parsed.port)
        assertEquals("legacyTok", parsed.token)
    }

    @Test
    fun rejectsMissingTokenOrInvalidScheme() {
        assertNull(PairingQrParser.parse("http://192.168.8.3:37921/pair"))
        assertNull(PairingQrParser.parse("ftp://192.168.8.3:37921/pair#token=abc"))
        assertNull(PairingQrParser.parse("not a url"))
    }
}
