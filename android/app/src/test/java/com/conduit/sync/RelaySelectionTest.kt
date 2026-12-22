package com.conduit.sync

import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RelaySelectionTest {
    @Test
    fun relayWaiterHasNoUserspaceReadDeadlineUntilNoiseIsUp() {
        assertEquals(150_000, initialReadDeadlineMs(null))
        assertEquals(0, initialReadDeadlineMs("paired-desktop", initiator = false))
        assertEquals(45_000, initialReadDeadlineMs("paired-desktop", initiator = true))
    }

    private val tyo = RelayEndpoint("tyo", "tyo.example", 41113, "192.0.2.1")
    private val wa = RelayEndpoint("wa", "wa.example", 41113, "192.0.2.2")
    private val us = RelayEndpoint("us", "us.example", 41113, "192.0.2.3")

    @Test
    fun relayCatalogParserIsStrictAndKeepsFallbackOptional() {
        assertTrue(RelayCatalog.defaults.isEmpty())
        assertEquals(
            RelayEndpoint("wa", "wa.example", 41113, "192.0.2.2"),
            RelayCatalog.parse("wa|wa.example|41113|192.0.2.2"),
        )
        assertEquals(
            RelayEndpoint("us", "us.example", 41113, null),
            RelayCatalog.parse("us|us.example|41113"),
        )
        assertEquals(null, RelayCatalog.parse("bad|host|0"))
        assertEquals(null, RelayCatalog.parse("# comment"))
    }

    @Test
    fun customRelayInventoryIsPreservedWithoutLegacyOverride() {
        assertTrue(
            !RelayCatalog.isLegacyDefault(
                listOf(
                    RelayEndpoint("wa", "wa.example", 41113),
                    RelayEndpoint("us", "us.example", 41113),
                    RelayEndpoint("tyo", "tyo.example", 41113),
                ),
            ),
        )
        assertTrue(
            !RelayCatalog.isLegacyDefault(
                listOf(RelayEndpoint("wa", "custom.example", 41113)),
            ),
        )
    }

    @Test
    fun selectorIsStickyButCoolsDownRepeatedDialFailuresWithoutAnyProbe() {
        val dir = Files.createTempDirectory("conduit-relay-quality").toFile()
        val store = RelayQualityStore(dir)
        val endpoints = listOf(tyo, wa, us)
        val now = 1_000_000L

        // With no observations, operator order is the deterministic tie-breaker.
        assertEquals(endpoints, store.candidates("vpn-cellular", endpoints, now))

        // A real successful session makes TYO sticky.
        store.connected("vpn-cellular", tyo, now)
        assertEquals(tyo, store.candidates("vpn-cellular", endpoints, now + 1).first())

        // Two real dial failures cool it down; there is no active retry/probe method in this store.
        store.dialFailed("vpn-cellular", tyo, now + 2)
        store.dialFailed("vpn-cellular", tyo, now + 3)
        val duringCooldown = store.candidates("vpn-cellular", endpoints, now + 4)
        assertTrue(tyo !in duringCooldown)
        assertEquals(wa, duringCooldown.first())

        // The outcome is persisted across process recreation.
        val reloaded = RelayQualityStore(dir)
        assertEquals(2, reloaded.snapshot("vpn-cellular", tyo).failureStreak)
        assertTrue(tyo !in reloaded.candidates("vpn-cellular", endpoints, now + 5))
    }

    @Test
    fun qualityHistoryIsSeparatedByNetworkClassAndLearnsOnlyFromRealPayloads() {
        val dir = Files.createTempDirectory("conduit-relay-context").toFile()
        val store = RelayQualityStore(dir)
        val now = 2_000_000L

        store.connected("wifi", wa, now)
        store.goodput("wifi", wa, bytes = 4L * 1024 * 1024, elapsedMs = 1_000)

        assertTrue(store.snapshot("wifi", wa).goodputBps > 4_000_000.0)
        assertEquals(0.0, store.snapshot("cellular", wa).goodputBps, 0.0)
        assertEquals(wa, store.candidates("wifi", listOf(tyo, wa), now + 1).first())
        assertEquals(tyo, store.candidates("cellular", listOf(tyo, wa), now + 1).first())
    }
    @Test
    fun realSessionUpTimeBreaksOtherwiseEqualRelayTiesAndPersists() {
        val dir = Files.createTempDirectory("conduit-relay-session-up").toFile()
        val store = RelayQualityStore(dir)
        val now = 3_000_000L

        store.connected("cellular", tyo, now, observedSessionUpMs = 900)
        store.connected("cellular", wa, now, observedSessionUpMs = 300)

        assertEquals(wa, store.candidates("cellular", listOf(tyo, wa), now + 1).first())
        val reloaded = RelayQualityStore(dir)
        assertEquals(300.0, reloaded.snapshot("cellular", wa).sessionUpMs, 0.01)
    }

    @Test
    fun hostPortParsingDeduplicationAndPersistenceRoundTrip() {
        assertEquals(RelayEndpoint("us", "conduit-us.example.com", 41113, null), RelayCatalog.parseHostPort("conduit-us.example.com:41113"))
        assertEquals(RelayEndpoint("tokyo", "relay-tokyo.example.com", 41113, null), RelayCatalog.parseHostPort("tcp://relay-tokyo.example.com:41113"))
        assertEquals(RelayEndpoint("2001-db8-1", "2001:db8::1", 41113, null), RelayCatalog.parseHostPort("[2001:db8::1]:41113"))
        assertEquals(null, RelayCatalog.parseHostPort("no-port.example.com"))
        assertEquals(null, RelayCatalog.parseHostPort("bad.example.com:70000"))

        val existing = listOf(RelayEndpoint("wa", "conduit-wa.example.com", 41113, "192.0.2.2"))
        val parsed = RelayCatalog.parseTextList(
            """
            # synced relays
            conduit-us.example.com:41113; conduit-wa.example.com:41113
            conduit-us.example.com:41113
            conduit-us.backup.example:41113
            """.trimIndent(),
            existing = existing,
        )
        assertEquals(3, parsed.size)
        assertEquals(RelayEndpoint("us", "conduit-us.example.com", 41113, null), parsed[0])
        assertEquals(RelayEndpoint("wa", "conduit-wa.example.com", 41113, "192.0.2.2"), parsed[1])
        assertEquals("us-2", parsed[2].id)
        assertEquals("conduit-us.backup.example", parsed[2].host)

        val dir = Files.createTempDirectory("conduit-relay-catalog").toFile()
        RelayCatalog.save(dir, parsed)
        assertEquals(parsed, RelayCatalog.load(dir))
        assertEquals(
            "conduit-us.example.com:41113\nconduit-wa.example.com:41113\nconduit-us.backup.example:41113",
            RelayCatalog.formatForEdit(parsed),
        )
        RelayCatalog.save(dir, emptyList())
        assertTrue(RelayCatalog.load(dir).isEmpty())
    }
}
