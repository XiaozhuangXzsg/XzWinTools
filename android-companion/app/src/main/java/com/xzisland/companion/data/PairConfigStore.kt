package com.xzisland.companion.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * 本地配置存储：敏感 Token 通过 Android KeyStore (AES-256-GCM) 加密落盘，
 * 绝不明文存储到 SharedPreferences。
 */
class PairConfigStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    private val _state = MutableStateFlow(readConfig())
    val state: StateFlow<PairConfig> = _state.asStateFlow()

    fun current(): PairConfig = _state.value

    fun update(transform: (PairConfig) -> PairConfig): PairConfig {
        val next = transform(_state.value)
        writeConfig(next)
        _state.value = next
        return next
    }

    fun applyPairing(parsed: ParsedPairingQr): PairConfig = update { old ->
        old.copy(
            lanIp = parsed.host,
            port = parsed.port,
            token = parsed.token,
        )
    }

    private fun readConfig(): PairConfig {
        val token = decryptToken(prefs.getString(KEY_TOKEN_ENC, null).orEmpty())
        val whitelist = prefs.getStringSet(KEY_WHITELIST, emptySet()).orEmpty().toSet()
        return PairConfig(
            lanIp = prefs.getString(KEY_LAN_IP, "").orEmpty(),
            port = prefs.getInt(KEY_PORT, PairConfig.DEFAULT_PORT).coerceIn(1, 65535),
            token = token,
            pcHost = prefs.getString(KEY_PC_HOST, "").orEmpty(),
            pcBtMac = prefs.getString(KEY_BT_MAC, "").orEmpty(),
            pcBtName = prefs.getString(KEY_BT_NAME, "").orEmpty(),
            tailscaleIp = prefs.getString(KEY_TAILSCALE_IP, "").orEmpty(),
            relayUrl = prefs.getString(KEY_RELAY_URL, "").orEmpty(),
            bluetoothEnabled = prefs.getBoolean(KEY_BT_ENABLED, true),
            keepAliveEnabled = prefs.getBoolean(KEY_KEEP_ALIVE, true),
            otpOnlyFilter = prefs.getBoolean(KEY_OTP_ONLY, false),
            smsCaptureEnabled = prefs.getBoolean(KEY_SMS_CAPTURE, true),
            notificationCaptureEnabled = prefs.getBoolean(KEY_NOTIF_CAPTURE, true),
            whitelistedPackages = whitelist,
        )
    }

    private fun writeConfig(cfg: PairConfig) {
        val encToken = if (cfg.token.isBlank()) "" else encryptToken(cfg.token)
        prefs.edit()
            .putString(KEY_LAN_IP, cfg.lanIp.trim())
            .putInt(KEY_PORT, cfg.port.coerceIn(1, 65535))
            .putString(KEY_TOKEN_ENC, encToken)
            .putString(KEY_PC_HOST, cfg.pcHost.trim())
            .putString(KEY_BT_MAC, cfg.pcBtMac.trim())
            .putString(KEY_BT_NAME, cfg.pcBtName.trim())
            .putString(KEY_TAILSCALE_IP, cfg.tailscaleIp.trim())
            .putString(KEY_RELAY_URL, cfg.relayUrl.trim())
            .putBoolean(KEY_BT_ENABLED, cfg.bluetoothEnabled)
            .putBoolean(KEY_KEEP_ALIVE, cfg.keepAliveEnabled)
            .putBoolean(KEY_OTP_ONLY, cfg.otpOnlyFilter)
            .putBoolean(KEY_SMS_CAPTURE, cfg.smsCaptureEnabled)
            .putBoolean(KEY_NOTIF_CAPTURE, cfg.notificationCaptureEnabled)
            .putStringSet(KEY_WHITELIST, cfg.whitelistedPackages)
            .apply()
    }

    private fun getOrCreateKey(): SecretKey {
        val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (ks.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }

        val keyGenerator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        keyGenerator.init(spec)
        return keyGenerator.generateKey()
    }

    private fun encryptToken(plain: String): String = runCatching {
        val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = cipher.iv
        val ciphertext = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
        val combined = ByteArray(1 + iv.size + ciphertext.size)
        combined[0] = iv.size.toByte()
        System.arraycopy(iv, 0, combined, 1, iv.size)
        System.arraycopy(ciphertext, 0, combined, 1 + iv.size, ciphertext.size)
        "gcm:" + Base64.encodeToString(combined, Base64.NO_WRAP)
    }.getOrDefault("")

    private fun decryptToken(stored: String): String {
        if (!stored.startsWith("gcm:")) return ""
        return runCatching {
            val combined = Base64.decode(stored.removePrefix("gcm:"), Base64.NO_WRAP)
            if (combined.size < 14) return ""
            val ivLen = combined[0].toInt() and 0xFF
            if (ivLen !in 12..16 || combined.size <= 1 + ivLen) return ""
            val iv = combined.copyOfRange(1, 1 + ivLen)
            val ciphertext = combined.copyOfRange(1 + ivLen, combined.size)
            val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(128, iv))
            String(cipher.doFinal(ciphertext), Charsets.UTF_8)
        }.getOrDefault("")
    }

    companion object {
        private const val PREFS_NAME = "xzisland_companion_prefs"
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val KEY_ALIAS = "xzisland_token_aes_gcm_v1"
        private const val AES_GCM_TRANSFORMATION = "AES/GCM/NoPadding"

        private const val KEY_LAN_IP = "lan_ip"
        private const val KEY_PORT = "port"
        private const val KEY_TOKEN_ENC = "token_enc"
        private const val KEY_PC_HOST = "pc_host"
        private const val KEY_BT_MAC = "pc_bt_mac"
        private const val KEY_BT_NAME = "pc_bt_name"
        private const val KEY_TAILSCALE_IP = "tailscale_ip"
        private const val KEY_RELAY_URL = "relay_url"
        private const val KEY_BT_ENABLED = "bt_enabled"
        private const val KEY_KEEP_ALIVE = "keep_alive"
        private const val KEY_OTP_ONLY = "otp_only"
        private const val KEY_SMS_CAPTURE = "sms_capture"
        private const val KEY_NOTIF_CAPTURE = "notif_capture"
        private const val KEY_WHITELIST = "whitelist_packages"
    }
}
