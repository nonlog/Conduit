package com.conduit.sync

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.util.Log
import com.conduit.sync.proto.FileChunk
import com.conduit.sync.proto.FileOffer
import com.google.protobuf.ByteString
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.io.RandomAccessFile
import java.security.MessageDigest

private const val TAG = "conduit.file"

/**
 * 32 KiB, matching the desktop. A larger chunk plus protobuf framing overflows the
 * 65519-byte Noise plaintext ceiling, and [WireSession.send] throws on an oversized frame —
 * which [Link] turns into a teardown of the session carrying the clipboard.
 */
private const val CHUNK = 32 * 1024

/** Mirrors `MAX_FILE` in the daemon's `file.rs`. Refused here so nothing is read at all. */
const val MAX_FILE = 512L * 1024 * 1024

/**
 * Files going to the desktop.
 *
 * [Outgoing] reads one 32 KiB buffer at a time and writes each one
 * out as a frame, so sharing a 400 MB video costs this process the buffer and not the
 * video — the same reason the desktop writes each chunk straight to disk.
 *
 * No thread of its own: [Link]'s sender thread is the only caller, which is also the only
 * thread allowed to block on a binder call into the app that owns the URI.
 */
object Files {

    /** What the provider says about a URI, resolved before a byte is read. */
    class Meta(val name: String, val mime: String, val size: Long)

    /**
     * An open file and what is known about it.
     *
     * The two are produced together on purpose. Both the size query and the stream open are
     * binder calls into whichever app owns the URI, so both belong on [Link]'s sender thread
     * rather than on the main thread the share intent arrives on.
     */
    class Source(val meta: Meta, val stream: java.io.InputStream)

    /** Resolves and opens [uri], or null if it cannot be offered. Closes nothing. */
    fun open(context: Context, uri: Uri): Source? {
        val meta = meta(context, uri) ?: return null
        val stream = runCatching { context.contentResolver.openInputStream(uri) }
            .onFailure { Log.w(TAG, "could not open $uri", it) }
            .getOrNull() ?: return null
        return Source(meta, stream)
    }

    /**
     * Asks the provider for a name and a size, or null if it will not say how big the file
     * is.
     *
     * The size has to be known up front: [FileOffer] declares a total and a chunk count,
     * and the receiver refuses an offer whose arithmetic does not hold. A provider that
     * reports no size is rare and the honest answer is to decline rather than to buffer the
     * whole stream to measure it.
     */
    fun meta(context: Context, uri: Uri): Meta? {
        val resolver = context.contentResolver
        var name: String? = null
        var size = -1L
        runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
                ?.use { cursor: Cursor ->
                    if (cursor.moveToFirst()) {
                        val nameAt = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        val sizeAt = cursor.getColumnIndex(OpenableColumns.SIZE)
                        if (nameAt >= 0 && !cursor.isNull(nameAt)) name = cursor.getString(nameAt)
                        if (sizeAt >= 0 && !cursor.isNull(sizeAt)) size = cursor.getLong(sizeAt)
                    }
                }
        }.onFailure { Log.w(TAG, "could not query $uri", it) }

        // Not every provider implements OpenableColumns; a file descriptor knows its own
        // length, and for a `file://` URI that is the only thing that does.
        if (size < 0) {
            size = runCatching {
                resolver.openAssetFileDescriptor(uri, "r")?.use { it.length }
            }.getOrNull() ?: -1L
        }
        if (size < 0) {
            Log.w(TAG, "$uri reports no size, so it cannot be offered")
            return null
        }
        if (size == 0L) {
            Log.w(TAG, "$uri is empty, skipped")
            return null
        }
        if (size > MAX_FILE) {
            Log.w(TAG, "$uri is $size B, past the $MAX_FILE B ceiling")
            return null
        }
        return Meta(
            // The last path segment is a poor name but a better one than nothing, and the
            // desktop sanitises whatever arrives regardless.
            name = name ?: uri.lastPathSegment ?: "file",
            mime = resolver.getType(uri) ?: "application/octet-stream",
            size = size,
        )
    }

    /** Reads at most one wire chunk per scheduler turn, with a single fixed-size buffer. */
    class Outgoing(
        val id: ByteString,
        private val input: InputStream,
        val meta: Meta,
        val sha256: ByteArray = ByteArray(0),
        val relativePath: String = "",
        val resumeToken: ByteArray = ByteArray(0),
        val startOffset: Long = 0L,
        val targetPeerId: String = "",
    ) : AutoCloseable {
        private val buffer = ByteArray(CHUNK)
        var sent = 0L
            private set
        private var index = 0L
        val offer: FileOffer

        init {
            require(id.size() == 16) { "invalid transfer id" }
            require(meta.size in 1..MAX_FILE) { "file is empty, unknown-size or over 512 MB" }
            require(startOffset >= 0L && startOffset < meta.size && startOffset % CHUNK == 0L) {
                "invalid start offset $startOffset"
            }
            if (startOffset > 0L) {
                var remaining = startOffset
                while (remaining > 0L) {
                    val skipped = input.skip(remaining)
                    if (skipped > 0L) {
                        remaining -= skipped
                    } else {
                        val want = minOf(buffer.size.toLong(), remaining).toInt()
                        val n = fill(input, buffer, want)
                        require(n == want) { "Source ended before resume offset $startOffset" }
                        remaining -= n
                    }
                }
                sent = startOffset
                index = startOffset / CHUNK
            }
            offer = FileOffer.newBuilder()
                .setName(meta.name.take(200)).setMime(meta.mime.take(200))
                .setTotalBytes(meta.size).setChunkSize(CHUNK).setChunkCount(chunkCount(meta.size))
                .setTransferId(id).setTimestampMs(System.currentTimeMillis())
                .apply {
                    if (this@Outgoing.sha256.size == 32) setSha256(ByteString.copyFrom(this@Outgoing.sha256))
                    if (this@Outgoing.relativePath.isNotBlank()) setRelativePath(this@Outgoing.relativePath.take(240))
                    if (this@Outgoing.resumeToken.size in 8..32) setResumeToken(ByteString.copyFrom(this@Outgoing.resumeToken))
                    if (this@Outgoing.startOffset > 0L) setStartOffset(this@Outgoing.startOffset)
                    if (this@Outgoing.targetPeerId.isNotBlank()) setTargetPeerId(this@Outgoing.targetPeerId.take(64))
                }.build()
        }

        fun next(): FileChunk {
            check(sent < meta.size) { "source already finished" }
            val want = minOf(CHUNK.toLong(), meta.size - sent).toInt()
            val got = fill(input, buffer, want)
            require(got == want) { "Source ended at ${sent + got} B; expected ${meta.size} B" }
            val chunk = FileChunk.newBuilder().setIndex(index)
                .setData(ByteString.copyFrom(buffer, 0, got)).setTransferId(id).build()
            sent += got
            index++
            return chunk
        }

        override fun close() = input.close()
    }

    /** [InputStream.read] may return short for any reason; this one only stops at EOF. */
    internal fun fill(input: InputStream, buffer: ByteArray, want: Int): Int {
        require(want in 0..buffer.size)
        var got = 0
        while (got < want) {
            val n = input.read(buffer, got, want - got)
            if (n < 0) break
            if (n == 0) {
                // Broken providers sometimes return zero; make progress without spinning.
                val byte = input.read()
                if (byte < 0) break
                buffer[got++] = byte.toByte()
            } else got += n
        }
        return got
    }

    /**
     * The chunk count the desktop will check the offer against.
     *
     * Exists so the arithmetic can be tested without a session or a file: get it wrong and
     * every transfer is refused by the receiver with nothing on this side to show why.
     */
    internal fun chunkCount(size: Long, chunk: Int = CHUNK): Long {
        require(size in 1..MAX_FILE && chunk in 1..CHUNK)
        return (size - 1) / chunk + 1
    }

    /**
     * One file arriving from the desktop.
     *
     * Android's Downloads MediaStore gives us the same transaction shape the Windows receiver
     * has with its `.part` file: insert with `IS_PENDING=1`, stream chunks straight into the
     * provider, then publish only after the declared byte/chunk counts are exact. [close] deletes
     * an unpublished row, so a dead Noise session cannot leave a half-file visible in Downloads.
     */
    class Incoming private constructor(
        private val resolver: ContentResolver,
        val uri: Uri,
        private var output: OutputStream?,
        val name: String,
        val mimeType: String,
        val id: ByteArray,
        val total: Long,
        private val chunks: Long,
        private val chunkSize: Int,
        private val cursor: FileReceiveCursor,
        private val expectedSha256: ByteArray,
        private val resumeToken: ByteArray,
        private val partialsDir: File?,
        private val digest: MessageDigest,
    ) : AutoCloseable {
        private var published = false
        var sha256Digest: ByteArray = ByteArray(0)
            private set
        var sha256Verified: Boolean = false
            private set
        val transferred: Long get() = cursor.written

        data class Progress(
            val transferred: Long,
            val total: Long,
            val complete: Boolean,
        )

        /** Writes one in-order chunk and reports exact byte progress. */
        fun push(chunk: FileChunk): Progress {
            if (!cursor.accept(chunk)) return Progress(transferred, total, complete = false)
            val bytes = chunk.data.toByteArray()
            val sink = requireNotNull(output) { "transfer already finished" }
            sink.write(bytes)
            digest.update(bytes)
            if (!cursor.complete) return Progress(transferred, total, complete = false)

            sink.flush()
            sink.close()
            output = null
            val computed = digest.digest()
            sha256Digest = computed
            if (expectedSha256.size == 32) {
                check(computed.contentEquals(expectedSha256)) {
                    "SHA-256 verification failed for $name"
                }
                sha256Verified = true
            }
            val values = ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }
            require(resolver.update(uri, values, null, null) == 1) {
                "Downloads provider did not publish $name"
            }
            published = true
            clearPartial()
            Log.i(TAG, "received $name, $transferred B as $chunks chunks (verified=$sha256Verified)")
            return Progress(transferred, total, complete = true)
        }

        /** Saves the aligned received prefix into the bounded partial cache before deleting pending MediaStore row. */
        fun preservePartial(): Long {
            val dir = partialsDir ?: return 0L
            if (published || resumeToken.size !in 8..32) return 0L
            val aligned = (transferred / chunkSize) * chunkSize
            if (aligned <= 0L || aligned >= total) return 0L
            return runCatching {
                output?.flush()
                output?.close()
                output = null
                dir.mkdirs()
                prunePartials(dir, keepMax = MAX_PARTIALS - 1)
                val stem = resumeToken.toHexString()
                val part = File(dir, "$stem.part")
                val meta = File(dir, "$stem.meta")
                resolver.openInputStream(uri)?.use { src ->
                    FileOutputStream(part).use { dst ->
                        val buf = ByteArray(32 * 1024)
                        var left = aligned
                        while (left > 0L) {
                            val n = src.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
                            if (n <= 0) break
                            dst.write(buf, 0, n)
                            left -= n
                        }
                        if (left > 0L) { part.delete(); return@runCatching 0L }
                    }
                } ?: return@runCatching 0L
                meta.writeText("$total\t$chunkSize\n")
                aligned
            }.getOrDefault(0L)
        }

        private fun clearPartial() {
            val dir = partialsDir ?: return
            if (resumeToken.size !in 8..32) return
            val stem = resumeToken.toHexString()
            runCatching { File(dir, "$stem.part").delete() }
            runCatching { File(dir, "$stem.meta").delete() }
        }

        override fun close() {
            runCatching { output?.close() }
            output = null
            if (!published) {
                runCatching { resolver.delete(uri, null, null) }
                Log.w(TAG, "incoming $name abandoned at $transferred/$total B, deleted pending row")
            }
        }

        companion object {
            private const val MAX_PARTIALS = 4

            /** Validates [offer] before creating a MediaStore row. */
            fun begin(
                resolver: ContentResolver,
                offer: FileOffer,
                partialsDir: File? = null,
            ): Incoming {
                val cursor = FileReceiveCursor(offer)
                val name = safeName(offer.name)
                val mime = offer.mime.takeIf { it.isNotBlank() } ?: "application/octet-stream"
                val subDir = sanitiseRelativeDir(offer.relativePath)
                val relPath = if (subDir.isEmpty()) {
                    Environment.DIRECTORY_DOWNLOADS + "/"
                } else {
                    Environment.DIRECTORY_DOWNLOADS + "/" + subDir
                }
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, name)
                    put(MediaStore.Downloads.MIME_TYPE, mime)
                    put(MediaStore.Downloads.RELATIVE_PATH, relPath)
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val uri = requireNotNull(
                    resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values),
                ) { "Downloads provider refused $name" }
                val digest = MessageDigest.getInstance("SHA-256")
                val token = offer.resumeToken.toByteArray()
                val stream = try {
                    val out = requireNotNull(resolver.openOutputStream(uri, "w")) {
                        "Downloads provider did not open $uri"
                    }
                    if (offer.startOffset > 0L) {
                        require(partialsDir != null && token.size in 8..32) {
                            "Resume offset requested without partial cache"
                        }
                        val part = File(partialsDir, "${token.toHexString()}.part")
                        require(part.exists() && part.length() >= offer.startOffset) {
                            "Partial file missing for resume"
                        }
                        FileInputStream(part).use { src ->
                            val buf = ByteArray(32 * 1024)
                            var left = offer.startOffset
                            while (left > 0L) {
                                val n = src.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
                                require(n > 0) { "Partial file ended early" }
                                out.write(buf, 0, n)
                                digest.update(buf, 0, n)
                                left -= n
                            }
                        }
                    }
                    out
                } catch (t: Throwable) {
                    runCatching { resolver.delete(uri, null, null) }
                    throw t
                }
                return Incoming(
                    resolver = resolver,
                    uri = uri,
                    output = stream,
                    name = name,
                    mimeType = mime,
                    id = offer.transferId.toByteArray(),
                    total = offer.totalBytes,
                    chunks = offer.chunkCount,
                    chunkSize = offer.chunkSize,
                    cursor = cursor,
                    expectedSha256 = offer.sha256.toByteArray(),
                    resumeToken = token,
                    partialsDir = partialsDir,
                    digest = digest,
                )
            }

            fun queryPartial(
                partialsDir: File,
                token: ByteArray,
                totalBytes: Long,
                chunkSize: Int,
            ): Pair<Long, ByteArray>? {
                if (token.size !in 8..32 || chunkSize !in 1..CHUNK) return null
                val stem = token.toHexString()
                val part = File(partialsDir, "$stem.part")
                val meta = File(partialsDir, "$stem.meta")
                if (!part.exists() || !meta.exists()) return null
                val fields = runCatching { meta.readText().trim().split('\t') }.getOrNull() ?: return null
                if (fields.size < 2) return null
                val savedTotal = fields[0].toLongOrNull() ?: return null
                val savedChunk = fields[1].toIntOrNull() ?: return null
                if (savedTotal != totalBytes || savedChunk != chunkSize) return null
                val aligned = (part.length() / chunkSize) * chunkSize
                if (aligned <= 0L || aligned >= totalBytes) return null
                val hash = runCatching { computeChunkSha256(part, aligned - chunkSize, chunkSize) }.getOrNull() ?: return null
                return aligned to hash
            }

            private fun prunePartials(dir: File, keepMax: Int) {
                val parts = dir.listFiles { f -> f.name.endsWith(".part") }?.sortedBy { it.lastModified() } ?: return
                var excess = parts.size - keepMax
                for (p in parts) {
                    if (excess <= 0) break
                    val stem = p.name.removeSuffix(".part")
                    runCatching { p.delete() }
                    runCatching { File(dir, "$stem.meta").delete() }
                    excess--
                }
            }
        }
    }

    /** A peer-supplied basename suitable for MediaStore Downloads. */
    internal fun safeName(name: String): String {
        val base = name.substringAfterLast('/').substringAfterLast('\\')
        val cleaned = buildString {
            for (c in base) {
                append(
                    when {
                        c.code < 0x20 || c in "<>:\"/\\|?*" -> '_'
                        else -> c
                    },
                )
            }
        }.trim().trimEnd('.', ' ')
        if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") return "file"

        val dot = cleaned.lastIndexOf('.')
        val stem = if (dot > 0) cleaned.substring(0, dot) else cleaned
        val ext = if (dot > 0) cleaned.substring(dot) else ""
        return stem.take(120) + ext.take(80)
    }

    /** Sanitises a peer-supplied POSIX relative path (including filename) into a safe Downloads subfolder. */
    internal fun sanitiseRelativeDir(raw: String): String {
        if (raw.isBlank()) return ""
        val norm = raw.replace('\\', '/')
        if (norm.startsWith("/") || norm.contains('\u0000')) return ""
        val parts = norm.split('/').filter { it.isNotEmpty() }
        if (parts.size <= 1) return ""
        if (parts.any { it == ".." || it == "." || it.contains(':') }) return ""
        val dirs = parts.dropLast(1).mapNotNull { seg ->
            val cleaned = safeName(seg)
            cleaned.takeIf { it.isNotEmpty() && it != "." && it != ".." && (it != "file" || seg == "file") }?.take(80)
        }.take(8)
        if (dirs.isEmpty()) return ""
        val joined = "Conduit/" + dirs.joinToString("/") + "/"
        return if (joined.length <= 240) joined else ""
    }

    internal fun computeSha256(file: File): ByteArray {
        val md = MessageDigest.getInstance("SHA-256")
        FileInputStream(file).use { input ->
            val buf = ByteArray(64 * 1024)
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                md.update(buf, 0, n)
            }
        }
        return md.digest()
    }

    internal fun computeChunkSha256(file: File, offset: Long, len: Int): ByteArray {
        val buf = ByteArray(len)
        RandomAccessFile(file, "r").use { raf ->
            raf.seek(offset)
            raf.readFully(buf)
        }
        return MessageDigest.getInstance("SHA-256").digest(buf)
    }

    internal fun resumeTokenFor(peerId: String, name: String, size: Long): ByteArray {
        val md = MessageDigest.getInstance("SHA-256")
        md.update("conduit-resume-v2:".toByteArray())
        md.update(peerId.toByteArray())
        md.update(":".toByteArray())
        md.update(name.toByteArray())
        md.update(":".toByteArray())
        md.update(size.toString().toByteArray())
        return md.digest().copyOf(16)
    }

    private fun ByteArray.toHexString(): String = joinToString("") { "%02x".format(it.toInt() and 0xff) }
}
