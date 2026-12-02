package com.conduit.sync

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.MediaStore
import android.telecom.TelecomManager
import android.telephony.SmsManager
import android.view.KeyEvent
import com.conduit.sync.proto.PluginControl
import com.conduit.sync.proto.TaskNotify
import com.google.protobuf.ByteString
import kotlin.math.roundToInt

/**
 * Event-driven phone state & quick-action controller for NectarLink-grade PC companion integration:
 * - Live Now Playing metadata & MediaSession transport control
 * - Live Flashlight (Torch) state & toggle via CameraManager.TorchCallback
 * - Live Ringer mode (`normal` / `vibrate` / `silent`) & Media Volume percentage
 * - Direct call placement (`ACTION_CALL` when granted) & incoming/active call control (`TelecomManager`)
 * - Silent background SMS delivery (`SmsManager` when granted) with graceful fallback
 * - Installed launcher apps catalog (`phone-apps.tsv`) for dedicated per-app desktop windows
 */
internal object PhoneQuickController {
    private val mainHandler by lazy { Handler(Looper.getMainLooper()) }

    @Volatile private var torchRegistered = false
    @Volatile private var torchCameraId: String? = null
    @Volatile var torchAvailable: Boolean = false
        private set
    @Volatile var torchOn: Boolean = false
        private set

    @Volatile var mediaTitle: String = ""
        private set
    @Volatile var mediaArtist: String = ""
        private set
    @Volatile var mediaApp: String = ""
        private set
    @Volatile var mediaPlaying: Boolean = false
        private set

    @Volatile var callState: String = "idle"
        private set
    @Volatile var callLabel: String = ""
        private set
    @Volatile var lastSmsStatus: String = ""
        private set

    private fun cleanLine(raw: String, maxLen: Int = 160): String =
        raw.replace(Regex("[\\t\\r\\n=]"), " ").trim().take(maxLen)

    fun ensureInitialized(context: Context) {
        if (torchRegistered) return
        val appCtx = context.applicationContext
        val cm = appCtx.getSystemService(CameraManager::class.java) ?: return
        runCatching {
            val backFlash =
                cm.cameraIdList.firstOrNull { id ->
                    val chars = cm.getCameraCharacteristics(id)
                    val hasFlash = chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true
                    val facing = chars.get(CameraCharacteristics.LENS_FACING)
                    hasFlash && facing == CameraCharacteristics.LENS_FACING_BACK
                } ?: cm.cameraIdList.firstOrNull { id ->
                    cm.getCameraCharacteristics(id).get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true
                }
            torchCameraId = backFlash
            torchAvailable = backFlash != null
            if (backFlash != null) {
                cm.registerTorchCallback(
                    object : CameraManager.TorchCallback() {
                        override fun onTorchModeChanged(
                            cameraId: String,
                            enabled: Boolean,
                        ) {
                            if (cameraId == torchCameraId && torchOn != enabled) {
                                torchOn = enabled
                                pushStateToConnectedPeers(appCtx)
                            }
                        }
                    },
                    mainHandler,
                )
                torchRegistered = true
            }
        }
    }

    fun updateMediaState(
        context: Context,
        title: String,
        artist: String,
        app: String,
        playing: Boolean,
    ) {
        val nextTitle = cleanLine(title, 140)
        val nextArtist = cleanLine(artist, 120)
        val nextApp = cleanLine(app, 80)
        if (mediaTitle == nextTitle &&
            mediaArtist == nextArtist &&
            mediaApp == nextApp &&
            mediaPlaying == playing
        ) {
            return
        }
        mediaTitle = nextTitle
        mediaArtist = nextArtist
        mediaApp = nextApp
        mediaPlaying = playing
        pushStateToConnectedPeers(context)
    }

    fun updateCallState(
        context: Context,
        state: String,
        label: String,
    ) {
        val nextState = state.trim().ifEmpty { "idle" }
        val nextLabel = cleanLine(label, 120)
        if (callState == nextState && callLabel == nextLabel) return
        callState = nextState
        callLabel = nextLabel
        pushStateToConnectedPeers(context)
    }

    fun buildStatePayload(context: Context): String {
        ensureInitialized(context)
        val audio = context.getSystemService(AudioManager::class.java)
        val ringer =
            when (audio?.ringerMode) {
                AudioManager.RINGER_MODE_SILENT -> "silent"
                AudioManager.RINGER_MODE_VIBRATE -> "vibrate"
                else -> "normal"
            }
        val maxVol = (audio?.getStreamMaxVolume(AudioManager.STREAM_MUSIC) ?: 15).coerceAtLeast(1)
        val curVol = (audio?.getStreamVolume(AudioManager.STREAM_MUSIC) ?: 0).coerceIn(0, maxVol)
        val volPct = ((curVol.toFloat() / maxVol.toFloat()) * 100f).roundToInt().coerceIn(0, 100)
        val effectiveCall =
            if (callState != "idle") {
                callState
            } else {
                when (audio?.mode) {
                    AudioManager.MODE_RINGTONE -> "ringing"
                    AudioManager.MODE_IN_CALL, AudioManager.MODE_IN_COMMUNICATION -> "active"
                    else -> "idle"
                }
            }
        val smsDirect =
            context.checkSelfPermission(Manifest.permission.SEND_SMS) == PackageManager.PERMISSION_GRANTED
        val callDirect =
            context.checkSelfPermission(Manifest.permission.CALL_PHONE) == PackageManager.PERMISSION_GRANTED

        return buildString(512) {
            append("media_title=").append(mediaTitle).append('\n')
            append("media_artist=").append(mediaArtist).append('\n')
            append("media_app=").append(mediaApp).append('\n')
            append("media_playing=").append(mediaPlaying).append('\n')
            append("torch_available=").append(torchAvailable).append('\n')
            append("torch_on=").append(torchOn).append('\n')
            append("ringer_mode=").append(ringer).append('\n')
            append("volume_pct=").append(volPct).append('\n')
            append("call_state=").append(effectiveCall).append('\n')
            append("call_label=").append(callLabel).append('\n')
            append("sms_direct=").append(smsDirect).append('\n')
            append("call_direct=").append(callDirect).append('\n')
            append("sms_status=").append(lastSmsStatus).append('\n')
            append("updated_ms=").append(System.currentTimeMillis()).append('\n')
        }
    }

    fun pushStateToLink(
        context: Context,
        link: Link,
    ) {
        val body = buildStatePayload(context)
        val reply =
            PluginControl
                .newBuilder()
                .setPluginId("remote-input")
                .setAction("state_reply")
                .setIrohAlpn("conduit/plugin/remote-input/1")
                .setPayload(ByteString.copyFromUtf8(body))
                .setTimestampMs(System.currentTimeMillis())
                .build()
        link.sendPluginControl(reply)
    }

    fun pushStateToConnectedPeers(context: Context) {
        val links = SyncService.connectedLinks()
        if (links.isEmpty()) return
        val body = buildStatePayload(context)
        val reply =
            PluginControl
                .newBuilder()
                .setPluginId("remote-input")
                .setAction("state_reply")
                .setIrohAlpn("conduit/plugin/remote-input/1")
                .setPayload(ByteString.copyFromUtf8(body))
                .setTimestampMs(System.currentTimeMillis())
                .build()
        links.forEach { (_, link) -> link.sendPluginControl(reply) }
    }

    fun buildInstalledAppsTsv(context: Context): String {
        val pm = context.packageManager
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val resolved =
            runCatching {
                if (Build.VERSION.SDK_INT >= 33) {
                    pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0L))
                } else {
                    @Suppress("DEPRECATION")
                    pm.queryIntentActivities(intent, 0)
                }
            }.getOrDefault(emptyList())

        val seen = HashSet<String>()
        val rows = ArrayList<Pair<String, String>>(resolved.size)
        for (info in resolved) {
            val pkg = info.activityInfo?.packageName?.trim().orEmpty()
            if (pkg.isEmpty() || pkg == context.packageName || !seen.add(pkg)) continue
            val label =
                runCatching { info.loadLabel(pm)?.toString().orEmpty() }
                    .getOrDefault("")
                    .replace(Regex("[\\t\\r\\n]"), " ")
                    .trim()
                    .ifEmpty { pkg }
            rows.add(label to pkg)
        }
        rows.sortBy { it.first.lowercase() }
        val sb = StringBuilder(4096)
        for ((label, pkg) in rows.take(150)) {
            val line = "$label\t$pkg\n"
            if (sb.length + line.length > 14 * 1024) break
            sb.append(line)
        }
        return sb.toString()
    }

    fun pushAppsToLink(
        context: Context,
        link: Link,
    ) {
        val tsv = buildInstalledAppsTsv(context)
        val reply =
            PluginControl
                .newBuilder()
                .setPluginId("screen-mirror")
                .setAction("apps_reply")
                .setIrohAlpn("conduit/plugin/screen-mirror/1")
                .setPayload(ByteString.copyFromUtf8(tsv))
                .setTimestampMs(System.currentTimeMillis())
                .build()
        link.sendPluginControl(reply)
    }

    fun setTorch(
        context: Context,
        mode: String,
    ): Boolean {
        ensureInitialized(context)
        val camId = torchCameraId ?: return false
        val cm = context.getSystemService(CameraManager::class.java) ?: return false
        val next =
            when (mode.trim().lowercase()) {
                "on", "true", "1" -> true
                "off", "false", "0" -> false
                else -> !torchOn
            }
        return runCatching {
            cm.setTorchMode(camId, next)
            torchOn = next
            pushStateToConnectedPeers(context)
            true
        }.getOrDefault(false)
    }

    fun setRinger(
        context: Context,
        mode: String,
    ): Boolean {
        val audio = context.getSystemService(AudioManager::class.java) ?: return false
        val target =
            when (mode.trim().lowercase()) {
                "silent" -> AudioManager.RINGER_MODE_SILENT
                "vibrate" -> AudioManager.RINGER_MODE_VIBRATE
                "normal", "sound", "ring" -> AudioManager.RINGER_MODE_NORMAL
                else -> return false
            }
        runCatching { audio.ringerMode = target }
        pushStateToConnectedPeers(context)
        return true
    }

    fun controlVolume(
        context: Context,
        arg: String,
    ): Boolean {
        val audio = context.getSystemService(AudioManager::class.java) ?: return false
        val trimmed = arg.trim().lowercase()
        when (trimmed) {
            "up" -> audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_RAISE, AudioManager.FLAG_SHOW_UI)
            "down" -> audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_LOWER, AudioManager.FLAG_SHOW_UI)
            "mute" -> audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_TOGGLE_MUTE, AudioManager.FLAG_SHOW_UI)
            else -> {
                val pct = trimmed.toIntOrNull()?.coerceIn(0, 100) ?: return false
                val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
                val level = ((pct / 100f) * max).roundToInt().coerceIn(0, max)
                audio.setStreamVolume(AudioManager.STREAM_MUSIC, level, AudioManager.FLAG_SHOW_UI)
            }
        }
        pushStateToConnectedPeers(context)
        return true
    }

    fun controlMedia(
        context: Context,
        cmd: String,
    ): Boolean {
        if (NotificationRelay.dispatchMediaTransport(cmd)) {
            mainHandler.postDelayed({ pushStateToConnectedPeers(context) }, 180L)
            return true
        }
        val audio = context.getSystemService(AudioManager::class.java) ?: return false
        val keyCode =
            when (cmd.trim().lowercase()) {
                "play_pause" -> KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
                "next" -> KeyEvent.KEYCODE_MEDIA_NEXT
                "prev" -> KeyEvent.KEYCODE_MEDIA_PREVIOUS
                else -> return false
            }
        val now = SystemClock.uptimeMillis()
        audio.dispatchMediaKeyEvent(KeyEvent(now, now, KeyEvent.ACTION_DOWN, keyCode, 0))
        audio.dispatchMediaKeyEvent(KeyEvent(now, now, KeyEvent.ACTION_UP, keyCode, 0))
        mainHandler.postDelayed({ pushStateToConnectedPeers(context) }, 180L)
        return true
    }

    fun launchCameraSnap(context: Context): Boolean {
        mainHandler.post {
            val camIntent =
                Intent(MediaStore.INTENT_ACTION_STILL_IMAGE_CAMERA)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            runCatching { context.startActivity(camIntent) }
        }
        return true
    }

    fun openAppOnPhone(
        context: Context,
        pkg: String,
    ): Boolean {
        val cleaned = pkg.trim()
        if (cleaned.isEmpty()) return false
        val launch = context.packageManager.getLaunchIntentForPackage(cleaned) ?: return false
        mainHandler.post {
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            runCatching { context.startActivity(launch) }
        }
        return true
    }

    @SuppressLint("MissingPermission")
    fun placeCall(
        context: Context,
        cleanNumber: String,
    ): Boolean {
        val hasDirect =
            context.checkSelfPermission(Manifest.permission.CALL_PHONE) == PackageManager.PERMISSION_GRANTED
        mainHandler.post {
            val uri = Uri.parse("tel:${Uri.encode(cleanNumber)}")
            val action = if (hasDirect) Intent.ACTION_CALL else Intent.ACTION_DIAL
            val intent = Intent(action, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            val started = runCatching { context.startActivity(intent) }.isSuccess
            if (!started && hasDirect) {
                runCatching {
                    context.startActivity(Intent(Intent.ACTION_DIAL, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                }
            }
            updateCallState(context, if (hasDirect) "active" else "idle", cleanNumber)
            DesktopAlerts.show(
                context,
                TaskNotify
                    .newBuilder()
                    .setId("call-${System.currentTimeMillis()}")
                    .setSource("Call companion")
                    .setTitle(if (hasDirect) "Calling $cleanNumber" else "Dial $cleanNumber")
                    .setBody(if (hasDirect) "Placed call from your PC" else "Opened phone dialer from your PC")
                    .setTag("conduit-dial")
                    .setTimestampMs(System.currentTimeMillis())
                    .build(),
                PeerCapabilities.snapshot.peerId.ifBlank { null },
            )
        }
        return true
    }

    @SuppressLint("MissingPermission")
    fun sendSms(
        context: Context,
        cleanNumber: String,
        body: String,
    ): Boolean {
        val text = body.take(1000)
        val hasDirect =
            context.checkSelfPermission(Manifest.permission.SEND_SMS) == PackageManager.PERMISSION_GRANTED
        if (hasDirect && text.isNotBlank()) {
            val sentDirect =
                runCatching {
                    val smsManager =
                        context.getSystemService(SmsManager::class.java)
                            ?: @Suppress("DEPRECATION") SmsManager.getDefault()
                    val parts = smsManager.divideMessage(text)
                    if (parts.size > 1) {
                        smsManager.sendMultipartTextMessage(cleanNumber, null, parts, null, null)
                    } else {
                        smsManager.sendTextMessage(cleanNumber, null, text, null, null)
                    }
                    true
                }.getOrDefault(false)
            if (sentDirect) {
                lastSmsStatus = cleanLine("Sent SMS to $cleanNumber", 100)
                pushStateToConnectedPeers(context)
                return true
            }
        }
        mainHandler.post {
            val smsIntent =
                Intent(Intent.ACTION_SENDTO, Uri.parse("smsto:${Uri.encode(cleanNumber)}"))
                    .putExtra("sms_body", text)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            runCatching { context.startActivity(smsIntent) }
            lastSmsStatus = cleanLine("Opened SMS composer for $cleanNumber", 100)
            pushStateToConnectedPeers(context)
        }
        return true
    }

    @SuppressLint("MissingPermission")
    fun handleCallControl(
        context: Context,
        accept: Boolean,
    ): Boolean {
        if (NotificationRelay.handleCallNotificationAction(accept)) {
            updateCallState(context, if (accept) "active" else "idle", callLabel)
            return true
        }
        val telecom = context.getSystemService(TelecomManager::class.java) ?: return false
        val ok =
            runCatching {
                if (accept) {
                    telecom.acceptRingingCall()
                    true
                } else {
                    @Suppress("DEPRECATION")
                    telecom.endCall()
                }
            }.getOrDefault(false)
        if (ok) {
            updateCallState(context, if (accept) "active" else "idle", if (accept) callLabel else "")
        }
        return ok
    }
}
