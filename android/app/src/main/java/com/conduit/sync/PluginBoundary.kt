package com.conduit.sync

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.conduit.sync.proto.CapabilityManifest
import com.conduit.sync.proto.PluginControl
import com.conduit.sync.proto.PluginDescriptor
import com.google.protobuf.ByteString
import java.io.File
import java.io.FileInputStream
import java.net.URLConnection
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

internal data class AddonSlotSpec(
    val id: String,
    val name: String,
    val packageName: String,
    val alpn: String,
    val capability: String,
    val summary: String,
)

internal data class AddonSlotStatus(
    val spec: AddonSlotSpec,
    val installed: Boolean,
    val signatureVerified: Boolean,
    val enabled: Boolean,
    val running: Boolean,
    val desktopReady: Boolean,
    val desktopRunning: Boolean = false,
)

internal data class DesktopCapabilitySnapshot(
    val peerId: String = "",
    val elevatedMode: String = "none",
    val capabilities: Set<String> = emptySet(),
    val readyAddons: Set<String> = emptySet(),
    val runningAddons: Set<String> = emptySet(),
)

internal object PeerCapabilities {
    var snapshot by mutableStateOf(DesktopCapabilitySnapshot())
        private set

    fun update(
        peerId: String,
        manifest: CapabilityManifest,
    ) {
        snapshot =
            DesktopCapabilitySnapshot(
                peerId = peerId,
                elevatedMode = manifest.elevatedMode.ifBlank { "none" },
                capabilities = manifest.capabilitiesList.take(64).toSet(),
                readyAddons =
                    manifest.pluginsList
                        .take(16)
                        .filter { it.enabled || it.installed }
                        .map { it.id }
                        .toSet(),
                runningAddons =
                    manifest.pluginsList
                        .take(16)
                        .filter { it.running }
                        .map { it.id }
                        .toSet(),
            )
    }

    fun reset() {
        snapshot = DesktopCapabilitySnapshot()
    }
}

/**
 * Out-of-process & built-in on-demand extension boundary for Android.
 *
 * Zero background threads or idle cost when unused:
 * - Screen Mirror & Camera stream run out-of-process on PC via scrcpy and can be started/stopped
 *   remotely from Android over PluginControl.
 * - Remote Input & Media, Call & SMS Dialer, and Remote Storage Browse execute strictly on demand
 *   when an authenticated peer sends a bounded PluginControl frame, while still supporting optional
 *   same-signer external add-on APKs (`com.conduit.addon.*`) via AIDL.
 */
internal object PluginBoundary {
    const val ACTION_BIND_ADDON = "com.conduit.sync.action.BIND_ADDON"
    const val AIDL_DESCRIPTOR = "com.conduit.sync.addon.IConduitAddon"
    private const val TRANSACTION_CONTROL = IBinder.FIRST_CALL_TRANSACTION
    private val mainHandler by lazy { Handler(Looper.getMainLooper()) }

    val CATALOG: List<AddonSlotSpec> =
        listOf(
            AddonSlotSpec(
                id = "audio-output",
                name = "Phone as Audio Output",
                packageName = "com.conduit.addon.audiooutput",
                alpn = "conduit/plugin/audio-output/1",
                capability = "plugin.audio-output",
                summary = "Stream your PC's audio directly to your phone speakers or headphones",
            ),
            AddonSlotSpec(
                id = "virtual-webcam",
                name = "Phone as Webcam",
                packageName = "com.conduit.addon.webcam",
                alpn = "conduit/plugin/virtual-webcam/1",
                capability = "plugin.virtual-webcam",
                summary = "Use your phone's camera on your PC",
            ),
            AddonSlotSpec(
                id = "telephony-sms",
                name = "SMS & Call Companion",
                packageName = "com.conduit.addon.telephony",
                alpn = "conduit/plugin/telephony-sms/1",
                capability = "plugin.telephony-sms",
                summary = "Dial numbers, compose texts from PC, and reply to incoming messages",
            ),
            AddonSlotSpec(
                id = "remote-input",
                name = "Remote Input & Media",
                packageName = "com.conduit.addon.remoteinput",
                alpn = "conduit/plugin/remote-input/1",
                capability = "plugin.remote-input",
                summary = "Control phone playback, volume, keyboard, and trackpad from PC",
            ),
            AddonSlotSpec(
                id = "cloud-files",
                name = "Remote Storage Browse",
                packageName = "com.conduit.addon.cloudfiles",
                alpn = "conduit/plugin/cloud-files/1",
                capability = "plugin.cloud-files",
                summary = "Browse your phone's folders from PC and download files on demand",
            ),
        )

    val CORE_CAPABILITIES: List<String> =
        listOf(
            "clipboard.text",
            "clipboard.image",
            "clipboard.files",
            "files.resumable",
            "notifications.mirror",
            "notifications.live_update",
            "handoff.url_geo_video",
            "device.battery",
            "device.ring",
            "transport.iroh_quic",
            "transport.usb_adb",
            "plugin.apk-installer",
        )

    private val activeConnections = ConcurrentHashMap<String, ServiceConnection>()

    internal data class VerifiedReceivedApk(
        val name: String,
        val uri: android.net.Uri?,
        val sha256Hex: String,
        val sizeBytes: Long,
        val receivedAtMs: Long,
    )

    private const val APK_INSTALL_TTL_MS = 30L * 60L * 1000L
    private const val MAX_VERIFIED_APKS = 16
    private val verifiedApksLock = Any()
    private val verifiedApks = ArrayDeque<VerifiedReceivedApk>()

    fun recordVerifiedApk(
        name: String,
        uri: android.net.Uri?,
        sha256Digest: ByteArray,
        sizeBytes: Long,
        nowMs: Long = System.currentTimeMillis(),
    ) {
        if (sha256Digest.size != 32 || sizeBytes <= 0L) return
        val hex = sha256Digest.joinToString("") { "%02x".format(it) }
        synchronized(verifiedApksLock) {
            pruneVerifiedApksLocked(nowMs)
            verifiedApks.removeAll { it.sha256Hex == hex }
            verifiedApks.addLast(VerifiedReceivedApk(name, uri, hex, sizeBytes, nowMs))
            while (verifiedApks.size > MAX_VERIFIED_APKS) {
                verifiedApks.removeFirst()
            }
        }
    }

    internal fun lookupVerifiedApk(
        sha256Hex: String,
        nowMs: Long = System.currentTimeMillis(),
    ): VerifiedReceivedApk? {
        val normalized = sha256Hex.trim().lowercase()
        if (normalized.length != 64 || !normalized.all { it in '0'..'9' || it in 'a'..'f' }) return null
        synchronized(verifiedApksLock) {
            pruneVerifiedApksLocked(nowMs)
            return verifiedApks.lastOrNull { it.sha256Hex == normalized }
        }
    }

    internal fun clearVerifiedApksForTest() {
        synchronized(verifiedApksLock) { verifiedApks.clear() }
    }

    private fun pruneVerifiedApksLocked(nowMs: Long) {
        while (verifiedApks.isNotEmpty() && nowMs - verifiedApks.first().receivedAtMs > APK_INSTALL_TTL_MS) {
            verifiedApks.removeFirst()
        }
    }

    internal data class ApkInstallRequest(
        val requestId: String,
        val sha256Hex: String,
        val filename: String,
    )

    internal fun parseApkInstallPayload(payloadStr: String): ApkInstallRequest? {
        val parts = payloadStr.split('\t', limit = 3)
        val requestId = parts.getOrNull(0).orEmpty().trim()
        val sha256Hex = parts.getOrNull(1).orEmpty().trim().lowercase()
        val filename = parts.getOrNull(2).orEmpty().trim()
        if (requestId.isEmpty() || requestId.length > 64) return null
        if (sha256Hex.length != 64 || !sha256Hex.all { it in '0'..'9' || it in 'a'..'f' }) return null
        return ApkInstallRequest(requestId, sha256Hex, filename)
    }

    private fun sanitizeSingleLine(raw: String): String =
        raw.replace(Regex("[\r\n\t]+"), " ").trim().take(400)

    private fun sendApkInstallResult(
        replyLink: Link?,
        requestId: String,
        ok: Boolean,
        method: String,
        detail: String,
    ) {
        if (replyLink == null) return
        val payload = "$requestId\t${if (ok) "1" else "0"}\t$method\t${sanitizeSingleLine(detail)}"
        val reply =
            PluginControl
                .newBuilder()
                .setPluginId("apk-installer")
                .setAction("install_result")
                .setPayload(ByteString.copyFromUtf8(payload))
                .setTimestampMs(System.currentTimeMillis())
                .build()
        replyLink.sendPluginControl(reply)
    }

    private fun installApkViaSu(
        context: Context,
        uri: android.net.Uri,
        sizeBytes: Long,
    ): Pair<Boolean, String>? {
        val suPaths = listOf("/system/bin/su", "/system/xbin/su", "/sbin/su", "/vendor/bin/su")
        val suBin = suPaths.firstOrNull { File(it).canExecute() } ?: "su"
        val proc =
            runCatching {
                ProcessBuilder(suBin, "-c", "cmd package install -r -S $sizeBytes")
                    .redirectErrorStream(true)
                    .start()
            }.getOrNull() ?: return null
        return runCatching {
            context.contentResolver.openInputStream(uri)?.use { src ->
                proc.outputStream.use { dst ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = src.read(buf)
                        if (n <= 0) break
                        dst.write(buf, 0, n)
                    }
                    dst.flush()
                }
            } ?: run {
                proc.destroyForcibly()
                return false to "Could not open APK input stream"
            }
            val out = proc.inputStream.bufferedReader().readText().trim()
            val finished = proc.waitFor(90L, TimeUnit.SECONDS)
            if (!finished) {
                proc.destroyForcibly()
                return false to "Root APK install timed out after 90s"
            }
            val exit = proc.exitValue()
            val ok = exit == 0 && out.contains("Success", ignoreCase = true)
            ok to out.ifBlank { if (ok) "Success" else "su exit $exit" }
        }.getOrElse { err ->
            runCatching { proc.destroyForcibly() }
            false to (err.message ?: "Root APK install failed")
        }
    }

    private fun handleApkInstaller(
        context: Context,
        action: String,
        payloadStr: String,
        replyLink: Link?,
    ): Boolean {
        if (action != "install_apk") return false
        val req = parseApkInstallPayload(payloadStr) ?: return false
        val record = lookupVerifiedApk(req.sha256Hex)
        val recordUri = record?.uri
        if (record == null || recordUri == null) {
            sendApkInstallResult(
                replyLink,
                req.requestId,
                ok = false,
                method = "rejected",
                detail = "APK was not recently received and SHA-256 verified by Conduit",
            )
            return true
        }
        val appCtx = context.applicationContext
        Thread({
            val verifyRes =
                runCatching {
                    val md = MessageDigest.getInstance("SHA-256")
                    var actualSize = 0L
                    appCtx.contentResolver.openInputStream(recordUri)?.use { input ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            md.update(buf, 0, n)
                            actualSize += n
                        }
                    } ?: error("Could not reopen verified APK from Downloads")
                    val digestHex = md.digest().joinToString("") { "%02x".format(it) }
                    digestHex to actualSize
                }
            val verified = verifyRes.getOrNull()
            if (verified == null || verified.first != req.sha256Hex || verified.second <= 0L) {
                sendApkInstallResult(
                    replyLink,
                    req.requestId,
                    ok = false,
                    method = "rejected",
                    detail = verifyRes.exceptionOrNull()?.message ?: "APK SHA-256 changed after receipt",
                )
                return@Thread
            }
            val actualSize = verified.second
            val suiOutcome = ElevatedMode.installApkViaBinderBlocking(appCtx, recordUri, actualSize)
            if (suiOutcome != null) {
                val method = if (ElevatedMode.isSuiAvailable(appCtx)) "sui" else "shizuku"
                sendApkInstallResult(replyLink, req.requestId, suiOutcome.first, method, suiOutcome.second)
                return@Thread
            }
            val suOutcome = installApkViaSu(appCtx, recordUri, actualSize)
            if (suOutcome != null) {
                sendApkInstallResult(replyLink, req.requestId, suOutcome.first, "su", suOutcome.second)
                return@Thread
            }
            sendApkInstallResult(
                replyLink,
                req.requestId,
                ok = false,
                method = "none",
                detail = "Neither Zygisk-Sui/Shizuku nor root su is available for unattended APK install",
            )
        }, "conduit-apk-install").apply {
            isDaemon = true
            start()
        }
        return true
    }

    fun isValidPluginId(id: String): Boolean = CATALOG.any { it.id == id.trim() }

    fun specFor(id: String): AddonSlotSpec? = CATALOG.firstOrNull { it.id == id.trim() }

    fun hasAllFilesAccess(): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            true
        }

    fun sha256Hex(bytes: ByteArray): String =
        MessageDigest
            .getInstance("SHA-256")
            .digest(bytes)
            .joinToString("") { "%02x".format(it) }

    fun verifySameSignature(
        hostCertDigests: Set<String>,
        candidateCertDigests: Set<String>,
    ): Boolean =
        hostCertDigests.isNotEmpty() &&
            candidateCertDigests.isNotEmpty() &&
            candidateCertDigests.all { it in hostCertDigests }

    private fun signingCertDigests(
        pm: PackageManager,
        packageName: String,
    ): Set<String> =
        runCatching {
            val info = pm.getPackageInfo(packageName, PackageManager.GET_SIGNING_CERTIFICATES)
            val signing = info.signingInfo ?: return emptySet()
            val signers =
                if (signing.hasMultipleSigners()) {
                    signing.apkContentsSigners
                } else {
                    signing.signingCertificateHistory
                }
            signers.orEmpty().map { sha256Hex(it.toByteArray()) }.toSet()
        }.getOrDefault(emptySet())

    fun inspectSlots(context: Context): List<AddonSlotStatus> {
        val pm = context.packageManager
        val hostDigests = signingCertDigests(pm, context.packageName)
        val resolvedPackages =
            runCatching {
                pm.queryIntentServices(Intent(ACTION_BIND_ADDON), 0)
                    .mapNotNull { it.serviceInfo?.packageName }
                    .toSet()
            }.getOrDefault(emptySet())
        val peerSnap = PeerCapabilities.snapshot
        val enabledSet = Settings.enabledAddons
        return CATALOG.map { spec ->
            val candidateInstalled =
                spec.packageName in resolvedPackages ||
                    runCatching { pm.getPackageInfo(spec.packageName, 0) != null }.getOrDefault(false)
            val verified =
                if (candidateInstalled) {
                    verifySameSignature(hostDigests, signingCertDigests(pm, spec.packageName))
                } else {
                    false
                }
            val builtInReady = true
            val deskRunning = spec.id in peerSnap.runningAddons
            AddonSlotStatus(
                spec = spec,
                installed = (candidateInstalled && verified) || builtInReady,
                signatureVerified = verified || builtInReady,
                enabled = spec.id in enabledSet,
                running = activeConnections.containsKey(spec.id) || deskRunning,
                desktopReady = spec.id in peerSnap.readyAddons,
                desktopRunning = deskRunning,
            )
        }
    }

    fun localCapabilityIds(context: Context): List<String> {
        val elev = ElevatedMode.inspect(context)
        val slots = inspectSlots(context)
        val out = ArrayList<String>(CORE_CAPABILITIES.size + 8)
        out.addAll(CORE_CAPABILITIES)
        if (elev.backgroundClipboardAllowed) out.add("elevated.background_clipboard")
        if (elev.sensitiveNotificationsAllowed) out.add("elevated.sensitive_notifications")
        slots.filter { it.enabled }.forEach { out.add(it.spec.capability) }
        return out
    }

    fun buildManifest(context: Context): CapabilityManifest {
        val elev = ElevatedMode.inspect(context)
        val slots = inspectSlots(context)
        val versionName =
            runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }
                .getOrNull()
                .orEmpty()
                .ifBlank { "0.1.56" }
        val caps = ArrayList<String>(CORE_CAPABILITIES.size + 8)
        caps.addAll(CORE_CAPABILITIES)
        if (elev.backgroundClipboardAllowed) caps.add("elevated.background_clipboard")
        if (elev.sensitiveNotificationsAllowed) caps.add("elevated.sensitive_notifications")
        slots.filter { it.enabled }.forEach { caps.add(it.spec.capability) }

        val descriptors =
            slots.map { slot ->
                PluginDescriptor
                    .newBuilder()
                    .setId(slot.spec.id)
                    .setName(slot.spec.name)
                    .setVersion(versionName)
                    .setTransport("aidl+iroh")
                    .setAlpn(slot.spec.alpn)
                    .setInstalled(slot.installed)
                    .setEnabled(slot.enabled)
                    .setRunning(slot.running)
                    .setSummary(slot.spec.summary)
                    .build()
            }
        return CapabilityManifest
            .newBuilder()
            .setPlatform("android")
            .setElevatedMode(elev.tier.wireName)
            .setBackgroundClipboard(elev.backgroundClipboardAllowed)
            .setSensitiveNotifications(elev.sensitiveNotificationsAllowed)
            .addAllCapabilities(caps)
            .addAllPlugins(descriptors)
            .setTimestampMs(System.currentTimeMillis())
            .build()
    }

    internal fun sanitizeRelativeStoragePath(raw: String): String {
        val cleaned = raw.trim().replace('\\', '/').trim('/')
        if (cleaned.isEmpty()) return ""
        val parts = cleaned.split('/').filter { it.isNotEmpty() && it != "." }
        if (parts.any { it == ".." }) return ""
        return parts.joinToString("/")
    }

    internal fun buildStorageListingTsv(rawRelPath: String): String {
        val rel = sanitizeRelativeStoragePath(rawRelPath)
        val extRoot = Environment.getExternalStorageDirectory()
        val rootCanonical = runCatching { extRoot.canonicalPath }.getOrDefault(extRoot.absolutePath)
        val target = if (rel.isEmpty()) extRoot else File(extRoot, rel)
        val targetCanonical = runCatching { target.canonicalPath }.getOrDefault("")
        if (targetCanonical.isEmpty() || !targetCanonical.startsWith(rootCanonical)) {
            return "PATH\t\t${if (hasAllFilesAccess()) "1" else "0"}\n"
        }
        val granted = hasAllFilesAccess()
        val children =
            runCatching { target.listFiles()?.toList().orEmpty() }
                .getOrDefault(emptyList())
                .filter { !it.name.startsWith(".") }
                .sortedWith(compareBy<File>({ !it.isDirectory }, { it.name.lowercase() }))
                .take(70)
        val sb = StringBuilder(2048)
        sb.append("PATH\t").append(rel.replace('\t', ' ')).append('\t').append(if (granted) "1" else "0").append('\n')
        if (children.isEmpty() && rel.isEmpty() && !granted) {
            for (preset in listOf("Download", "DCIM", "Pictures", "Documents", "Movies", "Music")) {
                val dir = File(extRoot, preset)
                if (dir.exists()) {
                    sb.append("DIR\t").append(preset).append("\t0\t").append(preset).append('\n')
                }
            }
            return sb.toString()
        }
        for (child in children) {
            val cleanName = child.name.replace(Regex("[\\t\\r\\n]"), " ").trim()
            if (cleanName.isEmpty()) continue
            val childRel = if (rel.isEmpty()) cleanName else "$rel/$cleanName"
            val kind = if (child.isDirectory) "DIR" else "FILE"
            val size = if (child.isFile) child.length().coerceAtLeast(0L) else 0L
            val mtime = child.lastModified().coerceAtLeast(0L)
            val line = "$kind\t$cleanName\t$size\t$childRel\t$mtime\n"
            if (sb.length + line.length > 14 * 1024) break
            sb.append(line)
        }
        return sb.toString()
    }

    fun pushStorageListingToLink(
        relPath: String,
        link: Link,
    ) {
        val tsv = buildStorageListingTsv(relPath)
        val reply =
            PluginControl
                .newBuilder()
                .setPluginId("cloud-files")
                .setAction("list_reply")
                .setIrohAlpn("conduit/plugin/cloud-files/1")
                .setPayload(ByteString.copyFromUtf8(tsv))
                .setTimestampMs(System.currentTimeMillis())
                .build()
        link.sendPluginControl(reply)
    }

    private fun handleRemoteInput(
        context: Context,
        action: String,
        payloadStr: String,
        replyLink: Link?,
    ): Boolean {
        if (!Settings.isAddonEnabled("remote-input")) {
            Settings.setAddonEnabled("remote-input", true)
        }
        return when (action) {
            "query_state" -> {
                if (replyLink != null) {
                    PhoneQuickController.pushStateToLink(context, replyLink)
                } else {
                    PhoneQuickController.pushStateToConnectedPeers(context)
                }
                true
            }
            "media" -> PhoneQuickController.controlMedia(context, payloadStr)
            "volume", "set_volume" -> PhoneQuickController.controlVolume(context, payloadStr)
            "set_torch" -> PhoneQuickController.setTorch(context, payloadStr)
            "set_ringer" -> PhoneQuickController.setRinger(context, payloadStr)
            "type_text" -> ClipboardAccessibilityService.injectText(context, payloadStr)
            "phone_key" -> ClipboardAccessibilityService.performPhoneKey(payloadStr)
            else -> false
        }
    }

    private fun handleTelephonySms(
        context: Context,
        action: String,
        payloadStr: String,
        replyLink: Link?,
    ): Boolean {
        if (!Settings.isAddonEnabled("telephony-sms")) {
            Settings.setAddonEnabled("telephony-sms", true)
        }
        when (action) {
            "query_state" -> {
                if (replyLink != null) {
                    PhoneQuickController.pushStateToLink(context, replyLink)
                } else {
                    PhoneQuickController.pushStateToConnectedPeers(context)
                }
                return true
            }
            "answer_call" -> return PhoneQuickController.handleCallControl(context, accept = true)
            "decline_call" -> return PhoneQuickController.handleCallControl(context, accept = false)
            "reply_notif" -> {
                val parts = payloadStr.split('\n', limit = 2)
                val key = parts.firstOrNull().orEmpty().trim()
                val text = parts.getOrNull(1).orEmpty().trim()
                return NotificationRelay.replyDirect(key, text)
            }
        }
        val lines = payloadStr.split('\n', limit = 2)
        val rawNumber = lines.firstOrNull().orEmpty().trim()
        val cleanNumber = rawNumber.filter { it.isDigit() || it in setOf('+', '*', '#', '-', ' ') }.trim()
        if (cleanNumber.isEmpty()) return false
        return when (action) {
            "dial" -> PhoneQuickController.placeCall(context, cleanNumber)
            "sms" -> PhoneQuickController.sendSms(context, cleanNumber, lines.getOrNull(1).orEmpty())
            else -> false
        }
    }

    private fun handleCloudFiles(
        control: PluginControl,
        action: String,
        payloadStr: String,
        replyLink: Link?,
    ): Boolean {
        if (!Settings.isAddonEnabled("cloud-files")) {
            Settings.setAddonEnabled("cloud-files", true)
        }
        if (replyLink == null) return false
        return when (action) {
            "list" -> {
                val tsv = buildStorageListingTsv(payloadStr)
                val reply =
                    PluginControl
                        .newBuilder()
                        .setPluginId("cloud-files")
                        .setAction("list_reply")
                        .setIrohAlpn(control.irohAlpn.ifBlank { "conduit/plugin/cloud-files/1" })
                        .setPayload(ByteString.copyFromUtf8(tsv))
                        .setTimestampMs(System.currentTimeMillis())
                        .build()
                replyLink.sendPluginControl(reply)
                true
            }

            "mkdir" -> {
                val rel = sanitizeRelativeStoragePath(payloadStr)
                if (rel.isEmpty()) return false
                val extRoot = Environment.getExternalStorageDirectory()
                val rootCanonical = runCatching { extRoot.canonicalPath }.getOrDefault(extRoot.absolutePath)
                val target = File(extRoot, rel)
                val targetCanonical = runCatching { target.canonicalPath }.getOrDefault("")
                if (!targetCanonical.startsWith(rootCanonical)) return false
                runCatching { target.mkdirs() }
                val parentRel = rel.substringBeforeLast('/', "")
                pushStorageListingToLink(parentRel, replyLink)
                true
            }

            "pull" -> {
                val rel = sanitizeRelativeStoragePath(payloadStr)
                if (rel.isEmpty()) return false
                val extRoot = Environment.getExternalStorageDirectory()
                val rootCanonical = runCatching { extRoot.canonicalPath }.getOrDefault(extRoot.absolutePath)
                val target = File(extRoot, rel)
                val targetCanonical = runCatching { target.canonicalPath }.getOrDefault("")
                if (!targetCanonical.startsWith(rootCanonical) || !target.isFile) return false
                val len = target.length()
                if (len <= 0L || len > MAX_FILE) return false
                val sha = runCatching { Files.computeSha256(target) }.getOrDefault(ByteArray(0))
                val mime = URLConnection.guessContentTypeFromName(target.name) ?: "application/octet-stream"
                replyLink.sendFile(
                    what = target.name,
                    sha256 = sha,
                ) {
                    Files.Source(Files.Meta(target.name, mime, len), FileInputStream(target))
                }
                true
            }

            "sync_folder" -> {
                val rel = sanitizeRelativeStoragePath(payloadStr)
                val extRoot = Environment.getExternalStorageDirectory()
                val rootCanonical = runCatching { extRoot.canonicalPath }.getOrDefault(extRoot.absolutePath)
                val dir = if (rel.isEmpty()) File(extRoot, "Download") else File(extRoot, rel)
                val dirCanonical = runCatching { dir.canonicalPath }.getOrDefault("")
                if (!dirCanonical.startsWith(rootCanonical) || !dir.isDirectory) return false
                val folderName = rel.ifEmpty { "Download" }
                val files =
                    runCatching { dir.listFiles()?.toList().orEmpty() }
                        .getOrDefault(emptyList())
                        .filter { it.isFile && !it.name.startsWith(".") && it.length() in 1L..(64L * 1024L * 1024L) }
                        .sortedByDescending { it.lastModified() }
                        .take(10)
                var totalBytes = 0L
                for (f in files) {
                    val len = f.length()
                    if (totalBytes + len > 160L * 1024L * 1024L) break
                    totalBytes += len
                    val sha = runCatching { Files.computeSha256(f) }.getOrDefault(ByteArray(0))
                    val mime = URLConnection.guessContentTypeFromName(f.name) ?: "application/octet-stream"
                    val relOut = sanitizeRelativeStoragePath("Conduit Phone/$folderName/${f.name}")
                    replyLink.sendFile(
                        what = f.name,
                        sha256 = sha,
                        relativePath = relOut,
                    ) {
                        Files.Source(Files.Meta(f.name, mime, len), FileInputStream(f))
                    }
                }
                val openReply =
                    PluginControl
                        .newBuilder()
                        .setPluginId("cloud-files")
                        .setAction("open_explorer")
                        .setIrohAlpn("conduit/plugin/cloud-files/1")
                        .setTimestampMs(System.currentTimeMillis())
                        .build()
                replyLink.sendPluginControl(openReply)
                true
            }

            else -> false
        }
    }

    fun dispatchControl(
        context: Context,
        control: PluginControl,
        replyLink: Link? = null,
    ): Boolean {
        val action = control.action.trim()
        val payloadStr = runCatching { control.payload.toStringUtf8() }.getOrDefault("")
        if (control.pluginId.trim() == "apk-installer") {
            return handleApkInstaller(context, action, payloadStr, replyLink)
        }
        val spec = specFor(control.pluginId) ?: return false

        when (spec.id) {
            "audio-output" -> {
                if (action == "stop") {
                    AudioOutputPlayer.stop()
                    return true
                }
                if (action == "start") {
                    Settings.setAddonEnabled("audio-output", true)
                    return true
                }
            }
            "virtual-webcam" -> {
                if (action == "snap_photo") {
                    return PhoneQuickController.launchCameraSnap(context)
                }
            }
            "remote-input" -> if (action in setOf("query_state", "media", "volume", "set_volume", "set_torch", "set_ringer", "type_text", "phone_key")) {
                return handleRemoteInput(context, action, payloadStr, replyLink)
            }
            "telephony-sms" -> if (action in setOf("query_state", "dial", "sms", "answer_call", "decline_call", "reply_notif")) {
                return handleTelephonySms(context, action, payloadStr, replyLink)
            }
            "cloud-files" -> if (action in setOf("list", "pull", "mkdir", "sync_folder")) {
                return handleCloudFiles(control, action, payloadStr, replyLink)
            }
        }

        if (action == "enable") {
            Settings.setAddonEnabled(spec.id, true)
            return true
        }
        if (action == "stop") {
            activeConnections.remove(spec.id)?.let { conn ->
                runCatching { context.applicationContext.unbindService(conn) }
            }
            return true
        }
        if (!Settings.isAddonEnabled(spec.id)) {
            Settings.setAddonEnabled(spec.id, true)
        }
        val pm = context.packageManager
        val hostDigests = signingCertDigests(pm, context.packageName)
        val addonDigests = signingCertDigests(pm, spec.packageName)
        if (!verifySameSignature(hostDigests, addonDigests)) return true

        val intent = Intent(ACTION_BIND_ADDON).setPackage(spec.packageName)
        val resolved = pm.resolveService(intent, 0)?.serviceInfo ?: return true
        intent.component = ComponentName(resolved.packageName, resolved.name)

        val latch = CountDownLatch(1)
        val binderRef = AtomicReference<IBinder?>(null)
        val conn =
            object : ServiceConnection {
                override fun onServiceConnected(
                    name: ComponentName?,
                    service: IBinder?,
                ) {
                    binderRef.set(service)
                    latch.countDown()
                }

                override fun onServiceDisconnected(name: ComponentName?) {
                    activeConnections.remove(spec.id)
                }
            }
        val appCtx = context.applicationContext
        val bound = runCatching { appCtx.bindService(intent, conn, Context.BIND_AUTO_CREATE) }.getOrDefault(false)
        if (!bound) return false
        return try {
            if (!latch.await(1_500L, TimeUnit.MILLISECONDS)) {
                runCatching { appCtx.unbindService(conn) }
                return false
            }
            val binder = binderRef.get() ?: run {
                runCatching { appCtx.unbindService(conn) }
                return false
            }
            val data = Parcel.obtain()
            val reply = Parcel.obtain()
            val ok =
                try {
                    data.writeInterfaceToken(AIDL_DESCRIPTOR)
                    data.writeString(spec.id)
                    data.writeString(action)
                    data.writeString(control.irohAlpn.ifBlank { spec.alpn })
                    data.writeByteArray(control.payload.toByteArray().take(16 * 1024).toByteArray())
                    binder.transact(TRANSACTION_CONTROL, data, reply, 0)
                } finally {
                    reply.recycle()
                    data.recycle()
                }
            if (action == "start" && ok) {
                activeConnections.put(spec.id, conn)?.let { prev ->
                    runCatching { appCtx.unbindService(prev) }
                }
            } else {
                runCatching { appCtx.unbindService(conn) }
            }
            ok
        } catch (_: Exception) {
            runCatching { appCtx.unbindService(conn) }
            false
        }
    }

    fun unbindAll(context: Context) {
        val appCtx = context.applicationContext
        val current = activeConnections.keys.toList()
        current.forEach { id ->
            activeConnections.remove(id)?.let { conn ->
                runCatching { appCtx.unbindService(conn) }
            }
        }
    }
}
