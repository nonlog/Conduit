package com.conduit.sync

import android.content.ClipData
import android.content.Context
import android.net.LocalServerSocket
import android.net.LocalSocket
import android.os.Binder
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import android.os.Process
import android.os.SystemClock
import android.util.Log
import rikka.shizuku.Shizuku
import rikka.shizuku.ShizukuBinderWrapper
import rikka.shizuku.SystemServiceHelper
import java.io.BufferedReader
import java.io.BufferedWriter
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.lang.reflect.Method
import java.nio.charset.StandardCharsets
import java.security.SecureRandom
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

internal object SuiWorkerRecoveryPolicy {
    val BACKOFF_MS = longArrayOf(2_000L, 5_000L, 15_000L, 30_000L, 60_000L)
    const val HEALTHY_UPTIME_MS = 10_000L

    fun nextDelayMs(consecutiveFailures: Int): Long =
        BACKOFF_MS[consecutiveFailures.coerceIn(0, BACKOFF_MS.lastIndex)]

    fun shouldResetBackoff(readyAtMs: Long, endedAtMs: Long): Boolean =
        readyAtMs > 0L && (endedAtMs - readyAtMs) >= HEALTHY_UPTIME_MS
}

internal object SuiClipboardBridge {
    private const val TAG = "conduit.clip.sui"
    private const val LISTENER_DESCRIPTOR = "android.content.IOnPrimaryClipChangedListener"
    private const val DEFAULT_DEVICE_ID = 0
    private const val SHELL_UID = 2000

    private val lock = Any()
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val io =
        Executors.newSingleThreadExecutor { r ->
            Thread(r, "conduit-sui-clip").apply { isDaemon = true }
        }
    private val screenshotIo =
        Executors.newSingleThreadExecutor { r ->
            Thread(r, "conduit-sui-shot").apply { isDaemon = true }
        }
    private val rng = SecureRandom()
    private val generation = AtomicLong(0L)

    private var activeClipboardProxy: Any? = null
    private var activeListenerProxy: Any? = null
    private var activeCallingPackage: String? = null

    private var shellServer: LocalServerSocket? = null
    private var shellClient: LocalSocket? = null
    private var shellWriter: BufferedWriter? = null
    private var shellSessionActive: Boolean = false
    private val shellWriteLock = Any()
    private val pendingReadLock = Any()
    private var pendingReadLatch: CountDownLatch? = null
    private val pendingReadResult = AtomicReference<ClipData?>(null)
    @Volatile private var lastEventClip: ClipData? = null
    @Volatile private var lastEventAtMs: Long = 0L

    @Volatile private var desiredListening: Boolean = false
    @Volatile private var desiredContext: Context? = null
    @Volatile private var desiredCallback: ((ClipData?) -> Unit)? = null
    @Volatile private var screenshotCallback: ((String, String, ByteArray) -> Unit)? = null
    @Volatile private var consecutiveFailures: Int = 0
    private var binderListenersRegistered: Boolean = false
    private var pendingRestart: Runnable? = null

    fun setScreenshotListener(listener: ((canonicalName: String, mime: String, bytes: ByteArray) -> Unit)?) {
        screenshotCallback = listener
    }

    private val binderReceivedListener = Shizuku.OnBinderReceivedListener {
        Log.i(TAG, "Shizuku/Sui binder received; ensuring background clipboard listener is active")
        consecutiveFailures = 0
        ensureRunning()
    }

    private val binderDeadListener = Shizuku.OnBinderDeadListener {
        Log.w(TAG, "Shizuku/Sui binder died; clearing cached direct proxy")
        synchronized(lock) {
            activeClipboardProxy = null
            activeListenerProxy = null
        }
        if (desiredListening) {
            scheduleRestart(generation.get(), readyAtMs = 0L)
        }
    }

    private fun ensureBinderListenersRegistered() {
        synchronized(lock) {
            if (binderListenersRegistered) return
            runCatching {
                Shizuku.addBinderReceivedListener(binderReceivedListener)
                Shizuku.addBinderDeadListener(binderDeadListener)
                binderListenersRegistered = true
            }
        }
    }

    private fun currentUserId(): Int = Process.myUid() / 100_000

    private fun suiUid(): Int = runCatching { Shizuku.getUid() }.getOrDefault(-1)

    private fun candidatePackages(context: Context): List<String> {
        val ordered = mutableListOf<String>()
        activeCallingPackage?.let { ordered.add(it) }
        ordered.add("com.android.shell")
        ordered.add("android")
        ordered.add(context.packageName)
        return ordered.distinct()
    }

    private fun obtainClipboardProxy(context: Context): Any? {
        if (!ElevatedMode.hasSuiOrShizukuPermission(context)) return null
        SuiHiddenApi.ensureExempted()
        val raw = runCatching { SystemServiceHelper.getSystemService("clipboard") }.getOrNull() ?: return null
        val wrapped = ShizukuBinderWrapper(raw)
        val stub = Class.forName("android.content.IClipboard" + '$' + "Stub")
        val asInterface = stub.getMethod("asInterface", IBinder::class.java)
        return asInterface.invoke(null, wrapped)
    }

    private fun invokeGetPrimaryClip(proxy: Any, pkg: String, userId: Int): ClipData? {
        val sorted = proxy.javaClass.methods.filter { it.name == "getPrimaryClip" }.sortedByDescending { it.parameterTypes.size }
        var lastErr: Throwable? = null
        for (m in sorted) {
            val args = buildClipArgs(m, null, pkg, userId) ?: continue
            try {
                return m.invoke(proxy, *args) as? ClipData
            } catch (err: Throwable) {
                lastErr = err.cause ?: err
            }
        }
        if (lastErr != null) throw lastErr
        return null
    }

    private fun invokeListenerMethod(proxy: Any, methodName: String, listenerProxy: Any, pkg: String, userId: Int): Boolean {
        val sorted = proxy.javaClass.methods.filter { it.name == methodName }.sortedByDescending { it.parameterTypes.size }
        var lastErr: Throwable? = null
        for (m in sorted) {
            val args = buildClipArgs(m, listenerProxy, pkg, userId) ?: continue
            try {
                m.invoke(proxy, *args)
                return true
            } catch (err: Throwable) {
                lastErr = err.cause ?: err
            }
        }
        if (lastErr != null) throw lastErr
        return false
    }

    private fun buildClipArgs(method: Method, listenerProxy: Any?, pkg: String, userId: Int): Array<Any?>? {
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
                    args[idx] = if (stringIndex == 0) pkg else null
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

    fun readPrimaryClip(context: Context): ClipData? {
        val appCtx = context.applicationContext
        ElevatedMode.ensureSuiInitialized(appCtx)
        if (!ElevatedMode.hasSuiOrShizukuPermission(appCtx)) return null
        if (suiUid() == 0) {
            if (Looper.myLooper() == Looper.getMainLooper()) {
                val age = SystemClock.elapsedRealtime() - lastEventAtMs
                return if (age in 0L..1_500L) lastEventClip else null
            }
            return readPrimaryClipViaShellWorker()
        }
        val proxy = synchronized(lock) { activeClipboardProxy } ?: runCatching { obtainClipboardProxy(context) }.getOrNull() ?: return null
        val userId = currentUserId()
        for (pkg in candidatePackages(appCtx)) {
            val attempt = runCatching { invokeGetPrimaryClip(proxy, pkg, userId) }
            if (attempt.isSuccess) {
                activeCallingPackage = pkg
                return attempt.getOrNull()
            }
        }
        return null
    }

    private fun readPrimaryClipViaShellWorker(): ClipData? {
        val writer = synchronized(lock) { shellWriter } ?: return null
        val latch = CountDownLatch(1)
        synchronized(pendingReadLock) {
            pendingReadResult.set(null)
            pendingReadLatch = latch
        }
        val sent =
            synchronized(shellWriteLock) {
                runCatching {
                    writer.write("READ")
                    writer.newLine()
                    writer.flush()
                    true
                }.getOrDefault(false)
            }
        if (!sent) {
            synchronized(pendingReadLock) { pendingReadLatch = null }
            return null
        }
        return try {
            if (latch.await(1_500L, TimeUnit.MILLISECONDS)) pendingReadResult.get() else null
        } catch (_: InterruptedException) {
            null
        } finally {
            synchronized(pendingReadLock) {
                if (pendingReadLatch === latch) pendingReadLatch = null
            }
        }
    }

    fun isHealthy(): Boolean = synchronized(lock) { shellSessionActive || activeListenerProxy != null }

    fun ensureRunning() {
        if (!desiredListening) return
        if (isHealthy()) return
        val ctx = desiredContext ?: return
        val cb = desiredCallback ?: return
        startListening(ctx, cb)
    }

    fun startListening(context: Context, onChanged: (ClipData?) -> Unit): Boolean {
        val appCtx = context.applicationContext
        desiredContext = appCtx
        desiredCallback = onChanged
        desiredListening = true
        ensureBinderListenersRegistered()
        cancelPendingRestart()
        ElevatedMode.ensureSuiInitialized(appCtx)
        val suiGranted = ElevatedMode.hasSuiOrShizukuPermission(appCtx)
        val viaRoot = !suiGranted && ElevatedMode.hasCachedRootGrant()
        if (!suiGranted && !viaRoot) {
            scheduleRestart(generation.get(), readyAtMs = 0L)
            return false
        }
        if (viaRoot || suiUid() == 0) {
            return startShellWorkerAsync(appCtx, onChanged, viaRoot = viaRoot)
        }
        synchronized(lock) {
            if (activeListenerProxy != null) return true
            val proxy = runCatching { obtainClipboardProxy(context) }.getOrNull() ?: return false
            val localBinder =
                object : Binder() {
                    override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                        return when (code) {
                            IBinder.INTERFACE_TRANSACTION -> {
                                reply?.writeString(LISTENER_DESCRIPTOR)
                                true
                            }
                            IBinder.FIRST_CALL_TRANSACTION -> {
                                runCatching { data.enforceInterface(LISTENER_DESCRIPTOR) }
                                io.execute {
                                    val clip = runCatching { readPrimaryClip(appCtx) }.getOrNull()
                                    onChanged(clip)
                                }
                                true
                            }
                            else -> super.onTransact(code, data, reply, flags)
                        }
                    }
                }
            val listenerStub = runCatching { Class.forName("android.content.IOnPrimaryClipChangedListener" + '$' + "Stub") }.getOrNull() ?: return false
            val listenerProxy =
                runCatching { listenerStub.getMethod("asInterface", IBinder::class.java).invoke(null, localBinder) }
                    .getOrNull() ?: return false
            val userId = currentUserId()
            for (pkg in candidatePackages(appCtx)) {
                val ok =
                    runCatching {
                        invokeListenerMethod(proxy, "addPrimaryClipChangedListener", listenerProxy, pkg, userId)
                    }.onFailure { err ->
                        Log.w(TAG, "addPrimaryClipChangedListener failed for pkg=" + pkg + ": " + (err.cause ?: err).message)
                    }.getOrDefault(false)
                if (ok) {
                    activeClipboardProxy = proxy
                    activeListenerProxy = listenerProxy
                    activeCallingPackage = pkg
                    consecutiveFailures = 0
                    Log.i(TAG, "Shizuku direct background clipboard listener active (pkg=" + pkg + ", userId=" + userId + ")")
                    return true
                }
            }
            Log.w(TAG, "Could not register Shizuku direct clipboard listener")
            return false
        }
    }

    private fun randomHex(bytes: Int): String {
        val buf = ByteArray(bytes)
        rng.nextBytes(buf)
        return buf.joinToString("") { "%02x".format(it) }
    }

    private fun startShellWorkerAsync(appCtx: Context, onChanged: (ClipData?) -> Unit, viaRoot: Boolean = false): Boolean {
        val gen: Long
        synchronized(lock) {
            if (shellSessionActive) return true
            shellSessionActive = true
            gen = generation.incrementAndGet()
        }
        io.execute {
            runShellWorkerSession(appCtx, gen, onChanged, viaRoot)
        }
        return true
    }

    private fun runShellWorkerSession(appCtx: Context, gen: Long, onChanged: (ClipData?) -> Unit, viaRoot: Boolean) {
        val socketName = "conduit_clip_" + randomHex(12)
        val authToken = randomHex(16)
        val userId = currentUserId()
        val server =
            runCatching { LocalServerSocket(socketName) }.getOrElse { err ->
                Log.w(TAG, "Could not open abstract LocalServerSocket: " + err.message)
                clearShellSessionAndRecover(gen, 0L)
                return
            }
        synchronized(lock) {
            if (generation.get() != gen) {
                runCatching { server.close() }
                return
            }
            shellServer = server
        }

        val acceptedRef = AtomicReference<LocalSocket?>(null)
        val acceptLatch = CountDownLatch(1)
        val acceptThread = Thread({
            try {
                val client = server.accept()
                acceptedRef.set(client)
            } catch (_: Throwable) {
            } finally {
                runCatching { server.close() }
                acceptLatch.countDown()
            }
        }, "conduit-sui-clip-accept")
        acceptThread.isDaemon = true
        acceptThread.start()

        val (launched, launchDetail) =
            if (viaRoot) {
                ElevatedMode.startShellClipboardViaRootBlocking(appCtx, socketName, authToken, userId)
            } else {
                ElevatedMode.startShellClipboardLauncherBlocking(appCtx, socketName, authToken, userId)
            }
        if (!launched || generation.get() != gen) {
            Log.w(TAG, "Failed to launch uid 2000 clipboard worker: " + launchDetail)
            runCatching { server.close() }
            clearShellSessionAndRecover(gen, 0L)
            return
        }

        if (!acceptLatch.await(10L, TimeUnit.SECONDS)) {
            Log.w(TAG, "Timed out waiting for uid 2000 clipboard worker connection")
            runCatching { server.close() }
            clearShellSessionAndRecover(gen, 0L)
            return
        }
        val client = acceptedRef.get()
        if (client == null || generation.get() != gen) {
            runCatching { client?.close() }
            clearShellSessionAndRecover(gen, 0L)
            return
        }

        val peerUid = runCatching { client.peerCredentials?.uid }.getOrDefault(-1)
        if (peerUid != SHELL_UID) {
            Log.w(TAG, "Rejected clipboard worker with unexpected peer uid=" + peerUid)
            runCatching { client.close() }
            clearShellSessionAndRecover(gen, 0L)
            return
        }

        val reader = BufferedReader(InputStreamReader(client.inputStream, StandardCharsets.UTF_8))
        val writer = BufferedWriter(OutputStreamWriter(client.outputStream, StandardCharsets.UTF_8))
        val hello = runCatching { reader.readLine() }.getOrNull()
        if (hello != "HELLO " + authToken) {
            Log.w(TAG, "Rejected clipboard worker with invalid handshake")
            runCatching { client.close() }
            clearShellSessionAndRecover(gen, 0L)
            return
        }

        synchronized(lock) {
            if (generation.get() != gen) {
                runCatching { client.close() }
                return
            }
            shellClient = client
            shellWriter = writer
        }

        val readerThread = Thread({
            var readyAtMs = 0L
            try {
                while (generation.get() == gen) {
                    val line = reader.readLine() ?: break
                    when {
                        line == "READY" -> {
                            readyAtMs = SystemClock.elapsedRealtime()
                            consecutiveFailures = 0
                            Log.i(TAG, "Zygisk-Sui uid 2000 background clipboard listener active (pkg=com.android.shell, userId=" + userId + ")")
                        }
                        line.startsWith("ERROR ") -> {
                            Log.w(TAG, "uid 2000 clipboard worker error: " + line.removePrefix("ERROR "))
                            break
                        }
                        line.startsWith("EVENT ") -> {
                            val encoded = line.removePrefix("EVENT ")
                            val clip = ClipWireCodec.toClipData(ClipWireCodec.decode(encoded))
                            lastEventClip = clip
                            lastEventAtMs = SystemClock.elapsedRealtime()
                            onChanged(clip)
                        }
                        line.startsWith("REPLY ") -> {
                            val encoded = line.removePrefix("REPLY ")
                            val clip = ClipWireCodec.toClipData(ClipWireCodec.decode(encoded))
                            synchronized(pendingReadLock) {
                                pendingReadResult.set(clip)
                                pendingReadLatch?.countDown()
                            }
                        }
                        line.startsWith("SCREENSHOT ") -> {
                            val encoded = line.removePrefix("SCREENSHOT ")
                            val parsed = ShellScreenshotWireCodec.decode(encoded)
                            val cb = screenshotCallback
                            if (parsed != null && cb != null) {
                                screenshotIo.execute {
                                    runCatching { cb(parsed.canonicalName, parsed.mime, parsed.bytes) }
                                        .onFailure { err ->
                                            Log.w(TAG, "fast screenshot callback failed: " + err.message)
                                        }
                                }
                            }
                        }
                    }
                }
            } catch (_: Throwable) {
            } finally {
                runCatching { client.close() }
                synchronized(pendingReadLock) { pendingReadLatch?.countDown() }
                clearShellSessionAndRecover(gen, readyAtMs)
            }
        }, "conduit-sui-clip-read")
        readerThread.isDaemon = true
        readerThread.start()
    }

    private fun clearShellSessionAndRecover(gen: Long, readyAtMs: Long) {
        val shouldRecover: Boolean
        synchronized(lock) {
            if (generation.get() == gen) {
                shellSessionActive = false
                shellServer = null
                shellClient = null
                shellWriter = null
                shouldRecover = desiredListening
            } else {
                shouldRecover = false
            }
        }
        if (shouldRecover) {
            scheduleRestart(gen, readyAtMs)
        }
    }

    private fun scheduleRestart(expectedGen: Long, readyAtMs: Long) {
        val now = SystemClock.elapsedRealtime()
        if (SuiWorkerRecoveryPolicy.shouldResetBackoff(readyAtMs, now)) {
            consecutiveFailures = 0
        }
        val delay = SuiWorkerRecoveryPolicy.nextDelayMs(consecutiveFailures)
        consecutiveFailures += 1
        val attempt = consecutiveFailures
        synchronized(lock) {
            pendingRestart?.let { main.removeCallbacks(it) }
            val task = Runnable {
                if (!desiredListening || generation.get() != expectedGen) return@Runnable
                ensureRunning()
            }
            pendingRestart = task
            Log.w(TAG, "background clipboard worker stopped unexpectedly; restarting in " + delay + "ms (attempt " + attempt + ")")
            main.postDelayed(task, delay)
        }
    }

    private fun cancelPendingRestart() {
        synchronized(lock) {
            pendingRestart?.let { main.removeCallbacks(it) }
            pendingRestart = null
        }
    }

    fun stopListening() {
        desiredListening = false
        desiredCallback = null
        consecutiveFailures = 0
        cancelPendingRestart()
        generation.incrementAndGet()
        val proxy: Any?
        val listener: Any?
        val pkg: String
        val server: LocalServerSocket?
        val client: LocalSocket?
        val writer: BufferedWriter?
        synchronized(lock) {
            proxy = activeClipboardProxy
            listener = activeListenerProxy
            pkg = activeCallingPackage ?: "com.android.shell"
            activeClipboardProxy = null
            activeListenerProxy = null
            shellSessionActive = false
            server = shellServer
            client = shellClient
            writer = shellWriter
            shellServer = null
            shellClient = null
            shellWriter = null
        }
        if (writer != null) {
            synchronized(shellWriteLock) {
                runCatching {
                    writer.write("QUIT")
                    writer.newLine()
                    writer.flush()
                }
            }
        }
        runCatching { client?.close() }
        runCatching { server?.close() }
        synchronized(pendingReadLock) { pendingReadLatch?.countDown() }
        if (proxy != null && listener != null) {
            val userId = currentUserId()
            runCatching {
                invokeListenerMethod(proxy, "removePrimaryClipChangedListener", listener, pkg, userId)
            }
            Log.i(TAG, "Shizuku direct background clipboard listener stopped")
        }
    }
}
