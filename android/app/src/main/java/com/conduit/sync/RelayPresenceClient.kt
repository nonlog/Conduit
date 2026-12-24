package com.conduit.sync

import android.os.SystemClock
import android.util.Log
import java.io.EOFException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.Executors

private const val PRESENCE_TAG = "conduit.presence"
internal const val PRESENCE_ID_LEN = 43
internal const val PRESENCE_MAX_WATCH_IDS = 32
internal const val PRESENCE_WAKE_COOLDOWN_MS = 15_000L
internal const val PRESENCE_RELAY_WAIT_DEADLINE_MS = 12_000
private const val PRESENCE_CONNECT_TIMEOUT_MS = 5_000
private const val PRESENCE_HANDSHAKE_TIMEOUT_MS = 10_000
private const val PRESENCE_RETRY_MIN_MS = 5_000L
private const val PRESENCE_RETRY_MAX_MS = 60_000L
private const val PRESENCE_UNSUPPORTED_RECHECK_MS = 5 * 60_000L

private val PRESENCE_MAGIC = "CDT1?".toByteArray(Charsets.US_ASCII)
private val PRESENCE_ACK = "CDTP1".toByteArray(Charsets.US_ASCII)
private const val PRESENCE_SET: Byte = 'S'.code.toByte()
private const val PRESENCE_PONG: Byte = 'p'.code.toByte()
private const val PRESENCE_ONLINE: Byte = '+'.code.toByte()

internal sealed class PresenceFrame {
    data class PeerOnline(val rendezvousId: String) : PresenceFrame()
    data object Pong : PresenceFrame()
}

internal fun isValidPresenceId(id: String): Boolean =
    id.length == PRESENCE_ID_LEN &&
        id.all { c -> c in 'A'..'Z' || c in 'a'..'z' || c in '0'..'9' || c == '-' || c == '_' }

internal fun encodePresenceSetFrame(ids: Collection<String>): ByteArray {
    val valid = LinkedHashSet<String>()
    for (id in ids) {
        if (isValidPresenceId(id)) {
            valid.add(id)
            if (valid.size >= PRESENCE_MAX_WATCH_IDS) break
        }
    }
    val out = ByteArray(2 + valid.size * PRESENCE_ID_LEN)
    out[0] = PRESENCE_SET
    out[1] = valid.size.toByte()
    var offset = 2
    for (id in valid) {
        val bytes = id.toByteArray(Charsets.US_ASCII)
        System.arraycopy(bytes, 0, out, offset, PRESENCE_ID_LEN)
        offset += PRESENCE_ID_LEN
    }
    return out
}

internal fun readPresenceFrame(input: InputStream): PresenceFrame? {
    val tag = input.read()
    if (tag < 0) return null
    return when (tag.toByte()) {
        PRESENCE_PONG -> PresenceFrame.Pong
        PRESENCE_ONLINE -> {
            val buf = ByteArray(PRESENCE_ID_LEN)
            var read = 0
            while (read < PRESENCE_ID_LEN) {
                val n = input.read(buf, read, PRESENCE_ID_LEN - read)
                if (n < 0) throw EOFException("truncated presence peer-online frame")
                read += n
            }
            val id = String(buf, Charsets.US_ASCII)
            if (!isValidPresenceId(id)) {
                throw IllegalArgumentException("invalid presence rendezvous id")
            }
            PresenceFrame.PeerOnline(id)
        }
        else -> throw IllegalArgumentException("unknown presence frame tag $tag")
    }
}

internal class PresenceWakeCooldown(
    private val cooldownMs: Long = PRESENCE_WAKE_COOLDOWN_MS,
) {
    private val lastWakeByPeer = HashMap<String, Long>()

    @Synchronized
    fun shouldWake(id: String, nowMs: Long): Boolean {
        val previous = lastWakeByPeer[id]
        if (previous != null && nowMs - previous < cooldownMs) return false
        lastWakeByPeer[id] = nowMs
        return true
    }

    @Synchronized
    fun reset(id: String) {
        lastWakeByPeer.remove(id)
    }

    @Synchronized
    fun clear() {
        lastWakeByPeer.clear()
    }
}

/**
 * Single shared low-power TCP Presence channel (`CDT1?` -> `CDTP1`) watching offline paired peers.
 *
 * Holds zero sockets whenever every enabled peer is online. Opens one long-lived socket with
 * `soTimeout = 0` only while at least one peer is sleeping offline, waking it in <1s when the
 * relay sees that peer park as a responder. Falls back cleanly (`isAvailable = false`) when
 * talking to un-upgraded relays that reject the `?` marker.
 */
internal class RelayPresenceClient(
    private val endpointsProvider: () -> List<RelayEndpoint>,
    private val networkAvailable: () -> Boolean,
    private val onPeerOnline: (String) -> Unit,
    private val onAvailabilityChanged: (Boolean) -> Unit = {},
) {
    private val lock = Object()
    private val writePool = Executors.newSingleThreadExecutor { r ->
        Thread(r, "conduit-presence-tx").apply { isDaemon = true }
    }

    @Volatile private var closed = false
    @Volatile var isAvailable: Boolean = true
        private set

    private var watchedIds: Set<String> = emptySet()
    private var activeSocket: Socket? = null
    private var activeOut: OutputStream? = null
    private var workerStarted = false
    private var reconnectRequested = false
    private val wakeCooldown = PresenceWakeCooldown()

    fun setWatchedIds(ids: Set<String>) {
        val filtered = ids.asSequence().filter(::isValidPresenceId).take(PRESENCE_MAX_WATCH_IDS).toSet()
        val outToWrite: OutputStream?
        val socketToClose: Socket?
        synchronized(lock) {
            if (closed || filtered == watchedIds) return
            watchedIds = filtered
            if (filtered.isEmpty()) {
                socketToClose = activeSocket
                activeSocket = null
                activeOut = null
                outToWrite = null
                lock.notifyAll()
            } else {
                socketToClose = null
                outToWrite = activeOut
                if (!workerStarted) {
                    workerStarted = true
                    Thread(::workerLoop, "conduit-presence").apply { isDaemon = true }.start()
                }
                lock.notifyAll()
            }
        }
        socketToClose?.let { runCatching { it.close() } }
        if (outToWrite != null) {
            val frame = encodePresenceSetFrame(filtered)
            writePool.execute {
                try {
                    synchronized(outToWrite) {
                        outToWrite.write(frame)
                        outToWrite.flush()
                    }
                } catch (_: Throwable) {
                    closeActiveSocket()
                }
            }
        }
    }

    fun onNetworkChanged() {
        wakeCooldown.clear()
        resetConnection(markAvailable = true)
    }

    fun updateEndpoints() {
        resetConnection(markAvailable = true)
    }

    fun resetWakeCooldown(id: String) {
        wakeCooldown.reset(id)
    }

    fun close() {
        val sock: Socket?
        synchronized(lock) {
            if (closed) return
            closed = true
            watchedIds = emptySet()
            sock = activeSocket
            activeSocket = null
            activeOut = null
            lock.notifyAll()
        }
        sock?.let { runCatching { it.close() } }
        writePool.shutdownNow()
    }

    private fun resetConnection(markAvailable: Boolean) {
        val sock: Socket?
        val notifyAvail: Boolean
        synchronized(lock) {
            if (closed) return
            notifyAvail = markAvailable && !isAvailable
            if (markAvailable) isAvailable = true
            reconnectRequested = true
            sock = activeSocket
            activeSocket = null
            activeOut = null
            lock.notifyAll()
        }
        sock?.let { runCatching { it.close() } }
        if (notifyAvail) onAvailabilityChanged(true)
    }

    private fun closeActiveSocket() {
        val sock: Socket?
        synchronized(lock) {
            sock = activeSocket
            activeSocket = null
            activeOut = null
        }
        sock?.let { runCatching { it.close() } }
    }

    private fun workerLoop() {
        var backoffMs = PRESENCE_RETRY_MIN_MS
        while (true) {
            synchronized(lock) {
                while (!closed && (watchedIds.isEmpty() || !networkAvailable())) {
                    reconnectRequested = false
                    runCatching { lock.wait(30_000L) }
                }
                if (closed) return
                reconnectRequested = false
            }

            val endpoints = endpointsProvider().take(8)
            if (endpoints.isEmpty()) {
                setAvailability(false)
                waitInterruptibly(PRESENCE_UNSUPPORTED_RECHECK_MS)
                continue
            }

            var unsupported = 0
            var established = false
            for (ep in endpoints) {
                if (closed || !networkAvailable()) break
                val stopLoop = synchronized(lock) { watchedIds.isEmpty() || reconnectRequested }
                if (stopLoop) break
                when (connectAndServe(ep)) {
                    ConnectResult.Served -> {
                        established = true
                        backoffMs = PRESENCE_RETRY_MIN_MS
                        break
                    }
                    ConnectResult.Unsupported -> unsupported += 1
                    ConnectResult.Failed -> Unit
                }
            }

            if (closed) return
            if (established) {
                continue
            }
            if (unsupported == endpoints.size && endpoints.isNotEmpty()) {
                Log.i(PRESENCE_TAG, "relays do not support Presence yet; falling back to 5m quiet retry")
                setAvailability(false)
                waitInterruptibly(PRESENCE_UNSUPPORTED_RECHECK_MS)
                backoffMs = PRESENCE_RETRY_MIN_MS
            } else {
                waitInterruptibly(backoffMs)
                backoffMs = (backoffMs * 2).coerceAtMost(PRESENCE_RETRY_MAX_MS)
            }
        }
    }

    private enum class ConnectResult { Served, Unsupported, Failed }

    private fun connectAndServe(ep: RelayEndpoint): ConnectResult {
        val sock = Socket()
        return try {
            val resolved = InetAddress.getByName(ep.host)
            val target = InetSocketAddress(relayTargetAddress(resolved, ep.fallbackIpv4), ep.port)
            sock.tcpNoDelay = true
            sock.keepAlive = true
            sock.soTimeout = PRESENCE_HANDSHAKE_TIMEOUT_MS
            sock.connect(target, PRESENCE_CONNECT_TIMEOUT_MS)
            val out = sock.getOutputStream()
            val input = sock.getInputStream()
            out.write(PRESENCE_MAGIC)
            out.flush()

            val ack = ByteArray(PRESENCE_ACK.size)
            var got = 0
            while (got < ack.size) {
                val n = input.read(ack, got, ack.size - got)
                if (n < 0) return ConnectResult.Unsupported
                got += n
            }
            if (!ack.contentEquals(PRESENCE_ACK)) return ConnectResult.Unsupported

            sock.soTimeout = 0
            val initialIds: Set<String>
            synchronized(lock) {
                if (closed || watchedIds.isEmpty() || reconnectRequested) return ConnectResult.Served
                activeSocket = sock
                activeOut = out
                initialIds = watchedIds
            }
            setAvailability(true)
            Log.i(PRESENCE_TAG, "presence channel active on ${ep.id} watching ${initialIds.size} peer(s)")
            val initialFrame = encodePresenceSetFrame(initialIds)
            synchronized(out) {
                out.write(initialFrame)
                out.flush()
            }

            while (!closed) {
                val frame = readPresenceFrame(input) ?: break
                if (frame is PresenceFrame.PeerOnline) {
                    val stillWatched = synchronized(lock) { frame.rendezvousId in watchedIds }
                    if (stillWatched && wakeCooldown.shouldWake(frame.rendezvousId, SystemClock.elapsedRealtime())) {
                        Log.i(PRESENCE_TAG, "relay ${ep.id} woke offline peer ${frame.rendezvousId.take(8)}")
                        onPeerOnline(frame.rendezvousId)
                    }
                }
            }
            ConnectResult.Served
        } catch (err: Throwable) {
            if (!closed) {
                Log.d(PRESENCE_TAG, "presence channel on ${ep.id} ended: ${err.message}")
            }
            if (err is EOFException) ConnectResult.Unsupported else ConnectResult.Failed
        } finally {
            synchronized(lock) {
                if (activeSocket === sock) {
                    activeSocket = null
                    activeOut = null
                }
            }
            runCatching { sock.close() }
        }
    }

    private fun setAvailability(available: Boolean) {
        val changed: Boolean
        synchronized(lock) {
            changed = isAvailable != available
            isAvailable = available
        }
        if (changed) onAvailabilityChanged(available)
    }

    private fun waitInterruptibly(ms: Long) {
        synchronized(lock) {
            if (closed || watchedIds.isEmpty() || reconnectRequested) return
            runCatching { lock.wait(ms) }
        }
    }
}
