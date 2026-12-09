package com.xzisland.companion.data

import java.security.MessageDigest

/**
 * 5 秒滑动窗口内容去重器，防止同一条短信同时触发 SMS_RECEIVED 与通知栏兜底而推送两次。
 */
class SmsDeduplicator(
    private val windowMs: Long = 5_000L,
    private val clock: () -> Long = { System.currentTimeMillis() },
) {
    private val seen = LinkedHashMap<String, Long>()

    @Synchronized
    fun shouldAccept(sender: String, body: String): Boolean {
        val now = clock()
        prune(now)
        val digest = fingerprint(sender, body)
        val prev = seen[digest]
        if (prev != null && now - prev < windowMs) {
            return false
        }
        seen[digest] = now
        return true
    }

    private fun prune(now: Long) {
        val it = seen.entries.iterator()
        while (it.hasNext()) {
            val entry = it.next()
            if (now - entry.value >= windowMs) {
                it.remove()
            }
        }
    }

    private fun fingerprint(sender: String, body: String): String {
        val normBody = body.trim().replace(Regex("\\s+"), " ")
        // 部分国产 ROM 通知栏的发件人名称与短信原始号码不同，因此以正文归一化为主指纹
        val material = if (normBody.length >= 8) normBody else "${sender.trim()}|$normBody"
        val md = MessageDigest.getInstance("SHA-256")
        val bytes = md.digest(material.toByteArray(Charsets.UTF_8))
        return bytes.joinToString("") { "%02x".format(it) }
    }
}
