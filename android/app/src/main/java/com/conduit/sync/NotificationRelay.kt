package com.conduit.sync

import android.app.Notification
import android.app.NotificationManager
import android.app.RemoteInput
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.Drawable
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import com.conduit.sync.proto.Kind
import com.conduit.sync.proto.NotifAction
import com.conduit.sync.proto.NotifActionDesc
import com.conduit.sync.proto.NotifNew
import com.conduit.sync.proto.NotifRemove
import com.conduit.sync.proto.NotifUpdate
import com.conduit.sync.proto.TextMessage
import com.google.protobuf.ByteString
import java.io.ByteArrayOutputStream

private const val TAG = "conduit.notif"

/** A toast shows two short lines; anything past this is padding nobody reads. */
internal const val NOTIF_MAX_TITLE = 200
internal const val NOTIF_MAX_TEXT = 2_000
internal const val NOTIF_MAX_MESSAGES = 3
internal const val NOTIF_MAX_MESSAGE_SENDER = 80
internal const val NOTIF_MAX_MESSAGE_TEXT = 320
private const val NOTIF_MAX_ACTIONS = 5
private const val NOTIF_MAX_ACTION_LABEL = 80
private const val NOTIF_MAX_REPLY = 2_000
private const val NOTIF_MAX_PROGRESS_STATUS = 80
/** Minimum interval between intermediate progress updates for one notification key (event-driven, zero timers). */
internal const val PROGRESS_THROTTLE_MS = 1_500L
/** Android 16 (API 36) Notification.FLAG_PROMOTED_ONGOING bit. */
private const val FLAG_PROMOTED_ONGOING = 1 shl 18

/**
 * Keys we have already posted, so a repost becomes an update rather than a second toast.
 * Bounded on purpose: [onNotificationRemoved] normally prunes it, but a removal that
 * never arrives — the listener is rebound, the posting app is killed — must not leak.
 * 256 is far past any real shade.
 */
private const val REMEMBERED_KEYS = 256

/** Packages whose icon has already gone across. One per installed app that ever notifies. */
private const val REMEMBERED_PACKAGES = 64

/**
 * Windows draws `appLogoOverride` at 48 px on a standard-DPI toast, so 96 is already a
 * generous source and the bytes are the thing being economised.
 */
private const val ICON_PX = 96

/**
 * Per-icon byte ceiling, and the reason it is not a comfort setting: [WireSession.send]
 * *throws* on a payload past [MAX_PLAINTEXT], and [Link.send] turns any throw into a
 * teardown. Two of these plus the text fields have to leave that ceiling untroubled, or a
 * single fat avatar ends a session that is also carrying the clipboard. An icon over the
 * cap is dropped instead.
 */
internal const val ICON_MAX_BYTES = 24_000

/**
 * What a mirrored notification says when [Settings.hideNotificationContent] is on.
 *
 * Deliberately not Android's own "Sensitive notification content", which is the string the
 * platform substitutes when it decides a listener may not read a notification at all. Those
 * two look identical on a toast and have completely different fixes — one is a switch in this
 * app, the other is an appop — so they must not read the same.
 */
private const val HIDDEN_TITLE = "Notification hidden by Conduit"

/**
 * The rendered notification content used to identify a repeated framework callback.
 *
 * Android may assign a fresh [StatusBarNotification.postTime] when an app reposts the
 * same notification without changing what the user sees. That timestamp is kept on the
 * wire, but deliberately does not participate in equality so such reposts do not become
 * duplicate desktop toasts.
 */
internal data class NotificationSnapshot(
    val postTime: Long,
    val title: String,
    val body: String,
    val messages: List<TextMessage>,
    val actions: List<NotifActionDesc>,
    val progress: Int = 0,
    val progressMax: Int = 0,
    val progressIndeterminate: Boolean = false,
    val isLiveUpdate: Boolean = false,
    val progressStatus: String = "",
    val isProgressCategory: Boolean = false,
    val lastSentElapsedMs: Long = 0L,
) {
    val isProgress: Boolean
        get() = progressMax > 0 || progressIndeterminate || isLiveUpdate || isProgressCategory

    override fun equals(other: Any?): Boolean =
        other is NotificationSnapshot &&
            title == other.title &&
            body == other.body &&
            messages == other.messages &&
            actions == other.actions &&
            progress == other.progress &&
            progressMax == other.progressMax &&
            progressIndeterminate == other.progressIndeterminate &&
            isLiveUpdate == other.isLiveUpdate &&
            progressStatus == other.progressStatus &&
            isProgressCategory == other.isProgressCategory

    override fun hashCode(): Int {
        var result = title.hashCode()
        result = 31 * result + body.hashCode()
        result = 31 * result + messages.hashCode()
        result = 31 * result + actions.hashCode()
        result = 31 * result + progress
        result = 31 * result + progressMax
        result = 31 * result + progressIndeterminate.hashCode()
        result = 31 * result + isLiveUpdate.hashCode()
        result = 31 * result + progressStatus.hashCode()
        result = 31 * result + isProgressCategory.hashCode()
        return result
    }
}

internal enum class DeliveryPlan {
    DROP_DUPLICATE,
    THROTTLED_PROGRESS,
    SEND_NEW,
    SEND_NEW_SILENT,
    SEND_UPDATE,
}

/**
 * Pure delivery policy for incoming Android notification callbacks.
 *
 * - Identical rendered snapshots are dropped.
 * - Download / progress / Live Update / FLAG_ONLY_ALERT_ONCE reposts coalesce onto a single
 *   Windows notification via NOTIF_UPDATE with event-driven timestamp throttling (zero timers).
 * - Ordinary messaging reposts keep emitting NOTIF_NEW so each chat message remains visible.
 */
internal fun decideNotificationDelivery(
    previous: NotificationSnapshot?,
    next: NotificationSnapshot,
    onlyAlertOnce: Boolean,
    nowElapsedMs: Long,
    throttleMs: Long = PROGRESS_THROTTLE_MS,
): DeliveryPlan {
    if (previous == next) return DeliveryPlan.DROP_DUPLICATE
    if (previous == null) {
        return if (next.isProgress && !next.isLiveUpdate) {
            DeliveryPlan.SEND_NEW_SILENT
        } else {
            DeliveryPlan.SEND_NEW
        }
    }
    val inPlace = next.isProgress || previous.isProgress || onlyAlertOnce
    if (!inPlace) return DeliveryPlan.SEND_NEW
    if (next.isProgress) {
        val finished = next.progressMax > 0 && next.progress >= next.progressMax
        val elapsed = nowElapsedMs - previous.lastSentElapsedMs
        if (!finished && previous.isProgress &&
            next.title == previous.title &&
            next.actions == previous.actions &&
            elapsed in 0L until throttleMs
        ) {
            return DeliveryPlan.THROTTLED_PROGRESS
        }
    }
    if (next.actions != previous.actions) {
        return if (previous.isProgress && !next.isProgress) {
            DeliveryPlan.SEND_NEW
        } else {
            DeliveryPlan.SEND_NEW_SILENT
        }
    }
    return DeliveryPlan.SEND_UPDATE
}

/**
 * Mirrors the shade to the desktop.
 *
 * The system owns this service's lifecycle: it binds on boot and rebinds whenever it
 * feels like it, which is exactly why the relay cannot own a [Link]. It borrows
 * [SyncService]'s instead, and when nothing is connected the notification is simply
 * dropped — there is no queue here, because a notification the desktop missed is not
 * worth showing minutes later.
 *
 * Everything is edge-triggered by the platform callbacks. No polling, no timer, and no
 * call to `getActiveNotifications`, which would be a binder round trip per event.
 */
internal fun shouldForwardNotificationRemoval(
    ownPackage: String,
    removedPackage: String,
): Boolean = removedPackage.isNotEmpty() && removedPackage != ownPackage

class NotificationRelay : NotificationListenerService() {

    companion object {
        @Volatile private var live: NotificationRelay? = null

        /**
         * Called only after the user activates a mirrored Windows toast. Resolve the current
         * notification at that moment instead of retaining Android PendingIntents in another
         * cache. If the listener or notification disappeared meanwhile, the action is dropped.
         */
        fun perform(action: NotifAction) {
            val listener = live
            if (listener == null) {
                Log.w(TAG, "notification action dropped; listener is not connected")
                return
            }
            listener.performNow(action)
        }

        /** Dismisses a notification on Android when the user dismisses it on Windows. */
        fun dismiss(key: String) {
            val listener = live ?: return
            listener.dismissNow(key)
        }

        /** Sends a free-form inline reply directly from Conduit on PC to a mirrored conversation. */
        fun replyDirect(
            keyOrPkg: String,
            replyText: String,
        ): Boolean {
            val listener = live ?: return false
            return listener.replyDirectNow(keyOrPkg, replyText)
        }

        /** Controls the active Android MediaSession directly without blind media key broadcasts. */
        fun dispatchMediaTransport(cmd: String): Boolean {
            val listener = live ?: return false
            return listener.dispatchMediaNow(cmd)
        }

        /** Triggers Answer or Decline/Hang-up on an active incoming/ongoing call notification. */
        fun handleCallNotificationAction(accept: Boolean): Boolean {
            val listener = live ?: return false
            return listener.handleCallActionNow(accept)
        }
    }

    private val mainHandler = Handler(Looper.getMainLooper())
    private var mediaSessionManager: MediaSessionManager? = null
    private var trackedController: MediaController? = null
    private var activeCallKey: String? = null

    private val mediaCallback =
        object : MediaController.Callback() {
            override fun onPlaybackStateChanged(state: PlaybackState?) {
                syncActiveMediaSession()
            }

            override fun onMetadataChanged(metadata: MediaMetadata?) {
                syncActiveMediaSession()
            }
        }

    private val sessionsListener =
        MediaSessionManager.OnActiveSessionsChangedListener { controllers ->
            bindMediaController(controllers?.firstOrNull())
        }

    /**
     * Last event payload per Android notification key. Chat apps routinely reuse one key while
     * new messages arrive; those are separate user-visible events on Windows. The cache suppresses
     * only an identical rendered payload, even if Android refreshes its post time, never a later
     * message.
     */
    private val posted = object : LinkedHashMap<String, NotificationSnapshot>(32, 0.75f, true) {
        override fun removeEldestEntry(eldest: Map.Entry<String, NotificationSnapshot>) =
            size > REMEMBERED_KEYS
    }

    /**
     * Packages whose app icon the desktop already has on disk, so it is sent once instead
     * of stapled to every notification — which for a day of chat is megabytes of the same
     * 8 kB PNG over a cellular relay.
     *
     * Cleared with [posted] when the listener is rebound, which doubles as the repair path:
     * if the desktop ever loses its icon cache, toggling notification access refills it.
     */
    private val iconSent = object : LinkedHashMap<String, Boolean>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: Map.Entry<String, Boolean>) =
            size > REMEMBERED_PACKAGES
    }

    override fun onListenerConnected() {
        // The system binds this on its own schedule and can do so before either the activity
        // or the service has run, so it loads the settings it reads rather than assuming
        // someone else already did. Idempotent.
        Settings.load(this)
        live = this
        PhoneQuickController.ensureInitialized(this)
        setupMediaObserver()
        // Logged because "notifications do not work" is almost always this never firing.
        Log.i(TAG, "listener connected")
    }

    override fun onListenerDisconnected() {
        Log.w(TAG, "listener disconnected")
        teardownMediaObserver()
        if (live === this) live = null
        posted.clear()
        synchronized(iconSent) { iconSent.clear() }
    }

    private fun setupMediaObserver() {
        runCatching {
            val msm = getSystemService(MediaSessionManager::class.java) ?: return
            mediaSessionManager = msm
            val comp = ComponentName(this, NotificationRelay::class.java)
            msm.addOnActiveSessionsChangedListener(sessionsListener, comp, mainHandler)
            bindMediaController(msm.getActiveSessions(comp).firstOrNull())
        }.onFailure { Log.w(TAG, "media session observer unavailable", it) }
    }

    private fun teardownMediaObserver() {
        runCatching { trackedController?.unregisterCallback(mediaCallback) }
        trackedController = null
        runCatching { mediaSessionManager?.removeOnActiveSessionsChangedListener(sessionsListener) }
        mediaSessionManager = null
    }

    private fun bindMediaController(next: MediaController?) {
        if (trackedController?.sessionToken == next?.sessionToken && next != null) {
            syncActiveMediaSession()
            return
        }
        runCatching { trackedController?.unregisterCallback(mediaCallback) }
        trackedController = next
        if (next != null) {
            runCatching { next.registerCallback(mediaCallback, mainHandler) }
        }
        syncActiveMediaSession()
    }

    private fun syncActiveMediaSession() {
        val ctrl = trackedController
        if (ctrl == null) {
            PhoneQuickController.updateMediaState(this, "", "", "", false)
            return
        }
        val meta = ctrl.metadata
        val title =
            meta?.getString(MediaMetadata.METADATA_KEY_TITLE)
                ?: meta?.getString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE)
                ?: ""
        val artist =
            meta?.getString(MediaMetadata.METADATA_KEY_ARTIST)
                ?: meta?.getString(MediaMetadata.METADATA_KEY_ALBUM_ARTIST)
                ?: meta?.getString(MediaMetadata.METADATA_KEY_AUTHOR)
                ?: ""
        val app = appLabel(ctrl.packageName)
        val state = ctrl.playbackState?.state ?: PlaybackState.STATE_NONE
        val playing =
            state == PlaybackState.STATE_PLAYING || state == PlaybackState.STATE_BUFFERING
        PhoneQuickController.updateMediaState(this, title, artist, app, playing)
    }

    private fun dispatchMediaNow(cmd: String): Boolean {
        val comp = ComponentName(this, NotificationRelay::class.java)
        val ctrl =
            trackedController
                ?: runCatching { mediaSessionManager?.getActiveSessions(comp)?.firstOrNull() }.getOrNull()
                ?: return false
        val tc = ctrl.transportControls
        return when (cmd.trim().lowercase()) {
            "play_pause" -> {
                val playing = ctrl.playbackState?.state == PlaybackState.STATE_PLAYING
                if (playing) tc.pause() else tc.play()
                true
            }
            "play" -> {
                tc.play()
                true
            }
            "pause" -> {
                tc.pause()
                true
            }
            "next" -> {
                tc.skipToNext()
                true
            }
            "prev" -> {
                tc.skipToPrevious()
                true
            }
            else -> false
        }
    }

    private fun replyDirectNow(
        keyOrPkg: String,
        replyText: String,
    ): Boolean {
        val needle = keyOrPkg.trim()
        val text = replyText.trim().take(NOTIF_MAX_REPLY)
        if (needle.isEmpty() || text.isEmpty()) return false
        val active = runCatching { activeNotifications?.toList().orEmpty() }.getOrDefault(emptyList())
        val sbn =
            active.firstOrNull { it.key == needle }
                ?: active
                    .filter { it.packageName == needle }
                    .maxByOrNull { it.postTime }
                ?: return false
        val actionPair =
            sbn.notification.actions
                .orEmpty()
                .firstNotNullOfOrNull { act ->
                    val ri = act.remoteInputs?.firstOrNull { it.allowFreeFormInput }
                    if (act.actionIntent != null && ri != null) act to ri else null
                } ?: return false
        return runCatching {
            val (act, remote) = actionPair
            val fillIn = Intent()
            val results = Bundle().apply { putCharSequence(remote.resultKey, text) }
            RemoteInput.addResultsToIntent(arrayOf(remote), fillIn, results)
            act.actionIntent.send(this, 0, fillIn)
            true
        }.getOrDefault(false)
    }

    private fun handleCallActionNow(accept: Boolean): Boolean {
        val active = runCatching { activeNotifications?.toList().orEmpty() }.getOrDefault(emptyList())
        val callSbn =
            active.firstOrNull { it.notification.category == Notification.CATEGORY_CALL }
                ?: return false
        val keywords =
            if (accept) {
                listOf("answer", "accept", "接听", "通话")
            } else {
                listOf("decline", "reject", "hang", "end", "dismiss", "挂断", "拒绝", "结束")
            }
        val matched =
            callSbn.notification.actions
                .orEmpty()
                .firstOrNull { act ->
                    val t = act.title?.toString()?.lowercase().orEmpty()
                    act.actionIntent != null && keywords.any { kw -> t.contains(kw) }
                } ?: return false
        return runCatching {
            matched.actionIntent.send()
            true
        }.getOrDefault(false)
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        val notification = sbn.notification
        if (isMedia(notification)) {
            syncActiveMediaSession()
        }
        if (notification.category == Notification.CATEGORY_CALL) {
            activeCallKey = sbn.key
            val caller =
                notification.extras.text(Notification.EXTRA_TITLE)
                    .ifEmpty { appLabel(sbn.packageName) }
            val ongoing = (notification.flags and Notification.FLAG_ONGOING_EVENT) != 0
            PhoneQuickController.updateCallState(
                this,
                if (ongoing && notification.actions.orEmpty().size <= 1) "active" else "ringing",
                caller,
            )
        }
        val targets = SyncService.notificationLinks()
        if (targets.isEmpty()) return
        val isLiveUpdate = isLiveUpdateNotification(notification)
        val ranking = ranking(sbn)
        if (!worthMirroring(sbn, ranking, isLiveUpdate)) return

        val hide = Settings.hideNotificationContent
        val title = notification.extras.text(Notification.EXTRA_TITLE).take(NOTIF_MAX_TITLE)
        val body = notification.extras.text(Notification.EXTRA_TEXT)
            .ifEmpty { notification.extras.text(Notification.EXTRA_BIG_TEXT) }
            .take(NOTIF_MAX_TEXT)
        val messageRecords = if (hide) emptyList() else messagingMessages(notification)
        val messageDescs = textMessages(messageRecords)
        val progressMax = notification.extras.getInt(Notification.EXTRA_PROGRESS_MAX, 0).coerceAtLeast(0)
        val progress = if (progressMax > 0) {
            notification.extras.getInt(Notification.EXTRA_PROGRESS, 0).coerceIn(0, progressMax)
        } else {
            0
        }
        val progressIndeterminate = notification.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE, false)
        val isProgressCategory = notification.category == Notification.CATEGORY_PROGRESS
        val progressStatus = if (hide) {
            ""
        } else {
            notification.extras.text(Notification.EXTRA_SUB_TEXT)
                .ifEmpty { notification.extras.text(Notification.EXTRA_INFO_TEXT) }
                .take(NOTIF_MAX_PROGRESS_STATUS)
        }
        // Nothing to render. A media-session or completely empty notification lands here.
        if (title.isEmpty() && body.isEmpty() && messageDescs.isEmpty()) return

        val outTitle = if (hide) HIDDEN_TITLE else title
        val outBody = if (hide) "" else body
        val actionDescs = if (hide) emptyList() else actions(notification)
        val nowElapsed = SystemClock.elapsedRealtime()
        val snapshot = NotificationSnapshot(
            postTime = sbn.postTime,
            title = outTitle,
            body = outBody,
            messages = messageDescs,
            actions = actionDescs,
            progress = if (hide) 0 else progress,
            progressMax = if (hide) 0 else progressMax,
            progressIndeterminate = if (hide) false else progressIndeterminate,
            isLiveUpdate = isLiveUpdate,
            progressStatus = progressStatus,
            isProgressCategory = isProgressCategory,
            lastSentElapsedMs = nowElapsed,
        )
        val previous = posted[sbn.key]
        val onlyAlertOnce = (notification.flags and Notification.FLAG_ONLY_ALERT_ONCE) != 0
        val plan = decideNotificationDelivery(previous, snapshot, onlyAlertOnce, nowElapsed)
        when (plan) {
            DeliveryPlan.DROP_DUPLICATE -> {
                Log.d(TAG, "duplicate notification callback dropped for ${sbn.packageName}")
                return
            }
            DeliveryPlan.THROTTLED_PROGRESS -> {
                Log.d(TAG, "throttled intermediate progress update for ${sbn.packageName}")
                return
            }
            DeliveryPlan.SEND_UPDATE -> {
                posted[sbn.key] = snapshot
                val key = sbn.key
                Log.i(TAG, "notif update ${sbn.packageName} ${outTitle.take(40)} progress=$progress/$progressMax live=$isLiveUpdate")
                val updatePayload = NotifUpdate.newBuilder()
                    .setKey(key)
                    .setTitle(outTitle)
                    .setText(outBody)
                    .addAllMessages(messageDescs)
                    .setProgress(snapshot.progress)
                    .setProgressMax(snapshot.progressMax)
                    .setProgressIndeterminate(snapshot.progressIndeterminate)
                    .setIsLiveUpdate(snapshot.isLiveUpdate)
                    .setProgressStatus(snapshot.progressStatus)
                    .build()
                    .toByteArray()
                targets.forEach { (_, link) -> link.send(Kind.NOTIF_UPDATE, updatePayload, "notif update", reportOffline = false) }
                return
            }
            DeliveryPlan.SEND_NEW, DeliveryPlan.SEND_NEW_SILENT -> {
                posted[sbn.key] = snapshot
            }
        }

        val suppressPopup = plan == DeliveryPlan.SEND_NEW_SILENT
        val key = sbn.key
        val packageName = sbn.packageName
        val tag = sbn.tag.orEmpty()
        val groupKey = notification.group.orEmpty()
        val timestampMs = sbn.postTime
        Log.i(TAG, "notif out $packageName ${outTitle.take(40)} messages=${messageDescs.size} progress=$progress/$progressMax live=$isLiveUpdate silent=$suppressPopup")
        // Keep the platform callback short. PackageManager/Icon loading and PNG encoding can
        // block while the phone is dozing, and NotificationListenerService callbacks run on the
        // main thread. Link builds this payload on its existing serialized sender thread.
        for ((desktopId, link) in targets) link.send(Kind.NOTIF_NEW, "notif", reportOffline = false) {
            val new = NotifNew.newBuilder()
                .setKey(key)
                .setPackage(packageName)
                .setAppName(appLabel(packageName))
                .setTag(tag)
                .setGroupKey(groupKey)
                .setTitle(outTitle)
                .setText(outBody)
                .setTimestampMs(timestampMs)
                .addAllMessages(messageDescs)
                .setSuppressPopup(suppressPopup)
                .setProgress(snapshot.progress)
                .setProgressMax(snapshot.progressMax)
                .setProgressIndeterminate(snapshot.progressIndeterminate)
                .setIsLiveUpdate(snapshot.isLiveUpdate)
                .setProgressStatus(snapshot.progressStatus)
            // A contact photo is content too, so hiding covers it. The app icon is not — it
            // says no more than the source-app line already does.
            if (!hide) face(notification, messageRecords)?.let {
                new.largeIconPng = ByteString.copyFrom(it)
            }
            new.addAllActions(actionDescs)
            // Marked sent even when the rasterise fails: the same package will fail the same
            // way, and retrying it on every notification buys nothing but the work.
            val firstIcon = synchronized(iconSent) {
                iconSent.put(desktopId + "|" + packageName, true) == null
            }
            if (firstIcon) {
                appIcon(packageName)?.let { new.appIconPng = ByteString.copyFrom(it) }
            }
            new.build().toByteArray()
        }
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        if (!shouldForwardNotificationRemoval(packageName, sbn.packageName)) return
        // Removed unconditionally: a key we never posted is absent anyway, and letting
        // the desktop hide a toast it does not have is harmless.
        posted.remove(sbn.key)
        if (sbn.key == activeCallKey || sbn.notification.category == Notification.CATEGORY_CALL) {
            activeCallKey = null
            PhoneQuickController.updateCallState(this, "idle", "")
        }
        if (isMedia(sbn.notification)) {
            syncActiveMediaSession()
        }
        val targets = SyncService.connectedLinks()
        if (targets.isEmpty()) return
        val remove = NotifRemove.newBuilder()
            .setKey(sbn.key).setTag(sbn.tag.orEmpty()).setPackage(sbn.packageName).build()
        targets.forEach { (_, link) -> link.send(Kind.NOTIF_REMOVE, remove.toByteArray(), "notif remove", reportOffline = false) }
    }

    override fun onDestroy() {
        if (live === this) live = null
        super.onDestroy()
    }

    /**
     * Describes only what Windows can safely render: bounded labels, original Android action index,
     * and at most one free-form remote-input key per action. PendingIntents never leave Android.
     */
    private fun actions(notification: Notification): List<NotifActionDesc> =
        notification.actions.orEmpty()
            .mapIndexedNotNull { index, action ->
                val label = action.title?.toString()?.trim().orEmpty().take(NOTIF_MAX_ACTION_LABEL)
                if (label.isEmpty() || action.actionIntent == null) return@mapIndexedNotNull null
                val remote = action.remoteInputs?.firstOrNull { it.allowFreeFormInput }
                NotifActionDesc.newBuilder()
                    .setLabel(label)
                    .setIndex(index)
                    .setHasRemoteInput(remote != null)
                    .setResultKey(remote?.resultKey.orEmpty())
                    .build()
            }
            .take(NOTIF_MAX_ACTIONS)

    /**
     * Executes against the current StatusBarNotification. The echoed label/result key rejects a
     * stale Windows toast if the posting app reused the same key but changed its action list.
     * This binder query happens only on an actual user click, never while idle.
     */
    private fun performNow(request: NotifAction) {
        val sbn = runCatching { activeNotifications?.firstOrNull { it.key == request.key } }
            .onFailure { Log.w(TAG, "could not resolve notification action", it) }
            .getOrNull()
        if (sbn == null) {
            Log.i(TAG, "notification action dropped; ${request.key.take(48)} is no longer active")
            return
        }
        val action = sbn.notification.actions?.getOrNull(request.actionIndex)
        if (action == null) {
            Log.w(TAG, "notification action ${request.actionIndex} no longer exists")
            return
        }
        val currentLabel = action.title?.toString()?.trim().orEmpty().take(NOTIF_MAX_ACTION_LABEL)
        if (currentLabel != request.actionLabel) {
            Log.w(TAG, "notification action changed since it was mirrored; refusing stale click")
            return
        }

        val remote = action.remoteInputs?.firstOrNull { it.allowFreeFormInput }
        if (remote?.resultKey.orEmpty() != request.resultKey) {
            Log.w(TAG, "notification reply target changed since it was mirrored; refusing stale click")
            return
        }

        runCatching {
            if (remote != null) {
                val fillIn = Intent()
                val results = Bundle().apply {
                    putCharSequence(remote.resultKey, request.replyText.take(NOTIF_MAX_REPLY))
                }
                RemoteInput.addResultsToIntent(arrayOf(remote), fillIn, results)
                action.actionIntent.send(this, 0, fillIn)
            } else {
                action.actionIntent.send()
            }
        }.onSuccess {
            Log.i(TAG, "notification action executed: ${request.actionLabel.take(40)}")
        }.onFailure {
            Log.w(TAG, "notification action failed", it)
        }
    }

    /**
     * Ongoing notifications are the persistent kind — media transports, other apps'
     * foreground services, download progress bars. They are not events, so mirroring
     * them would leave permanent toasts. Group summaries duplicate their children.
     */
    private fun dismissNow(key: String) {
        if (key.isEmpty()) return
        posted.remove(key)
        runCatching { cancelNotification(key) }
            .onSuccess { Log.i(TAG, "dismissed notification on phone: ${key.take(48)}") }
            .onFailure { Log.w(TAG, "could not dismiss notification on phone", it) }
    }

    private fun isLiveUpdateNotification(notification: Notification): Boolean {
        if ((notification.flags and FLAG_PROMOTED_ONGOING) != 0) return true
        val template = notification.extras.getString(Notification.EXTRA_TEMPLATE).orEmpty()
        if (template.contains("ProgressStyle", ignoreCase = true)) return true
        if (Build.VERSION.SDK_INT >= 36) {
            val promotable = runCatching { notification.hasPromotableCharacteristics() }.getOrDefault(false)
            if (promotable) return true
        }
        return false
    }

    private fun worthMirroring(
        sbn: StatusBarNotification,
        ranking: NotificationListenerService.Ranking?,
        isLiveUpdate: Boolean,
    ): Boolean {
        if (sbn.packageName == packageName) return false // our own ongoing link notice
        if (Settings.isNotificationAppMuted(sbn.packageName)) return false
        val notification = sbn.notification
        val flags = notification.flags
        if (flags and Notification.FLAG_ONGOING_EVENT != 0 && !isLiveUpdate) return false
        if (flags and Notification.FLAG_GROUP_SUMMARY != 0) return false
        if (isMedia(notification)) return false
        if (isSilent(ranking)) return false
        return true
    }

    /**
     * A now-playing notification, which is a remote control rather than an event.
     *
     * The ongoing flag catches most of them, but not all: a scrobbler or a player that
     * refreshes its notification per track posts a fresh, non-ongoing one each time, which
     * would be a toast per song. The media session extra is the definitive marker — it is what
     * `MediaStyle` puts there and what the shade itself keys its player UI off.
     */
    private fun isMedia(notification: Notification): Boolean =
        notification.category == Notification.CATEGORY_TRANSPORT ||
            notification.extras.containsKey(Notification.EXTRA_MEDIA_SESSION)

    /**
     * Posted below [NotificationManager.IMPORTANCE_DEFAULT], which is Android's own definition
     * of silent: it makes no sound on the phone and sits quietly in the shade.
     *
     * Something the phone deliberately declined to interrupt for has not earned a toast on the
     * desktop either. Read off the ranking map the platform hands the listener, so it costs no
     * binder call — asking the channel its importance would be one per notification.
     *
     * A key missing from the map mirrors, rather than being dropped: not knowing is not a
     * reason to lose a message.
     */
    private fun ranking(sbn: StatusBarNotification): NotificationListenerService.Ranking? {
        val ranking = NotificationListenerService.Ranking()
        return ranking.takeIf { currentRanking.getRanking(sbn.key, it) }
    }

    private fun isSilent(ranking: NotificationListenerService.Ranking?): Boolean =
        ranking?.importance?.let { it < NotificationManager.IMPORTANCE_DEFAULT } ?: false

    /** Falls back to the package name, which is still better than an empty toast source. */
    @Suppress("DEPRECATION")
    private fun appLabel(pkg: String): String = runCatching {
        val info = if (Build.VERSION.SDK_INT >= 33) {
            packageManager.getApplicationInfo(pkg, PackageManager.ApplicationInfoFlags.of(0))
        } else {
            packageManager.getApplicationInfo(pkg, 0)
        }
        packageManager.getApplicationLabel(info).toString()
    }.getOrDefault(pkg)

    /**
     * Reconstructs the public MessagingStyle records already embedded in the notification.
     * This is event-local work only: no active-notification query, shortcut lookup or provider read.
     */
    @Suppress("DEPRECATION")
    private fun messagingMessages(notification: Notification): List<Notification.MessagingStyle.Message> =
        runCatching {
            if (Build.VERSION.SDK_INT >= 30) {
                notification.extras
                    .getParcelableArray(Notification.EXTRA_MESSAGES)
                    ?.let(Notification.MessagingStyle.Message::getMessagesFromBundleArray)
                    .orEmpty()
            } else {
                legacyMessagingMessages(notification, this@NotificationRelay)
            }
        }.getOrDefault(emptyList())

    /**
     * Sends only the newest few human-readable messages. Keeping this tiny is deliberate: the
     * notification also carries up to two PNGs in one Noise frame, and conversation history must
     * never be able to disconnect the clipboard by overflowing that frame.
     */
    private fun textMessages(records: List<Notification.MessagingStyle.Message>): List<TextMessage> =
        records.mapNotNull { message ->
            val text = message.text?.toString()?.trim().orEmpty().take(NOTIF_MAX_MESSAGE_TEXT)
            if (text.isEmpty()) return@mapNotNull null
            TextMessage.newBuilder()
                .setSender(
                    message.senderPerson?.name?.toString()?.trim().orEmpty()
                        .take(NOTIF_MAX_MESSAGE_SENDER),
                )
                .setText(text)
                .build()
        }.takeLast(NOTIF_MAX_MESSAGES)

    /**
     * The face for the toast, when the notification has one.
     *
     * The notification's large icon wins when present. Conversation-aware apps do not all fill it,
     * though: a genuine Nagram X notification on the target device had `largeIcon=null` while still
     * carrying `Notification.EXTRA_MESSAGES`. The platform's public
     * [Notification.MessagingStyle.Message.getMessagesFromBundleArray] reconstructs those message
     * records without AndroidX, and each message exposes its sender [android.app.Person] and icon.
     * The newest sender icon is therefore the fallback.
     *
     * This remains event-driven and in-memory. No shortcut query, provider read, timer, hidden API,
     * reflection, or background lookup is added.
     *
     * Caught, because this is another app's [Icon] pointing at another app's resources and
     * a notification must not be able to bring the listener down. A resource-type icon
     * remembers the package that created it, so `loadDrawable` resolves it against that
     * package and needs no context beyond ours.
     */
    @Suppress("DEPRECATION")
    private fun face(
        notification: Notification,
        messageRecords: List<Notification.MessagingStyle.Message>,
    ): ByteArray? = runCatching {
        val messageIcon = messageRecords.asReversed()
            .firstNotNullOfOrNull { message -> message.senderPerson?.icon }
        val icon = notification.getLargeIcon() ?: messageIcon
        icon?.loadDrawable(this)?.let { png(it) }
    }.getOrNull()

    private fun appIcon(pkg: String): ByteArray? =
        runCatching { png(packageManager.getApplicationIcon(pkg)) }.getOrNull()

    /**
     * Rasterises to a square PNG, or null if it came out over [ICON_MAX_BYTES].
     *
     * Runs on Link's existing sender thread so the notification callback never blocks on
     * resource loading or PNG encoding while the phone is dozing.
     */
    private fun png(drawable: Drawable): ByteArray? {
        val bitmap = Bitmap.createBitmap(ICON_PX, ICON_PX, Bitmap.Config.ARGB_8888)
        // Aspect preserved and centred. A vector with no intrinsic size reports -1, which
        // coerces to a square and fills the canvas; a 4:3 contact photo stretched into a
        // square instead would give everyone a wide face, and Windows then crops a circle
        // out of the middle of that.
        val w = drawable.intrinsicWidth.coerceAtLeast(1)
        val h = drawable.intrinsicHeight.coerceAtLeast(1)
        val scale = ICON_PX.toFloat() / maxOf(w, h)
        val dw = (w * scale).toInt().coerceAtLeast(1)
        val dh = (h * scale).toInt().coerceAtLeast(1)
        drawable.setBounds(
            (ICON_PX - dw) / 2,
            (ICON_PX - dh) / 2,
            (ICON_PX + dw) / 2,
            (ICON_PX + dh) / 2,
        )
        drawable.draw(Canvas(bitmap))
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
        bitmap.recycle()
        val bytes = out.toByteArray()
        if (bytes.size > ICON_MAX_BYTES) {
            Log.i(TAG, "icon is ${bytes.size} B, past the frame budget; sending none")
            return null
        }
        return bytes
    }
}

/** Extras are `CharSequence`, sometimes spanned, and very often absent. */
private fun android.os.Bundle.text(key: String): String =
    getCharSequence(key)?.toString()?.trim().orEmpty()
