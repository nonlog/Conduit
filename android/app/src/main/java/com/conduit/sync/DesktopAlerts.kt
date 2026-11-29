package com.conduit.sync

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.util.Log
import com.conduit.sync.proto.TaskNotify

private const val TAG = "conduit.alerts"

/**
 * Renders PC -> Phone task and coding-agent alerts ([TaskNotify]) as native Android notifications.
 *
 * Strictly event-driven: no background thread, no database, no polling. Notifications are grouped
 * by source (e.g. "Codex", "Claude Code", "Pi") and replaced in place whenever a stable tag matches.
 */
internal object DesktopAlerts {
    private const val CHANNEL_DEFAULT = "conduit_desktop_alerts"
    private const val CHANNEL_URGENT = "conduit_desktop_alerts_urgent"
    private const val ALERT_ID_BASE = 20_000
    private const val ALERT_ID_SPAN = 8_000
    private const val MAX_TITLE = 200
    private const val MAX_BODY = 1_000
    private const val MAX_SOURCE = 64
    private const val MAX_TAG = 128
    private const val MAX_URL = 4_096

    fun ensureChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (manager.getNotificationChannel(CHANNEL_DEFAULT) == null) {
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_DEFAULT,
                    "Desktop & agent alerts",
                    NotificationManager.IMPORTANCE_DEFAULT,
                ).apply {
                    description = "Task completion and attention alerts pushed from paired computers"
                },
            )
        }
        if (manager.getNotificationChannel(CHANNEL_URGENT) == null) {
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_URGENT,
                    "Urgent desktop alerts",
                    NotificationManager.IMPORTANCE_HIGH,
                ).apply {
                    description = "High-priority desktop alerts requiring immediate attention"
                },
            )
        }
    }

    fun show(context: Context, task: TaskNotify, fallbackSource: String?) {
        val title = task.title.trim().take(MAX_TITLE)
        val body = task.body.trim().take(MAX_BODY)
        if (title.isEmpty() && body.isEmpty()) return
        if (Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            Log.w(TAG, "desktop alert dropped: POST_NOTIFICATIONS not granted")
            return
        }
        ensureChannels(context)
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        val source = task.source.trim().take(MAX_SOURCE)
            .ifEmpty { fallbackSource?.trim()?.take(MAX_SOURCE).orEmpty() }
            .ifEmpty { "Desktop" }
        val safeUrl = safeWebUrl(task.url)
        val stableKey = task.tag.trim().take(MAX_TAG)
            .ifEmpty { task.id.trim().take(MAX_TAG) }
            .ifEmpty { "$source:$title:${task.timestampMs}" }
        val notificationId = notificationIdFor(stableKey)
        val tapIntent = if (safeUrl != null) {
            Intent(Intent.ACTION_VIEW, Uri.parse(safeUrl)).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        } else {
            Intent(context, MainActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            }
        }
        val contentIntent = PendingIntent.getActivity(
            context,
            notificationId,
            tapIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val channelId = if (task.urgent) CHANNEL_URGENT else CHANNEL_DEFAULT
        val builder = Notification.Builder(context, channelId)
            .setSmallIcon(R.drawable.ic_stat_link)
            .setContentTitle(title.ifEmpty { source })
            .setSubText(source)
            .setGroup("conduit.desktop.alert.$source")
            .setAutoCancel(true)
            .setContentIntent(contentIntent)
            .setCategory(if (task.urgent) Notification.CATEGORY_ALARM else Notification.CATEGORY_STATUS)
        if (body.isNotEmpty()) {
            builder.setContentText(body)
            if (body.length > 60 || body.contains('\n')) {
                builder.setStyle(Notification.BigTextStyle().bigText(body))
            }
        }
        if (task.timestampMs > 0L) {
            builder.setWhen(task.timestampMs)
            builder.setShowWhen(true)
        }
        manager.notify(notificationId, builder.build())
        Log.i(TAG, "desktop alert posted source=$source urgent=${task.urgent} id=$notificationId")
    }

    internal fun safeWebUrl(raw: String): String? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty() || trimmed.length > MAX_URL) return null
        if (trimmed.any { it.isISOControl() }) return null
        val lower = trimmed.lowercase()
        return trimmed.takeIf { lower.startsWith("https://") || lower.startsWith("http://") }
    }

    internal fun notificationIdFor(stableKey: String): Int =
        ALERT_ID_BASE + ((stableKey.hashCode() and 0x7fffffff) % ALERT_ID_SPAN)
}
