package com.conduit.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class ApkInstallerBoundaryTest {
    @Before
    fun setup() {
        PluginBoundary.clearVerifiedApksForTest()
    }

    @Test
    fun parseApkInstallPayloadValidatesRequestAndSha256() {
        val sha = "a".repeat(64)
        val parsed = PluginBoundary.parseApkInstallPayload("req-01\t${sha.uppercase()}\tapp-release.apk")
        assertNotNull(parsed)
        assertEquals("req-01", parsed!!.requestId)
        assertEquals(sha, parsed.sha256Hex)
        assertEquals("app-release.apk", parsed.filename)

        assertNull(PluginBoundary.parseApkInstallPayload("\t$sha\tapp.apk"))
        assertNull(PluginBoundary.parseApkInstallPayload("req-01\tnot-a-sha\tapp.apk"))
        assertNull(PluginBoundary.parseApkInstallPayload("req-01\t${"g".repeat(64)}\tapp.apk"))
    }

    @Test
    fun verifiedApkRegistryEnforcesDigestAndTtl() {
        val digest = ByteArray(32) { it.toByte() }
        val hex = digest.joinToString("") { "%02x".format(it) }
        val t0 = 1_700_000_000_000L
        PluginBoundary.recordVerifiedApk("demo.apk", null, digest, 1024L, nowMs = t0)

        val found = PluginBoundary.lookupVerifiedApk(hex, nowMs = t0 + 60_000L)
        assertNotNull(found)
        assertEquals("demo.apk", found!!.name)
        assertEquals(1024L, found.sizeBytes)

        // Expired after 30 minutes
        assertNull(PluginBoundary.lookupVerifiedApk(hex, nowMs = t0 + 31L * 60L * 1000L))
    }

    @Test
    fun coreCapabilitiesAdvertiseApkInstaller() {
        assertTrue("plugin.apk-installer" in PluginBoundary.CORE_CAPABILITIES)
    }
}
