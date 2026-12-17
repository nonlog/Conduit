package com.conduit.sync

import android.Manifest
import android.content.ContentResolver
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.util.Log
import java.io.ByteArrayOutputStream

private const val TAG = "conduit.photo"

/**
 * Longest edge after downscaling.
 *
 * A Windows toast renders its hero image at 364x180 dip, so most of a 12 MP frame is
 * bytes nobody sees — and over the relay those bytes are cellular data. It is not
 * smaller than this because the toast is only the doorway: clicking it opens the photo
 * in Snipping Tool, and that is the resolution you then have to mark up.
 */
private const val MAX_EDGE = 1280

/** Photographs, so JPEG. 85 is where the artefacts stop being visible at this size. */
private const val QUALITY = 85

/**
 * New camera photos, mirrored to the desktop.
 *
 * Edge-triggered like everything else here: MediaStore notifies a [ContentObserver] when
 * the camera app publishes a picture, and nothing polls. No thread of its own either —
 * the callback does nothing but hand the work to [Link]'s existing sender thread, where
 * the query, the decode and the JPEG encode all happen. Idle cost is therefore zero.
 */
class Photos(private val context: Context, private val links: () -> List<Link>) {

    /**
     * Seconds, matching `DATE_ADDED`. The photos already on the phone when the service
     * started are not news, and mirroring a library on first launch would be the worst
     * possible first impression.
     */
    private var since = 0L
    private var active = false

    /**
     * Highest MediaStore id already sent. Touched only from inside the load lambda, which
     * runs on the one sender thread, so it needs no lock. It is also what makes the media
     * scanner's several writes per file cost one transfer instead of several.
     */
    private var lastId = 0L
    private val mainHandler = Handler(Looper.getMainLooper())
    private var scanScheduled = false

    private val dispatchScan = Runnable {
        scanScheduled = false
        if (!active) return@Runnable
        val recipients = links()
        if (recipients.isEmpty()) return@Runnable
        val payload = lazy(LazyThreadSafetyMode.SYNCHRONIZED) { next() }
        recipients.forEach { link ->
            link.sendImage("photo", photo = true, emptyIsNoop = true) { payload.value }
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
        if (links().isEmpty()) return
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
        // Captures taken while the desktop was offline are not a backlog to replay later.
        since = System.currentTimeMillis() / 1000
        lastId = 0L
        if (!granted(context)) {
            // Not fatal, and not worth refusing to register over: the permission can be
            // granted while the service runs, and this is then the only clue as to why
            // nothing arrived until it was.
            Log.w(TAG, "$READ not granted, so new photos will be noticed but not readable")
        }
        context.contentResolver.registerContentObserver(
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
            // Descendants too, because the notification names the individual item.
            true,
            observer,
        )
        active = true
        Log.i(TAG, "watching for photos added after $since")
    }

    fun stop() {
        if (!active) return
        context.contentResolver.unregisterContentObserver(observer)
        mainHandler.removeCallbacks(dispatchScan)
        scanScheduled = false
        active = false
    }

    /** The newest camera photo not yet sent, downscaled, or null if there is nothing new. */
    private fun next(): Images.Payload? {
        val (id, uri) = newest() ?: return null
        if (id <= lastId) return null
        lastId = id
        Log.i(TAG, "new photo $id")
        return downscale(uri)
    }

    private fun newest(): Pair<Long, Uri>? = runCatching {
        val hasTrashed = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
        val projection = if (hasTrashed) {
            arrayOf(
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.RELATIVE_PATH,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.DATE_TAKEN,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.IS_PENDING,
                MediaStore.Images.Media.IS_TRASHED,
            )
        } else {
            arrayOf(
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.RELATIVE_PATH,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.DATE_TAKEN,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.IS_PENDING,
            )
        }
        val selection =
            // Only real camera captures under DCIM/Camera/. Subfolders like DCIM/MyAlbums/
            // (user albums or extracted archives), pending/trashed rows, and images without
            // a fresh DATE_TAKEN must never trigger photo sync.
            "${MediaStore.Images.Media.RELATIVE_PATH} LIKE ? AND " +
                "${MediaStore.Images.Media.DATE_ADDED} > ? AND " +
                "${MediaStore.Images.Media.DATE_TAKEN} IS NOT NULL AND " +
                "${MediaStore.Images.Media.DATE_TAKEN} >= ? AND " +
                "${MediaStore.Images.Media.IS_PENDING} = 0" +
                if (hasTrashed) " AND ${MediaStore.Images.Media.IS_TRASHED} = 0" else ""
        context.contentResolver.query(
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
            projection,
            selection,
            arrayOf(
                CAMERA_PATH_PREFIX,
                since.toString(),
                ((since - CAPTURE_CLOCK_SKEW_SECS).coerceAtLeast(0L) * 1000L).toString(),
            ),
            // Ids are monotonic, so this orders by arrival and matches the dedupe key
            // exactly. No LIMIT in the sort order: Android 11 rejects that.
            "${MediaStore.Images.Media._ID} DESC",
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                val id = cursor.getLong(0)
                val relPath = cursor.getString(1).orEmpty()
                val dateAdded = cursor.getLong(2)
                val dateTaken = if (cursor.isNull(3)) null else cursor.getLong(3)
                val displayName = cursor.getString(4).orEmpty()
                val isPending = cursor.getInt(5)
                val isTrashed = if (hasTrashed) cursor.getInt(6) else 0
                if (!isNewCameraPhoto(relPath, dateAdded, dateTaken, since, displayName, isTrashed, isPending)) continue
                return@use id to ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, id)
            }
            null
        }
    }.onFailure { Log.w(TAG, "could not query MediaStore", it) }.getOrNull()

    private fun downscale(uri: Uri): Images.Payload? = runCatching {
        val source = ImageDecoder.createSource(context.contentResolver, uri)
        // ImageDecoder rather than BitmapFactory: it subsamples during the decode instead
        // of allocating the full frame first, and it applies the EXIF rotation a phone
        // camera always writes — without which half the photos arrive on their side.
        val bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val edge = maxOf(info.size.width, info.size.height)
            decoder.setTargetSampleSize(maxOf(1, edge / MAX_EDGE))
            // compress() needs pixels this process can read back, and the default
            // allocator is free to hand out a GPU-only bitmap.
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.JPEG, QUALITY, out)
        bitmap.recycle()
        Images.Payload(out.toByteArray(), "image/jpeg")
            .also { Log.i(TAG, "photo is ${it.bytes.size} B after downscaling") }
    }.onFailure { Log.w(TAG, "could not read $uri", it) }.getOrNull()

    companion object {
        internal const val CAMERA_PATH_PREFIX = "DCIM/Camera/%"
        internal const val CAPTURE_CLOCK_SKEW_SECS = 15L
        private const val BURST_COALESCE_MS = 150L

        /**
         * Pure predicate: true only for newly captured camera photos in `DCIM/Camera/`
         * with a fresh `DATE_TAKEN` timestamp. Rejects trashed/pending/hidden files,
         * extracted archive images in `DCIM/MyAlbums/...`, screenshots, and old copied photos.
         */
        internal fun isNewCameraPhoto(
            relativePath: String?,
            dateAddedSec: Long,
            dateTakenMs: Long?,
            sinceSec: Long,
            displayName: String? = null,
            isTrashed: Int = 0,
            isPending: Int = 0,
        ): Boolean {
            if (isTrashed != 0 || isPending != 0) return false
            val norm = relativePath?.replace('\\', '/').orEmpty()
            if (!norm.startsWith("DCIM/Camera/", ignoreCase = true)) return false
            if (norm.contains("/.")) return false
            val name = displayName.orEmpty()
            if (name.startsWith(".")) return false
            if (dateAddedSec <= sinceSec) return false
            val taken = dateTakenMs ?: return false
            if (taken <= 0L) return false
            val minTakenMs = (sinceSec - CAPTURE_CLOCK_SKEW_SECS).coerceAtLeast(0L) * 1000L
            return taken >= minTakenMs
        }

        /**
         * Reading photos split away from reading storage in Android 13, so which one to
         * ask for is a version question. Defined here rather than in the activity because
         * this is the code that needs it.
         */
        val READ = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Manifest.permission.READ_MEDIA_IMAGES
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }

        fun granted(context: Context) =
            context.checkSelfPermission(READ) == PackageManager.PERMISSION_GRANTED
    }
}
