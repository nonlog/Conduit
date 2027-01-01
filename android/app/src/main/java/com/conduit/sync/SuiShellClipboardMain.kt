package com.conduit.sync

import android.content.ClipData
import android.content.ClipDescription
import android.net.LocalSocket
import android.net.LocalSocketAddress
import android.net.Uri
import android.os.Binder
import android.os.Build
import android.os.FileObserver
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import android.os.PersistableBundle
import java.io.BufferedReader
import java.io.BufferedWriter
import java.io.File
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.lang.reflect.Method
import java.nio.charset.StandardCharsets
import java.util.Base64
import java.util.Locale
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import kotlin.system.exitProcess

internal data class ClipWirePayload(
    val sensitive: Boolean,
    val label: String,
    val mimeTypes: List<String>,
    val text: String?,
    val uriString: String?,
)

internal object ClipWireCodec {
    private const val PREFIX = "v1"
    private const val MAX_LINE_CHARS = 2 * 1024 * 1024

    fun encode(payload: ClipWirePayload?): String {
        if (payload == null) return "EMPTY"
        val labelB64 = b64Encode(payload.label)
        val mimes =
            payload.mimeTypes
                .filter { it.isNotBlank() && ',' !in it && '\t' !in it && '\n' !in it }
                .joinToString(",")
        if (payload.sensitive) {
            return listOf(PREFIX, "1", labelB64, mimes, "", "").joinToString("\t")
        }
        val textB64 = payload.text?.let { b64Encode(it) } ?: "-"
        val uriB64 = payload.uriString?.let { b64Encode(it) } ?: "-"
        return listOf(PREFIX, "0", labelB64, mimes, textB64, uriB64).joinToString("\t")
    }

    fun decode(line: String?): ClipWirePayload? {
        if (line.isNullOrBlank() || line == "EMPTY" || line.length > MAX_LINE_CHARS) return null
        val parts = line.split('\t')
        if (parts.size != 6 || parts[0] != PREFIX) return null
        val sensitive = parts[1] == "1"
        val label = b64Decode(parts[2]) ?: return null
        val mimeTypes = if (parts[3].isEmpty()) emptyList() else parts[3].split(',').filter { it.isNotBlank() }
        if (sensitive) {
            return ClipWirePayload(true, label, mimeTypes, null, null)
        }
        val text = if (parts[4] == "-") null else (b64Decode(parts[4]) ?: return null)
        val uriString = if (parts[5] == "-") null else (b64Decode(parts[5]) ?: return null)
        return ClipWirePayload(false, label, mimeTypes, text, uriString)
    }

    fun fromClipData(clip: ClipData?): ClipWirePayload? {
        if (clip == null || clip.itemCount <= 0) return null
        val desc = clip.description
        val extras = desc?.extras
        val sensitive =
            if (extras != null) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    extras.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE, false)
                } else {
                    extras.getBoolean("android.content.extra.IS_SENSITIVE", false)
                }
            } else {
                false
            }
        val label = desc?.label?.toString().orEmpty()
        val mimes = mutableListOf<String>()
        if (desc != null) {
            for (i in 0 until desc.mimeTypeCount) {
                val m = desc.getMimeType(i)
                if (!m.isNullOrBlank()) mimes.add(m)
            }
        }
        if (sensitive) {
            return ClipWirePayload(true, label, mimes, null, null)
        }
        val item = clip.getItemAt(0)
        val text = item.text?.toString()
        val uri = item.uri?.toString()
        if (text == null && uri == null) return null
        return ClipWirePayload(false, label, mimes, text, uri)
    }

    fun toClipData(payload: ClipWirePayload?): ClipData? {
        if (payload == null) return null
        val mimes =
            payload.mimeTypes.ifEmpty {
                when {
                    payload.text != null -> listOf(ClipDescription.MIMETYPE_TEXT_PLAIN)
                    payload.uriString != null -> listOf("image/*")
                    else -> listOf(ClipDescription.MIMETYPE_TEXT_PLAIN)
                }
            }
        val desc = ClipDescription(payload.label, mimes.toTypedArray())
        if (payload.sensitive) {
            val extras = PersistableBundle()
            val key =
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    ClipDescription.EXTRA_IS_SENSITIVE
                } else {
                    "android.content.extra.IS_SENSITIVE"
                }
            extras.putBoolean(key, true)
            desc.extras = extras
            return ClipData(desc, ClipData.Item(""))
        }
        val item =
            when {
                payload.uriString != null -> ClipData.Item(payload.text, null, Uri.parse(payload.uriString))
                payload.text != null -> ClipData.Item(payload.text)
                else -> return null
            }
        return ClipData(desc, item)
    }

    private fun b64Encode(s: String): String =
        Base64.getEncoder().encodeToString(s.toByteArray(StandardCharsets.UTF_8))

    private fun b64Decode(b64: String): String? =
        runCatching {
            String(Base64.getDecoder().decode(b64), StandardCharsets.UTF_8)
        }.getOrNull()
}

internal data class ShellScreenshotWirePayload(
    val canonicalName: String,
    val mime: String,
    val bytes: ByteArray,
)

internal object ShellScreenshotPolicy {
    const val MAX_SCREENSHOT_BYTES = 10 * 1024 * 1024
    const val MAX_SCREENSHOT_AGE_MS = 30_000L
    const val STARTUP_GRACE_MS = 5_000L
    const val CREATE_TRACK_TTL_MS = 30_000L
    private const val PENDING_PREFIX = ".pending-"

    fun isFreshScreenshotTimestamp(
        lastModifiedMs: Long,
        nowMs: Long,
        observerStartedAtMs: Long,
    ): Boolean {
        if (lastModifiedMs <= 0L) return false
        if (lastModifiedMs < observerStartedAtMs - STARTUP_GRACE_MS) return false
        if (nowMs - lastModifiedMs > MAX_SCREENSHOT_AGE_MS) return false
        return true
    }

    fun shouldProcessFileEvent(maskedEvent: Int, seenCreateRecently: Boolean): Boolean {
        val isCreate = (maskedEvent and FileObserver.CREATE) != 0
        val isMovedTo = (maskedEvent and FileObserver.MOVED_TO) != 0
        val isCloseWrite = (maskedEvent and FileObserver.CLOSE_WRITE) != 0
        return isCreate || isMovedTo || (isCloseWrite && seenCreateRecently)
    }

    fun canonicalScreenshotName(fileName: String?): String? {
        val raw = fileName?.trim().orEmpty()
        if (raw.isEmpty() || '/' in raw || '\\' in raw) return null
        val candidate =
            if (raw.startsWith(PENDING_PREFIX)) {
                val rest = raw.substring(PENDING_PREFIX.length)
                val dash = rest.indexOf('-')
                if (dash !in 1..20) return null
                val digits = rest.substring(0, dash)
                if (!digits.all { it in '0'..'9' }) return null
                rest.substring(dash + 1)
            } else if (raw.startsWith(".")) {
                return null
            } else {
                raw
            }
        if (candidate.isEmpty() || candidate.startsWith(".")) return null
        val lower = candidate.lowercase(Locale.ROOT)
        val supported =
            lower.endsWith(".jpg") ||
                lower.endsWith(".jpeg") ||
                lower.endsWith(".png") ||
                lower.endsWith(".webp")
        return if (supported) candidate else null
    }

    fun mimeForFileName(name: String): String {
        val lower = name.lowercase(Locale.ROOT)
        return when {
            lower.endsWith(".png") -> "image/png"
            lower.endsWith(".webp") -> "image/webp"
            else -> "image/jpeg"
        }
    }

    fun isCompleteImageBytes(bytes: ByteArray, mime: String): Boolean {
        if (bytes.size < 32 || bytes.size > MAX_SCREENSHOT_BYTES) return false
        return when (mime) {
            "image/jpeg" -> {
                if (bytes[0] != 0xFF.toByte() || bytes[1] != 0xD8.toByte() || bytes[2] != 0xFF.toByte()) {
                    return false
                }
                var end = bytes.size - 1
                var trimmed = 0
                while (end > 3 && bytes[end] == 0.toByte() && trimmed < 8) {
                    end--
                    trimmed++
                }
                end >= 3 && bytes[end - 1] == 0xFF.toByte() && bytes[end] == 0xD9.toByte()
            }
            "image/png" -> {
                val sig = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
                for (i in sig.indices) {
                    if (bytes[i] != sig[i]) return false
                }
                val start = maxOf(8, bytes.size - 16)
                for (i in start..(bytes.size - 4)) {
                    if (bytes[i] == 0x49.toByte() &&
                        bytes[i + 1] == 0x45.toByte() &&
                        bytes[i + 2] == 0x4E.toByte() &&
                        bytes[i + 3] == 0x44.toByte()
                    ) {
                        return true
                    }
                }
                false
            }
            "image/webp" -> {
                bytes[0] == 'R'.code.toByte() &&
                    bytes[1] == 'I'.code.toByte() &&
                    bytes[2] == 'F'.code.toByte() &&
                    bytes[3] == 'F'.code.toByte() &&
                    bytes[8] == 'W'.code.toByte() &&
                    bytes[9] == 'E'.code.toByte() &&
                    bytes[10] == 'B'.code.toByte() &&
                    bytes[11] == 'P'.code.toByte()
            }
            else -> false
        }
    }
}

internal object ShellScreenshotWireCodec {
    private const val PREFIX = "s1"
    private const val MAX_LINE_CHARS = 16 * 1024 * 1024

    fun encode(payload: ShellScreenshotWirePayload): String {
        val nameB64 = Base64.getEncoder().encodeToString(payload.canonicalName.toByteArray(StandardCharsets.UTF_8))
        val dataB64 = Base64.getEncoder().encodeToString(payload.bytes)
        return listOf(PREFIX, nameB64, payload.mime, dataB64).joinToString("\t")
    }

    fun decode(line: String?): ShellScreenshotWirePayload? {
        if (line.isNullOrBlank() || line.length > MAX_LINE_CHARS) return null
        val parts = line.split('\t')
        if (parts.size != 4 || parts[0] != PREFIX) return null
        val name = runCatching { String(Base64.getDecoder().decode(parts[1]), StandardCharsets.UTF_8) }.getOrNull()
            ?: return null
        val mime = parts[2].trim()
        if (name.isBlank() || !mime.startsWith("image/")) return null
        val bytes = runCatching { Base64.getDecoder().decode(parts[3]) }.getOrNull() ?: return null
        if (bytes.isEmpty() || bytes.size > ShellScreenshotPolicy.MAX_SCREENSHOT_BYTES) return null
        return ShellScreenshotWirePayload(name, mime, bytes)
    }
}

object SuiShellClipboardMain {
    private const val SHELL_PACKAGE = "com.android.shell"
    private const val LISTENER_DESCRIPTOR = "android.content.IOnPrimaryClipChangedListener"
    private const val DEFAULT_DEVICE_ID = 0
    private const val RECENT_SCREENSHOT_CAP = 64

    @JvmStatic
    fun main(args: Array<String>) {
        if (args.isEmpty()) exitProcess(2)
        if (args[0] == "--probe") {
            val userId = args.getOrNull(1)?.toIntOrNull() ?: 0
            runProbe(userId)
            return
        }
        if (args.size < 3) exitProcess(2)
        val socketName = args[0]
        val authToken = args[1]
        val userId = args[2].toIntOrNull() ?: 0

        runCatching { Looper.prepareMainLooper() }
        SuiHiddenApi.ensureExempted()

        val socket = LocalSocket()
        try {
            socket.connect(LocalSocketAddress(socketName, LocalSocketAddress.Namespace.ABSTRACT))
        } catch (_: Throwable) {
            exitProcess(3)
        }

        val writerLock = Any()
        val writer = BufferedWriter(OutputStreamWriter(socket.outputStream, StandardCharsets.UTF_8))
        val reader = BufferedReader(InputStreamReader(socket.inputStream, StandardCharsets.UTF_8))

        fun sendLine(line: String): Boolean = synchronized(writerLock) {
            runCatching {
                writer.write(line)
                writer.newLine()
                writer.flush()
                true
            }.getOrDefault(false)
        }

        if (!sendLine("HELLO $authToken")) {
            runCatching { socket.close() }
            exitProcess(4)
        }

        val clipboardProxy = runCatching { obtainClipboardProxy() }.getOrNull()
        if (clipboardProxy == null) {
            sendLine("ERROR no_clipboard_service")
            runCatching { socket.close() }
            exitProcess(5)
        }

        val worker = Executors.newSingleThreadExecutor { r ->
            Thread(r, "conduit-shell-clip").apply { isDaemon = true }
        }

        val localBinder =
            object : Binder() {
                override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean =
                    when (code) {
                        IBinder.INTERFACE_TRANSACTION -> {
                            reply?.writeString(LISTENER_DESCRIPTOR)
                            true
                        }
                        IBinder.FIRST_CALL_TRANSACTION -> {
                            runCatching { data.enforceInterface(LISTENER_DESCRIPTOR) }
                            worker.execute {
                                val clip = runCatching { invokeGetPrimaryClip(clipboardProxy, userId) }.getOrNull()
                                val encoded = ClipWireCodec.encode(ClipWireCodec.fromClipData(clip))
                                if (!sendLine("EVENT $encoded")) {
                                    exitProcess(0)
                                }
                            }
                            true
                        }
                        else -> super.onTransact(code, data, reply, flags)
                    }
            }

        val listenerStub = runCatching { Class.forName("android.content.IOnPrimaryClipChangedListener\$Stub") }.getOrNull()
        val listenerProxy =
            runCatching { listenerStub?.getMethod("asInterface", IBinder::class.java)?.invoke(null, localBinder) }
                .getOrNull()

        if (listenerProxy == null || !invokeListenerMethod(clipboardProxy, "addPrimaryClipChangedListener", listenerProxy, userId)) {
            sendLine("ERROR register_listener_failed")
            runCatching { socket.close() }
            exitProcess(6)
        }

        if (!sendLine("READY")) {
            runCatching { invokeListenerMethod(clipboardProxy, "removePrimaryClipChangedListener", listenerProxy, userId) }
            runCatching { socket.close() }
            exitProcess(0)
        }

        val screenshotWorker = Executors.newSingleThreadExecutor { r ->
            Thread(r, "conduit-shell-shot").apply { isDaemon = true }
        }
        val screenshotObservers = startScreenshotObservers(userId, screenshotWorker, ::sendLine)

        val cmdThread = Thread({
            try {
                while (true) {
                    val line = reader.readLine() ?: break
                    when (line.trim()) {
                        "READ" -> {
                            val clip = runCatching { invokeGetPrimaryClip(clipboardProxy, userId) }.getOrNull()
                            val encoded = ClipWireCodec.encode(ClipWireCodec.fromClipData(clip))
                            if (!sendLine("REPLY $encoded")) break
                        }
                        "QUIT" -> break
                    }
                }
            } catch (_: Throwable) {
            } finally {
                screenshotObservers.forEach { runCatching { it.stopWatching() } }
                runCatching { screenshotWorker.shutdownNow() }
                runCatching { invokeListenerMethod(clipboardProxy, "removePrimaryClipChangedListener", listenerProxy, userId) }
                runCatching { socket.close() }
                exitProcess(0)
            }
        }, "conduit-shell-clip-cmd")
        cmdThread.isDaemon = false
        cmdThread.start()

        Looper.loop()
    }

    private fun startScreenshotObservers(
        userId: Int,
        worker: ExecutorService,
        sendLine: (String) -> Boolean,
    ): List<FileObserver> {
        val dirs =
            listOf(
                File("/storage/emulated/$userId/Pictures/Screenshots"),
                File("/storage/emulated/$userId/DCIM/Screenshots"),
            ).filter { it.isDirectory && it.canRead() }
                .distinctBy { runCatching { it.canonicalPath }.getOrDefault(it.absolutePath) }
        if (dirs.isEmpty()) return emptyList()

        val observerStartedAtMs = System.currentTimeMillis()
        val seenLock = Any()
        val sentCanonical = LinkedHashSet<String>()
        val inFlight = HashSet<String>()
        val recentlyCreated = LinkedHashMap<String, Long>()
        val mask = FileObserver.CREATE or FileObserver.CLOSE_WRITE or FileObserver.MOVED_TO

        fun handleEvent(dir: File, event: Int, path: String?) {
            val masked = event and FileObserver.ALL_EVENTS
            val rawName = path?.trim().orEmpty()
            val canonical = ShellScreenshotPolicy.canonicalScreenshotName(rawName) ?: return
            val key = canonical.lowercase(Locale.ROOT)
            val nowMs = System.currentTimeMillis()
            val accepted =
                synchronized(seenLock) {
                    val it = recentlyCreated.entries.iterator()
                    while (it.hasNext()) {
                        if (nowMs - it.next().value > ShellScreenshotPolicy.CREATE_TRACK_TTL_MS) {
                            it.remove()
                        }
                    }
                    if ((masked and FileObserver.CREATE) != 0) {
                        recentlyCreated.remove(key)
                        recentlyCreated[key] = nowMs
                        while (recentlyCreated.size > RECENT_SCREENSHOT_CAP) {
                            val first = recentlyCreated.keys.iterator().next()
                            recentlyCreated.remove(first)
                        }
                    }
                    val seenCreateRecently = recentlyCreated.containsKey(key)
                    if (!ShellScreenshotPolicy.shouldProcessFileEvent(masked, seenCreateRecently)) {
                        false
                    } else if (sentCanonical.contains(key) || inFlight.contains(key)) {
                        false
                    } else {
                        inFlight.add(key)
                        true
                    }
                }
            if (!accepted) return

            worker.execute {
                try {
                    val mime = ShellScreenshotPolicy.mimeForFileName(canonical)
                    val bytes = readCompleteScreenshot(dir, rawName, canonical, mime, observerStartedAtMs) ?: return@execute
                    val shouldSend =
                        synchronized(seenLock) {
                            if (sentCanonical.contains(key)) {
                                false
                            } else {
                                sentCanonical.add(key)
                                while (sentCanonical.size > RECENT_SCREENSHOT_CAP) {
                                    val first = sentCanonical.iterator().next()
                                    sentCanonical.remove(first)
                                }
                                true
                            }
                        }
                    if (!shouldSend) return@execute
                    val wire = ShellScreenshotWireCodec.encode(
                        ShellScreenshotWirePayload(canonical, mime, bytes),
                    )
                    if (!sendLine("SCREENSHOT $wire")) {
                        exitProcess(0)
                    }
                } finally {
                    synchronized(seenLock) { inFlight.remove(key) }
                }
            }
        }

        val observers = mutableListOf<FileObserver>()
        for (dir in dirs) {
            val obs =
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    object : FileObserver(dir, mask) {
                        override fun onEvent(event: Int, path: String?) {
                            handleEvent(dir, event, path)
                        }
                    }
                } else {
                    @Suppress("DEPRECATION")
                    object : FileObserver(dir.absolutePath, mask) {
                        override fun onEvent(event: Int, path: String?) {
                            handleEvent(dir, event, path)
                        }
                    }
                }
            runCatching {
                obs.startWatching()
                observers.add(obs)
            }
        }
        return observers
    }

    private fun readCompleteScreenshot(
        dir: File,
        rawName: String,
        canonicalName: String,
        mime: String,
        observerStartedAtMs: Long,
    ): ByteArray? {
        val backoffMs = longArrayOf(0L, 40L, 60L, 80L, 100L, 120L, 150L, 200L, 250L, 300L, 300L)
        for (delay in backoffMs) {
            if (delay > 0L) {
                try {
                    Thread.sleep(delay)
                } catch (_: InterruptedException) {
                    return null
                }
            }
            val rawFile = File(dir, rawName)
            val target =
                when {
                    rawFile.isFile && rawFile.length() > 32L -> rawFile
                    else -> {
                        val finalFile = File(dir, canonicalName)
                        if (finalFile.isFile && finalFile.length() > 32L) finalFile else null
                    }
                }
            if (target != null) {
                val lastMod = target.lastModified()
                if (!ShellScreenshotPolicy.isFreshScreenshotTimestamp(
                        lastMod,
                        System.currentTimeMillis(),
                        observerStartedAtMs,
                    )
                ) {
                    return null
                }
                val len = target.length()
                if (len in 32L..ShellScreenshotPolicy.MAX_SCREENSHOT_BYTES.toLong()) {
                    val bytes = runCatching { target.readBytes() }.getOrNull()
                    if (bytes != null && ShellScreenshotPolicy.isCompleteImageBytes(bytes, mime)) {
                        return bytes
                    }
                }
            }
        }
        return null
    }

    private fun runProbe(userId: Int) {
        runCatching { Looper.prepareMainLooper() }
        SuiHiddenApi.ensureExempted()
        val proxy = obtainClipboardProxy()
        val clip = invokeGetPrimaryClip(proxy, userId)
        val payload = ClipWireCodec.fromClipData(clip)
        val localBinder =
            object : Binder() {
                override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean =
                    when (code) {
                        IBinder.INTERFACE_TRANSACTION -> {
                            reply?.writeString(LISTENER_DESCRIPTOR)
                            true
                        }
                        else -> super.onTransact(code, data, reply, flags)
                    }
            }
        val stub = Class.forName("android.content.IOnPrimaryClipChangedListener\$Stub")
        val listener = stub.getMethod("asInterface", IBinder::class.java).invoke(null, localBinder)!!
        val registered = invokeListenerMethod(proxy, "addPrimaryClipChangedListener", listener, userId)
        if (registered) {
            runCatching { invokeListenerMethod(proxy, "removePrimaryClipChangedListener", listener, userId) }
        }
        println(
            "PROBE_OK registered=$registered hasClip=${payload != null} sensitive=${payload?.sensitive == true} " +
                "mimes=${payload?.mimeTypes?.joinToString(",") ?: ""} textLen=${payload?.text?.length ?: 0} hasUri=${payload?.uriString != null}"
        )
        exitProcess(if (registered) 0 else 1)
    }

    private fun obtainClipboardProxy(): Any {
        val sm = Class.forName("android.os.ServiceManager")
        val raw = sm.getMethod("getService", String::class.java).invoke(null, "clipboard") as IBinder
        val stub = Class.forName("android.content.IClipboard\$Stub")
        return stub.getMethod("asInterface", IBinder::class.java).invoke(null, raw)!!
    }

    private fun invokeGetPrimaryClip(proxy: Any, userId: Int): ClipData? {
        val sorted = proxy.javaClass.methods.filter { it.name == "getPrimaryClip" }.sortedByDescending { it.parameterTypes.size }
        var lastErr: Throwable? = null
        for (m in sorted) {
            val args = buildClipArgs(m, null, userId) ?: continue
            try {
                return m.invoke(proxy, *args) as? ClipData
            } catch (err: Throwable) {
                lastErr = err.cause ?: err
            }
        }
        if (lastErr != null) throw lastErr
        return null
    }

    private fun invokeListenerMethod(proxy: Any, methodName: String, listenerProxy: Any, userId: Int): Boolean {
        val sorted = proxy.javaClass.methods.filter { it.name == methodName }.sortedByDescending { it.parameterTypes.size }
        for (m in sorted) {
            val args = buildClipArgs(m, listenerProxy, userId) ?: continue
            val ok = runCatching { m.invoke(proxy, *args); true }.getOrDefault(false)
            if (ok) return true
        }
        return false
    }

    private fun buildClipArgs(method: Method, listenerProxy: Any?, userId: Int): Array<Any?>? {
        val params = method.parameterTypes
        val args = arrayOfNulls<Any>(params.size)
        var idx = 0
        if (listenerProxy != null) {
            if (params.isEmpty()) return null
            args[0] = listenerProxy
            idx = 1
        }
        var stringIndex = 0
        var intIndex = 0
        while (idx < params.size) {
            val t = params[idx]
            when {
                t == String::class.java -> {
                    args[idx] = if (stringIndex == 0) SHELL_PACKAGE else null
                    stringIndex++
                }
                t == Int::class.javaPrimitiveType || t == Int::class.java -> {
                    args[idx] = if (intIndex == 0) userId else DEFAULT_DEVICE_ID
                    intIndex++
                }
                else -> return null
            }
            idx++
        }
        return args
    }
}
