package com.conduit.sync

import androidx.compose.material3.darkColorScheme
import androidx.compose.ui.graphics.Color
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
    fun darkSurfaceContrastMeetsExpressiveThresholdsAcrossFixedAndDynamicSeeds() {
        val seeds =
            listOf(
                Color(0xFFA8C7FA) to false,
                Color(0xFFA8C7FA) to true,
                Color(0xFFFFB4AB) to true,
                Color(0xFF7DD88F) to true,
                Color(0xFFFFE082) to true,
                Color(0xFF1A1C1E) to true,
            )
        for ((primary, preserveHue) in seeds) {
            val base =
                darkColorScheme(
                    primary = primary,
                    background = Color(0xFF101218),
                    surface = Color(0xFF101218),
                    onSurfaceVariant = Color(0xFF888888),
                )
            val colors = ensureDarkSurfaceContrast(base, preserveWallpaperHue = preserveHue)
            val page = colors.background.luminance() + 0.05f
            val card = colors.surfaceContainerLow.luminance() + 0.05f
            val control = colors.surfaceContainer.luminance() + 0.05f
            val top = colors.surfaceContainerHighest.luminance() + 0.05f
            assertTrue("card/page ratio ${card / page} < 1.5 for $primary", card / page >= 1.5f)
            assertTrue("control/card ratio ${control / card} < 1.2 for $primary", control / card >= 1.2f)
            assertTrue(
                "secondary text contrast < 4.5 for $primary",
                (colors.onSurfaceVariant.luminance() + 0.05f) / top >= 4.5f,
            )
        }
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
    fun pluginBoundaryEnforcesSameSignerAndPersistsAddonPreferences() {
        val host = setOf("aa11bb22cc33")
        assertTrue(PluginBoundary.verifySameSignature(host, setOf("aa11bb22cc33")))
        assertFalse(PluginBoundary.verifySameSignature(host, setOf("dd44ee55ff66")))
        assertFalse(PluginBoundary.verifySameSignature(emptySet(), host))
        assertFalse(PluginBoundary.verifySameSignature(host, emptySet()))

        assertTrue(PluginBoundary.isValidPluginId("screen-mirror"))
        assertTrue(PluginBoundary.isValidPluginId("telephony-sms"))
        assertFalse(PluginBoundary.isValidPluginId("../evil"))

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
