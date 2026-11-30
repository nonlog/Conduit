package com.conduit.sync

import com.conduit.sync.proto.UpdateHint
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class Phase3DiagnosticsUsbUpdateTest {
    @Test
    fun semverComparisonAndReleaseUrlValidation() {
        assertEquals(Triple(0, 1, 33), UpdateChecker.parseSemver("v0.1.33"))
        assertEquals(Triple(1, 2, 0), UpdateChecker.parseSemver("1.2.0-rc1"))
        assertTrue(UpdateChecker.isNewer("0.1.32", "v0.1.33"))
        assertTrue(UpdateChecker.isNewer("0.1.32", "0.2.0"))
        assertFalse(UpdateChecker.isNewer("0.1.32", "0.1.32"))
        assertFalse(UpdateChecker.isNewer("0.1.32", "0.1.31"))
        assertFalse(UpdateChecker.isNewer("0.1.32", "not-a-version"))
        assertTrue(UpdateChecker.isValidReleaseUrl("https://github.com/nonlog/Conduit/releases/tag/v0.1.33"))
        assertFalse(UpdateChecker.isValidReleaseUrl("https://evil.example/releases/v0.1.33"))
        assertFalse(UpdateChecker.isValidReleaseUrl("https://github.com/nonlog/Conduit/releases/../other"))
    }

    @Test
    fun sha256SumsParsingAndFileVerification() {
        val abcHash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        val parsed = UpdateChecker.parseSha256Sums(abcHash + "  conduit-android.apk\n# comment\n")
        assertEquals(1, parsed.size)
        assertEquals("conduit-android.apk", parsed[0].first)
        assertEquals(abcHash, parsed[0].second)
        val tmp = File.createTempFile("conduit-sha", ".bin")
        try {
            tmp.writeBytes("abc".toByteArray())
            assertEquals(abcHash, UpdateChecker.verifyFileSha256(tmp, abcHash).getOrThrow())
            assertTrue(UpdateChecker.verifyFileSha256(tmp, "0".repeat(64)).isFailure)
        } finally {
            tmp.delete()
        }
    }

    @Test
    fun peerUpdateHintRejectsUntrustedUrlAndAcceptsNewerVersion() {
        val bad = UpdateHint.newBuilder().setVersion("9.9.9").setReleaseUrl("https://attacker.example/conduit").build()
        assertNull(UpdateChecker.validatePeerHint("0.1.32", bad))
        val good = UpdateHint.newBuilder()
            .setVersion("0.1.33")
            .setReleaseUrl("https://github.com/nonlog/Conduit/releases/tag/v0.1.33")
            .setSha256("a".repeat(64))
            .setNotes("Phase 3 release")
            .setSourcePlatform("windows")
            .build()
        val snap = UpdateChecker.validatePeerHint("0.1.32", good)
        assertNotNull(snap)
        assertTrue(snap!!.updateAvailable)
        assertEquals("peer-windows", snap.source)
        assertEquals("0.1.33", snap.latestVersion)
    }

    @Test
    fun connectionDoctorEvaluatesVpnUsbAndPermissions() {
        val checks = ConnectionDoctor.evaluate(
            LinkState.Connected,
            "USB",
            true,
            true,
            false,
            true,
            true,
            true,
            false,
            true,
            ClipboardSyncMode.Accessibility,
        )
        val byId = checks.associateBy { it.id }
        assertEquals(DoctorSeverity.Ok, byId["link"]?.severity)
        assertEquals(DoctorSeverity.Warn, byId["network"]?.severity)
        assertEquals(DoctorSeverity.Ok, byId["usb"]?.severity)
        assertEquals(DoctorSeverity.Warn, byId["battery"]?.severity)
        assertEquals(DoctorSeverity.Ok, byId["notifications"]?.severity)
    }
}