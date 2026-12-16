package com.conduit.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SuiWorkerRecoveryPolicyTest {
    @Test
    fun backoffCapsAtSixtySeconds() {
        assertEquals(2_000L, SuiWorkerRecoveryPolicy.nextDelayMs(0))
        assertEquals(5_000L, SuiWorkerRecoveryPolicy.nextDelayMs(1))
        assertEquals(15_000L, SuiWorkerRecoveryPolicy.nextDelayMs(2))
        assertEquals(30_000L, SuiWorkerRecoveryPolicy.nextDelayMs(3))
        assertEquals(60_000L, SuiWorkerRecoveryPolicy.nextDelayMs(4))
        assertEquals(60_000L, SuiWorkerRecoveryPolicy.nextDelayMs(5))
        assertEquals(60_000L, SuiWorkerRecoveryPolicy.nextDelayMs(99))
    }

    @Test
    fun resetsBackoffOnlyAfterHealthyUptime() {
        assertFalse(SuiWorkerRecoveryPolicy.shouldResetBackoff(readyAtMs = 0L, endedAtMs = 50_000L))
        assertFalse(SuiWorkerRecoveryPolicy.shouldResetBackoff(readyAtMs = 1_000L, endedAtMs = 10_999L))
        assertTrue(SuiWorkerRecoveryPolicy.shouldResetBackoff(readyAtMs = 1_000L, endedAtMs = 11_000L))
        assertTrue(SuiWorkerRecoveryPolicy.shouldResetBackoff(readyAtMs = 10_000L, endedAtMs = 25_000L))
    }
}
