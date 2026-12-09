package com.xzisland.companion

import com.xzisland.companion.data.OtpFilter
import com.xzisland.companion.data.SmsDeduplicator
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OtpFilterAndDeduplicatorTest {
    @Test
    fun detectsNumericAndAlphanumericOtpAndVerifyLinks() {
        assertTrue(OtpFilter.containsOtpOrVerifyLink("招商银行", "您的验证码是 426815，5分钟内有效"))
        assertEquals("426815", OtpFilter.extractCodePreview("您的验证码是 426815，5分钟内有效"))

        assertTrue(OtpFilter.containsOtpOrVerifyLink("GitHub", "Your verification code is A7K9P2."))
        assertEquals("A7K9P2", OtpFilter.extractCodePreview("Your verification code is A7K9P2."))

        assertTrue(OtpFilter.containsOtpOrVerifyLink("Notion", "Click to verify your login: https://example.com/auth?t=123"))

        assertFalse(OtpFilter.containsOtpOrVerifyLink("某商城", "双十二全场五折大促，点击抢购限时优惠券！"))
        assertFalse(OtpFilter.containsOtpOrVerifyLink("快递", "欢迎光临本店，今日全场包邮"))
    }

    @Test
    fun deduplicatesWithinSlidingWindowAcrossSmsAndNotification() {
        var now = 10_000L
        val dedup = SmsDeduplicator(windowMs = 5_000L, clock = { now })

        // 原始短信广播到达
        assertTrue(dedup.shouldAccept("10690123", "【银行】您的验证码是 884210，切勿泄露"))
        // 1 秒后通知栏兜底以中文标题到达相同正文 → 应去重
        now += 1_200L
        assertFalse(dedup.shouldAccept("招商银行", "【银行】您的验证码是 884210，切勿泄露"))

        // 超过 5 秒窗口后允许再次接收
        now += 4_500L
        assertTrue(dedup.shouldAccept("10690123", "【银行】您的验证码是 884210，切勿泄露"))
    }
}
