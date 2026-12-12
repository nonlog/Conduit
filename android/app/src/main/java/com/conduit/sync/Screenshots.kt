package com.conduit.sync

import android.content.ContentUris
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.util.Log

private const val TAG = "conduit.screenshot"

/**
 * Standard Android & OEM screenshot directories. Keep this narrow rather than
 * treating every image whose name happens to contain "Screenshot" as a capture.
 */
private const val PATH = "Pictures/Screenshots/%"
private const val DCIM_PATH = "DCIM/Screenshots/%"
private const val NAME_PREFIX = "Screenshot_"

/**
 * New phone screenshots mirrored to the desktop.
 *
 * The observer is edge-triggered and owns no thread/timer. Its callback only queues work on
 * [Link]'s existing sender. The query then walks new MediaStore rows in id order, which means
 * two screenshots taken before the sender drains its queue are delivered one per callback
 * instead of the newest one causing the older one to disappear.
 */
class Screenshots(private val context: Context, private val links: () -> List<Link>) {

    /** Existing screenshots are not news when the service starts. */
    private var since = 0L
    private var active = false

    /** Last row consumed, touched only by the sender thread through [next]. */
    private var lastId = 0L

    private val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
        override fun onChange(selfChange: Boolean, uri: Uri?) {
            // `photo=true` is intentional compatibility: an older desktop that does not
            // know the screenshot field still keeps the image out of the clipboard.
            val recipients = links()
            if (recipients.isEmpty()) return
            val payload = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { next() }
            recipients.forEach { link ->
                link.sendImage("screenshot", photo = true, screenshot = true, emptyIsNoop = true) {
                    payload.value
                }
            }
        }
    }

    fun start() {
        if (active) return
        // Do not replay screenshots captured while the desktop was offline.
        since = System.currentTimeMillis() / 1000
        lastId = 0L
        if (!Photos.granted(context)) {
            Log.w(TAG, "${Photos.READ} not granted, so screenshots cannot be read")
        }
        context.contentResolver.registerContentObserver(
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
            true,
            observer,
        )
        active = true
        Log.i(TAG, "watching $PATH for screenshots added after $since")
    }

    fun stop() {
        if (!active) return
        context.contentResolver.unregisterContentObserver(observer)
        active = false
    }

    /** The oldest new screenshot not yet consumed, or null when this callback was unrelated. */
    private fun next(): Images.Payload? {
        val (id, uri) = nextRow() ?: return null
        // Consume the row before I/O. A corrupt/unreadable screenshot must not be retried on
        // every later MediaStore event forever.
        lastId = id
        val mime = context.contentResolver.getType(uri) ?: "image/png"
        Log.i(TAG, "new screenshot $id ($mime)")
        return Images.read(context, uri, mime)
    }

    private fun nextRow(): Pair<Long, Uri>? = runCatching {
        context.contentResolver.query(
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
            arrayOf(
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.RELATIVE_PATH,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.DATE_TAKEN,
            ),
            "(${MediaStore.Images.Media.RELATIVE_PATH} LIKE ? OR ${MediaStore.Images.Media.RELATIVE_PATH} LIKE ?) AND " +
                "${MediaStore.Images.Media.DATE_ADDED} > ? AND " +
                "${MediaStore.Images.Media._ID} > ?",
            arrayOf(PATH, DCIM_PATH, since.toString(), lastId.toString()),
            // Oldest first so a burst is drained rather than collapsed to its last row.
            "${MediaStore.Images.Media._ID} ASC",
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                val id = cursor.getLong(0)
                val name = cursor.getString(1).orEmpty()
                val relPath = cursor.getString(2).orEmpty()
                val dateAdded = cursor.getLong(3)
                val dateTaken = if (cursor.isNull(4)) null else cursor.getLong(4)
                if (!isNewScreenshot(relPath, name, dateAdded, dateTaken, since)) continue
                return@use id to ContentUris.withAppendedId(
                    MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                    id,
                )
            }
            null
        }
    }.onFailure { Log.w(TAG, "could not query screenshots", it) }.getOrNull()

    companion object {
        internal const val CAPTURE_CLOCK_SKEW_SECS = 30L

        internal fun isNewScreenshot(
            relativePath: String?,
            displayName: String?,
            dateAddedSec: Long,
            dateTakenMs: Long?,
            sinceSec: Long,
        ): Boolean {
            val norm = relativePath?.replace('\\', '/').orEmpty()
            val inDir =
                norm.startsWith("Pictures/Screenshots/", ignoreCase = true) ||
                    norm.startsWith("DCIM/Screenshots/", ignoreCase = true)
            if (!inDir) return false
            val name = displayName.orEmpty()
            if (!name.startsWith(NAME_PREFIX, ignoreCase = true)) return false
            if (dateAddedSec <= sinceSec) return false
            if (dateTakenMs != null && dateTakenMs > 0L) {
                val minTakenMs = (sinceSec - CAPTURE_CLOCK_SKEW_SECS).coerceAtLeast(0L) * 1000L
                if (dateTakenMs < minTakenMs) return false
            }
            return true
        }
    }
}
