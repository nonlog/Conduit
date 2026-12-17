package com.conduit.sync

/** A passive capture observer can report no new item without implying a failed send. */
internal fun shouldReportMissingCapture(emptyIsNoop: Boolean, loadFailed: Boolean): Boolean =
    loadFailed || !emptyIsNoop

/**
 * Passive capture observers (`emptyIsNoop = true`) run in the background on MediaStore changes
 * and must never pop user-facing rejection toasts (e.g. when the bulk queue is busy during a
 * gallery batch operation or an oversized image is skipped).
 */
internal fun shouldReportCaptureRejection(emptyIsNoop: Boolean): Boolean = !emptyIsNoop

/**
 * Pure Android 11+ ContentObserver flag filter: ignore pure deletion callbacks and any non-zero
 * notification flags that indicate neither insert nor update.
 */
internal fun shouldIgnoreMediaStoreChange(
    flags: Int,
    notifyDelete: Int,
    notifyInsert: Int,
    notifyUpdate: Int,
): Boolean {
    if (flags == 0) return false
    if ((flags and notifyDelete) != 0) return true
    return (flags and (notifyInsert or notifyUpdate)) == 0
}
