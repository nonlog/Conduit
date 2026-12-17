package com.conduit.sync

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CaptureFeedbackTest {
    @Test fun passiveObserverWithNoNewPhotoDoesNotNotifyFailure() {
        assertFalse(shouldReportMissingCapture(emptyIsNoop = true, loadFailed = false))
    }
    @Test fun actualLoadFailureIsStillVisible() {
        assertTrue(shouldReportMissingCapture(emptyIsNoop = true, loadFailed = true))
    }
    @Test fun explicitRequestDoesNotSilentlyDiscardMissingContent() {
        assertTrue(shouldReportMissingCapture(emptyIsNoop = false, loadFailed = false))
    }
    @Test fun passiveObserverSuppressesQueueFullAndOversizeRejections() {
        assertFalse(shouldReportCaptureRejection(emptyIsNoop = true))
        assertTrue(shouldReportCaptureRejection(emptyIsNoop = false))
    }
    @Test fun mediaStoreDeleteCallbacksAreIgnored() {
        val insert = 1 shl 2
        val update = 1 shl 3
        val delete = 1 shl 4
        assertTrue(shouldIgnoreMediaStoreChange(delete, delete, insert, update))
        assertTrue(shouldIgnoreMediaStoreChange(delete or update, delete, insert, update))
        assertFalse(shouldIgnoreMediaStoreChange(insert, delete, insert, update))
        assertFalse(shouldIgnoreMediaStoreChange(update, delete, insert, update))
        assertFalse(shouldIgnoreMediaStoreChange(0, delete, insert, update))
    }
}
