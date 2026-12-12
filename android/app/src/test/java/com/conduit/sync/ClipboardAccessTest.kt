package com.conduit.sync

import org.junit.Assert.assertEquals
import org.junit.Test

class ClipboardAccessTest {
    @Test
    fun elevated_sui_shizuku_is_preferred_over_lsposed_in_auto_mode() {
        assertEquals(
            ClipboardSyncMode.Elevated,
            selectClipboardSyncMode(
                lsposedActive = true,
                accessibilityEnabled = true,
                elevatedAppOpGranted = true,
            ),
        )
    }

    @Test
    fun lsposed_is_used_when_elevated_is_unavailable() {
        assertEquals(
            ClipboardSyncMode.Lsposed,
            selectClipboardSyncMode(
                lsposedActive = true,
                accessibilityEnabled = true,
                elevatedAppOpGranted = false,
            ),
        )
    }

    @Test
    fun accessibility_is_the_non_root_fallback() {
        assertEquals(
            ClipboardSyncMode.Accessibility,
            selectClipboardSyncMode(lsposedActive = false, accessibilityEnabled = true),
        )
    }

    @Test
    fun unavailable_requires_enabling_a_compatibility_path() {
        assertEquals(
            ClipboardSyncMode.Unavailable,
            selectClipboardSyncMode(lsposedActive = false, accessibilityEnabled = false),
        )
    }
}
