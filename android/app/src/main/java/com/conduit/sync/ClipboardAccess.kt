package com.conduit.sync

import android.content.ComponentName
import android.content.Context
import android.provider.Settings as AndroidSettings

internal enum class ClipboardSyncMode(
    val label: String,
) {
    Lsposed("LSPosed"),
    Elevated("Elevated"),
    Accessibility("Accessibility"),
    Unavailable("Unavailable"),
}

internal fun selectClipboardSyncMode(
    lsposedActive: Boolean,
    accessibilityEnabled: Boolean,
    elevatedAppOpGranted: Boolean = false,
    preference: String = "auto",
): ClipboardSyncMode =
    when (preference.trim().lowercase()) {
        "lsposed" -> if (lsposedActive) ClipboardSyncMode.Lsposed else ClipboardSyncMode.Unavailable
        "elevated" -> if (elevatedAppOpGranted) ClipboardSyncMode.Elevated else ClipboardSyncMode.Unavailable
        "accessibility" -> if (accessibilityEnabled) ClipboardSyncMode.Accessibility else ClipboardSyncMode.Unavailable
        else -> when {
            lsposedActive -> ClipboardSyncMode.Lsposed
            elevatedAppOpGranted -> ClipboardSyncMode.Elevated
            accessibilityEnabled -> ClipboardSyncMode.Accessibility
            else -> ClipboardSyncMode.Unavailable
        }
    }

/**
 * Runtime clipboard-access capability. LSPosed replaces only [isLsposedActive] in Conduit's own
 * process; non-root installs prefer Elevated AppOp (`READ_CLIPBOARD_IN_BACKGROUND`) when granted
 * via Sui/Shizuku/ADB and fall back to Accessibility otherwise.
 */
internal object ClipboardAccess {
    @Volatile
    private var lsposedActiveMarker: Boolean = false

    @JvmStatic
    fun isLsposedActive(): Boolean = lsposedActiveMarker

    fun isAccessibilityEnabled(context: Context): Boolean {
        val expected = ComponentName(context, ClipboardAccessibilityService::class.java)
        val enabled =
            AndroidSettings.Secure
                .getString(
                    context.contentResolver,
                    AndroidSettings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
                ).orEmpty()
        return enabled
            .split(':')
            .mapNotNull(ComponentName::unflattenFromString)
            .any { it == expected }
    }

    fun mode(context: Context, preference: String = Settings.clipboardModePreferenceFast()): ClipboardSyncMode =
        selectClipboardSyncMode(
            lsposedActive = isLsposedActive(),
            accessibilityEnabled = isAccessibilityEnabled(context),
            elevatedAppOpGranted = ElevatedMode.hasBackgroundClipboardOp(context),
            preference = preference,
        )

    /** True only when Accessibility is the active clipboard sync backend. */
    fun shouldUseAccessibilityCompatibility(context: Context): Boolean {
        val pref = Settings.clipboardModePreferenceFast()
        if (pref == "lsposed" || pref == "elevated") return false
        if (pref == "accessibility") return true
        return !isLsposedActive() && !ElevatedMode.hasBackgroundClipboardOp(context)
    }
}
