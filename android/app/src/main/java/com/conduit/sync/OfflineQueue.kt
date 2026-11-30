package com.conduit.sync

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.io.FileOutputStream
import java.security.SecureRandom

enum class OfflineKind(val wire: String) {
    FILE("file"),
    URL("url"),
    CLIPBOARD("clipboard"),
}

data class OfflineItem(
    val id: String,
    val kind: OfflineKind,
    val peerId: String,
    val createdMs: Long,
    val name: String,
    val path: String = "",
    val mime: String = "",
    val url: String = "",
    val title: String = "",
    val text: String = "",
    val resumeTokenHex: String = "",
) {
    fun displayLabel(): String = when (kind) {
        OfflineKind.FILE -> name.ifBlank { File(path).name }
        OfflineKind.URL -> title.ifBlank { url }
        OfflineKind.CLIPBOARD -> text.replace("\n", " ").take(80)
    }
}

object OfflineQueueState {
    var items by mutableStateOf<List<OfflineItem>>(emptyList())
        internal set
}

/**
 * Bounded persistent queue for shares and clipboard copies initiated while offline.
 * Drained once on Noise session connect — zero polling or background timers.
 */
class OfflineQueue(private val filesDir: File, private val cacheDir: File) {
    private val lock = Any()
    private val file = File(filesDir, FILE_NAME)
    private val stagingDir = File(cacheDir, "offline-queue")
    private val items = ArrayDeque<OfflineItem>()

    init {
        loadLocked()
        publishState()
    }

    fun list(): List<OfflineItem> = synchronized(lock) { items.toList() }

    fun enqueueFile(context: Context, peerId: String?, uri: Uri): OfflineItem? {
        val source = Files.open(context, uri) ?: return null
        return source.stream.use { input ->
            synchronized(lock) {
                enforceCacheBudgetLocked(source.meta.size)
                stagingDir.mkdirs()
                val id = nextId()
                val staged = File(stagingDir, "$id.bin")
                try {
                    FileOutputStream(staged).use { out ->
                        val buf = ByteArray(32 * 1024)
                        var copied = 0L
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            copied += n
                            if (copied > MAX_FILE) error("File exceeds size limit")
                            out.write(buf, 0, n)
                        }
                    }
                } catch (e: Exception) {
                    staged.delete()
                    return null
                }
                val target = peerId?.takeIf { it.isNotBlank() } ?: "*"
                val tokenHex = Files.resumeTokenFor(target, source.meta.name, staged.length()).toHex()
                val item = OfflineItem(
                    id = id,
                    kind = OfflineKind.FILE,
                    peerId = target,
                    createdMs = System.currentTimeMillis(),
                    name = source.meta.name.take(200),
                    path = staged.absolutePath,
                    mime = source.meta.mime.take(200),
                    resumeTokenHex = tokenHex,
                )
                pushLocked(item, replaceClipboard = false)
                item
            }
        }
    }

    fun enqueueCachedFile(
        peerId: String?,
        staged: File,
        name: String,
        mime: String = "application/octet-stream",
        resumeTokenHex: String = "",
    ): OfflineItem = synchronized(lock) {
        val target = peerId?.takeIf { it.isNotBlank() } ?: "*"
        val token = resumeTokenHex.ifBlank {
            Files.resumeTokenFor(target, name, staged.length()).toHex()
        }
        val item = OfflineItem(
            id = nextId(),
            kind = OfflineKind.FILE,
            peerId = target,
            createdMs = System.currentTimeMillis(),
            name = name.take(200),
            path = staged.absolutePath,
            mime = mime.take(200),
            resumeTokenHex = token,
        )
        pushLocked(item, replaceClipboard = false)
        item
    }

    fun enqueueUrl(peerId: String?, url: String, title: String): OfflineItem = synchronized(lock) {
        val item = OfflineItem(
            id = nextId(),
            kind = OfflineKind.URL,
            peerId = peerId?.takeIf { it.isNotBlank() } ?: "*",
            createdMs = System.currentTimeMillis(),
            name = title.ifBlank { url }.take(200),
            url = url.take(4096),
            title = title.take(256),
        )
        pushLocked(item, replaceClipboard = false)
        item
    }

    /** Keeps only the latest offline clipboard text per target peer. */
    fun enqueueClipboard(peerId: String?, text: String): OfflineItem? = synchronized(lock) {
        if (text.isEmpty() || text.toByteArray().size > MAX_CLIP_BYTES) return null
        val item = OfflineItem(
            id = nextId(),
            kind = OfflineKind.CLIPBOARD,
            peerId = peerId?.takeIf { it.isNotBlank() } ?: "*",
            createdMs = System.currentTimeMillis(),
            name = "Clipboard",
            text = text,
        )
        pushLocked(item, replaceClipboard = true)
        item
    }

    fun drainForPeer(peerId: String): List<OfflineItem> = synchronized(lock) {
        val matched = mutableListOf<OfflineItem>()
        val remaining = ArrayDeque<OfflineItem>()
        while (items.isNotEmpty()) {
            val item = items.removeFirst()
            if (item.peerId == "*" || item.peerId == peerId) matched += item else remaining.addLast(item)
        }
        items.addAll(remaining)
        if (matched.isNotEmpty()) {
            persistLocked()
            publishState()
        }
        matched
    }

    fun remove(id: String): Boolean = synchronized(lock) {
        val removed = items.firstOrNull { it.id == id } ?: return false
        items.remove(removed)
        deleteStaged(removed)
        persistLocked()
        publishState()
        true
    }

    fun clear(): Int = synchronized(lock) {
        val count = items.size
        items.forEach(::deleteStaged)
        items.clear()
        persistLocked()
        publishState()
        count
    }

    private fun pushLocked(item: OfflineItem, replaceClipboard: Boolean) {
        if (replaceClipboard) {
            items.removeAll { it.kind == OfflineKind.CLIPBOARD && it.peerId == item.peerId }
        }
        while (items.size >= MAX_ITEMS) {
            deleteStaged(items.removeFirst())
        }
        items.addLast(item)
        persistLocked()
        publishState()
    }

    private fun enforceCacheBudgetLocked(incomingBytes: Long) {
        var total = items.filter { it.kind == OfflineKind.FILE }.sumOf { File(it.path).length() }
        while (total + incomingBytes > MAX_CACHE_BYTES) {
            val oldest = items.firstOrNull { it.kind == OfflineKind.FILE } ?: break
            total -= File(oldest.path).length()
            items.remove(oldest)
            deleteStaged(oldest)
        }
    }

    private fun deleteStaged(item: OfflineItem) {
        if (item.kind == OfflineKind.FILE && item.path.isNotBlank()) {
            val f = File(item.path)
            if (f.parentFile?.absolutePath == stagingDir.absolutePath) {
                runCatching { f.delete() }
            }
        }
    }

    private fun publishState() {
        OfflineQueueState.items = items.toList()
    }

    private fun loadLocked() {
        if (!file.exists()) return
        runCatching { file.readLines() }.getOrNull()?.forEach { line ->
            if (items.size >= MAX_ITEMS || line.isBlank()) return@forEach
            val cols = line.split('\t')
            if (cols.size < 8) return@forEach
            val id = cols[0]
            val kind = OfflineKind.entries.firstOrNull { it.wire == cols[1] } ?: return@forEach
            val peerId = cols[2]
            val createdMs = cols[3].toLongOrNull() ?: 0L
            val a = decodeB64(cols[4])
            val b = decodeB64(cols[5])
            val c = decodeB64(cols[6])
            val d = cols[7]
            val item = when (kind) {
                OfflineKind.FILE -> {
                    if (a.isBlank() || !File(a).exists()) return@forEach
                    OfflineItem(id, kind, peerId, createdMs, name = b.ifBlank { File(a).name }, path = a, mime = c, resumeTokenHex = d)
                }
                OfflineKind.URL -> OfflineItem(id, kind, peerId, createdMs, name = b.ifBlank { a }, url = a, title = b)
                OfflineKind.CLIPBOARD -> OfflineItem(id, kind, peerId, createdMs, name = "Clipboard", text = a)
            }
            items.addLast(item)
        }
    }

    private fun persistLocked() {
        filesDir.mkdirs()
        val tmp = File(filesDir, "$FILE_NAME.tmp")
        val body = buildString {
            for (it in items) {
                val (a, b, c, d) = when (it.kind) {
                    OfflineKind.FILE -> listOf(encodeB64(it.path), encodeB64(it.name), encodeB64(it.mime), it.resumeTokenHex)
                    OfflineKind.URL -> listOf(encodeB64(it.url), encodeB64(it.title), "", "")
                    OfflineKind.CLIPBOARD -> listOf(encodeB64(it.text), "", "", "")
                }
                append(it.id).append('\t')
                    .append(it.kind.wire).append('\t')
                    .append(it.peerId).append('\t')
                    .append(it.createdMs).append('\t')
                    .append(a).append('\t')
                    .append(b).append('\t')
                    .append(c).append('\t')
                    .append(d).append('\n')
            }
        }
        tmp.writeText(body)
        if (!tmp.renameTo(file)) {
            file.writeText(body)
            tmp.delete()
        }
    }

    companion object {
        const val FILE_NAME = "offline-queue.tsv"
        const val MAX_ITEMS = 32
        const val MAX_CACHE_BYTES = 128L * 1024 * 1024
        private const val MAX_CLIP_BYTES = 60 * 1024
        private val rng = SecureRandom()

        private fun nextId(): String = ByteArray(8).also(rng::nextBytes).toHex()

        private fun encodeB64(s: String): String =
            if (s.isEmpty()) "" else java.util.Base64.getEncoder().encodeToString(s.toByteArray(Charsets.UTF_8))

        private fun decodeB64(s: String): String =
            if (s.isEmpty()) "" else runCatching { String(java.util.Base64.getDecoder().decode(s), Charsets.UTF_8) }.getOrDefault("")

        private fun ByteArray.toHex(): String = joinToString("") { "%02x".format(it.toInt() and 0xff) }
    }
}
