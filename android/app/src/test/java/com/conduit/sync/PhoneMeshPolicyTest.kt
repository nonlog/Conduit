package com.conduit.sync

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress

class PhoneMeshPolicyTest {
    private val phoneA = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
    private val phoneB = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"

    @Test
    fun initiatorRoleIsAntisymmetric() {
        assertNotEquals(
            PhoneMeshPolicy.isPhoneInitiator(phoneA, phoneB),
            PhoneMeshPolicy.isPhoneInitiator(phoneB, phoneA),
        )
        assertTrue(PhoneMeshPolicy.isPhoneInitiator(phoneB, phoneA))
        assertFalse(PhoneMeshPolicy.isPhoneInitiator(phoneA, phoneB))
    }

    @Test
    fun pairRendezvousIsSymmetricAndValidBase64Url() {
        val ab = PhoneMeshPolicy.phonePairRendezvous(phoneA, phoneB)
        val ba = PhoneMeshPolicy.phonePairRendezvous(phoneB, phoneA)
        assertEquals(ID_LEN, ab.length)
        assertEquals(ab, ba)
        assertNotEquals(phoneA, ab)
        assertNotEquals(phoneB, ab)
    }

    @Test
    fun relayPreambleEncodesInitiatorAndResponderRoles() {
        val rendezvous = PhoneMeshPolicy.phonePairRendezvous(phoneA, phoneB)
        val init = relayPreamble(rendezvous, initiator = true)
        val resp = relayPreamble(rendezvous, initiator = false)
        assertEquals(48, init.size)
        assertEquals(48, resp.size)
        assertEquals('>'.code.toByte(), init[4])
        assertEquals('<'.code.toByte(), resp[4])
        assertArrayEquals(init.copyOfRange(5, 48), resp.copyOfRange(5, 48))
    }

    @Test
    fun autoEnrollRespectsLocalExistingForgottenAndMaxPeers() {
        assertTrue(
            PhoneMeshPolicy.shouldAutoEnrollPhone(
                peerId = phoneB,
                localId = phoneA,
                existingIds = emptySet(),
                forgottenIds = emptySet(),
                maxPeers = 8,
            ),
        )
        assertFalse(
            PhoneMeshPolicy.shouldAutoEnrollPhone(
                peerId = phoneA,
                localId = phoneA,
                existingIds = emptySet(),
                forgottenIds = emptySet(),
                maxPeers = 8,
            ),
        )
        assertFalse(
            PhoneMeshPolicy.shouldAutoEnrollPhone(
                peerId = phoneB,
                localId = phoneA,
                existingIds = setOf(phoneB),
                forgottenIds = emptySet(),
                maxPeers = 8,
            ),
        )
        assertFalse(
            PhoneMeshPolicy.shouldAutoEnrollPhone(
                peerId = phoneB,
                localId = phoneA,
                existingIds = emptySet(),
                forgottenIds = setOf(phoneB),
                maxPeers = 8,
            ),
        )
        assertFalse(
            PhoneMeshPolicy.shouldAutoEnrollPhone(
                peerId = phoneB,
                localId = phoneA,
                existingIds = (1..8).map { "X".repeat(42) + it }.toSet(),
                forgottenIds = emptySet(),
                maxPeers = 8,
            ),
        )
    }

    @Test
    fun relayMatrixPreventsThreeAndFourNodeClipboardCycles() {
        assertTrue(PhoneMeshPolicy.shouldRelayClip(originIsPhone = false, targetIsPhone = false))
        assertFalse(PhoneMeshPolicy.shouldRelayClip(originIsPhone = false, targetIsPhone = true))
        assertFalse(PhoneMeshPolicy.shouldRelayClip(originIsPhone = true, targetIsPhone = false))
        assertFalse(PhoneMeshPolicy.shouldRelayClip(originIsPhone = true, targetIsPhone = true))
        // Never bounce back to the originating desktop or exceed max hops.
        assertFalse(
            PhoneMeshPolicy.shouldRelayClip(
                originIsPhone = false,
                targetIsPhone = false,
                originId = "pc-log",
                targetId = "pc-log",
                hops = 0,
            ),
        )
        assertFalse(
            PhoneMeshPolicy.shouldRelayClip(
                originIsPhone = false,
                targetIsPhone = false,
                originId = "pc-log",
                targetId = "pc-www",
                hops = PhoneMeshPolicy.MAX_CLIP_HOPS,
            ),
        )
        assertTrue(
            PhoneMeshPolicy.shouldRelayClip(
                originIsPhone = false,
                targetIsPhone = false,
                originId = "pc-log",
                targetId = "pc-www",
                hops = 1,
            ),
        )
        assertEquals("pc-log" to 1, PhoneMeshPolicy.resolveClipOrigin("", 0, "pc-log"))
        assertEquals("origin-pc" to 2, PhoneMeshPolicy.resolveClipOrigin("origin-pc", 2, "phone-a"))
    }

    @Test
    fun textAndImageDedupSuppressBothRemoteAndLocalEchoesWithinWindow() {
        assertTrue(
            PhoneMeshPolicy.shouldSuppressIncomingText(
                normalised = "hello",
                lastRemoteText = "",
                lastRemoteAtMs = 0L,
                lastLocalText = "hello",
                lastLocalAtMs = 1_000L,
                nowMs = 3_500L,
            ),
        )
        assertFalse(
            PhoneMeshPolicy.shouldSuppressIncomingText(
                normalised = "hello",
                lastRemoteText = "",
                lastRemoteAtMs = 0L,
                lastLocalText = "hello",
                lastLocalAtMs = 1_000L,
                nowMs = 32_000L,
            ),
        )
        val bytes = byteArrayOf(1, 2, 3, 4)
        val digest = PhoneMeshPolicy.imageDigestHex(bytes)
        assertEquals(64, digest.length)
        assertTrue(
            PhoneMeshPolicy.shouldSuppressRecentImage(
                hash = digest,
                lastRemoteHash = "",
                lastRemoteAtMs = 0L,
                lastLocalHash = digest,
                lastLocalAtMs = 10_000L,
                nowMs = 14_000L,
            ),
        )
        assertFalse(
            PhoneMeshPolicy.shouldSuppressRecentImage(
                hash = digest,
                lastRemoteHash = "",
                lastRemoteAtMs = 0L,
                lastLocalHash = digest,
                lastLocalAtMs = 10_000L,
                nowMs = 315_000L,
            ),
        )
        val cache = PhoneMeshPolicy.RecentImageCache(capacity = 4, windowMs = 30_000L)
        val transcoded = PhoneMeshPolicy.imageDigestHex(byteArrayOf(5, 6, 7, 8))
        assertTrue(cache.recordIfFresh(digest, 1_000L))
        assertTrue(cache.recordIfFresh(transcoded, 2_000L))
        assertTrue(cache.seenRecently(digest, 15_000L))
        assertFalse(cache.recordIfFresh(transcoded, 20_000L))
        assertTrue(cache.recordIfFresh(digest, 35_000L))
        val textCache = PhoneMeshPolicy.RecentTextCache(capacity = 4, windowMs = 3_000L)
        assertTrue(textCache.recordIfFresh("hello", 1_000L))
        assertFalse(textCache.recordIfFresh("hello", 1_005L))
        assertTrue(textCache.recordIfFresh("other", 1_010L))
        assertFalse(textCache.recordIfFresh("hello", 2_500L))
        assertTrue(textCache.recordIfFresh("hello", 4_500L))
    }

    @Test
    fun formatLanHintsOrdersLanBeforeTailscaleAndDropsFakeVpn() {
        val addrs = listOf(
            InetAddress.getByName("127.0.0.1"),
            InetAddress.getByName("198.18.0.2"),
            InetAddress.getByName("169.254.1.9"),
            InetAddress.getByName("100.92.245.69"),
            InetAddress.getByName("192.168.1.50"),
        )
        assertEquals(
            "192.168.1.50:41114,100.92.245.69:41114",
            PhoneMeshPolicy.formatLanHints(addrs, PhoneMeshPolicy.PHONE_LAN_PORT),
        )
    }

    @Test
    fun qrPayloadRoundTripsWithPairingCode() {
        val code = PhoneMeshPolicy.generatePairingCode()
        assertTrue(PairingCode.isValid(code))
        assertEquals(code, PairingCode.fromQrPayload(PhoneMeshPolicy.qrPayload(code)))
    }
}
