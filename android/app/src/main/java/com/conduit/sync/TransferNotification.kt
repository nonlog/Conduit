package com.conduit.sync

import kotlin.math.abs

internal data class TransferNotificationCopy(
    val title: String,
    val body: String,
    val subText: String,
    val cancelLabel: String,
    val isTerminal: Boolean,
)

internal fun formatTransferNotification(
    transfer: FileTransfer,
    peerName: String,
    lang: ConduitLang,
): TransferNotificationCopy {
    val zh = lang == ConduitLang.Zh
    val peer = peerName.trim().ifEmpty { if (zh) "设备" else "device" }
    val receiving = transfer.direction == FileTransferDirection.ToPhone
    val sizeText = formatTransferBytes(transfer.total)
    val progressText =
        if (transfer.total > 0L) {
            "${formatTransferBytes(transfer.transferred)} / $sizeText"
        } else {
            formatTransferBytes(transfer.transferred)
        }
    val title =
        when (transfer.phase) {
            TransferPhase.Completed, TransferPhase.Unconfirmed ->
                if (receiving) {
                    if (zh) "已收到来自 $peer 的文件" else "Received from $peer"
                } else {
                    if (zh) "已发送到 $peer" else "Sent to $peer"
                }
            TransferPhase.Failed ->
                if (receiving) {
                    if (zh) "无法从 $peer 接收" else "Couldn't receive from $peer"
                } else {
                    if (zh) "无法发送到 $peer" else "Couldn't send to $peer"
                }
            TransferPhase.Cancelled ->
                if (zh) "已取消传输" else "Transfer cancelled"
            TransferPhase.Sending ->
                if (zh) "正在发送到 $peer" else "Sending to $peer"
            TransferPhase.Receiving ->
                if (zh) "正在从 $peer 接收" else "Receiving from $peer"
            TransferPhase.Queued ->
                if (receiving) {
                    if (zh) "等待从 $peer 接收" else "Queued from $peer"
                } else {
                    if (zh) "等待发送到 $peer" else "Queued for $peer"
                }
            TransferPhase.WaitingConfirmation ->
                if (zh) "正在确认送达 · $peer" else "Finishing send to $peer"
            TransferPhase.Paused ->
                if (zh) "已暂停 · $peer" else "Paused · $peer"
            TransferPhase.Cancelling ->
                if (zh) "正在取消 · $peer" else "Cancelling · $peer"
        }
    val subText =
        when (transfer.phase) {
            TransferPhase.Completed ->
                if (transfer.verified) {
                    if (zh) "$sizeText · 已校验" else "$sizeText · Verified"
                } else {
                    sizeText
                }
            TransferPhase.Unconfirmed ->
                if (zh) "$sizeText · 已发完" else sizeText
            TransferPhase.Failed ->
                transfer.error.trim().ifEmpty { if (zh) "传输失败" else "Transfer failed" }
            TransferPhase.Cancelled ->
                peer
            else ->
                transfer.error.trim().ifEmpty { progressText }
        }
    return TransferNotificationCopy(
        title = title,
        body = transfer.name,
        subText = subText,
        cancelLabel = if (zh) "取消" else "Cancel",
        isTerminal = transfer.phase.terminal,
    )
}

internal fun transferResultNotificationId(direction: FileTransferDirection, transferId: String): Int {
    val key = "${direction.name}:$transferId"
    val hash = abs(key.hashCode().toLong()) % 500_000L
    return 1_000 + hash.toInt()
}

internal fun formatTransferBytes(bytes: Long): String {
    val safe = bytes.coerceAtLeast(0L)
    return when {
        safe < 1024L -> "$safe B"
        safe < 1024L * 1024L -> String.format(java.util.Locale.US, "%.1f KB", safe / 1024.0)
        safe < 1024L * 1024L * 1024L -> String.format(java.util.Locale.US, "%.1f MB", safe / (1024.0 * 1024.0))
        else -> String.format(java.util.Locale.US, "%.2f GB", safe / (1024.0 * 1024.0 * 1024.0))
    }
}
