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
}
