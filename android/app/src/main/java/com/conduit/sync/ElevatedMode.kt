package com.conduit.sync

import android.app.AppOpsManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.os.Process
import android.provider.Settings as AndroidSettings

internal enum class ElevatedTier(
    val wireName: String,
    val label: String,
) {
    Lsposed("lsposed", "Enhanced · System"),
    AdbAppOps("adb", "Enhanced · USB / Wi-Fi"),
    Shizuku("shizuku", "Shizuku available"),
    None("none", "Standard access"),
}

internal data class ElevatedStatusSnapshot(
    val tier: ElevatedTier = ElevatedTier.None,
    val sensitiveNotificationsAllowed: Boolean = false,
    val backgroundClipboardAllowed: Boolean = false,
    val accessibilityEnabled: Boolean = false,
    val batteryOptimizationIgnored: Boolean = false,
    val shizukuInstalled: Boolean = false,
    val adbEnabled: Boolean = false,
) {
    val isElevated: Boolean
        get() = tier == ElevatedTier.Lsposed || tier == ElevatedTier.AdbAppOps ||
            sensitiveNotificationsAllowed || backgroundClipboardAllowed
}

/**
 * Pure + on-demand inspection of non-root Elevated permissions granted via USB ADB,
 * Wireless Debugging (`conduit-daemon elevated grant`), Shizuku, or LSPosed.
 * Zero background polling or hidden timers.
 */
internal object ElevatedMode {
    const val SHIZUKU_PACKAGE = "moe.shizuku.privileged.api"
    const val PC_UNLOCK_COMMAND = "conduit-daemon elevated grant"
    private const val OP_READ_CLIPBOARD_IN_BACKGROUND = "android:read_clipboard_in_background"
    private const val OP_RECEIVE_SENSITIVE_NOTIFICATIONS = "android:receive_sensitive_notifications"

    fun selectTier(
        lsposedActive: Boolean,
        sensitiveNotificationsAllowed: Boolean,
        backgroundClipboardAllowed: Boolean,
        shizukuInstalled: Boolean,
    ): ElevatedTier =
        when {
            lsposedActive -> ElevatedTier.Lsposed
            sensitiveNotificationsAllowed || backgroundClipboardAllowed -> ElevatedTier.AdbAppOps
            shizukuInstalled -> ElevatedTier.Shizuku
            else -> ElevatedTier.None
        }

    fun adbShellCommand(packageName: String = "com.conduit.sync"): String =
        "adb shell \"cmd appops set $packageName RECEIVE_SENSITIVE_NOTIFICATIONS allow; " +
            "cmd appops set $packageName READ_CLIPBOARD_IN_BACKGROUND allow; " +
            "dumpsys deviceidle whitelist +$packageName\""

    private fun checkAppOpExplicitlyAllowed(
        context: Context,
        opName: String,
    ): Boolean =
        runCatching {
            val appOps = context.getSystemService(AppOpsManager::class.java) ?: return false
            appOps.unsafeCheckOpNoThrow(opName, Process.myUid(), context.packageName) ==
                AppOpsManager.MODE_ALLOWED
        }.getOrDefault(false)

    fun hasBackgroundClipboardOp(context: Context): Boolean =
        checkAppOpExplicitlyAllowed(context, OP_READ_CLIPBOARD_IN_BACKGROUND)

    fun hasSensitiveNotificationsOp(context: Context): Boolean =
        if (Build.VERSION.SDK_INT >= 35) {
            checkAppOpExplicitlyAllowed(context, OP_RECEIVE_SENSITIVE_NOTIFICATIONS)
        } else {
            checkAppOpExplicitlyAllowed(context, OP_RECEIVE_SENSITIVE_NOTIFICATIONS)
        }

    fun isShizukuInstalled(context: Context): Boolean =
        runCatching {
            context.packageManager.getPackageInfo(SHIZUKU_PACKAGE, 0) != null
        }.getOrDefault(false)

    fun inspect(context: Context): ElevatedStatusSnapshot {
        val lsposed = ClipboardAccess.isLsposedActive()
        val bgClip = lsposed || hasBackgroundClipboardOp(context)
        val sensitive = hasSensitiveNotificationsOp(context)
        val accessibility = ClipboardAccess.isAccessibilityEnabled(context)
        val batteryIgnored =
            runCatching {
                context
                    .getSystemService(PowerManager::class.java)
                    ?.isIgnoringBatteryOptimizations(context.packageName) == true
            }.getOrDefault(false)
        val shizuku = isShizukuInstalled(context)
        val adbEnabled =
            runCatching {
                AndroidSettings.Global.getInt(
                    context.contentResolver,
                    AndroidSettings.Global.ADB_ENABLED,
                    0,
                ) == 1
            }.getOrDefault(false)
        val tier =
            selectTier(
                lsposedActive = lsposed,
                sensitiveNotificationsAllowed = sensitive,
                backgroundClipboardAllowed = bgClip,
                shizukuInstalled = shizuku,
            )
        return ElevatedStatusSnapshot(
            tier = tier,
            sensitiveNotificationsAllowed = sensitive,
            backgroundClipboardAllowed = bgClip,
            accessibilityEnabled = accessibility,
            batteryOptimizationIgnored = batteryIgnored,
            shizukuInstalled = shizuku,
            adbEnabled = adbEnabled,
        )
    }

    fun openDeveloperOptions(context: Context) {
        val devIntent =
            Intent(AndroidSettings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { context.startActivity(devIntent) }
            .onFailure {
                runCatching {
                    context.startActivity(
                        Intent(AndroidSettings.ACTION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                    )
                }
            }
    }

    fun openShizuku(context: Context) {
        val launch = context.packageManager.getLaunchIntentForPackage(SHIZUKU_PACKAGE)
        if (launch != null) {
            runCatching {
                context.startActivity(launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                return
            }
        }
        runCatching {
            context.startActivity(
                Intent(Intent.ACTION_VIEW, Uri.parse("https://shizuku.rikka.app/"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }
    }
}
