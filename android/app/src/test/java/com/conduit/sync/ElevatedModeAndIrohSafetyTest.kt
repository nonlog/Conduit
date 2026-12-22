package com.conduit.sync

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ElevatedModeAndIrohSafetyTest {
    @Test
    fun suiGrantButtonShowsWhenUserExplicitlyChoosesElevatedEvenIfLsposedIsActive() {
        assertTrue(
            shouldShowSuiGrantAction(
                currentPref = "elevated",
                elevatedOp = false,
                lsposedActive = true,
                binderReady = true,
            ),
        )
        assertFalse(
            shouldShowSuiGrantAction(
                currentPref = "elevated",
                elevatedOp = true,
                lsposedActive = true,
                binderReady = true,
            ),
        )
        assertTrue(
            shouldShowSuiGrantAction(
                currentPref = "auto",
                elevatedOp = false,
                lsposedActive = true,
                binderReady = true,
            ),
        )
        assertTrue(
            shouldShowSuiGrantAction(
                currentPref = "auto",
                elevatedOp = false,
                lsposedActive = false,
                binderReady = true,
            ),
        )
    }

    @Test
    fun accessibilityFallbackHiddenWhenRootOrSuiOrLsposedAvailable() {
        assertFalse(
            shouldShowAccessibilityFallback(
                currentPref = "auto",
                elevatedOp = false,
                lsposedActive = false,
                binderReady = true,
                rootDetected = true,
            ),
        )
        assertFalse(
            shouldShowAccessibilityFallback(
                currentPref = "auto",
                elevatedOp = false,
                lsposedActive = false,
                binderReady = false,
                rootDetected = true,
            ),
        )
        assertTrue(
            shouldShowAccessibilityFallback(
                currentPref = "auto",
                elevatedOp = false,
                lsposedActive = false,
                binderReady = false,
                rootDetected = false,
            ),
        )
        assertTrue(
            shouldShowAccessibilityFallback(
                currentPref = "accessibility",
                elevatedOp = false,
                lsposedActive = false,
                binderReady = true,
                rootDetected = true,
            ),
        )
    }

    @Test
    fun irohBridgeStopAndNetworkChangedAreNonBlockingAndIdempotent() {
        val startNs = System.nanoTime()
        repeat(20) {
            IrohBridge.networkChanged()
            IrohBridge.stop()
        }
        val elapsedMs = (System.nanoTime() - startNs) / 1_000_000L
        assertTrue("Expected non-blocking IrohBridge calls, took ${elapsedMs}ms", elapsedMs < 500L)
    }
}
