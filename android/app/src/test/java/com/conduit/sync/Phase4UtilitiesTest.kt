package com.conduit.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class Phase4UtilitiesTest {
    @Test
    fun batteryReporterSuppressesNoisyDeltasAndReportsThresholds() {
        val initial = BatterySnapshot(level = 50, charging = false, plugged = "none", temperatureTenthsC = 300)
        assertTrue(BatteryReporter.shouldReport(null, initial))
        // 1-4% drift without charging change is suppressed.
        assertFalse(BatteryReporter.shouldReport(initial, initial.copy(level = 48)))
        // >= 5% drift reports.
        assertTrue(BatteryReporter.shouldReport(initial, initial.copy(level = 45)))
        // Charging state transition reports immediately.
        assertTrue(BatteryReporter.shouldReport(initial, initial.copy(charging = true, plugged = "usb")))
        // Crossing low threshold (16 -> 15) reports even with 1% delta.
        val nearLow = initial.copy(level = 16)
        assertTrue(BatteryReporter.shouldReport(nearLow, nearLow.copy(level = 15)))
        // Reaching 100% while charging reports even with 1% delta.
        val nearFull = initial.copy(level = 99, charging = true, plugged = "ac")
        assertTrue(BatteryReporter.shouldReport(nearFull, nearFull.copy(level = 100)))
    }

    @Test
    fun deviceRingerClampsDuration() {
        assertEquals(DeviceRinger.DEFAULT_DURATION_SECS, DeviceRinger.clampDuration(0))
        assertEquals(DeviceRinger.MIN_DURATION_SECS, DeviceRinger.clampDuration(1))
        assertEquals(DeviceRinger.MAX_DURATION_SECS, DeviceRinger.clampDuration(120))
        assertEquals(20, DeviceRinger.clampDuration(20))
    }

    @Test
    fun handoffLinksValidateGeoAndEnrichVideoTimestamps() {
        assertNotNull(HandoffLinks.validateUrl("geo:35.6812,139.7671?q=Tokyo%20Station"))
        assertEquals("Map: Tokyo Station", HandoffLinks.enrichTitle("geo:35.6812,139.7671?q=Tokyo%20Station", ""))
        assertNull(HandoffLinks.validateUrl("geo:0,0"))
        assertNull(HandoffLinks.validateUrl("geo:91.0,0.0"))
        assertNull(HandoffLinks.validateUrl("javascript:alert(1)"))

        val yt = "https://www.youtube.com/watch?v=abc123&t=1m35s"
        assertEquals(95, HandoffLinks.extractVideoTimestamp(yt))
        assertEquals("Demo @ 01:35", HandoffLinks.enrichTitle(yt, "Demo"))

        val bili = "https://www.bilibili.com/video/BV1xx411c7mD?t=125"
        assertEquals("Bilibili @ 02:05", HandoffLinks.enrichTitle(bili, ""))

        assertNotNull(sharedWebUrl("geo:37.4220,-122.0841?q=Googleplex"))
    }
}