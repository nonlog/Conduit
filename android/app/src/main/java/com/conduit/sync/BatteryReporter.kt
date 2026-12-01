package com.conduit.sync

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import kotlin.math.abs

/** Immutable battery state parsed from Android's sticky ACTION_BATTERY_CHANGED broadcast. */
internal data class BatterySnapshot(
    val level: Int,
    val charging: Boolean,
    val plugged: String,
    val temperatureTenthsC: Int,
)

/**
 * Strictly event-driven, threshold-gated battery reporter.
 *
 * Zero polling, zero wake locks, zero timers: only emits a ~20-byte frame over an already-open
 * Noise link when charging state changes, battery moves >= 5%, or a low/full threshold is crossed.
 */
internal object BatteryReporter {
    private val LOW_THRESHOLDS = intArrayOf(20, 15, 10, 5)

    fun parseIntent(intent: Intent?): BatterySnapshot? {
        if (intent == null) return null
        val rawLevel = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
        if (rawLevel < 0 || scale <= 0) return null
        val pct = ((rawLevel * 100) / scale).coerceIn(0, 100)
        val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
        val pluggedRaw = intent.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0)
        val plugged = when {
            (pluggedRaw and BatteryManager.BATTERY_PLUGGED_AC) != 0 -> "ac"
            (pluggedRaw and BatteryManager.BATTERY_PLUGGED_USB) != 0 -> "usb"
            (pluggedRaw and BatteryManager.BATTERY_PLUGGED_WIRELESS) != 0 -> "wireless"
            (pluggedRaw and BatteryManager.BATTERY_PLUGGED_DOCK) != 0 -> "dock"
            else -> "none"
        }
        val charging =
            status == BatteryManager.BATTERY_STATUS_CHARGING ||
                status == BatteryManager.BATTERY_STATUS_FULL ||
                plugged != "none"
        val temp = intent.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0)
        return BatterySnapshot(
            level = pct,
            charging = charging,
            plugged = plugged,
            temperatureTenthsC = temp,
        )
    }

    fun readSticky(context: Context): BatterySnapshot? =
        parseIntent(context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)))

    fun shouldReport(previous: BatterySnapshot?, next: BatterySnapshot): Boolean {
        if (previous == null) return true
        if (previous.charging != next.charging) return true
        if (previous.plugged != next.plugged) return true
        if (abs(next.level - previous.level) >= 5) return true
        if (!next.charging) {
            for (t in LOW_THRESHOLDS) {
                if (previous.level > t && next.level <= t) return true
            }
        }
        if (next.charging && previous.level < 100 && next.level >= 100) return true
        return false
    }
}