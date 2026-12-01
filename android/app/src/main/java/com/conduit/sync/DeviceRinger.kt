package com.conduit.sync

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.Ringtone
import android.media.RingtoneManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log

private const val RING_TAG = "conduit.ring"

/**
 * Bounded, cancellable Find My Phone ringer.
 *
 * Plays the system alarm tone via [AudioAttributes.USAGE_ALARM] so the phone rings even in
 * silent or vibrate mode, and always auto-stops after a bounded duration (5..60 s).
 */
internal object DeviceRinger {
    const val MIN_DURATION_SECS = 5
    const val MAX_DURATION_SECS = 60
    const val DEFAULT_DURATION_SECS = 30
    private const val CHANNEL_ID = "conduit_find_device"
    private const val NOTIFICATION_ID = 29_901

    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val lock = Any()
    private var activeRingtone: Ringtone? = null
    private var stopTask: Runnable? = null

    fun clampDuration(requested: Int): Int =
        if (requested <= 0) DEFAULT_DURATION_SECS else requested.coerceIn(MIN_DURATION_SECS, MAX_DURATION_SECS)

    fun start(context: Context, durationSecs: Int, reason: String, sourceName: String) {
        val appCtx = context.applicationContext
        val bounded = clampDuration(durationSecs)
        main.post {
            stopLocked(appCtx)
            val uri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_ALARM)
                ?: RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE)
                ?: RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION)
            val tone = runCatching { RingtoneManager.getRingtone(appCtx, uri) }.getOrNull()
            if (tone != null) {
                runCatching {
                    tone.audioAttributes = AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_ALARM)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                        .build()
                    if (Build.VERSION.SDK_INT >= 28) {
                        tone.isLooping = true
                    }
                    tone.play()
                }.onFailure { Log.w(RING_TAG, "could not play ringtone: ${it.message}") }
            }
            synchronized(lock) {
                activeRingtone = tone
                val task = Runnable { stop(appCtx) }
                stopTask = task
                main.postDelayed(task, bounded * 1000L)
            }
            showNotification(appCtx, reason, sourceName)
        }
    }

    fun stop(context: Context) {
        val appCtx = context.applicationContext
        main.post { stopLocked(appCtx) }
    }

    private fun stopLocked(appCtx: Context) {
        synchronized(lock) {
            stopTask?.let { main.removeCallbacks(it) }
            stopTask = null
            activeRingtone?.let { tone ->
                runCatching { tone.stop() }
            }
            activeRingtone = null
        }
        runCatching {
            appCtx.getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
        }
    }

    private fun showNotification(context: Context, reason: String, sourceName: String) {
        if (Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (manager.getNotificationChannel(CHANNEL_ID) == null) {
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ID,
                    "Find My Phone",
                    NotificationManager.IMPORTANCE_HIGH,
                ).apply {
                    description = "Audible alert when locating this phone from a paired PC"
                    enableVibration(true)
                },
            )
        }
        val stopIntent = Intent(context, SyncService::class.java).setAction(ACTION_STOP_RING)
        val stopPi = PendingIntent.getService(
            context,
            NOTIFICATION_ID,
            stopIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val caller = sourceName.trim().ifEmpty { "Paired PC" }
        val body = reason.trim().ifEmpty { "$caller is ringing this phone. Tap to stop." }
        val notif = Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_link)
            .setContentTitle("Find My Phone")
            .setContentText(body)
            .setCategory(Notification.CATEGORY_ALARM)
            .setOngoing(true)
            .setContentIntent(stopPi)
            .addAction(Notification.Action.Builder(null, "Stop ringing", stopPi).build())
            .build()
        manager.notify(NOTIFICATION_ID, notif)
    }
}