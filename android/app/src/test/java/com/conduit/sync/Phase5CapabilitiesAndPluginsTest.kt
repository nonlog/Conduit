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

        assertEquals("LAN · 192.168.31.192", cleanRouteLabel("LAN · /192.168.31.192:41112"))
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
        assertTrue(ElevatedMode.adbShellCommand("com.conduit.sync").contains("RECEIVE_SENSITIVE_NOTIFICATIONS allow"))
    }

    @Test
    fun pluginBoundaryEnforcesSameSignerHumanSummariesAndPersistsAddonPreferences() {
        val host = setOf("aa11bb22cc33")
        assertTrue(PluginBoundary.verifySameSignature(host, setOf("aa11bb22cc33")))
        assertFalse(PluginBoundary.verifySameSignature(host, setOf("dd44ee55ff66")))
        assertFalse(PluginBoundary.verifySameSignature(emptySet(), host))
        assertFalse(PluginBoundary.verifySameSignature(host, emptySet()))

        assertTrue(PluginBoundary.isValidPluginId("screen-mirror"))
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
            Settings.setAddonEnabled("screen-mirror", true)
            assertTrue(Settings.isAddonEnabled("screen-mirror"))
            Settings.loadFromDirForTest(dir)
            assertTrue(Settings.isAddonEnabled("screen-mirror"))
            Settings.setAddonEnabled("screen-mirror", false)
            assertFalse(Settings.isAddonEnabled("screen-mirror"))
        } finally {
            dir.deleteRecursively()
        }

        val manifest =
            CapabilityManifest
                .newBuilder()
                .setPlatform("windows")
                .setElevatedMode("adb")
                .addCapabilities("clipboard.text")
                .addCapabilities("plugin.screen-mirror")
                .addPlugins(
                    PluginDescriptor
                        .newBuilder()
                        .setId("screen-mirror")
                        .setEnabled(true)
                        .build(),
                ).build()
        PeerCapabilities.update("pc-1", manifest)
        assertEquals("adb", PeerCapabilities.snapshot.elevatedMode)
        assertTrue("screen-mirror" in PeerCapabilities.snapshot.readyAddons)
        PeerCapabilities.reset()
    }
}
