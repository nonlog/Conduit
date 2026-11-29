package com.conduit.sync

import com.conduit.sync.proto.NotifActionDesc
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.util.Base64

class Phase1NotificationsTest {
    @get:Rule
    val tmp = TemporaryFolder()

    private fun snap(
        title: String = "Obtainium",
        body: String = "Downloading",
        progress: Int = 0,
        max: Int = 0,
        indeterminate: Boolean = false,
        liveUpdate: Boolean = false,
        progressCategory: Boolean = false,
        actions: List<NotifActionDesc> = emptyList(),
        lastSentElapsedMs: Long = 0L,
    ) = NotificationSnapshot(
        postTime = 1_000L,
        title = title,
        body = body,
        messages = emptyList(),
        actions = actions,
        progress = progress,
        progressMax = max,
        progressIndeterminate = indeterminate,
        isLiveUpdate = liveUpdate,
        progressStatus = "",
        isProgressCategory = progressCategory,
        lastSentElapsedMs = lastSentElapsedMs,
    )

    @Test
    fun obtainiumProgressCoalescesThrottlesAndFinishesImmediately() {
        val first = snap(body = "10%", progress = 10, max = 100, lastSentElapsedMs = 1_000L)
        assertEquals(
            DeliveryPlan.SEND_NEW_SILENT,
            decideNotificationDelivery(null, first, onlyAlertOnce = true, nowElapsedMs = 1_000L),
        )

        // Rapid 20% tick 300ms later is throttled without creating any timer.
        val fastTick = snap(body = "20%", progress = 20, max = 100, lastSentElapsedMs = 1_300L)
        assertEquals(
            DeliveryPlan.THROTTLED_PROGRESS,
            decideNotificationDelivery(first, fastTick, onlyAlertOnce = true, nowElapsedMs = 1_300L),
        )

        // Tick after throttle interval updates in place via NOTIF_UPDATE.
        val nextTick = snap(body = "50%", progress = 50, max = 100, lastSentElapsedMs = 2_600L)
        assertEquals(
            DeliveryPlan.SEND_UPDATE,
            decideNotificationDelivery(first, nextTick, onlyAlertOnce = true, nowElapsedMs = 2_600L),
        )

        // Completion (100/100) bypasses throttle immediately.
        val done = snap(body = "100%", progress = 100, max = 100, lastSentElapsedMs = 2_700L)
        assertEquals(
            DeliveryPlan.SEND_UPDATE,
            decideNotificationDelivery(nextTick, done, onlyAlertOnce = true, nowElapsedMs = 2_700L),
        )
    }

    @Test
    fun onlyAlertOnceWithoutProgressExtrasUpdatesInPlace() {
        val first = snap(title = "Downloading app", body = "12 MB / 50 MB", lastSentElapsedMs = 1_000L)
        val second = snap(title = "Downloading app", body = "24 MB / 50 MB", lastSentElapsedMs = 1_200L)
        assertEquals(
            DeliveryPlan.SEND_UPDATE,
            decideNotificationDelivery(first, second, onlyAlertOnce = true, nowElapsedMs = 1_200L),
        )
    }

    @Test
    fun liveUpdatesAlertOnceThenUpdateInPlace() {
        val first = snap(title = "Ride arriving", body = "3 min away", progress = 40, max = 100, liveUpdate = true, lastSentElapsedMs = 5_000L)
        assertEquals(
            DeliveryPlan.SEND_NEW,
            decideNotificationDelivery(null, first, onlyAlertOnce = false, nowElapsedMs = 5_000L),
        )
        val second = snap(title = "Ride arriving", body = "2 min away", progress = 65, max = 100, liveUpdate = true, lastSentElapsedMs = 7_000L)
        assertEquals(
            DeliveryPlan.SEND_UPDATE,
            decideNotificationDelivery(first, second, onlyAlertOnce = false, nowElapsedMs = 7_000L),
        )
    }

    @Test
    fun chatRepostWithoutOnlyAlertOnceStillSendsNew() {
        val first = snap(title = "Alice", body = "hello", lastSentElapsedMs = 1_000L)
        val second = snap(title = "Alice", body = "world", lastSentElapsedMs = 1_100L)
        assertEquals(
            DeliveryPlan.SEND_NEW,
            decideNotificationDelivery(first, second, onlyAlertOnce = false, nowElapsedMs = 1_100L),
        )
    }

    @Test
    fun pairedDesktopsFeatureFlagsAreBackwardCompatibleAndPersist() {
        val dir = tmp.newFolder("peers")
        val id = "a".repeat(ID_LEN)
        val encoded = Base64.getUrlEncoder().withoutPadding().encodeToString("LOG".toByteArray())
        // Legacy 3-column row defaults all feature switches to true.
        File(dir, "paired-desktops.tsv").writeText("$id\t$encoded\t1\n")
        val loaded = PairedDesktops.list(dir).single()
        assertTrue(loaded.notificationsEnabled)
        assertTrue(loaded.clipboardEnabled)
        assertTrue(loaded.capturesEnabled)

        PairedDesktops.setFeatures(dir, id, notifications = false, captures = false)
        val updated = PairedDesktops.list(dir).single()
        assertFalse(updated.notificationsEnabled)
        assertTrue(updated.clipboardEnabled)
        assertFalse(updated.capturesEnabled)
    }

    @Test
    fun settingsMutedNotificationAppsPersistAndValidate() {
        val dir = tmp.newFolder("settings")
        Settings.loadFromDirForTest(dir)
        Settings.setNotificationAppMuted("dev.imranr.obtainium", true)
        Settings.setNotificationAppMuted("bad package name!", true)
        assertTrue(Settings.isNotificationAppMuted("dev.imranr.obtainium"))
        assertFalse(Settings.isNotificationAppMuted("bad package name!"))
        Settings.loadFromDirForTest(dir)
        assertTrue(Settings.isNotificationAppMuted("dev.imranr.obtainium"))
        Settings.setNotificationAppMuted("dev.imranr.obtainium", false)
        assertFalse(Settings.isNotificationAppMuted("dev.imranr.obtainium"))
    }

    @Test
    fun desktopAlertsValidatesUrlsAndStableIds() {
        assertNotNull(DesktopAlerts.safeWebUrl("https://github.com/nonlog/Conduit"))
        assertNull(DesktopAlerts.safeWebUrl("file:///etc/passwd"))
        assertNull(DesktopAlerts.safeWebUrl("javascript:alert(1)"))
        assertEquals(
            DesktopAlerts.notificationIdFor("codex-build"),
            DesktopAlerts.notificationIdFor("codex-build"),
        )
    }
}
