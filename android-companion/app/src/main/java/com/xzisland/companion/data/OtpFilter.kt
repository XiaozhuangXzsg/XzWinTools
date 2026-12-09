package com.xzisland.companion.data

/**
 * 与 XzIsland PC 端 `xz-core::otp_filter` 保持一致的本地验证码与验证链接检测器。
 * 开启「仅转发含验证码/验证链接」时用于就地过滤广告/营销类短信与通知。
 */
object OtpFilter {
    private val OTP_KEYWORDS = listOf(
        "验证码", "校验码", "动态码", "安全码", "确认码", "登录码", "注册码",
        "取件码", "核销码", "授权码", "口令",
        "verification code", "verify code", "security code", "login code",
        "passcode", "one-time", "otp", "pin code", "auth code", "2fa",
    )

    private val LINK_KEYWORDS = listOf(
        "验证", "确认", "登录", "激活", "重置", "绑定", "授权",
        "verify", "confirm", "login", "sign in", "activate", "reset", "auth", "token",
    )

    private val DIGIT_CODE_REGEX = Regex("""(?<![A-Za-z0-9])\d{4,8}(?![A-Za-z0-9])""")
    private val ALNUM_CODE_REGEX = Regex("""(?<![A-Za-z0-9])(?=[A-Za-z0-9]*\d)(?=[A-Za-z0-9]*[A-Za-z])[A-Za-z0-9]{4,8}(?![A-Za-z0-9])""")
    private val URL_REGEX = Regex("""https?://[^\s<>"'，。；！？）】]+""", RegexOption.IGNORE_CASE)

    fun containsOtpOrVerifyLink(sender: String, body: String): Boolean {
        val combined = "$sender $body"
        val lower = combined.lowercase()

        val hasOtpKeyword = OTP_KEYWORDS.any { lower.contains(it) }
        if (hasOtpKeyword) {
            if (DIGIT_CODE_REGEX.containsMatchIn(body) || ALNUM_CODE_REGEX.containsMatchIn(body)) {
                return true
            }
        }

        val hasUrl = URL_REGEX.containsMatchIn(body)
        if (hasUrl && LINK_KEYWORDS.any { lower.contains(it) }) {
            return true
        }

        return false
    }

    fun extractCodePreview(body: String): String? {
        val lower = body.lowercase()
        if (OTP_KEYWORDS.none { lower.contains(it) }) return null
        return DIGIT_CODE_REGEX.find(body)?.value
            ?: ALNUM_CODE_REGEX.find(body)?.value
    }
}
