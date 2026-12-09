package com.xzisland.companion.data

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

data class DeliveryRecord(
    val id: String = UUID.randomUUID().toString(),
    val sender: String,
    val body: String,
    val timestampMs: Long = System.currentTimeMillis(),
    val channel: String,
    val success: Boolean,
    val detail: String,
)

class DeliveryHistoryStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    private val _records = MutableStateFlow(load())
    val records: StateFlow<List<DeliveryRecord>> = _records.asStateFlow()

    @Synchronized
    fun add(record: DeliveryRecord) {
        val updated = (listOf(record) + _records.value).take(MAX_RECORDS)
        save(updated)
        _records.value = updated
    }

    @Synchronized
    fun replace(id: String, updatedRecord: DeliveryRecord) {
        val updated = _records.value.map { if (it.id == id) updatedRecord else it }
        save(updated)
        _records.value = updated
    }

    @Synchronized
    fun clear() {
        prefs.edit().remove(KEY_HISTORY).apply()
        _records.value = emptyList()
    }

    private fun load(): List<DeliveryRecord> {
        val raw = prefs.getString(KEY_HISTORY, null) ?: return emptyList()
        return runCatching {
            val arr = JSONArray(raw)
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.getJSONObject(i)
                    add(
                        DeliveryRecord(
                            id = o.optString("id", UUID.randomUUID().toString()),
                            sender = o.optString("sender"),
                            body = o.optString("body"),
                            timestampMs = o.optLong("ts"),
                            channel = o.optString("channel", "NONE"),
                            success = o.optBoolean("ok"),
                            detail = o.optString("detail"),
                        ),
                    )
                }
            }
        }.getOrDefault(emptyList())
    }

    private fun save(list: List<DeliveryRecord>) {
        val arr = JSONArray()
        for (r in list) {
            arr.put(
                JSONObject().apply {
                    put("id", r.id)
                    put("sender", r.sender)
                    put("body", r.body)
                    put("ts", r.timestampMs)
                    put("channel", r.channel)
                    put("ok", r.success)
                    put("detail", r.detail)
                },
            )
        }
        prefs.edit().putString(KEY_HISTORY, arr.toString()).apply()
    }

    companion object {
        private const val PREFS_NAME = "xzisland_delivery_history"
        private const val KEY_HISTORY = "records_v1"
        private const val MAX_RECORDS = 30
    }
}
