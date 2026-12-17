package com.conduit.sync

import androidx.compose.ui.graphics.luminance
import com.conduit.sync.proto.CapabilityManifest
import com.conduit.sync.proto.PluginDescriptor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class Phase5CapabilitiesAndPluginsTest {
    @Test
    fun fixedColorSchemesMaintainMonotonicTonalElevationAndReadableContrast() {
        val dark = fixedDarkColorScheme()
        assertTrue(dark.surfaceContainerLowest.luminance() < dark.background.luminance())
        assertTrue(dark.background.luminance() < dark.surfaceContainerLow.luminance())
        assertTrue(dark.surfaceContainerLow.luminance() < dark.surfaceContainer.luminance())
        assertTrue(dark.surfaceContainer.luminance() < dark.surfaceContainerHigh.luminance())
        assertTrue(dark.surfaceContainerHigh.luminance() < dark.surfaceContainerHighest.luminance())
        assertTrue(
            "dark secondary text must meet WCAG AA contrast",
            (dark.onSurfaceVariant.luminance() + 0.05f) / (dark.surfaceContainerHighest.luminance() + 0.05f) >= 4.5f,
        )

        val light = fixedLightColorScheme()
        assertTrue(light.surfaceContainerLowest.luminance() > light.surfaceContainerLow.luminance())
        assertTrue(light.surfaceContainerLow.luminance() > light.surfaceContainer.luminance())
        assertTrue(light.surfaceContainer.luminance() > light.surfaceContainerHigh.luminance())
        assertTrue(light.surfaceContainerHigh.luminance() > light.surfaceContainerHighest.luminance())

        assertEquals("LAN · 192.168.1.20", cleanRouteLabel("LAN · /192.168.1.20:41112"))
        assertEquals("LAN", cleanRouteLabel("LAN"))
        assertEquals("Relay · TYO", cleanRouteLabel("Relay · TYO"))
    }

    @Test
    fun elevatedModeAndClipboardSelectionPrioritizesLsposedThenElevatedThenAccessibility() {
        assertEquals(
            ElevatedTier.Lsposed,
            ElevatedMode.selectTier(
                lsposedActive = true,
                sensitiveNotificationsAllowed = false,
                backgroundClipboardAllowed = false,
                shizukuInstalled = true,
            ),
        )
        assertEquals(
            ElevatedTier.AdbAppOps,
            ElevatedMode.selectTier(
                lsposedActive = false,
                sensitiveNotificationsAllowed = true,
                backgroundClipboardAllowed = false,
                shizukuInstalled = false,
            ),
        )
        assertEquals(
            ElevatedTier.Sui,
            ElevatedMode.selectTier(
                lsposedActive = false,
                sensitiveNotificationsAllowed = false,
                backgroundClipboardAllowed = false,
                shizukuInstalled = false,
                suiAvailable = true,
            ),
        )
        assertEquals(
            ElevatedTier.Shizuku,
            ElevatedMode.selectTier(
                lsposedActive = false,
                sensitiveNotificationsAllowed = false,
                backgroundClipboardAllowed = false,
                shizukuInstalled = true,
            ),
        )
        assertEquals(
            ClipboardSyncMode.Elevated,
            selectClipboardSyncMode(
                lsposedActive = false,
                accessibilityEnabled = false,
                elevatedAppOpGranted = true,
            ),
        )
        assertEquals(
            ClipboardSyncMode.Unavailable,
            selectClipboardSyncMode(
                lsposedActive = false,
                accessibilityEnabled = true,
                elevatedAppOpGranted = false,
                preference = "lsposed",
            ),
        )
        assertEquals(
            ClipboardSyncMode.Lsposed,
            selectClipboardSyncMode(
                lsposedActive = true,
                accessibilityEnabled = true,
                elevatedAppOpGranted = true,
                preference = "lsposed",
            ),
        )
        assertTrue(ElevatedMode.adbShellCommand("com.conduit.sync").contains("RECEIVE_SENSITIVE_NOTIFICATIONS allow"))
    }

    @Test
    fun photoAndScreenshotFiltersRejectUnzippedAlbumsAndAcceptRealCaptures() {
        val since = 1_797_060_000L
        assertTrue(
            Photos.isNewCameraPhoto(
                relativePath = "DCIM/Camera/",
                dateAddedSec = since + 5,
                dateTakenMs = (since + 4) * 1000L,
                sinceSec = since,
            ),
        )
        assertFalse(
            "Extracted archive in DCIM/MyAlbums/temp/ must be rejected",
            Photos.isNewCameraPhoto(
                relativePath = "DCIM/MyAlbums/temp/",
                dateAddedSec = since + 5,
                dateTakenMs = null,
                sinceSec = since,
            ),
        )
        assertFalse(
            "Old copied photo in DCIM/Camera/ with stale DATE_TAKEN must be rejected",
            Photos.isNewCameraPhoto(
                relativePath = "DCIM/Camera/",
                dateAddedSec = since + 5,
                dateTakenMs = (since - 3600) * 1000L,
                sinceSec = since,
            ),
        )
        assertTrue(
            Screenshots.isNewScreenshot(
                relativePath = "Pictures/Screenshots/",
                displayName = "Screenshot_2026-12-12-15-18-31.jpg",
                dateAddedSec = since + 5,
                dateTakenMs = (since + 5) * 1000L,
                sinceSec = since,
            ),
        )
        assertFalse(
            Screenshots.isNewScreenshot(
                relativePath = "DCIM/MyAlbums/temp/",
                displayName = "18_vampire.png",
                dateAddedSec = since + 5,
                dateTakenMs = null,
                sinceSec = since,
            ),
        )
        assertFalse(
            "Trashed screenshots must never trigger capture sync",
            Screenshots.isNewScreenshot(
                relativePath = "Pictures/Screenshots/",
                displayName = ".trashed-1797468594-Screenshot_2026-12-17.jpg",
                dateAddedSec = since + 5,
                dateTakenMs = (since + 5) * 1000L,
                sinceSec = since,
                isTrashed = 1,
            ),
        )
        assertFalse(
            "Trashed camera photos must never trigger capture sync",
            Photos.isNewCameraPhoto(
                relativePath = "DCIM/Camera/",
                dateAddedSec = since + 5,
                dateTakenMs = (since + 5) * 1000L,
                sinceSec = since,
                displayName = ".trashed-1797468594-IMG_20261217.jpg",
                isTrashed = 1,
            ),
        )
    }

    @Test
    fun pluginBoundaryEnforcesSameSignerHumanSummariesAndPersistsAddonPreferences() {
        val host = setOf("aa11bb22cc33")
        assertTrue(PluginBoundary.verifySameSignature(host, setOf("aa11bb22cc33")))
        assertFalse(PluginBoundary.verifySameSignature(host, setOf("dd44ee55ff66")))
        assertFalse(PluginBoundary.verifySameSignature(emptySet(), host))
        assertFalse(PluginBoundary.verifySameSignature(host, emptySet()))

        assertTrue(PluginBoundary.isValidPluginId("audio-output"))
        assertFalse(PluginBoundary.isValidPluginId("screen-mirror"))
        assertTrue(PluginBoundary.isValidPluginId("telephony-sms"))
        assertFalse(PluginBoundary.isValidPluginId("../evil"))

        for (spec in PluginBoundary.CATALOG) {
            assertFalse("summary must not leak ALPN: ${spec.summary}", spec.summary.contains("ALPN"))
            assertFalse("summary must not leak sidecar jargon: ${spec.summary}", spec.summary.contains("sidecar"))
        }

        val dir = File(System.getProperty("java.io.tmpdir"), "conduit-p5-settings-${System.nanoTime()}")
        dir.mkdirs()
        try {
            Settings.loadFromDirForTest(dir)
            Settings.setAddonEnabled("audio-output", true)
            assertTrue(Settings.isAddonEnabled("audio-output"))
            Settings.loadFromDirForTest(dir)
            assertTrue(Settings.isAddonEnabled("audio-output"))
            Settings.setAddonEnabled("audio-output", false)
            assertFalse(Settings.isAddonEnabled("audio-output"))
            Settings.clipboardModePreference = "lsposed"
            Settings.loadFromDirForTest(dir)
            assertEquals("lsposed", Settings.clipboardModePreference)
        } finally {
            dir.deleteRecursively()
        }

        val manifest =
            CapabilityManifest
                .newBuilder()
                .setPlatform("windows")
                .setElevatedMode("adb")
                .addCapabilities("clipboard.text")
                .addCapabilities("plugin.audio-output")
                .addPlugins(
                    PluginDescriptor
                        .newBuilder()
                        .setId("audio-output")
                        .setEnabled(true)
                        .build(),
                ).build()
        PeerCapabilities.update("pc-1", manifest)
        assertEquals("adb", PeerCapabilities.snapshot.elevatedMode)
        assertTrue("audio-output" in PeerCapabilities.snapshot.readyAddons)
        PeerCapabilities.reset()
    }
}
