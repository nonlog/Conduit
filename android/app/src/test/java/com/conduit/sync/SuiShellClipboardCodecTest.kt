package com.conduit.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SuiShellClipboardCodecTest {
    @Test
    fun roundTripsUnicodeTextWithNewlinesAndTabs() {
        val input = ClipWirePayload(
            sensitive = false,
            label = "conduit",
            mimeTypes = listOf("text/plain"),
            text = "Hello\t世界\nLine 2",
            uriString = null,
        )
        val encoded = ClipWireCodec.encode(input)
        assertFalse(encoded.contains("\n"))
        val decoded = ClipWireCodec.decode(encoded)
        assertNotNull(decoded)
        assertEquals(input, decoded)
    }

    @Test
    fun roundTripsImageUriPayload() {
        val input = ClipWirePayload(
            sensitive = false,
            label = "",
            mimeTypes = listOf("image/png"),
            text = null,
            uriString = "content://com.example.provider/img/1",
        )
        val decoded = ClipWireCodec.decode(ClipWireCodec.encode(input))
        assertEquals(input, decoded)
    }

    @Test
    fun sensitiveClipsStripSecretTextBeforeCrossingSocket() {
        val input = ClipWirePayload(
            sensitive = true,
            label = "password",
            mimeTypes = listOf("text/plain"),
            text = "super-secret-password",
            uriString = null,
        )
        val encoded = ClipWireCodec.encode(input)
        assertFalse(encoded.contains("super-secret"))
        val decoded = ClipWireCodec.decode(encoded)
        assertNotNull(decoded)
        assertTrue(decoded!!.sensitive)
        assertNull(decoded.text)
        assertNull(decoded.uriString)
    }

    @Test
    fun rejectsEmptyAndMalformedLines() {
        assertNull(ClipWireCodec.decode(null))
        assertNull(ClipWireCodec.decode(""))
        assertNull(ClipWireCodec.decode("EMPTY"))
        assertNull(ClipWireCodec.decode("v2\t0\t\t\t-\t-"))
        assertNull(ClipWireCodec.decode("v1\t0\t!!!not-b64!!!\ttext/plain\t-\t-"))
    }

    @Test
    fun normalizesColorOsPendingAndNormalScreenshotFilenames() {
        assertEquals(
            "Screenshot_2026-04-17-12-34-56-78.jpg",
            ShellScreenshotPolicy.canonicalScreenshotName(".pending-1776479902-Screenshot_2026-04-17-12-34-56-78.jpg"),
        )
        assertEquals(
            "Screenshot_2026-04-17-12-34-56-78.png",
            ShellScreenshotPolicy.canonicalScreenshotName("Screenshot_2026-04-17-12-34-56-78.png"),
        )
        assertEquals(
            Screenshots.canonicalNameKey(".pending-1776479902-Screenshot_2026-04-17.jpg"),
            Screenshots.canonicalNameKey("Screenshot_2026-04-17.jpg"),
        )
        assertNull(ShellScreenshotPolicy.canonicalScreenshotName(".trashed-1776479902-Screenshot_1.jpg"))
        assertNull(ShellScreenshotPolicy.canonicalScreenshotName(".nomedia"))
        assertNull(ShellScreenshotPolicy.canonicalScreenshotName(".pending-abc-Screenshot_1.jpg"))
        assertNull(ShellScreenshotPolicy.canonicalScreenshotName("notes.txt"))
        assertNull(ShellScreenshotPolicy.canonicalScreenshotName("../Screenshot_1.jpg"))
    }

    @Test
    fun validatesCompleteJpegAndPngBytesAndRoundTripsWireCodec() {
        val validJpeg = ByteArray(48)
        validJpeg[0] = 0xFF.toByte()
        validJpeg[1] = 0xD8.toByte()
        validJpeg[2] = 0xFF.toByte()
        validJpeg[46] = 0xFF.toByte()
        validJpeg[47] = 0xD9.toByte()
        assertTrue(ShellScreenshotPolicy.isCompleteImageBytes(validJpeg, "image/jpeg"))

        val truncatedJpeg = validJpeg.copyOf(46)
        assertFalse(ShellScreenshotPolicy.isCompleteImageBytes(truncatedJpeg, "image/jpeg"))

        val encoded = ShellScreenshotWireCodec.encode(
            ShellScreenshotWirePayload("Screenshot_1.jpg", "image/jpeg", validJpeg),
        )
        val decoded = ShellScreenshotWireCodec.decode(encoded)
        assertNotNull(decoded)
        assertEquals("Screenshot_1.jpg", decoded!!.canonicalName)
        assertEquals("image/jpeg", decoded.mime)
        assertTrue(validJpeg.contentEquals(decoded.bytes))
    }

    @Test
    fun rejectsStrayCloseWriteAndStaleScreenshotTimestamps() {
        val startedAt = 1_798_776_103_000L
        val now = startedAt + 120_000L

        // Brand-new screenshot created right now passes.
        assertTrue(ShellScreenshotPolicy.isFreshScreenshotTimestamp(now - 200L, now, startedAt))
        // Pre-existing screenshot from hours earlier (e.g. opened O_RDWR by Gallery or restored from Trash) is rejected.
        assertFalse(ShellScreenshotPolicy.isFreshScreenshotTimestamp(startedAt - 600_000L, now, startedAt))
        // Screenshot older than 30s even after observer started is rejected.
        assertFalse(ShellScreenshotPolicy.isFreshScreenshotTimestamp(now - 45_000L, now, startedAt))
        assertFalse(ShellScreenshotPolicy.isFreshScreenshotTimestamp(0L, now, startedAt))

        // Stray CLOSE_WRITE on an existing file without a prior CREATE is rejected.
        assertFalse(ShellScreenshotPolicy.shouldProcessFileEvent(android.os.FileObserver.CLOSE_WRITE, seenCreateRecently = false))
        // CLOSE_WRITE for a newly created file is accepted.
        assertTrue(ShellScreenshotPolicy.shouldProcessFileEvent(android.os.FileObserver.CLOSE_WRITE, seenCreateRecently = true))
        // CREATE and MOVED_TO are accepted (MOVED_TO is still gated by isFreshScreenshotTimestamp).
        assertTrue(ShellScreenshotPolicy.shouldProcessFileEvent(android.os.FileObserver.CREATE, seenCreateRecently = false))
        assertTrue(ShellScreenshotPolicy.shouldProcessFileEvent(android.os.FileObserver.MOVED_TO, seenCreateRecently = false))
    }
}
