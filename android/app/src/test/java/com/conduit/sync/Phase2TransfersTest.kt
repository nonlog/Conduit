package com.conduit.sync

import com.conduit.sync.proto.FileChunk
import com.conduit.sync.proto.FileOffer
import com.google.protobuf.ByteString
import java.io.File
import kotlin.io.path.createTempDirectory
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class Phase2TransfersTest {

    @Test
    fun offlineQueuePersistsReplacesClipboardAndDrainsPerPeer() {
        val dir = createTempDirectory("conduit-oq-test").toFile()
        try {
            val filesDir = File(dir, "files").apply { mkdirs() }
            val cacheDir = File(dir, "cache").apply { mkdirs() }
            val staged = File(cacheDir, "offline-queue").apply { mkdirs() }.let { File(it, "a.bin") }
            staged.writeBytes(byteArrayOf(1, 2, 3, 4))

            val q = OfflineQueue(filesDir, cacheDir)
            q.enqueueClipboard("pc-a", "first copy")
            q.enqueueClipboard("pc-a", "second copy")
            q.enqueueUrl("pc-b", "https://example.com", "Example")
            q.enqueueCachedFile("pc-a", staged, "report.pdf", "application/pdf")

            // Reload from disk to verify atomic persistence
            val reloaded = OfflineQueue(filesDir, cacheDir)
            val items = reloaded.list()
            assertEquals(3, items.size)
            assertEquals("second copy", items.first { it.kind == OfflineKind.CLIPBOARD }.text)

            val drainedA = reloaded.drainForPeer("pc-a")
            assertEquals(2, drainedA.size)
            assertEquals(1, reloaded.list().size)
            assertEquals("pc-b", reloaded.list().first().peerId)
            assertEquals(1, reloaded.clear())
            assertTrue(reloaded.list().isEmpty())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun fileReceiveCursorSupportsAlignedStartOffsetAndRejectsBadOffsets() {
        val id = ByteString.copyFrom(ByteArray(16) { 7 })
        val offer = FileOffer.newBuilder()
            .setName("resume.bin")
            .setTotalBytes(96 * 1024L)
            .setChunkSize(32 * 1024)
            .setChunkCount(3)
            .setTransferId(id)
            .setStartOffset(32 * 1024L)
            .build()
        val cursor = FileReceiveCursor(offer)
        assertEquals(32 * 1024L, cursor.written)
        assertFalse(cursor.complete)

        assertTrue(cursor.accept(FileChunk.newBuilder().setTransferId(id).setIndex(1).setData(ByteString.copyFrom(ByteArray(32 * 1024))).build()))
        assertTrue(cursor.accept(FileChunk.newBuilder().setTransferId(id).setIndex(2).setData(ByteString.copyFrom(ByteArray(32 * 1024))).build()))
        assertTrue(cursor.complete)

        val badOffset = offer.toBuilder().setStartOffset(123L).build()
        assertTrue(runCatching { FileReceiveCursor(badOffset) }.isFailure)
    }

    @Test
    fun sanitiseRelativeDirDefendsAgainstTraversalAndPreservesNestedSubfolders() {
        assertEquals("Conduit/project/src/", Files.sanitiseRelativeDir("project/src/main.rs"))
        assertEquals("", Files.sanitiseRelativeDir("plain.txt"))
        assertEquals("", Files.sanitiseRelativeDir("../../etc/passwd"))
        assertEquals("Conduit/docs/", Files.sanitiseRelativeDir("docs\\report.pdf"))
    }

    @Test
    fun queryPartialVerifiesChunkBoundarySha256() {
        val dir = createTempDirectory("conduit-part-test").toFile()
        try {
            val token = ByteArray(16) { (it + 1).toByte() }
            val hex = token.joinToString("") { "%02x".format(it.toInt() and 0xff) }
            val data = ByteArray(64 * 1024) { (it % 251).toByte() }
            val part = File(dir, "$hex.part").apply { writeBytes(data) }
            File(dir, "$hex.meta").writeText("${96 * 1024}\t${32 * 1024}\n")
            val found = Files.Incoming.queryPartial(dir, token, 96 * 1024L, 32 * 1024)
            assertNotNull(found)
            assertEquals(64 * 1024L, found!!.first)
            assertArrayEquals(Files.computeChunkSha256(part, 32 * 1024L, 32 * 1024), found.second)
            assertNull(Files.Incoming.queryPartial(dir, token, 128 * 1024L, 32 * 1024))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun transferReceiptSupportsPauseAndResumeTransitions() {
        val receipt = TransferReceipt("11".repeat(16))
        assertTrue(receipt.sending())
        assertTrue(receipt.pause())
        assertEquals(TransferPhase.Paused, receipt.phase)
        assertTrue(receipt.resume())
        assertEquals(TransferPhase.Sending, receipt.phase)
        assertTrue(receipt.sent(confirmable = true))
        assertTrue(receipt.result("11".repeat(16), success = true, cancelled = false, reason = ""))
        assertEquals(TransferPhase.Completed, receipt.phase)
    }
}
