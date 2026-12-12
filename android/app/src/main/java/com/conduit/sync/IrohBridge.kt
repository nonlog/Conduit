package com.conduit.sync

import android.content.Context
import android.util.Log
import java.io.File
import java.util.concurrent.Executors

/**
 * Optional JNI bridge to `libconduit_iroh_android.so` (Rust iroh QUIC WAN transport).
 *
 * When the native library is present in the APK, Conduit uses iroh (n0_dns/Pkarr address
 * lookup + UDP hole-punching + default/custom iroh relays) as its primary off-LAN transport
 * while keeping Noise XX + Protobuf unchanged on top of a local loopback TCP bridge.
 * If the native library is absent (e.g. local JVM unit tests), every method degrades safely.
 *
 * All lifecycle teardown (`stop`) and network-change notifications (`networkChanged`) are
 * strictly non-blocking so callers on the Android main thread (such as `SyncService.onDestroy`
 * and `ACTION_CONNECT`) never stall or trigger an ANR. Native handles are reference-counted
 * across active JNI calls so rapid disconnect/reconnect taps cannot use-after-free.
 */
object IrohBridge {
    private const val TAG = "conduit.iroh"
    private val lock = Any()
    private val startLock = Any()

    private class NativeHandle(
        val ptr: Long,
        var activeCalls: Int = 0,
        var closing: Boolean = false,
    )

    private val bgExecutor =
        Executors.newCachedThreadPool { r ->
            Thread(r, "conduit-iroh-bg").apply { isDaemon = true }
        }

    @Volatile
    private var loaded: Boolean = false

    private var current: NativeHandle? = null
    private var generation: Long = 0L

    @Volatile
    private var cachedEndpointId: String = ""

    init {
        loaded =
            runCatching {
                System.loadLibrary("conduit_iroh_android")
                true
            }.onFailure { err ->
                runCatching { Log.w(TAG, "conduit_iroh_android native library unavailable: ${err.message}") }
            }.getOrDefault(false)
    }

    val isAvailable: Boolean
        get() = loaded

    val endpointId: String
        get() = cachedEndpointId

    private fun acquire(): NativeHandle? =
        synchronized(lock) {
            val nh = current ?: return@synchronized null
            if (nh.closing) return@synchronized null
            nh.activeCalls++
            nh
        }

    private fun release(nh: NativeHandle) {
        var ptrToStop = 0L
        synchronized(lock) {
            nh.activeCalls--
            if (nh.closing && nh.activeCalls == 0) {
                ptrToStop = nh.ptr
            }
        }
        if (ptrToStop != 0L) {
            closeNativeAsync(ptrToStop)
        }
    }

    private fun closeNativeAsync(ptr: Long) {
        if (!loaded || ptr == 0L) return
        bgExecutor.execute {
            runCatching { nativeStop(ptr) }
                .onFailure { err -> Log.w(TAG, "nativeStop failed", err) }
        }
    }

    fun ensureStarted(
        context: Context,
        filesDir: File,
        customRelays: List<String> = emptyList(),
        useDefaultRelays: Boolean = true,
    ): String {
        if (!loaded) return ""
        synchronized(startLock) {
            val gen =
                synchronized(lock) {
                    if (current != null) return cachedEndpointId
                    generation
                }
            val kp = runCatching { Identity.loadOrCreate(filesDir) }.getOrNull() ?: return ""
            val h =
                runCatching {
                    nativeStart(
                        context.applicationContext,
                        kp.private,
                        customRelays.toTypedArray(),
                        useDefaultRelays,
                    )
                }.onFailure { err ->
                    Log.w(TAG, "nativeStart failed", err)
                }.getOrDefault(0L)
            if (h == 0L) return ""
            val id = runCatching { nativeEndpointId(h).orEmpty() }.getOrDefault("")
            var discard = false
            synchronized(lock) {
                if (generation != gen || current != null) {
                    discard = true
                } else {
                    current = NativeHandle(h)
                    cachedEndpointId = id
                }
            }
            if (discard) {
                closeNativeAsync(h)
                return cachedEndpointId
            }
            Log.i(TAG, "iroh WAN endpoint ready: ${id.take(12)}")
            return id
        }
    }

    /**
     * Dials [peerIrohIdHex] over iroh QUIC and returns a local loopback TCP port (`127.0.0.1:<port>`)
     * spliced to the QUIC bidirectional stream, or `-1` on failure.
     */
    fun dialLocalPort(
        peerIrohIdHex: String,
        timeoutMs: Int = 15_000,
    ): Int {
        if (!loaded || peerIrohIdHex.length != 64) return -1
        val nh = acquire() ?: return -1
        return try {
            runCatching { nativeDialLocalPort(nh.ptr, peerIrohIdHex, timeoutMs) }
                .onFailure { err -> Log.w(TAG, "nativeDialLocalPort failed", err) }
                .getOrDefault(-1)
        } finally {
            release(nh)
        }
    }

    /** Non-blocking: safe to invoke from the Android main thread or connectivity callbacks. */
    fun networkChanged() {
        if (!loaded) return
        val nh = acquire() ?: return
        bgExecutor.execute {
            try {
                runCatching { nativeNetworkChanged(nh.ptr) }
                    .onFailure { err -> Log.w(TAG, "nativeNetworkChanged failed", err) }
            } finally {
                release(nh)
            }
        }
    }

    /**
     * Non-blocking: detaches the active native handle immediately and finishes Rust/QUIC
     * teardown asynchronously so `SyncService.onDestroy()` never stalls the main thread.
     */
    fun stop() {
        var ptrToStop = 0L
        synchronized(lock) {
            generation++
            val nh = current
            current = null
            if (nh != null) {
                nh.closing = true
                if (nh.activeCalls == 0) {
                    ptrToStop = nh.ptr
                }
            }
        }
        if (ptrToStop != 0L) {
            closeNativeAsync(ptrToStop)
        }
    }

    @JvmStatic
    private external fun nativeStart(
        context: Context,
        noisePrivateKey: ByteArray,
        customRelays: Array<String>,
        useDefaultRelays: Boolean,
    ): Long

    @JvmStatic
    private external fun nativeEndpointId(handle: Long): String?

    @JvmStatic
    private external fun nativeDialLocalPort(
        handle: Long,
        peerIdHex: String,
        timeoutMs: Int,
    ): Int

    @JvmStatic
    private external fun nativeNetworkChanged(handle: Long)

    @JvmStatic
    private external fun nativeStop(handle: Long)
}
