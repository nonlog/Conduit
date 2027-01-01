package com.conduit.sync

import android.content.ContentResolver
import android.content.ContentUris
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.util.Log

private const val TAG = "conduit.screenshot"
private const val PATH = "Pictures/Screenshots/%"
private const val DCIM_PATH = "DCIM/Screenshots/%"

class Screenshots(
    private val context: Context,
    private val links: () -> List<Link>,
    private val phoneLinks: () -> List<Link> = { emptyList() },
    private val onPayloadReady: (ByteArray) -> Unit = {},
    private val localDeviceId: () -> String = { "" },
) {
    private var since = 0L
    private var active = false
    private var lastId = 0L
    private val mainHandler = Handler(Looper.getMainLooper())
    private var scanScheduled = false
    private val dedupLock = Any()
    private val sentCanonicalNames = LinkedHashSet<String>()

    private val dispatchScan = Runnable {
        scanScheduled = false
        if (!active) return@Runnable
        val desktops = links()
        val phones = phoneLinks()
        if (desktops.isEmpty() && phones.isEmpty()) return@Runnable
        val payload = lazy(LazyThreadSafetyMode.SYNCHRONIZED) {
            next()?.also { onPayloadReady(it.bytes) }
        }
        val originId = localDeviceId()
        desktops.forEach { link ->
            link.sendImage("screenshot", photo = true, screenshot = true, emptyIsNoop = true, originId = originId, hops = 0) {
                payload.value
            }
        }
        phones.forEach { link ->
            link.sendImage("screenshot", photo = false, screenshot = false, emptyIsNoop = true, originId = originId, hops = 0) {
                payload.value
            }
        }
    }

    private fun handleMediaChange(flags: Int) {
        if (!active) return
        if (
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
            shouldIgnoreMediaStoreChange(
                flags = flags,
                notifyDelete = ContentResolver.NOTIFY_DELETE,
                notifyInsert = ContentResolver.NOTIFY_INSERT,
                notifyUpdate = ContentResolver.NOTIFY_UPDATE,
            )
        ) {
            return
        }
        if (links().isEmpty() && phoneLinks().isEmpty()) return
        if (!scanScheduled) {
            scanScheduled = true
            mainHandler.postDelayed(dispatchScan, BURST_COALESCE_MS)
        }
    }

    private val observer = object : ContentObserver(mainHandler) {
        override fun onChange(selfChange: Boolean, uri: Uri?) {
            handleMediaChange(flags = 0)
        }

        override fun onChange(selfChange: Boolean, uri: Uri?, flags: Int) {
            handleMediaChange(flags)
        }

        override fun onChange(selfChange: Boolean, uris: Collection<Uri>, flags: Int) {
            handleMediaChange(flags)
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
        mainHandler.removeCallbacks(dispatchScan)
        scanScheduled = false
        active = false
    }

    fun onFastScreenshot(canonicalName: String, mime: String, bytes: ByteArray) {
        if (!active) return
        if (bytes.isEmpty() || bytes.size > MAX_IMAGE) return
        val desktops = links()
        val phones = phoneLinks()
        if (desktops.isEmpty() && phones.isEmpty()) return
        if (!markCanonicalNameSent(canonicalName)) {
            Log.d(TAG, "fast screenshot duplicate skipped: $canonicalName")
            return
        }
        Log.i(TAG, "fast screenshot $canonicalName ($mime, ${bytes.size} B)")
        onPayloadReady(bytes)
        val payload = Images.Payload(bytes, mime)
        val originId = localDeviceId()
        desktops.forEach { link ->
            link.sendImage("screenshot", photo = true, screenshot = true, emptyIsNoop = true, originId = originId, hops = 0) {
                payload
            }
        }
        phones.forEach { link ->
            link.sendImage("screenshot", photo = false, screenshot = false, emptyIsNoop = true, originId = originId, hops = 0) {
                payload
            }
        }
    }

    internal fun markCanonicalNameSent(name: String): Boolean {
        val key = canonicalNameKey(name)
        if (key.isEmpty()) return false
        synchronized(dedupLock) {
            if (sentCanonicalNames.contains(key)) return false
            sentCanonicalNames.add(key)
            while (sentCanonicalNames.size > SENT_NAME_CAP) {
                val first = sentCanonicalNames.iterator().next()
                sentCanonicalNames.remove(first)
            }
            return true
        }
    }

    internal fun wasCanonicalNameSent(name: String): Boolean {
        val key = canonicalNameKey(name)
        if (key.isEmpty()) return false
        synchronized(dedupLock) {
            return sentCanonicalNames.contains(key)
        }
    }

    private fun next(): Images.Payload? {
        val (id, uri, displayName) = nextRow() ?: return null
        lastId = id
        markCanonicalNameSent(displayName)
        val mime = context.contentResolver.getType(uri) ?: "image/png"
        Log.i(TAG, "new screenshot " + id + " (" + mime + ")")
        return Images.read(context, uri, mime)
    }

    private fun nextRow(): Triple<Long, Uri, String>? = runCatching {
        val hasTrashed = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
        val projection = if (hasTrashed) {
            arrayOf(
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.RELATIVE_PATH,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.DATE_TAKEN,
                MediaStore.Images.Media.IS_PENDING,
                MediaStore.Images.Media.IS_TRASHED,
            )
        } else {
            arrayOf(
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.RELATIVE_PATH,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.DATE_TAKEN,
                MediaStore.Images.Media.IS_PENDING,
            )
        }
        val selection =
            "(" + MediaStore.Images.Media.RELATIVE_PATH + " LIKE ? OR " + MediaStore.Images.Media.RELATIVE_PATH + " LIKE ?) AND " +
                MediaStore.Images.Media.DATE_ADDED + " > ? AND " +
                MediaStore.Images.Media._ID + " > ? AND " +
                MediaStore.Images.Media.IS_PENDING + " = 0" +
                if (hasTrashed) " AND " + MediaStore.Images.Media.IS_TRASHED + " = 0" else ""
        context.contentResolver.query(
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
            projection,
            selection,
            arrayOf(PATH, DCIM_PATH, since.toString(), lastId.toString()),
            MediaStore.Images.Media._ID + " ASC",
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                val id = cursor.getLong(0)
                val name = cursor.getString(1).orEmpty()
                val relPath = cursor.getString(2).orEmpty()
                val dateAdded = cursor.getLong(3)
                val dateTaken = if (cursor.isNull(4)) null else cursor.getLong(4)
                val isPending = cursor.getInt(5)
                val isTrashed = if (hasTrashed) cursor.getInt(6) else 0
                if (!isNewScreenshot(relPath, name, dateAdded, dateTaken, since, isTrashed, isPending)) continue
                if (wasCanonicalNameSent(name)) {
                    lastId = id
                    Log.i(TAG, "skipping MediaStore screenshot $id ($name): already synced via fast path")
                    continue
                }
                return@use Triple(
                    id,
                    ContentUris.withAppendedId(
                        MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                        id,
                    ),
                    name,
                )
            }
            null
        }
    }.onFailure { Log.w(TAG, "could not query screenshots", it) }.getOrNull()

    internal companion object {
        private const val BURST_COALESCE_MS = 150L
        private const val SENT_NAME_CAP = 64

        fun canonicalNameKey(name: String): String {
            val normalized = ShellScreenshotPolicy.canonicalScreenshotName(name) ?: name.trim()
            return normalized.lowercase(java.util.Locale.ROOT)
        }

        fun isNewScreenshot(
            relativePath: String,
            displayName: String,
            dateAddedSec: Long,
            dateTakenMs: Long?,
            sinceSec: Long,
            isTrashed: Int = 0,
            isPending: Int = 0,
        ): Boolean {
            if (isTrashed != 0 || isPending != 0) return false
            val normalizedPath = relativePath.replace('\\', '/')
            val inScreenshotDir =
                normalizedPath.startsWith("Pictures/Screenshots/", ignoreCase = true) ||
                    normalizedPath.startsWith("DCIM/Screenshots/", ignoreCase = true) ||
                    normalizedPath.equals("Pictures/Screenshots", ignoreCase = true) ||
                    normalizedPath.equals("DCIM/Screenshots", ignoreCase = true)
            if (!inScreenshotDir) return false
            if (normalizedPath.contains("/.")) return false
            if (displayName.startsWith(".")) return false
            if (dateAddedSec <= sinceSec) return false
            if (dateTakenMs != null && dateTakenMs > 0L && (dateTakenMs / 1000L) < sinceSec - 60L) {
                return false
            }
            return true
        }
    }
}
