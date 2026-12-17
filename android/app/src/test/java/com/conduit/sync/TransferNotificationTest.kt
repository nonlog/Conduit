package com.conduit.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TransferNotificationTest {
    @Test fun outboundCompletedShowsSentTitleInEnglishAndChinese() {
        val transfer = FileTransfer(
            direction = FileTransferDirection.ToDesktop,
            name = "report.pdf",
            transferred = 2_097_152L,
            total = 2_097_152L,
            id = "tx1",
            phase = TransferPhase.Completed,
            verified = true,
        )
        val en = formatTransferNotification(transfer, "Studio-PC", ConduitLang.En)
        assertEquals("Sent to Studio-PC", en.title)
        assertEquals("report.pdf", en.body)
        assertEquals("2.0 MB · Verified", en.subText)
        assertTrue(en.isTerminal)

        val zh = formatTransferNotification(transfer, "Studio-PC", ConduitLang.Zh)
        assertEquals("已发送到 Studio-PC", zh.title)
        assertEquals("report.pdf", zh.body)
        assertEquals("2.0 MB · 已校验", zh.subText)
        assertTrue(zh.isTerminal)
    }

    @Test fun inboundCompletedAndOutboundFailedHaveClearCopy() {
        val inbound = FileTransfer(
            direction = FileTransferDirection.ToPhone,
            name = "photo.jpg",
            transferred = 512_000L,
            total = 512_000L,
            id = "tx2",
            phase = TransferPhase.Completed,
        )
        val zhIn = formatTransferNotification(inbound, "Workstation", ConduitLang.Zh)
        assertEquals("已收到来自 Workstation 的文件", zhIn.title)
        assertTrue(zhIn.isTerminal)

        val failed = FileTransfer(
            direction = FileTransferDirection.ToDesktop,
            name = "clip.mp4",
            transferred = 1024L,
            total = 10_240L,
            id = "tx3",
            phase = TransferPhase.Failed,
            error = "Connection lost",
        )
        val enFail = formatTransferNotification(failed, "Phone-2", ConduitLang.En)
        assertEquals("Couldn't send to Phone-2", enFail.title)
        assertEquals("Connection lost", enFail.subText)
        assertTrue(enFail.isTerminal)
    }

    @Test fun ongoingSendingIsNonTerminalAndResultIdsStayDistinct() {
        val sending = FileTransfer(
            direction = FileTransferDirection.ToDesktop,
            name = "archive.zip",
            transferred = 512L * 1024L,
            total = 1024L * 1024L,
            id = "tx4",
            phase = TransferPhase.Sending,
        )
        val zh = formatTransferNotification(sending, "MyPC", ConduitLang.Zh)
        assertEquals("正在发送到 MyPC", zh.title)
        assertEquals("取消", zh.cancelLabel)
        assertFalse(zh.isTerminal)

        assertNotEquals(
            transferResultNotificationId(FileTransferDirection.ToDesktop, "tx-a"),
            transferResultNotificationId(FileTransferDirection.ToDesktop, "tx-b"),
        )
    }
}
