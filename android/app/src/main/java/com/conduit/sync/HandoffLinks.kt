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
import java.net.URI
import java.net.URLDecoder

/**
 * Richer Handoff validation and enrichment for web links, `geo:` maps, and timestamped video URLs.
 */
internal object HandoffLinks {
    private const val CHANNEL_ID = "conduit_handoff_links"
    private const val NOTIF_ID_BASE = 28_500
    private const val NOTIF_ID_SPAN = 1_000
    private const val MAX_URL_LEN = 4096

    fun validateUrl(raw: String): String? {
        val candidate = raw.trim()
        if (candidate.isEmpty() || candidate.length > MAX_URL_LEN || candidate.any { it.code < 0x20 }) return null
        val lower = candidate.lowercase()
        if (lower.startsWith("http://") || lower.startsWith("https://")) {
            if (candidate.any { it.isWhitespace() }) return null
            val uri = runCatching { URI(candidate) }.getOrNull() ?: return null
            if (uri.rawAuthority.isNullOrBlank()) return null
            return candidate
        }
        if (lower.startsWith("geo:")) {
            return if (parseGeoUri(candidate) != null) candidate else null
        }
        return null
    }

    data class GeoPoint(val lat: Double, val lon: Double, val query: String?)

    fun parseGeoUri(url: String): GeoPoint? {
        if (url.length < 4 || !url.substring(0, 4).equals("geo:", ignoreCase = true)) return null
        val rest = url.substring(4)
        val qIdx = rest.indexOf('?')
        val coordsPart = (if (qIdx >= 0) rest.substring(0, qIdx) else rest).substringBefore(';').trim()
        val queryPart = if (qIdx >= 0) rest.substring(qIdx + 1) else null
        val parts = coordsPart.split(',')
        if (parts.size != 2) return null
        val lat = parts[0].toDoubleOrNull() ?: return null
        val lon = parts[1].toDoubleOrNull() ?: return null
        if (!lat.isFinite() || !lon.isFinite() || lat !in -90.0..90.0 || lon !in -180.0..180.0) return null
        val query = queryPart?.split('&')?.firstNotNullOfOrNull { pair ->
            val eq = pair.indexOf('=')
            if (eq <= 0) return@firstNotNullOfOrNull null
            val k = pair.substring(0, eq)
            val v = pair.substring(eq + 1)
            if (k.equals("q", ignoreCase = true)) {
                runCatching { URLDecoder.decode(v, "UTF-8") }.getOrDefault(v).trim().ifEmpty { null }
            } else null
        }
        if (lat == 0.0 && lon == 0.0 && query == null) return null
        return GeoPoint(lat, lon, query)
    }

    fun parseTimestampSpec(spec: String): Int? {
        val trimmed = spec.trim()
        if (trimmed.isEmpty()) return null
        val plain = trimmed.removeSuffix("s").removeSuffix("S").trim()
        plain.toIntOrNull()?.let { secs ->
            return if (secs in 0..(86_400 * 7)) secs else null
        }
        if (':' in plain) {
            val parts = plain.split(':')
            if (parts.size == 2) {
                val m = parts[0].toIntOrNull() ?: return null
                val s = parts[1].toIntOrNull() ?: return null
                return if (m >= 0 && s in 0..59) m * 60 + s else null
            }
            if (parts.size == 3) {
                val h = parts[0].toIntOrNull() ?: return null
                val m = parts[1].toIntOrNull() ?: return null
                val s = parts[2].toIntOrNull() ?: return null
                return if (h >= 0 && m in 0..59 && s in 0..59) h * 3600 + m * 60 + s else null
            }
            return null
        }
        val lower = trimmed.lowercase()
        var total = 0
        var num = 0
        var hasDigit = false
        var hasUnit = false
        for (ch in lower) {
            when {
                ch in '0'..'9' -> {
                    num = num * 10 + (ch - '0')
                    hasDigit = true
                }
                hasDigit && ch == 'h' -> { total += num * 3600; num = 0; hasDigit = false; hasUnit = true }
                hasDigit && ch == 'm' -> { total += num * 60; num = 0; hasDigit = false; hasUnit = true }
                hasDigit && ch == 's' -> { total += num; num = 0; hasDigit = false; hasUnit = true }
                else -> return null
            }
        }
        if (hasDigit) total += num
        return if (hasUnit && total in 0..(86_400 * 7)) total else null
    }

    fun formatTimestamp(secs: Int): String {
        val h = secs / 3600
        val m = (secs % 3600) / 60
        val s = secs % 60
        return if (h > 0) String.format("%d:%02d:%02d", h, m, s) else String.format("%02d:%02d", m, s)
    }

    fun videoPlatform(url: String): String? {
        val host = runCatching { URI(url).host }.getOrNull()?.lowercase() ?: return null
        return when {
            host == "youtu.be" || host == "youtube.com" || host.endsWith(".youtube.com") -> "YouTube"
            host == "bilibili.com" || host.endsWith(".bilibili.com") || host == "b23.tv" -> "Bilibili"
            host == "twitch.tv" || host.endsWith(".twitch.tv") -> "Twitch"
            host == "vimeo.com" || host.endsWith(".vimeo.com") -> "Vimeo"
            else -> null
        }
    }

    fun extractVideoTimestamp(url: String): Int? {
        if (videoPlatform(url) == null) return null
        val beforeFrag = url.substringBefore('#')
        val frag = url.substringAfter('#', "")
        val query = beforeFrag.substringAfter('?', "")
        if (query.isNotEmpty()) {
            for (pair in query.split('&')) {
                val k = pair.substringBefore('=')
                val v = pair.substringAfter('=', "")
                if (k.equals("t", ignoreCase = true) || k.equals("start", ignoreCase = true)) {
                    parseTimestampSpec(v)?.let { return it }
                }
            }
        }
        if (frag.startsWith("t=", ignoreCase = true)) {
            parseTimestampSpec(frag.substring(2))?.let { return it }
        }
        return null
    }

    fun enrichTitle(url: String, title: String): String {
        val clean = title.trim()
        parseGeoUri(url)?.let { geo ->
            val label = geo.query ?: String.format("%.5f, %.5f", geo.lat, geo.lon)
            return when {
                clean.isEmpty() -> "Map: $label"
                clean.startsWith("Map:", ignoreCase = true) -> clean
                else -> "Map: $clean"
            }
        }
        val platform = videoPlatform(url)
        val secs = extractVideoTimestamp(url)
        if (platform != null && secs != null) {
            val stamp = formatTimestamp(secs)
            return when {
                clean.isEmpty() -> "$platform @ $stamp"
                stamp in clean -> clean
                else -> "$clean @ $stamp"
            }
        }
        return clean
    }

    fun showIncomingHandoff(context: Context, url: String, title: String, sourceDevice: String) {
        val valid = validateUrl(url) ?: return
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
                    "Handoff links & maps",
                    NotificationManager.IMPORTANCE_HIGH,
                ).apply {
                    description = "Pages, maps, and timestamped videos sent from your paired PC"
                },
            )
        }
        val openIntent = Intent(Intent.ACTION_VIEW, Uri.parse(valid)).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        val notifId = NOTIF_ID_BASE + ((valid.hashCode() and 0x7fff_ffff) % NOTIF_ID_SPAN)
        val pi = PendingIntent.getActivity(
            context,
            notifId,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val displayTitle = enrichTitle(valid, title).ifEmpty { "Open from ${sourceDevice.ifBlank { "PC" }}" }
        val notif = Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_link)
            .setContentTitle(displayTitle)
            .setContentText(valid)
            .setSubText(sourceDevice.ifBlank { "Desktop Handoff" })
            .setAutoCancel(true)
            .setContentIntent(pi)
            .build()
        manager.notify(notifId, notif)
    }
}