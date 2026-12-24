package com.conduit.sync

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.net.InetSocketAddress
import java.net.SocketException

class RelayPresenceClientTest {
    private val idA = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
    private val idB = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"

    @Test fun encodePresenceSetFrameFiltersInvalidAndDeduplicates() {
        val frame = encodePresenceSetFrame(listOf(idA, "short", idA, "invalid!char" + "a".repeat(31), idB))
        assertEquals('S'.code.toByte(), frame[0])
        assertEquals(2.toByte(), frame[1])
        assertEquals(2 + 2 * PRESENCE_ID_LEN, frame.size)
        assertArrayEquals(idA.toByteArray(Charsets.US_ASCII), frame.copyOfRange(2, 2 + PRESENCE_ID_LEN))
        assertArrayEquals(
            idB.toByteArray(Charsets.US_ASCII),
            frame.copyOfRange(2 + PRESENCE_ID_LEN, 2 + 2 * PRESENCE_ID_LEN),
        )
    }

    @Test fun readPresenceFrameDecodesPeerOnlinePongAndEof() {
        val bytes = byteArrayOf('p'.code.toByte(), '+'.code.toByte()) + idB.toByteArray(Charsets.US_ASCII)
        val input = ByteArrayInputStream(bytes)
        assertEquals(PresenceFrame.Pong, readPresenceFrame(input))
        assertEquals(PresenceFrame.PeerOnline(idB), readPresenceFrame(input))
        assertNull(readPresenceFrame(input))
    }

    @Test fun presenceWakeCooldownThrottlesRapidRewakes() {
        val cooldown = PresenceWakeCooldown(cooldownMs = 15_000L)
        assertTrue(cooldown.shouldWake(idA, 1_000L))
        assertFalse(cooldown.shouldWake(idA, 5_000L))
        assertTrue(cooldown.shouldWake(idB, 5_000L))
        assertTrue(cooldown.shouldWake(idA, 16_000L))
        cooldown.reset(idA)
        assertTrue(cooldown.shouldWake(idA, 16_500L))
    }

    @Test fun probeDirectTcpReachableRetriesSystemRouteOnVpnEpermOnly() {
        val lan = InetSocketAddress("192.168.31.127", 41112)
        val attempts = mutableListOf<Boolean>()
        val ok = probeDirectTcpReachableWith(lan, hasNetwork = true) { useNetwork ->
            attempts.add(useNetwork)
            if (useNetwork) {
                throw SocketException("Binding socket to network 112 failed: EPERM (Operation not permitted)")
            }
        }
        assertTrue(ok)
        assertEquals(listOf(true, false), attempts)

        val nonEpermAttempts = mutableListOf<Boolean>()
        val failed = probeDirectTcpReachableWith(lan, hasNetwork = true) { useNetwork ->
            nonEpermAttempts.add(useNetwork)
            throw SocketException("ECONNREFUSED")
        }
        assertFalse(failed)
        assertEquals(listOf(true), nonEpermAttempts)
    }

    @Test fun phonePeerListenerExcludesCellularAndTunnelInterfaces() {
        assertTrue(isLanCandidateInterface("wlan0"))
        assertTrue(isLanCandidateInterface("eth0"))
        assertTrue(isLanCandidateInterface("ap0"))
        assertTrue(isLanCandidateInterface("rndis0"))
        assertFalse(isLanCandidateInterface("rmnet_data3"))
        assertFalse(isLanCandidateInterface("ccmni0"))
        assertFalse(isLanCandidateInterface("tun0"))
        assertFalse(isLanCandidateInterface("vgate0"))
        assertFalse(isLanCandidateInterface("dummy0"))
    }
}
