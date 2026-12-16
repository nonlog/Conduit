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
private const val PATH = "Pictures/Screenshots/%"
private const val DCIM_PATH = "DCIM/Screenshots/%"
private const val NAME_PREFIX = "Screenshot_"

class Screenshots(
    private val context: Context,
    private val links: () -> List<Link>,
    private val phoneLinks: () -> List<Link> = { emptyList() },
    private val onPayloadReady: (ByteArray) -> Unit = {},
) {
    private var since = 0L
    private var active = false
    private var lastId = 0L

    private val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
        override fun onChange(selfChange: Boolean, uri: Uri?) {
            val desktops = links()
            val phones = phoneLinks()
            if (desktops.isEmpty() && phones.isEmpty()) return
            val payload = lazy(LazyThreadSafetyMode.SYNCHRONIZED) {
                next()?.also { onPayloadReady(it.bytes) }
            }
            desktops.forEach { link ->
                link.sendImage("screenshot", photo = true, screenshot = true, emptyIsNoop = true) {
                    payload.value
                }
            }
            phones.forEach { link ->
                link.sendImage("screenshot", photo = false, screenshot = false, emptyIsNoop = true) {
                    payload.value
                }
            }
        }
    }

    fun start() {
        if (active) return
        since = System.currentTimeMillis() / 1000
        lastId = 0L
        if (!Photos.granted(context)) {
            Log.w(TAG, Photos.READ + " not granted, so screenshots cannot be read")
        }
        context.contentResolver.registerContentObserver(
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
            true,
            observer,
        )
        active = true
        Log.i(TAG, "watching " + PATH + " for screenshots added after " + since)
    }

    fun stop() {
        if (!active) return
        context.contentResolver.unregisterContentObserver(observer)
        active = false
    }

    private fun next(): Images.Payload? {
        val (id, uri) = nextRow() ?: return null
        lastId = id
        val mime = context.contentResolver.getType(uri) ?: "image/png"
        Log.i(TAG, "new screenshot " + id + " (" + mime + ")")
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
            "(" + MediaStore.Images.Media.RELATIVE_PATH + " LIKE ? OR " + MediaStore.Images.Media.RELATIVE_PATH + " LIKE ?) AND " +
                MediaStore.Images.Media.DATE_ADDED + " > ? AND " +
                MediaStore.Images.Media._ID + " > ?",
            arrayOf(PATH, DCIM_PATH, since.toString(), lastId.toString()),
            MediaStore.Images.Media._ID + " ASC",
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

    internal companion object {
        fun isNewScreenshot(
            relativePath: String,
            displayName: String,
            dateAddedSec: Long,
            dateTakenMs: Long?,
            sinceSec: Long,
        ): Boolean {
            val normalizedPath = relativePath.replace('\\', '/')
            val inScreenshotDir =
                normalizedPath.startsWith("Pictures/Screenshots/", ignoreCase = true) ||
                    normalizedPath.startsWith("DCIM/Screenshots/", ignoreCase = true) ||
                    normalizedPath.equals("Pictures/Screenshots", ignoreCase = true) ||
                    normalizedPath.equals("DCIM/Screenshots", ignoreCase = true)
            if (!inScreenshotDir) return false
            if (displayName.startsWith(".pending-")) return false
            if (dateAddedSec <= sinceSec) return false
            if (dateTakenMs != null && dateTakenMs > 0L && (dateTakenMs / 1000L) < sinceSec - 60L) {
                return false
            }
            return true
        }
    }
}
