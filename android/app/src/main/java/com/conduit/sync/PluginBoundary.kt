package com.conduit.sync

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.IBinder
import android.os.Parcel
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.conduit.sync.proto.CapabilityManifest
import com.conduit.sync.proto.PluginControl
import com.conduit.sync.proto.PluginDescriptor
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
)

internal data class DesktopCapabilitySnapshot(
    val peerId: String = "",
    val elevatedMode: String = "none",
    val capabilities: Set<String> = emptySet(),
    val readyAddons: Set<String> = emptySet(),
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
                        .filter { it.enabled }
                        .map { it.id }
                        .toSet(),
            )
    }

    fun reset() {
        snapshot = DesktopCapabilitySnapshot()
    }
}

/**
 * Out-of-process add-on boundary for Android (`Phase 5`).
 *
 * Heavy codecs (screen mirror, virtual webcam) and store-restricted permissions (SMS/telephony)
 * live in optional separate APKs (`com.conduit.addon.*`) signed with the exact same certificate
 * as `com.conduit.sync`. Core Conduit discovers and binds them strictly on demand via AIDL
 * (`com.conduit.sync.addon.IConduitAddon`), keeping 0 MB idle footprint when unused.
 */
internal object PluginBoundary {
    const val ACTION_BIND_ADDON = "com.conduit.sync.action.BIND_ADDON"
    const val AIDL_DESCRIPTOR = "com.conduit.sync.addon.IConduitAddon"
    private const val TRANSACTION_CONTROL = IBinder.FIRST_CALL_TRANSACTION

    val CATALOG: List<AddonSlotSpec> =
        listOf(
            AddonSlotSpec(
                id = "screen-mirror",
                name = "Screen Mirror & Audio",
                packageName = "com.conduit.addon.screenmirror",
                alpn = "conduit/plugin/screen-mirror/1",
                capability = "plugin.screen-mirror",
                summary = "MediaProjection H.264/Opus stream over dedicated iroh QUIC ALPN",
            ),
            AddonSlotSpec(
                id = "virtual-webcam",
                name = "Phone as Webcam & Mic",
                packageName = "com.conduit.addon.webcam",
                alpn = "conduit/plugin/virtual-webcam/1",
                capability = "plugin.virtual-webcam",
                summary = "Camera2 + microphone capture add-on isolated from core sync service",
            ),
            AddonSlotSpec(
                id = "telephony-sms",
                name = "SMS & Call Companion",
                packageName = "com.conduit.addon.telephony",
                alpn = "conduit/plugin/telephony-sms/1",
                capability = "plugin.telephony-sms",
                summary = "Same-signature SMS & call-state add-on keeping core APK Play-clean",
            ),
            AddonSlotSpec(
                id = "remote-input",
                name = "Remote Input & Media",
                packageName = "com.conduit.addon.remoteinput",
                alpn = "conduit/plugin/remote-input/1",
                capability = "plugin.remote-input",
                summary = "Touchpad, keyboard, and MediaSession transport controls",
            ),
            AddonSlotSpec(
                id = "cloud-files",
                name = "Remote Storage Browse",
                packageName = "com.conduit.addon.cloudfiles",
                alpn = "conduit/plugin/cloud-files/1",
                capability = "plugin.cloud-files",
                summary = "On-demand folder tree provider over isolated QUIC stream",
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
        )

    private val activeConnections = ConcurrentHashMap<String, ServiceConnection>()

    fun isValidPluginId(id: String): Boolean = CATALOG.any { it.id == id.trim() }

    fun specFor(id: String): AddonSlotSpec? = CATALOG.firstOrNull { it.id == id.trim() }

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
        val peerReady = PeerCapabilities.snapshot.readyAddons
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
            AddonSlotStatus(
                spec = spec,
                installed = candidateInstalled && verified,
                signatureVerified = verified,
                enabled = spec.id in enabledSet,
                running = activeConnections.containsKey(spec.id),
                desktopReady = spec.id in peerReady,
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
                .ifBlank { "0.1.34" }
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

    fun dispatchControl(
        context: Context,
        control: PluginControl,
    ): Boolean {
        val spec = specFor(control.pluginId) ?: return false
        val action = control.action.trim()
        if (action == "stop") {
            activeConnections.remove(spec.id)?.let { conn ->
                runCatching { context.applicationContext.unbindService(conn) }
            }
            return true
        }
        if (!Settings.isAddonEnabled(spec.id)) return false
        val pm = context.packageManager
        val hostDigests = signingCertDigests(pm, context.packageName)
        val addonDigests = signingCertDigests(pm, spec.packageName)
        if (!verifySameSignature(hostDigests, addonDigests)) return false

        val intent = Intent(ACTION_BIND_ADDON).setPackage(spec.packageName)
        val resolved = pm.resolveService(intent, 0)?.serviceInfo ?: return false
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
