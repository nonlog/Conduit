package com.conduit.sync

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.AccessibilityServiceInfo
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.util.Log
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo

private const val ACCESSIBILITY_TAG = "conduit.clip.accessibility"
private const val MIN_LAUNCH_INTERVAL_MS = 100L

/**
 * Stock-Android clipboard & remote companion bridge.
 *
 * Observes UI copy events only while a Conduit link is connected, and executes explicit
 * user-initiated PC -> Phone navigation actions (`Back`, `Home`, `Recents`, `Screenshot`, `Lock`)
 * and direct focused-field text injection without background polling.
 */
class ClipboardAccessibilityService : AccessibilityService() {
    companion object {
        private const val MONITORED_EVENTS =
            AccessibilityEvent.TYPE_VIEW_CLICKED or
                AccessibilityEvent.TYPE_VIEW_FOCUSED or
                AccessibilityEvent.TYPE_VIEW_LONG_CLICKED or
                AccessibilityEvent.TYPE_VIEW_SELECTED or
                AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED or
                AccessibilityEvent.TYPE_VIEW_TEXT_SELECTION_CHANGED or
                AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED or
                AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED or
                AccessibilityEvent.TYPE_NOTIFICATION_STATE_CHANGED

        @Volatile
        private var instance: ClipboardAccessibilityService? = null

        fun isConnected(): Boolean = instance != null

        fun setLinkActive(active: Boolean) {
            val service = instance ?: return
            service.mainExecutor.execute {
                if (instance === service) service.configure(active)
            }
        }

        fun performPhoneKey(action: String): Boolean {
            val service = instance ?: return false
            val global =
                when (action.trim().lowercase()) {
                    "back" -> GLOBAL_ACTION_BACK
                    "home" -> GLOBAL_ACTION_HOME
                    "recents" -> GLOBAL_ACTION_RECENTS
                    "notifications" -> GLOBAL_ACTION_NOTIFICATIONS
                    "lock" -> if (Build.VERSION.SDK_INT >= 28) GLOBAL_ACTION_LOCK_SCREEN else return false
                    "screenshot" -> if (Build.VERSION.SDK_INT >= 28) GLOBAL_ACTION_TAKE_SCREENSHOT else return false
                    else -> return false
                }
            return runCatching { service.performGlobalAction(global) }.getOrDefault(false)
        }

        fun injectText(
            context: Context,
            rawText: String,
        ): Boolean {
            val text = rawText.take(1000)
            if (text.isEmpty()) return false
            val service = instance
            if (service != null) {
                val target = service.findFocusedEditable()
                if (target != null) {
                    val existing =
                        if (target.isShowingHintText) {
                            ""
                        } else {
                            target.text?.toString().orEmpty()
                        }
                    val selStart = target.textSelectionStart
                    val selEnd = target.textSelectionEnd
                    val merged =
                        if (selStart >= 0 && selEnd >= selStart && selEnd <= existing.length) {
                            existing.substring(0, selStart) + text + existing.substring(selEnd)
                        } else {
                            existing + text
                        }
                    val args =
                        Bundle().apply {
                            putCharSequence(
                                AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,
                                merged,
                            )
                        }
                    if (target.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) {
                        return true
                    }
                    val cm = context.getSystemService(ClipboardManager::class.java)
                    cm?.setPrimaryClip(ClipData.newPlainText("Conduit", text))
                    if (target.performAction(AccessibilityNodeInfo.ACTION_PASTE)) {
                        return true
                    }
                }
            }
            val cm = context.getSystemService(ClipboardManager::class.java)
            cm?.setPrimaryClip(ClipData.newPlainText("Conduit", text))
            return false
        }
    }

    private lateinit var detector: ClipboardDetection
    private var runForNextEventAlso = false
    private var lastLaunchAtMs = 0L

    internal fun findFocusedEditable(): AccessibilityNodeInfo? {
        runCatching { rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }
            .getOrNull()
            ?.takeIf { it.isEditable }
            ?.let { return it }
        val winList = runCatching { windows }.getOrNull().orEmpty()
        for (win in winList) {
            val root = runCatching { win.root }.getOrNull() ?: continue
            val focused =
                runCatching { root.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }.getOrNull()
            if (focused != null && focused.isEditable) return focused
        }
        return null
    }

    override fun onServiceConnected() {
        super.onServiceConnected()
        instance = this
        detector = ClipboardDetection(ClipboardLocale.copyLabel(this))
        configure(SyncService.connectedLinks().isNotEmpty())
        Log.i(ACCESSIBILITY_TAG, "clipboard accessibility service connected")
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (
            event == null ||
            SyncService.connectedLinks().isEmpty() ||
            ClipboardAccess.isLsposedActive()
        ) {
            return
        }
        val snapshot = ClipboardEventSnapshot.from(event) ?: return
        val detected = detector.isClipboardReadTrigger(snapshot)
        val followUp = runForNextEventAlso
        when {
            detected -> runForNextEventAlso = true
            followUp -> runForNextEventAlso = false
            else -> return
        }

        val now = SystemClock.elapsedRealtime()
        if (now - lastLaunchAtMs < MIN_LAUNCH_INTERVAL_MS) return
        lastLaunchAtMs = now
        ClipboardChangeActivity.launch(this)
    }

    override fun onInterrupt() = Unit

    override fun onDestroy() {
        if (instance === this) instance = null
        super.onDestroy()
    }

    private fun configure(active: Boolean) {
        val compatibilityActive = active && !ClipboardAccess.isLsposedActive()
        if (::detector.isInitialized && !compatibilityActive) detector.reset()
        if (!compatibilityActive) runForNextEventAlso = false
        serviceInfo =
            AccessibilityServiceInfo().apply {
                eventTypes = if (compatibilityActive) MONITORED_EVENTS else 0
                feedbackType = AccessibilityServiceInfo.FEEDBACK_GENERIC
                notificationTimeout = 120L
                flags = AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
            }
        Log.d(
            ACCESSIBILITY_TAG,
            "clipboard accessibility events active=$compatibilityActive " +
                "lsposed=${ClipboardAccess.isLsposedActive()}",
        )
    }
}
