package com.xzisland.companion.capture

import android.content.Context
import com.xzisland.companion.CompanionApp
import com.xzisland.companion.data.DeliveryRecord
import com.xzisland.companion.data.OtpFilter
import com.xzisland.companion.transport.DispatchOutcome

object RelayEntrypoint {
    /**
     * 自动监听入口（来自 SmsReceiver 或 IslandNotificationListener）：
     * 依次经过配对检查 → 可选 OTP/链接过滤 → 5 秒滑动窗口去重 → 三通道容灾投递 → 历史落盘。
     */
    suspend fun submitCaptured(
        context: Context,
        sender: String,
        body: String,
        sourceTag: String,
    ): DispatchOutcome? {
        val app = CompanionApp.from(context)
        val cfg = app.configStore.current()
        if (!cfg.isPaired) return null

        val cleanSender = sender.trim().ifBlank { sourceTag }
        val cleanBody = body.trim()
        if (cleanBody.isEmpty()) return null

        if (cfg.otpOnlyFilter && !OtpFilter.containsOtpOrVerifyLink(cleanSender, cleanBody)) {
            return null
        }

        if (!app.deduplicator.shouldAccept(cleanSender, cleanBody)) {
            return null
        }

        val outcome = app.dispatcher.dispatchWithRetry(cfg, cleanSender, cleanBody) { discovered ->
            app.configStore.update { old ->
                old.copy(
                    lanIp = discovered.ip.ifBlank { old.lanIp },
                    port = discovered.port,
                    pcHost = discovered.host.ifBlank { old.pcHost },
                    tailscaleIp = discovered.tailscaleIp ?: old.tailscaleIp,
                )
            }
        }

        app.historyStore.add(
            DeliveryRecord(
                sender = cleanSender,
                body = cleanBody,
                channel = outcome.channel.badge,
                success = outcome.success,
                detail = outcome.detail,
            ),
        )
        return outcome
    }

    /** 首页「发送测试验证码」直接触发三通道单轮测试（不经去重和过滤） */
    suspend fun sendTestOtp(context: Context): DispatchOutcome {
        val app = CompanionApp.from(context)
        val cfg = app.configStore.current()
        val code = (100000..999999).random()
        val sender = "XzIsland 伴侣测试"
        val body = "【XzIsland】您的测试验证码是 $code，用于验证手机免代理接力链路是否畅通。"
        val outcome = app.dispatcher.dispatchOnce(cfg, sender, body) { discovered ->
            app.configStore.update { old ->
                old.copy(
                    lanIp = discovered.ip.ifBlank { old.lanIp },
                    port = discovered.port,
                    pcHost = discovered.host.ifBlank { old.pcHost },
                    tailscaleIp = discovered.tailscaleIp ?: old.tailscaleIp,
                )
            }
        }
        app.historyStore.add(
            DeliveryRecord(
                sender = sender,
                body = body,
                channel = outcome.channel.badge,
                success = outcome.success,
                detail = outcome.detail,
            ),
        )
        return outcome
    }

    /** 历史记录失败条目手动重发 */
    suspend fun retryRecord(context: Context, record: DeliveryRecord): DispatchOutcome {
        val app = CompanionApp.from(context)
        val cfg = app.configStore.current()
        val outcome = app.dispatcher.dispatchOnce(cfg, record.sender, record.body) { discovered ->
            app.configStore.update { old ->
                old.copy(
                    lanIp = discovered.ip.ifBlank { old.lanIp },
                    port = discovered.port,
                    pcHost = discovered.host.ifBlank { old.pcHost },
                    tailscaleIp = discovered.tailscaleIp ?: old.tailscaleIp,
                )
            }
        }
        app.historyStore.replace(
            record.id,
            record.copy(
                timestampMs = System.currentTimeMillis(),
                channel = outcome.channel.badge,
                success = outcome.success,
                detail = outcome.detail,
            ),
        )
        return outcome
    }
}
