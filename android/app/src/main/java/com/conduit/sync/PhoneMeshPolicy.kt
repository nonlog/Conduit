package com.conduit.sync

import java.net.Inet4Address
import java.net.InetAddress
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64

internal object PhoneMeshPolicy {
    const val PHONE_LAN_PORT = 41114
    private const val P2P_DOMAIN = "conduit-p2p-v1:"
    private const val TEXT_WINDOW_MS = 30_000L
    internal const val IMAGE_WINDOW_MS = 300_000L
    const val MAX_CLIP_HOPS = 2
    private val rng = SecureRandom()
    private val HEX = "0123456789abcdef".toCharArray()

    fun isPhoneInitiator(localId: String, peerId: String): Boolean {
        require(localId.isNotEmpty() && peerId.isNotEmpty() && localId != peerId)
        return localId > peerId
    }

    fun phonePairRendezvous(idA: String, idB: String): String {
        require(idA.length == ID_LEN && idB.length == ID_LEN && idA != idB)
        val lo = if (idA < idB) idA else idB
        val hi = if (idA < idB) idB else idA
        val digest = MessageDigest.getInstance("SHA-256")
            .digest((P2P_DOMAIN + lo + ":" + hi).toByteArray(Charsets.UTF_8))
        return Base64.getUrlEncoder().withoutPadding().encodeToString(digest)
    }

    fun generatePairingCode(): String =
        rng.nextInt(1000000).toString().padStart(PairingCode.LENGTH, '0')

    fun qrPayload(code: String): String = "conduit" + "://pair?code=" + PairingCode.normalize(code)

    fun shouldAutoEnrollPhone(
        peerId: String,
        localId: String,
        existingIds: Set<String>,
        forgottenIds: Set<String>,
        maxPeers: Int,
    ): Boolean = peerId.length == ID_LEN && peerId != localId &&
        peerId !in existingIds && peerId !in forgottenIds && existingIds.size < maxPeers

    // Phones send local copies directly to all connected peers, and desktops already hub-relay
    // between their connected phones. Allowing phone-origin -> desktop or desktop-origin -> phone
    // relaying on phones creates a 3-node cycle (PC -> Phone A -> Phone B -> PC), so phones only
    // bridge desktop-to-desktop (PC1 -> Phone -> PC2).
    fun shouldRelayClip(
        originIsPhone: Boolean,
        targetIsPhone: Boolean,
        originId: String = "",
        targetId: String = "",
        hops: Int = 0,
        maxHops: Int = MAX_CLIP_HOPS,
    ): Boolean = !originIsPhone && !targetIsPhone &&
        hops < maxHops &&
        (originId.isEmpty() || targetId != originId)

    /**
     * Resolves origin device id and hop count for an incoming clipboard frame.
     * Legacy peers omit `originId`, so treat the direct sender as origin at hop=1.
     */
    fun resolveClipOrigin(originId: String, hops: Int, remoteId: String?): Pair<String, Int> =
        if (originId.isEmpty()) (remoteId.orEmpty() to 1) else (originId to hops)

    fun shouldSuppressIncomingText(
        normalised: String,
        lastRemoteText: String,
        lastRemoteAtMs: Long,
        lastLocalText: String,
        lastLocalAtMs: Long,
        nowMs: Long,
        windowMs: Long = TEXT_WINDOW_MS,
    ): Boolean = normalised.isEmpty() ||
        (normalised == lastRemoteText && (nowMs - lastRemoteAtMs) in 0L..windowMs) ||
        (normalised == lastLocalText && (nowMs - lastLocalAtMs) in 0L..windowMs)

    fun imageDigestHex(bytes: ByteArray): String {
        if (bytes.isEmpty()) return ""
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        val out = StringBuilder(digest.size * 2)
        for (b in digest) {
            val v = b.toInt() and 0xff
            out.append(HEX[v ushr 4]).append(HEX[v and 0x0f])
        }
        return out.toString()
    }

    fun shouldSuppressRecentImage(
        hash: String,
        lastRemoteHash: String,
        lastRemoteAtMs: Long,
        lastLocalHash: String,
        lastLocalAtMs: Long,
        nowMs: Long,
        windowMs: Long = IMAGE_WINDOW_MS,
    ): Boolean = hash.isNotEmpty() && (
        (hash == lastRemoteHash && (nowMs - lastRemoteAtMs) in 0L..windowMs) ||
            (hash == lastLocalHash && (nowMs - lastLocalAtMs) in 0L..windowMs)
        )

    // Bounded multi-entry text cache so concurrent multi-peer relays never duplicate history.
    class RecentTextCache(
        private val capacity: Int = 64,
        private val windowMs: Long = TEXT_WINDOW_MS,
    ) {
        private val entries = LinkedHashMap<String, Long>()

        @Synchronized
        fun recordIfFresh(text: String, nowMs: Long): Boolean {
            if (text.isEmpty()) return false
            prune(nowMs)
            val at = entries[text]
            if (at != null && (nowMs - at) in 0L..windowMs) return false
            entries.remove(text)
            entries[text] = nowMs
            while (entries.size > capacity) {
                val first = entries.keys.iterator().next()
                entries.remove(first)
            }
            return true
        }

        @Synchronized
        fun record(text: String, nowMs: Long) {
            if (text.isEmpty()) return
            prune(nowMs)
            entries.remove(text)
            entries[text] = nowMs
            while (entries.size > capacity) {
                val first = entries.keys.iterator().next()
                entries.remove(first)
            }
        }

        private fun prune(nowMs: Long) {
            val it = entries.entries.iterator()
            while (it.hasNext()) {
                val delta = nowMs - it.next().value
                if (delta !in 0L..windowMs) it.remove()
            }
        }
    }

    // Bounded multi-entry image hash cache so alternating/re-encoded images never loop.
    class RecentImageCache(
        private val capacity: Int = 64,
        private val windowMs: Long = IMAGE_WINDOW_MS,
    ) {
        private val entries = LinkedHashMap<String, Long>()

        @Synchronized
        fun seenRecently(hash: String, nowMs: Long): Boolean {
            if (hash.isEmpty()) return false
            prune(nowMs)
            val at = entries[hash] ?: return false
            return (nowMs - at) in 0L..windowMs
        }

        @Synchronized
        fun record(hash: String, nowMs: Long) {
            if (hash.isEmpty()) return
            prune(nowMs)
            entries.remove(hash)
            entries[hash] = nowMs
            while (entries.size > capacity) {
                val first = entries.keys.iterator().next()
                entries.remove(first)
            }
        }

        @Synchronized
        fun recordIfFresh(hash: String, nowMs: Long): Boolean {
            if (hash.isEmpty()) return false
            if (seenRecently(hash, nowMs)) return false
            record(hash, nowMs)
            return true
        }

        private fun prune(nowMs: Long) {
            val it = entries.entries.iterator()
            while (it.hasNext()) {
                val delta = nowMs - it.next().value
                if (delta !in 0L..windowMs) it.remove()
            }
        }
    }

    fun formatLanHints(addresses: List<InetAddress>, port: Int): String {
        if (port !in 1..65535) return ""
        val lan = LinkedHashSet<String>()
        val tailscale = LinkedHashSet<String>()
        for (addr in addresses) {
            val v4 = addr as? Inet4Address ?: continue
            if (v4.isAnyLocalAddress || v4.isLoopbackAddress || v4.isMulticastAddress) continue
            val b = v4.address
            val b0 = b[0].toInt() and 0xff
            val b1 = b[1].toInt() and 0xff
            if ((b0 == 198 && (b1 == 18 || b1 == 19)) || (b0 == 169 && b1 == 254)) continue
            val host = v4.hostAddress ?: continue
            val entry = host + ":" + port
            if (LanDiscoveryPolicy.isTailscaleIpv4(v4)) tailscale.add(entry)
            else if (v4.isSiteLocalAddress) lan.add(entry)
        }
        return (lan + tailscale).take(8).joinToString(",")
    }
}
