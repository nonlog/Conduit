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
): ClipboardSyncMode =
    when {
        lsposedActive -> ClipboardSyncMode.Lsposed
        elevatedAppOpGranted -> ClipboardSyncMode.Elevated
        accessibilityEnabled -> ClipboardSyncMode.Accessibility
        else -> ClipboardSyncMode.Unavailable
    }

/**
 * Runtime clipboard-access capability. LSPosed replaces only [isLsposedActive] in Conduit's own
 * process; non-root installs prefer Elevated AppOp (`READ_CLIPBOARD_IN_BACKGROUND`) when granted
 * via ADB/Shizuku and fall back to Accessibility otherwise.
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

    fun mode(context: Context): ClipboardSyncMode =
        selectClipboardSyncMode(
            lsposedActive = isLsposedActive(),
            accessibilityEnabled = isAccessibilityEnabled(context),
            elevatedAppOpGranted = ElevatedMode.hasBackgroundClipboardOp(context),
        )
}
