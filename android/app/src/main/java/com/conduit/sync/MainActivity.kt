package com.conduit.sync

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.GetContent
import androidx.activity.result.contract.ActivityResultContracts.GetMultipleContents
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import android.view.HapticFeedbackConstants
import android.widget.Toast
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import android.provider.Settings as AndroidSettings

private const val TAG = "conduit.ui"
private const val OPPO_APP_FREEZE_FEATURE = "oplus.software.pms_app_frozen"
private const val OPPO_APP_DISABLE_FEATURE = "oppo.appdisable.support"

/** What the one screen has to say. */
enum class LinkState(
    val label: String,
) {
    Idle("Not linked"),
    Discovering("Looking for the desktop"),

    /** Relay is reachable and this socket is parked without polling until the desktop appears. */
    Waiting("Offline · auto reconnect on"),

    /** Down, with an attempt already scheduled. See `SyncService.scheduleRetry`. */
    Retrying("Reconnecting"),
    Pairing("Pairing on LAN"),
    Connected("Linked"),

    /** The user disconnected this computer on its own; no socket, retry or notification runs. */
    Paused("Paused"),
}

/** Discovery and retry are still an active user request and therefore must remain stoppable. */
internal fun isLinkRequestedState(state: LinkState): Boolean = state != LinkState.Idle && state != LinkState.Paused

/**
 * The screen's whole state. Snapshot state rather than a flow because writes come from
 * [Link]'s threads and Compose already handles that; a repository layer for four
 * fields would be scaffolding.
 */
object LinkStatus {
    var state by mutableStateOf(LinkState.Idle)

    /**
     * The peer's fingerprint, not a device name — it is what [Link] hands to `onState`,
     * and it is the value compared by eye against the desktop when pairing.
     */
    var peer by mutableStateOf<String?>(null)

    /**
     * The desktop's own name for itself, which is the one thing here a human recognises.
     * Survives a restart, so it is on screen before the first session of the day connects.
     */
    var peerName by mutableStateOf<String?>(null)

    /** Persisted desktop id, separate from the fingerprint of the currently live session. */
    var pairedDeviceId by mutableStateOf<String?>(null)

    /** Durable identities with per-device live state; each connection is independent. */
    var devices by mutableStateOf<List<ConnectedDevice>>(emptyList())
    var selectedDeviceId by mutableStateOf<String?>(null)
    var relayPhones by mutableStateOf<List<RelayPhone>>(emptyList())

    /** True only during the explicit two-minute same-LAN pairing window. */
    var pairing by mutableStateOf(false)
    var phonePairHostCode by mutableStateOf<String?>(null)

    /** "LAN", "Relay" or "Direct": which route the current attempt is taking. */
    var path by mutableStateOf<String?>(null)
    var fingerprint by mutableStateOf("-- : -- : -- : -- : -- : -- : -- : --")
}

data class ConnectedDevice(
    val id: String,
    val name: String,
    val state: LinkState,
    val path: String,
    val enabled: Boolean = true,
    val notificationsEnabled: Boolean = true,
    val clipboardEnabled: Boolean = true,
    val capturesEnabled: Boolean = true,
    val isPhone: Boolean = false,
)

data class RelayPhone(
    val id: String,
    val name: String,
    val viaDesktopId: String,
    val viaDesktopName: String,
)

class MainActivity : ComponentActivity() {
    /**
     * Registered before `onCreate` runs, which is the contract: the result callback has
     * to survive the activity being recreated behind the system's permission dialog.
     */
    private var clipboardMode by mutableStateOf(ClipboardSyncMode.Unavailable)
    private var clipboardAccessibilityEnabled by mutableStateOf(false)
    private var batteryOptimizationIgnored by mutableStateOf(true)
    private val pairingQrScanGate = PairingQrScanGate()

    /** The public Settings page is only usable on Oplus builds that expose the freezer feature. */
    private val oplusAppFreezeSupported: Boolean by lazy(LazyThreadSafetyMode.NONE) {
        packageManager.hasSystemFeature(OPPO_APP_FREEZE_FEATURE) ||
            packageManager.hasSystemFeature(OPPO_APP_DISABLE_FEATURE)
    }

    private var scanResultHandler: ((String) -> Unit)? = null
    private val pairingScanner =
        registerForActivityResult(ScanContract()) { result ->
            pairingQrScanGate.finish()
            val handler = scanResultHandler
            scanResultHandler = null
            if (!isPairingQrResultDeliverable(
                    isDestroyed,
                    isFinishing,
                    lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED),
                )
            ) {
                return@registerForActivityResult
            }
            val payload = result.contents ?: return@registerForActivityResult
            val code = PairingCode.fromQrPayload(payload)
            if (code == null) {
                android.widget.Toast
                    .makeText(this, "That is not a Conduit pairing QR code", android.widget.Toast.LENGTH_SHORT)
                    .show()
            } else {
                // ActivityResultRegistry retains pending results across recreation.
                // Its callback can precede onResume; a valid scan must not be dropped.
                (handler ?: ::sendPair)(code)
            }
        }

    private val ask =
        registerForActivityResult(RequestMultiplePermissions()) { granted ->
            granted.filterValues { !it }.keys.forEach {
                // Not fatal, and not worth nagging over. Photo mirroring simply stays off
                // until it is granted in Settings, and the service says so in its log.
                Log.i(TAG, "$it denied")
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Let the system bars share the app's dynamic surface. No black strip around the dock.
        enableEdgeToEdge()
        // Shown before anything is running, so the desktop can be paired against it.
        LinkStatus.fingerprint = Identity.fingerprint(Identity.loadOrCreate(filesDir).public)
        // Same reason as History below: the activity can be the first component to run, and
        // pairing state must be accurate before the background service happens to start.
        if (LinkStatus.pairedDeviceId == null) LinkStatus.pairedDeviceId = Identity.peer(filesDir)
        if (LinkStatus.peerName == null) LinkStatus.peerName = Identity.peerName(filesDir)
        // Loaded before the rows below, because the remembered master switch and each paused
        // computer decide whether those first rows already read "Paused".
        Settings.load(this)
        if (LinkStatus.devices.isEmpty()) {
            LinkStatus.devices =
                Identity.peers(filesDir).map { peer ->
                    val state = if (!Settings.linkWanted || !peer.enabled) LinkState.Paused else LinkState.Idle
                    ConnectedDevice(
                        id = peer.id,
                        name = peer.name,
                        state = state,
                        path = "",
                        enabled = peer.enabled,
                        notificationsEnabled = peer.notificationsEnabled,
                        clipboardEnabled = peer.clipboardEnabled,
                        capturesEnabled = peer.capturesEnabled,
                        isPhone = peer.isPhone,
                    )
                }
        }
        if (LinkStatus.selectedDeviceId == null) LinkStatus.selectedDeviceId = PairedDesktops.selected(filesDir)
        // The activity can be the first component to run, so it loads history too rather
        // than showing an empty list until the service happens to start.
        History.load(this)
        ElevatedMode.ensureSuiInitialized(this)
        refreshClipboardAccessMode()
        refreshBatteryOptimization()
        request()
        val appVersion = appVersionName()
        // A host on the launch intent pins the address and links straight away. It has to
        // go through the activity: Android 12+ refuses a foreground service started from
        // the background, so `am start-foreground-service` cannot drive the service itself.
        intent.getStringExtra("host")?.let(::startLink)
        selectShortcutPeer(intent)
        handlePairIntent(intent)
        setContent {
            ConduitTheme {
                ConduitApp(
                    appVersion = appVersion,
                    peerName = LinkStatus.peerName,
                    pairedDeviceId = LinkStatus.pairedDeviceId,
                    pairing = LinkStatus.pairing,
                    path = LinkStatus.path,
                    state = LinkStatus.state,
                    history = History.entries,
                    transfers = FileTransfers.entries,
                    onCancelTransfer = { id ->
                        startService(
                            Intent(this, SyncService::class.java)
                                .setAction(ACTION_CANCEL_TRANSFER)
                                .putExtra(EXTRA_TRANSFER_ID, id),
                        )
                    },
                    onPauseTransfer = { id ->
                        startService(
                            Intent(this, SyncService::class.java)
                                .setAction(ACTION_PAUSE_TRANSFER)
                                .putExtra(EXTRA_TRANSFER_ID, id),
                        )
                    },
                    onResumeTransfer = { id ->
                        startService(
                            Intent(this, SyncService::class.java)
                                .setAction(ACTION_RESUME_TRANSFER)
                                .putExtra(EXTRA_TRANSFER_ID, id),
                        )
                    },
                    offlineQueue = OfflineQueueState.items,
                    onRemoveQueued = { id ->
                        startService(
                            Intent(this, SyncService::class.java)
                                .setAction(ACTION_REMOVE_OFFLINE_ITEM)
                                .putExtra(EXTRA_OFFLINE_ITEM_ID, id),
                        )
                    },
                    onClearQueued = {
                        startService(
                            Intent(this, SyncService::class.java)
                                .setAction(ACTION_CLEAR_OFFLINE_QUEUE),
                        )
                    },
                    hideNotifications = Settings.hideNotificationContent,
                    onHideNotifications = { Settings.hideNotificationContent = it },
                    clipboardMode = clipboardMode,
                    clipboardAccessibilityEnabled = clipboardAccessibilityEnabled,
                    onOpenClipboardAccessibility = {
                        startActivity(Intent(AndroidSettings.ACTION_ACCESSIBILITY_SETTINGS))
                    },
                    batteryOptimizationIgnored = batteryOptimizationIgnored,
                    oplusAppFreezeSupported = oplusAppFreezeSupported,
                    onRequestBatteryOptimization = ::requestBatteryOptimization,
                    onOpenOplusFreezeSettings = ::openOplusFreezeSettings,
                    onConnect = {
                        if (LinkStatus.pairedDeviceId != null && LinkStatus.state != LinkState.Connected) {
                            LinkStatus.state = LinkState.Discovering
                        }
                        send(ACTION_CONNECT)
                    },
                    onDisconnect = {
                        LinkStatus.state = LinkState.Idle
                        LinkStatus.path = null
                        send(ACTION_DISCONNECT)
                    },
                    onPair = ::sendPair,
                    onScanPairQr = ::scanPairingQr,
                    onCancelPair = { send(ACTION_CANCEL_PAIR) },
                    phonePairHostCode = LinkStatus.phonePairHostCode,
                    onHostPhonePair = { send(ACTION_HOST_PHONE_PAIR) },
                    onCancelPhonePairHost = { send(ACTION_CANCEL_PHONE_PAIR_HOST) },
                    onForget = { send(ACTION_FORGET) },
                    devices = LinkStatus.devices,
                    selectedDeviceId = LinkStatus.selectedDeviceId,
                    relayPhones = LinkStatus.relayPhones,
                    onSelectDevice = { id ->
                        startService(
                            Intent(this, SyncService::class.java)
                                .setAction(ACTION_SELECT_DEVICE)
                                .putExtra(EXTRA_PEER_ID, id),
                        )
                    },
                    onForgetDevice = { id ->
                        startService(
                            Intent(this, SyncService::class.java)
                                .setAction(ACTION_FORGET_DEVICE)
                                .putExtra(EXTRA_PEER_ID, id),
                        )
                    },
                    onSetDeviceEnabled = ::setDeviceEnabled,
                    onSetDeviceFeature = ::setDeviceFeature,
                    onRenameDevice = ::renameDevice,
                    onSendFiles = ::sendFiles,
                    onSendFilesToPhone = ::sendFilesToPhone,
                    onClearHistory = History::clear,
                )
            }
        }
    }

    private fun renameDevice(id: String, name: String) {
        startService(
            Intent(this, SyncService::class.java)
                .setAction(ACTION_RENAME_DEVICE)
                .putExtra(EXTRA_PEER_ID, id)
                .putExtra(EXTRA_PEER_NAME, name),
        )
    }

    private fun sendFilesToPhone(phone: RelayPhone, uris: List<android.net.Uri>) {
        val unique = uris.distinct()
        if (unique.isEmpty()) return
        val clip = android.content.ClipData.newRawUri("conduit", unique.first())
        unique.drop(1).forEach { clip.addItem(android.content.ClipData.Item(it)) }
        val ok = runCatching {
            startForegroundService(
                Intent(this, SyncService::class.java).apply {
                    action = ACTION_SHARE
                    putExtra(EXTRA_PEER_ID, phone.viaDesktopId)
                    putExtra(EXTRA_TARGET_PEER_ID, phone.id)
                    clipData = clip
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                },
            )
        }.isSuccess
        android.widget.Toast.makeText(
            this,
            tr(
                resolveConduitLang(Settings.language),
                if (ok) "Sending to ${phone.name} via ${phone.viaDesktopName}" else "Cannot read selected file",
            ),
            android.widget.Toast.LENGTH_SHORT,
        ).show()
    }

    private fun sendFiles(uris: List<android.net.Uri>) {
        val unique = uris.distinct()
        if (unique.isEmpty()) return

        // The picker can stay open while the desktop disappears. Re-check at the moment we
        // actually hand work to the service instead of trusting the state that made the button
        // visible before the picker launched.
        val selected =
            resolveActiveDevice(
                LinkStatus.devices,
                LinkStatus.selectedDeviceId,
                LinkStatus.pairedDeviceId,
            )
        if (selected?.state != LinkState.Connected) {
            val peer = selected?.name?.ifBlank { "the desktop" } ?: "the desktop"
            Log.w(TAG, "picked files while ${LinkStatus.state}; connecting instead of sending")
            send(ACTION_CONNECT)
            android.widget.Toast
                .makeText(
                    this,
                    "Not linked to $peer yet - connecting, try again in a moment",
                    android.widget.Toast.LENGTH_SHORT,
                ).show()
            return
        }
        val targetId = selected?.id ?: return

        val sending = boundedShare(unique)
        if (unique.size > sending.size) {
            Log.w(TAG, "picker returned ${unique.size} files, sending the first $MAX_SHARE_FILES")
            android.widget.Toast
                .makeText(
                    this,
                    "Queuing ${sending.size} of ${unique.size} files",
                    android.widget.Toast.LENGTH_SHORT,
                ).show()
        }

        val clip = android.content.ClipData.newRawUri("conduit", sending.first())
        sending.drop(1).forEach { clip.addItem(android.content.ClipData.Item(it)) }
        runCatching {
            startForegroundService(
                Intent(this, SyncService::class.java).apply {
                    action = ACTION_SHARE
                    putExtra(EXTRA_PEER_ID, targetId)
                    clipData = clip
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                },
            )
        }.onFailure {
            Log.w(TAG, "cannot send ${sending.size} files", it)
            android.widget.Toast
                .makeText(
                    this,
                    "Could not queue the selected files; check read access",
                    android.widget.Toast.LENGTH_SHORT,
                ).show()
        }
    }

    @Suppress("DEPRECATION")
    private fun appVersionName(): String = packageManager.getPackageInfo(packageName, 0).versionName ?: "unknown"

    override fun onResume() {
        super.onResume()
        refreshClipboardAccessMode()
        refreshBatteryOptimization()
    }

    override fun onDestroy() {
        pairingQrScanGate.cancel()
        scanResultHandler = null
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        // singleTop means a second launch reuses this instance, so onCreate does not run
        // and the new extras would be dropped. setIntent first, because startLink reads
        // the port off the activity's current intent.
        setIntent(intent)
        intent.getStringExtra("host")?.let(::startLink)
        selectShortcutPeer(intent)
        handlePairIntent(intent)
    }

    private fun selectShortcutPeer(intent: Intent) {
        val id = intent.getStringExtra(EXTRA_PEER_ID) ?: return
        if (PairedDesktops.list(filesDir).none { it.id == id }) return
        runCatching { PairedDesktops.choose(filesDir, id) }
            .onSuccess { LinkStatus.selectedDeviceId = id }
    }

    /** QR payload from the Windows pairing dialog. Invalid/foreign links never start the service. */
    private fun handlePairIntent(intent: Intent): Boolean {
        if (intent.action != Intent.ACTION_VIEW) return false
        val uri = intent.data ?: return false
        val code = PairingCode.fromQrPayload(uri.toString())
        if (code == null) {
            android.widget.Toast
                .makeText(this, "Invalid Conduit pairing code", android.widget.Toast.LENGTH_SHORT)
                .show()
            return true
        }
        sendPair(code)
        return true
    }

    /** A finite offline scanner, with camera permission requested only after this explicit tap. */
    private fun scanPairingQr(onCode: (String) -> Unit) {
        if (!pairingQrScanGate.tryBegin()) {
            Log.d(TAG, "pairing QR scan already active")
            return
        }

        scanResultHandler = onCode
        try {
            check(lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) { "Activity is not ready for scanning" }
            pairingScanner.launch(
                ScanOptions()
                    .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                    .setPrompt("Scan the Conduit pairing code on your computer")
                    .setBeepEnabled(false)
                    .setBarcodeImageEnabled(false)
                    .setOrientationLocked(false)
                    .setCaptureActivity(PairingScannerActivity::class.java),
            )
        } catch (error: RuntimeException) {
            pairingQrScanGate.cancel()
            scanResultHandler = null
            Log.w(TAG, "Could not launch QR scanner", error)
            android.widget.Toast
                .makeText(
                    this,
                    "Could not open the scanner. Enter the six-digit pairing code instead.",
                    android.widget.Toast.LENGTH_LONG,
                ).show()
        }
    }

    /**
     * The two runtime permissions the manifest declares.
     *
     * Only ever asked for what is actually missing, and only the dangerous ones: reading
     * photos, and — on Android 13+ — posting the foreground service's own notification,
     * without which the service runs but shows nothing. Everything else Conduit needs is
     * install-time or a trip to Settings the user has to make anyway.
     */
    private fun request() {
        val wanted =
            buildList {
                add(Photos.READ)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    add(Manifest.permission.POST_NOTIFICATIONS)
                }
            }.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (wanted.isNotEmpty()) ask.launch(wanted.toTypedArray())
    }

    /** A null host means discover; anything else is a literal address. */
    private fun startLink(host: String?) {
        val service = Intent(this, SyncService::class.java)
        if (host != null) {
            service.putExtra("host", host)
            // Left unset when absent, so the service's own default applies.
            intent.getIntExtra("port", 0).takeIf { it > 0 }?.let { service.putExtra("port", it) }
        }
        startForegroundService(service)
    }

    /** Connect and disconnect are the same call with a different action. */
    private fun send(action: String) {
        val intent = Intent(this, SyncService::class.java).setAction(action)
        when (action) {
            ACTION_DISCONNECT, ACTION_CANCEL_PAIR, ACTION_CANCEL_PHONE_PAIR_HOST, ACTION_FORGET -> startService(intent)
            else -> startForegroundService(intent)
        }
    }

    private fun sendPair(code: String?) {
        val intent = Intent(this, SyncService::class.java).setAction(ACTION_PAIR)
        code?.let { intent.putExtra(EXTRA_PAIRING_CODE, PairingCode.normalize(it)) }
        startForegroundService(intent)
    }

    /**
     * Pausing is a background-service action. Resuming owns a transport, so it must start and
     * promote a foreground service within the platform's deadline.
     */
    private fun setDeviceFeature(
        id: String,
        feature: String,
        enabled: Boolean,
    ) {
        startService(
            Intent(this, SyncService::class.java)
                .setAction(ACTION_SET_DEVICE_FEATURE)
                .putExtra(EXTRA_PEER_ID, id)
                .putExtra(EXTRA_FEATURE, feature)
                .putExtra(EXTRA_ENABLED, enabled),
        )
    }

    private fun setDeviceEnabled(
        id: String,
        enabled: Boolean,
    ) {
        val intent =
            Intent(this, SyncService::class.java)
                .setAction(ACTION_SET_DEVICE_ENABLED)
                .putExtra(EXTRA_PEER_ID, id)
                .putExtra(EXTRA_ENABLED, enabled)
        if (enabled) startForegroundService(intent) else startService(intent)
    }

    private fun refreshClipboardAccessMode() {
        clipboardAccessibilityEnabled = ClipboardAccess.isAccessibilityEnabled(this)
        clipboardMode = ClipboardAccess.mode(this)
    }

    private fun refreshBatteryOptimization() {
        batteryOptimizationIgnored =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)
            } else {
                true
            }
    }

    private fun requestBatteryOptimization() {
        refreshBatteryOptimization()
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M || batteryOptimizationIgnored) {
            openBackgroundDeliverySettings()
            return
        }
        val request =
            Intent(AndroidSettings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS)
                .setData(Uri.parse("package:$packageName"))
        runCatching { startActivity(request) }
            .onFailure {
                Log.w(TAG, "battery optimization request unavailable", it)
                openBackgroundDeliverySettings()
            }
    }

    /** Opens the OEM freezer when that feature exists, otherwise the usable per-app controls. */
    private fun openOplusFreezeSettings() {
        // Some export builds keep this legacy Settings activity in the manifest but make it
        // finish immediately because the app-freezer feature is disabled for that model/region.
        // Open the standard page instead of appearing to do nothing. It contains this phone's
        // "Allow background activity" switch.
        if (!oplusAppFreezeSupported) {
            openBackgroundDeliverySettings()
            return
        }

        val oplus =
            Intent("oplus.intent.action.settings.APP_FORZEN_OPLUS_SETTINGS")
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP)
        runCatching { startActivity(oplus) }
            .onFailure {
                Log.i(TAG, "Oplus app-freeze settings unavailable", it)
                openBackgroundDeliverySettings()
            }
    }

    private fun openBackgroundDeliverySettings() {
        val battery =
            Intent("android.settings.VIEW_ADVANCED_POWER_USAGE_DETAIL")
                .setData(Uri.parse("package:$packageName"))
                .putExtra("request_ignore_background_restriction", true)
        runCatching { startActivity(battery) }
            .onFailure {
                Log.w(TAG, "per-app battery settings unavailable", it)
                startActivity(
                    Intent(AndroidSettings.ACTION_APPLICATION_DETAILS_SETTINGS)
                        .setData(Uri.parse("package:$packageName")),
                )
            }
    }
}

private enum class MainTab(
    val title: String,
) {
    Home("Home"),
    Transfers("Transfers"),
    Clipboard("Clipboard"),
    Settings("Settings"),
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ConduitApp(
    appVersion: String,
    peerName: String?,
    pairedDeviceId: String?,
    pairing: Boolean,
    path: String?,
    state: LinkState,
    history: List<HistoryEntry>,
    transfers: List<FileTransfer>,
    onCancelTransfer: (String) -> Unit,
    hideNotifications: Boolean,
    onHideNotifications: (Boolean) -> Unit,
    clipboardMode: ClipboardSyncMode,
    clipboardAccessibilityEnabled: Boolean,
    onOpenClipboardAccessibility: () -> Unit,
    batteryOptimizationIgnored: Boolean,
    oplusAppFreezeSupported: Boolean,
    onRequestBatteryOptimization: () -> Unit,
    onOpenOplusFreezeSettings: () -> Unit,
    onConnect: () -> Unit,
    onDisconnect: () -> Unit,
    onPair: (String?) -> Unit,
    onScanPairQr: (((String) -> Unit) -> Unit),
    onCancelPair: () -> Unit,
    onForget: () -> Unit,
    onSendFiles: (List<android.net.Uri>) -> Unit,
    onClearHistory: () -> Unit,
    devices: List<ConnectedDevice> = emptyList(),
    selectedDeviceId: String? = null,
    onSelectDevice: (String) -> Unit = {},
    onForgetDevice: (String) -> Unit = {},
    onRenameDevice: (String, String) -> Unit = { _, _ -> },
    onSetDeviceEnabled: (String, Boolean) -> Unit = { _, _ -> },
    onSetDeviceFeature: (String, String, Boolean) -> Unit = { _, _, _ -> },
    relayPhones: List<RelayPhone> = emptyList(),
    onSendFilesToPhone: (RelayPhone, List<android.net.Uri>) -> Unit = { _, _ -> },
    onPauseTransfer: (String) -> Unit = {},
    onResumeTransfer: (String) -> Unit = {},
    offlineQueue: List<OfflineItem> = emptyList(),
    onRemoveQueued: (String) -> Unit = {},
    onClearQueued: () -> Unit = {},
    phonePairHostCode: String? = null,
    onHostPhonePair: () -> Unit = {},
    onCancelPhonePairHost: () -> Unit = {},
) {
    val selected = resolveActiveDevice(devices, selectedDeviceId, pairedDeviceId)
    val effectivePeer = selected?.name?.ifBlank { "Desktop" } ?: peerName
    val effectiveId = selected?.id ?: pairedDeviceId
    val effectiveState = selected?.state ?: state
    val effectivePath = selected?.path ?: path
    var page by rememberSaveable { mutableStateOf("main") }
    var tabName by rememberSaveable { mutableStateOf(MainTab.Home.name) }
    var showPairDialog by rememberSaveable { mutableStateOf(false) }
    var pairCode by rememberSaveable { mutableStateOf("") }
    val tab = runCatching { MainTab.valueOf(tabName) }.getOrDefault(MainTab.Home)
    val requestPair = {
        pairCode = ""
        showPairDialog = true
    }

    MotionAlertDialog(
        visible = showPairDialog,
        onDismissRequest = { showPairDialog = false },
        title = { Text("Pair desktop") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    "On Windows, open Conduit Settings and choose Pair phone. " +
                        "Scan the QR code shown there, or enter its six-digit code. " +
                        "Both methods work through Conduit Relay even when the devices are on different networks.",
                )
                FilledTonalButton(
                    onClick = {
                        onScanPairQr { code ->
                            pairCode = code
                            showPairDialog = false
                            onPair(code)
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("Scan QR code")
                }
                OutlinedTextField(
                    value = pairCode,
                    onValueChange = { pairCode = PairingCode.normalize(it).take(PairingCode.LENGTH) },
                    label = { Text("Pairing code") },
                    placeholder = { Text("123456") },
                    supportingText = { Text("6 digits · valid for two minutes") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedButton(
                    onClick = {
                        showPairDialog = false
                        onHostPhonePair()
                    },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(tr("Pair another phone"))
                }
                TextButton(
                    onClick = {
                        showPairDialog = false
                        onPair(null)
                    },
                ) {
                    Text("Search the same LAN instead")
                }
            }
        },
        confirmButton = {
            Button(
                enabled = PairingCode.isValid(pairCode),
                onClick = {
                    val code = PairingCode.normalize(pairCode)
                    showPairDialog = false
                    onPair(code)
                },
            ) {
                Text("Pair")
            }
        },
        dismissButton = {
            TextButton(onClick = { showPairDialog = false }) { Text("Cancel") }
        },
    )


    MotionAlertDialog(
        visible = phonePairHostCode != null,
        onDismissRequest = onCancelPhonePairHost,
        title = { Text(tr("Pair phone directly")) },
        text = {
            val activeCode = phonePairHostCode.orEmpty()
            val qrBitmap = remember(activeCode) {
                if (activeCode.length == PairingCode.LENGTH) renderPairingQrBitmap(PhoneMeshPolicy.qrPayload(activeCode), 520) else null
            }
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                if (qrBitmap != null) {
                    Surface(
                        shape = RoundedCornerShape(20.dp),
                        color = Color.White,
                    ) {
                        Image(
                            bitmap = qrBitmap.asImageBitmap(),
                            contentDescription = tr("Scan QR code"),
                            modifier = Modifier.padding(14.dp).size(196.dp),
                        )
                    }
                }
                if (activeCode.length == PairingCode.LENGTH) {
                    Text(
                        activeCode.substring(0, 3) + " " + activeCode.substring(3),
                        style = MaterialTheme.typography.headlineMedium,
                        fontWeight = FontWeight.Bold,
                        letterSpacing = 4.sp,
                    )
                }
                Text(
                    tr("Scan this QR code or enter the six-digit code on the other phone. Direct phone sync works over LAN, Tailscale, or Relay without a PC."),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = {},
        dismissButton = {
            TextButton(onClick = onCancelPhonePairHost) { Text(tr("Cancel")) }
        },
    )

    BackHandler(enabled = page == "history" || tab != MainTab.Home) {
        if (page == "history") page = "main" else tabName = MainTab.Home.name
    }
    if (page == "history") {
        HistoryScreen(
            history = history,
            onBack = { page = "main" },
            onClear = onClearHistory,
        )
        return
    }

    Scaffold(
        containerColor = ExpressiveSurface.pageBackground(),
        topBar = {
            ExpressiveTopBar(
                title = if (tab == MainTab.Home) "Conduit" else tab.title,
                action = if (tab == MainTab.Home) requestPair else null,
            )
        },
        bottomBar = {
            ExpressiveNavigationDock(
                selectedSettings = tab == MainTab.Settings,
                onHome = { tabName = MainTab.Home.name },
                onSettings = { tabName = MainTab.Settings.name },
                destination = tabName,
                onTransfers = { tabName = MainTab.Transfers.name },
                onClipboard = { tabName = MainTab.Clipboard.name },
            )
        },
    ) { insets ->
        MotionPageHost(index = tab.ordinal, modifier = Modifier.padding(insets)) { shown ->
            when (MainTab.entries[shown]) {
                MainTab.Home -> {
                    HomeTab(
                        modifier = Modifier,
                        peerName = effectivePeer,
                        pairedDeviceId = effectiveId,
                        pairing = pairing,
                        path = effectivePath,
                        state = effectiveState,
                        history = history,
                        transfers = transfers,
                        onOpenTransfers = { tabName = MainTab.Transfers.name },
                        onConnect = onConnect,
                        onDisconnect = onDisconnect,
                        onPair = requestPair,
                        onCancelPair = onCancelPair,
                        onSendFiles = onSendFiles,
                        onOpenHistory = { tabName = MainTab.Clipboard.name },
                        devices = devices,
                        relayPhones = relayPhones,
                        onSelectDevice = onSelectDevice,
                        onSetDeviceEnabled = onSetDeviceEnabled,
                        onSendFilesToPhone = onSendFilesToPhone,
                    )
                }

                MainTab.Transfers -> {
                    val ctx = LocalContext.current
                    TransfersTab(
                        modifier = Modifier,
                        transfers = transfers,
                        peerName = effectivePeer,
                        onCancel = onCancelTransfer,
                        onClearHistory = { FileTransfers.clearFinished() },
                        onOpenTransfer = { transfer -> openReceivedTransfer(ctx, transfer) },
                        onOpenFolder = { openDownloadsFolder(ctx) },
                        onPause = onPauseTransfer,
                        onResume = onResumeTransfer,
                        offlineQueue = offlineQueue,
                        onRemoveQueued = onRemoveQueued,
                        onClearQueued = onClearQueued,
                    )
                }

                MainTab.Clipboard -> {
                    ClipboardTab(Modifier, history, onClearHistory)
                }

                MainTab.Settings -> {
                    SettingsTab(
                        modifier = Modifier,
                        appVersion = appVersion,
                        pairedDeviceId = pairedDeviceId,
                        peerName = peerName,
                        pairing = pairing,
                        historyCount = history.size,
                        hideNotifications = hideNotifications,
                        onHideNotifications = onHideNotifications,
                        clipboardMode = clipboardMode,
                        clipboardAccessibilityEnabled = clipboardAccessibilityEnabled,
                        onOpenClipboardAccessibility = onOpenClipboardAccessibility,
                        batteryOptimizationIgnored = batteryOptimizationIgnored,
                        oplusAppFreezeSupported = oplusAppFreezeSupported,
                        onRequestBatteryOptimization = onRequestBatteryOptimization,
                        onOpenOplusFreezeSettings = onOpenOplusFreezeSettings,
                        onPair = requestPair,
                        onCancelPair = onCancelPair,
                        onForget = onForget,
                        devices = devices,
                        selectedDeviceId = selectedDeviceId,
                        onSelectDevice = onSelectDevice,
                        onForgetDevice = onForgetDevice,
                        onRenameDevice = onRenameDevice,
                        onSetDeviceEnabled = onSetDeviceEnabled,
                        onSetDeviceFeature = onSetDeviceFeature,
                        onOpenHistory = { tabName = MainTab.Clipboard.name },
                    )
                }
            }
        }
    }
}

@Composable
private fun HomeTab(
    modifier: Modifier,
    peerName: String?,
    pairedDeviceId: String?,
    pairing: Boolean,
    path: String?,
    state: LinkState,
    history: List<HistoryEntry>,
    transfers: List<FileTransfer>,
    onOpenTransfers: () -> Unit,
    onConnect: () -> Unit,
    onDisconnect: () -> Unit,
    onPair: () -> Unit,
    onCancelPair: () -> Unit,
    onSendFiles: (List<android.net.Uri>) -> Unit,
    onOpenHistory: () -> Unit,
    devices: List<ConnectedDevice> = emptyList(),
    relayPhones: List<RelayPhone> = emptyList(),
    onSelectDevice: (String) -> Unit = {},
    onSetDeviceEnabled: (String, Boolean) -> Unit = { _, _ -> },
    onSendFilesToPhone: (RelayPhone, List<android.net.Uri>) -> Unit = { _, _ -> },
) {
    val ctx = LocalContext.current
    var pendingPhoneTarget by androidx.compose.runtime.remember { mutableStateOf<RelayPhone?>(null) }
    val pickPhoneFiles = rememberLauncherForActivityResult(GetMultipleContents()) { uris ->
        val target = pendingPhoneTarget
        pendingPhoneTarget = null
        if (target != null && uris.isNotEmpty()) onSendFilesToPhone(target, uris)
    }
    val pickFiles =
        rememberLauncherForActivityResult(GetMultipleContents()) { uris ->
            if (uris.isNotEmpty()) onSendFiles(uris)
        }
    val pickPhoto =
        rememberLauncherForActivityResult(GetContent()) { uri ->
            if (uri != null) onSendFiles(listOf(uri))
        }
    var showTrackpadSheet by rememberSaveable { mutableStateOf(false) }
    RemoteControlModalSheet(
        visible = showTrackpadSheet,
        peerName = peerName,
        onDismiss = { showTrackpadSheet = false },
    )

    LazyColumn(
        modifier = modifier.fillMaxWidth(),
        contentPadding =
            PaddingValues(
                start = ExpressiveLayout.pageInset,
                top = 10.dp,
                end = ExpressiveLayout.pageInset,
                bottom = 26.dp,
            ),
        verticalArrangement = Arrangement.spacedBy(ExpressiveLayout.cardSpacing),
    ) {
        item {
            ExpressiveDeviceCard(
                state = state,
                peerName = peerName,
                pairedDeviceId = pairedDeviceId,
                pairing = pairing,
                path = path,
                onConnect = onConnect,
                onDisconnect = onDisconnect,
                onPair = onPair,
                onCancelPair = onCancelPair,
                onSendFiles = { pickFiles.launch("*/*") },
                onSendPhoto = { pickPhoto.launch("image/*") },
                devices = devices,
                onSelectDevice = onSelectDevice,
            )
        }
        if (pairedDeviceId != null || devices.isNotEmpty()) {
            item {
                HomeRemoteControlCard(
                    connected = state == LinkState.Connected,
                    peerName = peerName,
                    onOpenTrackpad = { showTrackpadSheet = true },
                )
            }
        }
        if (devices.size > 1) {
            item {
                ExpressiveComputersCard(
                    devices = devices,
                    sendTargetId = pairedDeviceId,
                    onSelectDevice = onSelectDevice,
                    onSetDeviceEnabled = onSetDeviceEnabled,
                )
            }
        }
        if (relayPhones.isNotEmpty()) {
            item {
                ExpressiveCard(Modifier.fillMaxWidth()) {
                    Column {
                        relayPhones.forEachIndexed { idx, phone ->
                            PreferenceRow(
                                icon = R.drawable.ic_smartphone,
                                title = phone.name,
                                subtitle = "Online · via ${phone.viaDesktopName}",
                                onClick = {
                                    pendingPhoneTarget = phone
                                    pickPhoneFiles.launch("*/*")
                                },
                                trailing = {
                                    FilledTonalButton(
                                        onClick = {
                                            pendingPhoneTarget = phone
                                            pickPhoneFiles.launch("*/*")
                                        },
                                        shape = CircleShape,
                                        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 4.dp),
                                    ) { Text("Send file") }
                                },
                            )
                            if (idx < relayPhones.lastIndex) SettingsDivider()
                        }
                    }
                }
            }
        }
        item {
            HomeTransfersSummary(
                transfers = transfers,
                onOpenTransfers = onOpenTransfers,
            )
        }
        item {
            DeviceActionsCard(
                history = history,
                onOpenHistory = onOpenHistory,
            )
        }
    }
}

@Composable
private fun SettingsTab(
    modifier: Modifier,
    appVersion: String,
    pairedDeviceId: String?,
    peerName: String?,
    pairing: Boolean,
    historyCount: Int,
    hideNotifications: Boolean,
    onHideNotifications: (Boolean) -> Unit,
    clipboardMode: ClipboardSyncMode,
    clipboardAccessibilityEnabled: Boolean,
    onOpenClipboardAccessibility: () -> Unit,
    batteryOptimizationIgnored: Boolean,
    oplusAppFreezeSupported: Boolean,
    onRequestBatteryOptimization: () -> Unit,
    onOpenOplusFreezeSettings: () -> Unit,
    onPair: () -> Unit,
    onCancelPair: () -> Unit,
    onForget: () -> Unit,
    onOpenHistory: () -> Unit,
    devices: List<ConnectedDevice> = emptyList(),
    selectedDeviceId: String? = null,
    onSelectDevice: (String) -> Unit = {},
    onForgetDevice: (String) -> Unit = {},
    onRenameDevice: (String, String) -> Unit = { _, _ -> },
    onSetDeviceEnabled: (String, Boolean) -> Unit = { _, _ -> },
    onSetDeviceFeature: (String, String, Boolean) -> Unit = { _, _, _ -> },
) {
    val settingsCtx = LocalContext.current
    var showTheme by rememberSaveable { mutableStateOf(false) }
    var showLanguage by rememberSaveable { mutableStateOf(false) }
    var showClipboardModeSheet by rememberSaveable { mutableStateOf(false) }
    var clipboardModeTick by androidx.compose.runtime.remember { mutableStateOf(0) }
    var showRelayServersSheet by rememberSaveable { mutableStateOf(false) }
    var relayListTick by androidx.compose.runtime.remember { mutableStateOf(0) }
    val configuredRelays =
        androidx.compose.runtime.remember(relayListTick, showRelayServersSheet) {
            RelayCatalog.load(settingsCtx.filesDir)
        }
    val effectiveClipboardMode =
        androidx.compose.runtime.remember(clipboardMode, clipboardAccessibilityEnabled, Settings.clipboardModePreference, clipboardModeTick) {
            ClipboardAccess.mode(settingsCtx)
        }
    if (showClipboardModeSheet) {
        ClipboardSyncModeSheet(
            onDismiss = { showClipboardModeSheet = false },
            onOpenAccessibility = {
                showClipboardModeSheet = false
                onOpenClipboardAccessibility()
            },
            onChanged = {
                clipboardModeTick++
                ClipboardAccessibilityService.setLinkActive(SyncService.connectedLinks().isNotEmpty())
            },
        )
    }
    if (showRelayServersSheet) {
        RelayServersSheet(
            initialEndpoints = configuredRelays,
            onDismiss = { showRelayServersSheet = false },
            onSaved = {
                showRelayServersSheet = false
                relayListTick++
            },
        )
    }
    MotionAlertDialog(
        visible = showTheme,
        onDismissRequest = { showTheme = false },
        title = { Text(tr("Theme")) },
        text = {
            Column {
                listOf("system" to "Follow system", "light" to "Light", "dark" to "Dark").forEach { (value, label) ->
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 52.dp)
                            .selectable(Settings.themeMode == value, role = Role.RadioButton) {
                                Settings.themeMode = value
                                showTheme = false
                            },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = Settings.themeMode == value, onClick = null)
                        Spacer(Modifier.width(12.dp))
                        Text(tr(label))
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { showTheme = false }) { Text(tr("Close")) } },
    )
    MotionAlertDialog(
        visible = showLanguage,
        onDismissRequest = { showLanguage = false },
        title = { Text(tr("Language")) },
        text = {
            Column {
                listOf("system" to "Follow system", "en" to "English", "zh" to "简体中文").forEach { (value, label) ->
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 52.dp)
                            .selectable(Settings.language == value, role = Role.RadioButton) {
                                Settings.language = value
                                showLanguage = false
                            },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = Settings.language == value, onClick = null)
                        Spacer(Modifier.width(12.dp))
                        Text(tr(label))
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { showLanguage = false }) { Text(tr("Close")) } },
    )
    var renameDeviceId by rememberSaveable { mutableStateOf<String?>(null) }
    var renameDraft by rememberSaveable { mutableStateOf("") }
    MotionAlertDialog(
        visible = renameDeviceId != null,
        onDismissRequest = { renameDeviceId = null },
        title = { Text("Rename device") },
        text = {
            OutlinedTextField(
                value = renameDraft,
                onValueChange = { renameDraft = it.take(64) },
                singleLine = true,
                label = { Text("Display name") },
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = {
            TextButton(
                enabled = renameDraft.trim().isNotEmpty(),
                onClick = {
                    val id = renameDeviceId
                    val next = renameDraft.trim()
                    renameDeviceId = null
                    if (id != null && next.isNotEmpty()) onRenameDevice(id, next)
                },
            ) { Text("Save") }
        },
        dismissButton = {
            TextButton(onClick = { renameDeviceId = null }) { Text("Cancel") }
        },
    )
    var confirmForgetId by rememberSaveable { mutableStateOf<String?>(null) }
    MotionAlertDialog(
        visible = confirmForgetId != null,
        onDismissRequest = { confirmForgetId = null },
        title = { Text("Forget ${devices.firstOrNull { it.id == confirmForgetId }?.name ?: peerName ?: "desktop"}?") },
        text = {
            Text(
                "This removes the pairing from this phone and tells the connected desktop to forget it too. " +
                    "Your phone identity, clipboard history, and settings are kept.",
            )
        },
        confirmButton = {
            TextButton(onClick = {
                val id = confirmForgetId
                confirmForgetId = null
                if (id == null) onForget() else onForgetDevice(id)
            }) { Text("Forget") }
        },
        dismissButton = {
            TextButton(onClick = { confirmForgetId = null }) { Text("Cancel") }
        },
    )

    LazyColumn(
        modifier = modifier.fillMaxWidth(),
        contentPadding =
            PaddingValues(
                start = ExpressiveLayout.pageInset,
                top = 8.dp,
                end = ExpressiveLayout.pageInset,
                bottom = 26.dp,
            ),
        verticalArrangement = Arrangement.spacedBy(ExpressiveLayout.cardSpacing),
    ) {
        item { ExpressiveSectionTitle("Appearance") }
        item {
            ExpressiveCard(Modifier.fillMaxWidth()) {
                Column {
                    PreferenceRow(
                        icon = R.drawable.ic_palette,
                        title = "Theme",
                        subtitle =
                            when (Settings.themeMode) {
                                "dark" -> "Dark"
                                "light" -> "Light"
                                else -> "Follow system"
                            },
                        onClick = { showTheme = true },
                    )
                    SettingsDivider()
                    PreferenceRow(
                        icon = R.drawable.ic_settings_outline,
                        title = "Language",
                        subtitle =
                            when (Settings.language) {
                                "en" -> "English"
                                "zh" -> "简体中文"
                                else -> "Follow system"
                            },
                        onClick = { showLanguage = true },
                    )
                    SettingsDivider()
                    SwitchPreferenceRow(
                        icon = R.drawable.ic_palette,
                        title = "Wallpaper accent",
                        subtitle = "Match your phone's Material You wallpaper colors",
                        checked = Settings.wallpaperAccent,
                        onCheckedChange = { Settings.wallpaperAccent = it },
                    )
                    SettingsDivider()
                    WallpaperPreviewPreference()
                }
            }
        }
        item {
            ExpressiveSectionTitle("Devices")
        }
        item {
            DeviceManagementCard(
                peerName = peerName,
                pairedDeviceId = pairedDeviceId,
                pairing = pairing,
                onPair = onPair,
                onCancelPair = onCancelPair,
                onForget = { confirmForgetId = selectedDeviceId ?: pairedDeviceId },
                devices = devices,
                selectedDeviceId = selectedDeviceId,
                onSelectDevice = onSelectDevice,
                onForgetDevice = { confirmForgetId = it },
                onRenameDevice = { id, current -> renameDeviceId = id; renameDraft = current },
                onSetDeviceEnabled = onSetDeviceEnabled,
                onSetDeviceFeature = onSetDeviceFeature,
            )
        }
        item {
            MotionSettingsSection("Sync & privacy") {
                ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
                    Column {
                        PreferenceRow(
                            icon = R.drawable.ic_clipboard,
                            title = "Clipboard history",
                            subtitle = if (historyCount == 0) "No saved items" else "$historyCount saved items",
                            onClick = onOpenHistory,
                        )
                        SettingsDivider()
                        val prefLabel =
                            when (Settings.clipboardModePreference) {
                                "lsposed" -> "LSPosed"
                                "elevated" -> "Enhanced"
                                "accessibility" -> "Accessibility"
                                else -> "Auto"
                            }
                        PreferenceRow(
                            icon = R.drawable.ic_sync,
                            title = "Clipboard sync mode",
                            subtitle =
                                when (effectiveClipboardMode) {
                                    ClipboardSyncMode.Lsposed -> "$prefLabel · LSPosed hook active"
                                    ClipboardSyncMode.Elevated -> "$prefLabel · Enhanced access active"
                                    ClipboardSyncMode.Accessibility -> "$prefLabel · Accessibility active"
                                    ClipboardSyncMode.Unavailable -> "$prefLabel · Not active yet — tap to configure"
                                },
                            onClick = { showClipboardModeSheet = true },
                        )
                        SettingsDivider()
                        PreferenceRow(
                            icon = R.drawable.ic_connection_status,
                            title = "Relay servers",
                            subtitle =
                                if (configuredRelays.isEmpty()) {
                                    "Synced automatically from PC · Tap to configure"
                                } else {
                                    "${configuredRelays.size} server(s) · ${configuredRelays.joinToString(", ") { it.id.uppercase() }}"
                                },
                            onClick = { showRelayServersSheet = true },
                        )
                        SettingsDivider()
                        SwitchPreferenceRow(
                            icon = R.drawable.ic_notifications,
                            title = "Hide notification content",
                            subtitle = "Show app names only on Windows",
                            checked = hideNotifications,
                            onCheckedChange = onHideNotifications,
                        )
                        val mutedApps = Settings.mutedNotificationApps.sorted()
                        if (mutedApps.isNotEmpty()) {
                            SettingsDivider()
                            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
                                Text(
                                    "Muted notification apps (${mutedApps.size})",
                                    style = MaterialTheme.typography.labelLarge,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                mutedApps.forEach { pkg ->
                                    Row(
                                        Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            pkg,
                                            modifier = Modifier.weight(1f),
                                            style = MaterialTheme.typography.bodyMedium,
                                            maxLines = 1,
                                        )
                                        TextButton(onClick = { Settings.setNotificationAppMuted(pkg, false) }) {
                                            Text("Unmute")
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        item {
            MotionSettingsSection("Background delivery") {
                BackgroundDeliverySettingsCard(
                    batteryOptimizationIgnored = batteryOptimizationIgnored,
                    showOplusBatteryRow =
                        Build.MANUFACTURER.equals("oneplus", ignoreCase = true) ||
                            Build.MANUFACTURER.equals("oppo", ignoreCase = true) ||
                            Build.BRAND.equals("oneplus", ignoreCase = true) ||
                            Build.BRAND.equals("oppo", ignoreCase = true),
                    oplusAppFreezeSupported = oplusAppFreezeSupported,
                    onRequestBatteryOptimization = onRequestBatteryOptimization,
                    onOpenOplusFreezeSettings = onOpenOplusFreezeSettings,
                )
            }
        }
        item {
            MotionSettingsSection("Enhanced access & add-ons") {
                ElevatedModeAndExtensionsCard()
            }
        }
        item {
            ExpressiveSectionTitle("Diagnostics & updates")
        }
        item {
            val ctx = LocalContext.current
            var doctorRunning by androidx.compose.runtime.remember { mutableStateOf(false) }
            var doctorExpanded by rememberSaveable { mutableStateOf(false) }
            var doctorChecks by androidx.compose.runtime.remember { mutableStateOf<List<DoctorCheck>>(emptyList()) }
            val runDoctorNow = {
                if (!doctorRunning) {
                    doctorRunning = true
                    val enabledListeners =
                        android.provider.Settings.Secure.getString(
                            ctx.contentResolver,
                            "enabled_notification_listeners",
                        ).orEmpty()
                    val notifGranted = enabledListeners.contains(ctx.packageName)
                    ConnectionDoctor.runAsync(
                        context = ctx,
                        linkState = LinkStatus.state,
                        linkPath = LinkStatus.path,
                        paired = pairedDeviceId != null || devices.isNotEmpty(),
                        batteryOptimizationIgnored = batteryOptimizationIgnored,
                        notificationAccessGranted = notifGranted,
                        clipboardMode = clipboardMode,
                    ) { checks ->
                        doctorChecks = checks
                        doctorExpanded = true
                        doctorRunning = false
                    }
                }
            }
            val updateSnap = UpdateState.snapshot
            ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
                Column(Modifier.fillMaxWidth()) {
                    PreferenceRow(
                        icon = R.drawable.ic_pulse_doctor,
                        title = "Connection Doctor",
                        subtitle =
                            when {
                                doctorRunning -> "Checking network, Wi-Fi, USB cable, and permissions..."
                                doctorChecks.isEmpty() -> "Run a quick check if connection feels slow or offline"
                                else -> {
                                    val warns = doctorChecks.count { it.severity != DoctorSeverity.Ok }
                                    if (warns == 0) {
                                        "All ${doctorChecks.size} checks passed"
                                    } else {
                                        "${doctorChecks.size - warns}/${doctorChecks.size} passed · $warns ${if (warns == 1) "needs" else "need"} attention"
                                    }
                                }
                            },
                        onClick = {
                            if (!doctorRunning) {
                                if (doctorChecks.isEmpty()) {
                                    runDoctorNow()
                                } else {
                                    doctorExpanded = !doctorExpanded
                                }
                            }
                        },
                        trailing = {
                            StatusPill(
                                text =
                                    when {
                                        doctorRunning -> "..."
                                        doctorChecks.isEmpty() -> "Check"
                                        doctorExpanded -> "Hide"
                                        else -> "Show"
                                    },
                                active = doctorChecks.isEmpty() || doctorExpanded,
                            )
                        },
                    )
                    if (doctorChecks.isNotEmpty() && doctorExpanded) {
                        ExpressiveBlock(
                            modifier =
                                Modifier
                                    .fillMaxWidth()
                                    .padding(start = 16.dp, end = 16.dp, bottom = 14.dp),
                            corner = 16.dp,
                        ) {
                            Column(
                                Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp),
                                verticalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                doctorChecks.forEach { check ->
                                    val dotColor =
                                        when (check.severity) {
                                            DoctorSeverity.Ok -> Color(0xFF2EA043)
                                            DoctorSeverity.Warn -> Color(0xFFD97706)
                                            DoctorSeverity.Fail -> MaterialTheme.colorScheme.error
                                        }
                                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        ) {
                                            Box(
                                                Modifier
                                                    .size(8.dp)
                                                    .clip(CircleShape)
                                                    .background(dotColor),
                                            )
                                            Text(
                                                text = "${check.title} · ${check.detail}",
                                                style = MaterialTheme.typography.bodySmall,
                                                color = MaterialTheme.colorScheme.onSurface,
                                            )
                                        }
                                        if (check.hint.isNotBlank()) {
                                            Text(
                                                text = check.hint,
                                                modifier = Modifier.padding(start = 16.dp),
                                                style = MaterialTheme.typography.labelSmall,
                                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            )
                                        }
                                    }
                                }
                                Row(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.End,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Surface(
                                        onClick = { runDoctorNow() },
                                        shape = CircleShape,
                                        color = MaterialTheme.colorScheme.secondaryContainer,
                                    ) {
                                        Text(
                                            text = "Re-check",
                                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 5.dp),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = MaterialTheme.colorScheme.onSecondaryContainer,
                                        )
                                    }
                                }
                            }
                        }
                    }
                    SettingsDivider()
                    PreferenceRow(
                        icon = R.drawable.ic_usb_cable,
                        title = "USB cable connection",
                        subtitle = "Sync directly over a USB cable when Wi-Fi is unavailable",
                        onClick = {
                            ctx.startForegroundService(Intent(ctx, SyncService::class.java).setAction(ACTION_CONNECT_USB))
                            Toast.makeText(ctx, "Connecting over USB cable...", Toast.LENGTH_SHORT).show()
                        },
                    )
                    SettingsDivider()
                    val updSubtitle =
                        when {
                            updateSnap.checking -> "Checking for updates..."
                            updateSnap.error.isNotBlank() -> "Check failed: " + updateSnap.error
                            updateSnap.updateAvailable && updateSnap.latestVersion.isNotBlank() ->
                                "New version v${updateSnap.latestVersion} available"
                            updateSnap.latestVersion.isNotBlank() -> "Up to date on v$appVersion"
                            else -> "Version $appVersion · Tap to check for updates"
                        }
                    PreferenceRow(
                        icon = R.drawable.ic_brand_sync,
                        title = "App updates",
                        subtitle = updSubtitle,
                        onClick = {
                            if (!updateSnap.checking) {
                                UpdateChecker.checkGitHubLatest(appVersion) { snap ->
                                    if (snap.updateAvailable && UpdateChecker.isValidReleaseUrl(snap.releaseUrl)) {
                                        runCatching {
                                            ctx.startService(
                                                Intent(ctx, SyncService::class.java)
                                                    .setAction(ACTION_BROADCAST_UPDATE_HINT)
                                                    .putExtra("version", snap.latestVersion)
                                                    .putExtra("release_url", snap.releaseUrl)
                                                    .putExtra("sha256", snap.sha256)
                                                    .putExtra("notes", snap.notes),
                                            )
                                        }
                                    }
                                }
                            }
                        },
                    )
                    if (updateSnap.updateAvailable && UpdateChecker.isValidReleaseUrl(updateSnap.releaseUrl)) {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .padding(start = 18.dp, end = 18.dp, bottom = 14.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            if (updateSnap.notes.isNotBlank()) {
                                Text(
                                    text = updateSnap.notes,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            FilledTonalButton(
                                onClick = {
                                    runCatching {
                                        ctx.startActivity(
                                            Intent(Intent.ACTION_VIEW, Uri.parse(updateSnap.releaseUrl))
                                                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                        )
                                    }
                                },
                                shape = CircleShape,
                            ) { Text("Download update") }
                        }
                    }
                }
            }
        }
        item {
            ExpressiveSectionTitle("About")
        }
        item {
            ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
                PreferenceRow(
                    icon = R.drawable.ic_brand_sync,
                    title = "Conduit",
                    subtitle = "Version $appVersion",
                )
            }
        }
    }
}

/** Group OEM battery controls vertically; never let Surface's Box slot overlay siblings. */
@Composable
internal fun BackgroundDeliverySettingsCard(
    batteryOptimizationIgnored: Boolean,
    showOplusBatteryRow: Boolean,
    oplusAppFreezeSupported: Boolean,
    onRequestBatteryOptimization: () -> Unit,
    onOpenOplusFreezeSettings: () -> Unit,
) {
    ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.fillMaxWidth()) {
            PreferenceRow(
                icon = R.drawable.ic_battery_bolt,
                title = "Battery optimization",
                subtitle =
                    if (batteryOptimizationIgnored) {
                        "Unrestricted · Conduit stays active when your screen is off"
                    } else {
                        "Tap to allow Conduit to stay connected while your screen is off"
                    },
                onClick = onRequestBatteryOptimization,
            )
            if (showOplusBatteryRow) {
                SettingsDivider()
                PreferenceRow(
                    icon = R.drawable.ic_battery_bolt,
                    title =
                        if (oplusAppFreezeSupported) {
                            "ColorOS app freeze"
                        } else {
                            "Background battery settings"
                        },
                    subtitle =
                        if (oplusAppFreezeSupported) {
                            "Keep Quick Freeze turned off for Conduit"
                        } else {
                            "Allow Conduit to run while the screen is off"
                        },
                    onClick = onOpenOplusFreezeSettings,
                )
            }
        }
    }
}

private fun addonIconRes(id: String): Int =
    when (id) {
        "audio-output" -> R.drawable.ic_volume_up
        "virtual-webcam" -> R.drawable.ic_webcam
        "telephony-sms" -> R.drawable.ic_sms_chat
        "remote-input" -> R.drawable.ic_touchpad
        "cloud-files" -> R.drawable.ic_folder_cloud
        else -> R.drawable.ic_blocks_addon
    }

internal fun shouldShowSuiGrantAction(
    currentPref: String,
    elevatedOp: Boolean,
    lsposedActive: Boolean,
    binderReady: Boolean,
): Boolean = !elevatedOp && binderReady && (currentPref == "elevated" || currentPref == "auto")

internal fun shouldShowAccessibilityFallback(
    currentPref: String,
    elevatedOp: Boolean,
    lsposedActive: Boolean,
    binderReady: Boolean,
    rootDetected: Boolean,
): Boolean = currentPref == "accessibility" || (!elevatedOp && !lsposedActive && !binderReady && !rootDetected)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ClipboardSyncModeSheet(
    onDismiss: () -> Unit,
    onOpenAccessibility: () -> Unit,
    onChanged: () -> Unit,
) {
    val ctx = LocalContext.current
    val c = MaterialTheme.colorScheme
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var tick by androidx.compose.runtime.remember { mutableStateOf(0) }
    val lsposedActive = androidx.compose.runtime.remember(tick) { ClipboardAccess.isLsposedActive() }
    val elevatedOp = androidx.compose.runtime.remember(tick) { ElevatedMode.hasBackgroundClipboardOp(ctx) }
    val a11yEnabled = androidx.compose.runtime.remember(tick) { ClipboardAccess.isAccessibilityEnabled(ctx) }
    val elevSnap = androidx.compose.runtime.remember(tick) { ElevatedMode.inspect(ctx) }
    val currentPref = Settings.clipboardModePreference
    val activeMode = selectClipboardSyncMode(lsposedActive, a11yEnabled, elevatedOp, currentPref)
    var suiGranting by androidx.compose.runtime.remember { mutableStateOf(false) }
    var suiFeedback by androidx.compose.runtime.remember { mutableStateOf<String?>(null) }

    fun requestSuiGrant() {
        if (suiGranting) return
        suiGranting = true
        suiFeedback = null
        ElevatedMode.grantViaSuiOrShizuku(ctx) { _, msg ->
            suiGranting = false
            suiFeedback = msg
            tick++
            onChanged()
            runCatching {
                ctx.startService(
                    Intent(ctx, SyncService::class.java)
                        .setAction(ACTION_REFRESH_CAPABILITIES),
                )
            }
            Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show()
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Clipboard sync mode", style = MaterialTheme.typography.headlineSmall)
                StatusPill(
                    text = if (activeMode == ClipboardSyncMode.Unavailable) "Inactive" else activeMode.label,
                    active = activeMode != ClipboardSyncMode.Unavailable,
                    showDot = activeMode != ClipboardSyncMode.Unavailable,
                )
            }
            val options =
                listOf(
                    Triple("auto", "Auto (Recommended)", "Uses Sui / Shizuku / Root -> LSPosed -> Accessibility automatically"),
                    Triple(
                        "elevated",
                        "Sui / Shizuku (Primary · No reboot)",
                        when {
                            elevatedOp && elevSnap.suiAvailable -> "Active via Zygisk-Sui · Clipboard & freeze protection ready"
                            elevatedOp && elevSnap.shizukuRunning -> "Active via Shizuku · Clipboard & freeze protection ready"
                            elevatedOp -> "Granted · Background clipboard active"
                            else -> "Not granted · Tap to unlock via ${elevSnap.providerDisplayName}"
                        },
                    ),
                    Triple(
                        "lsposed",
                        "LSPosed hook (Legacy · Reboot required)",
                        if (lsposedActive) "Active in LSPosed · Optional fallback when Sui / Shizuku is unavailable"
                        else "Optional · Only needed if you prefer a System Framework hook over Sui / Shizuku",
                    ),
                    Triple(
                        "accessibility",
                        "Accessibility service",
                        if (a11yEnabled) "Enabled · Compatibility mode"
                        else "Disabled · Only needed if LSPosed and Enhanced access are unavailable",
                    ),
                )
            options.forEach { (value, label, desc) ->
                val selected = currentPref == value
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(14.dp))
                        .selectable(selected = selected, role = Role.RadioButton) {
                            Settings.clipboardModePreference = value
                            suiFeedback = null
                            tick++
                            runCatching { ctx.startService(Intent(ctx, SyncService::class.java).setAction(ACTION_REFRESH_CAPABILITIES)) }
                            onChanged()
                            if (value == "elevated") {
                                val latestElev = ElevatedMode.inspect(ctx)
                                val hasOp = ElevatedMode.hasBackgroundClipboardOp(ctx)
                                if (!hasOp) {
                                    if (latestElev.binderReady) {
                                        requestSuiGrant()
                                    } else {
                                        val msg = "Zygisk-Sui / Shizuku is not running. Start Sui / Shizuku or grant via PC ADB."
                                        suiFeedback = msg
                                        Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show()
                                    }
                                }
                            }
                        }
                        .padding(vertical = 8.dp, horizontal = 4.dp),
                    verticalAlignment = Alignment.Top,
                ) {
                    RadioButton(selected = selected, onClick = null)
                    Spacer(Modifier.width(12.dp))
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(label, style = MaterialTheme.typography.bodyLarge, color = c.onSurface)
                        Text(desc, style = MaterialTheme.typography.bodySmall, color = c.onSurfaceVariant)
                    }
                }
            }
            if (currentPref == "lsposed" && !lsposedActive) {
                ExpressiveBlock(Modifier.fillMaxWidth()) {
                    Text(
                        "LSPosed hook is not active in this process yet. Open LSPosed Manager, enable Conduit with both System Framework and Conduit checked in scope, then force-stop Conduit (or reboot).",
                        style = MaterialTheme.typography.bodySmall,
                        color = c.onSurfaceVariant,
                    )
                }
            }
            if (shouldShowSuiGrantAction(currentPref, elevatedOp, lsposedActive, elevSnap.binderReady)) {
                FilledTonalButton(
                    onClick = { requestSuiGrant() },
                    enabled = !suiGranting,
                    modifier = Modifier.fillMaxWidth(),
                    shape = CircleShape,
                ) {
                    Text(
                        if (suiGranting) "Granting via ${elevSnap.providerDisplayName}…"
                        else "Grant background clipboard via ${elevSnap.providerDisplayName}",
                    )
                }
            }
            if (elevSnap.rootDetected && !elevatedOp && !elevSnap.binderReady && (currentPref == "elevated" || currentPref == "auto")) {
                FilledTonalButton(
                    onClick = {
                        if (suiGranting) return@FilledTonalButton
                        suiGranting = true
                        suiFeedback = null
                        ElevatedMode.grantViaRoot(ctx) { _, msg ->
                            suiGranting = false
                            suiFeedback = msg
                            tick++
                            onChanged()
                            runCatching {
                                ctx.startService(Intent(ctx, SyncService::class.java).setAction(ACTION_REFRESH_CAPABILITIES))
                            }
                            Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show()
                        }
                    },
                    enabled = !suiGranting,
                    modifier = Modifier.fillMaxWidth(),
                    shape = CircleShape,
                ) {
                    Text(if (suiGranting) "Granting via Root…" else "Grant background clipboard via Root (su)")
                }
            }
            if (currentPref == "elevated" && !elevatedOp && !elevSnap.binderReady && !elevSnap.rootDetected) {
                ExpressiveBlock(Modifier.fillMaxWidth()) {
                    Text(
                        "Zygisk-Sui / Shizuku was not detected. Ensure Sui or Shizuku is running, or run `conduit-daemon elevated grant` from your PC.",
                        style = MaterialTheme.typography.bodySmall,
                        color = c.onSurfaceVariant,
                    )
                }
            }
            suiFeedback?.takeIf { it.isNotBlank() }?.let { note ->
                Text(
                    note,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (elevatedOp) c.primary else c.onSurfaceVariant,
                )
            }
            if (shouldShowAccessibilityFallback(currentPref, elevatedOp, lsposedActive, elevSnap.binderReady, elevSnap.rootDetected)) {
                OutlinedButton(
                    onClick = onOpenAccessibility,
                    modifier = Modifier.fillMaxWidth(),
                    shape = CircleShape,
                ) {
                    Text(if (a11yEnabled) "Manage Accessibility service" else "Open Accessibility settings")
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
internal fun ElevatedModeAndExtensionsCard() {
    val ctx = LocalContext.current
    val view = LocalView.current
    val c = MaterialTheme.colorScheme
    var refreshTick by androidx.compose.runtime.remember { mutableStateOf(0) }
    var showGuide by rememberSaveable { mutableStateOf(false) }
    var showAddonTrackpad by rememberSaveable { mutableStateOf(false) }
    var addonsExpanded by rememberSaveable { mutableStateOf(false) }
    var grantingViaSui by androidx.compose.runtime.remember { mutableStateOf(false) }
    val telephonyPermLauncher =
        rememberLauncherForActivityResult(RequestMultiplePermissions()) {
            refreshTick++
            PhoneQuickController.pushStateToConnectedPeers(ctx)
        }
    RemoteControlModalSheet(
        visible = showAddonTrackpad,
        peerName = LinkStatus.peerName,
        onDismiss = { showAddonTrackpad = false },
    )
    val elev =
        androidx.compose.runtime.remember(refreshTick, Settings.enabledAddons) {
            ElevatedMode.inspect(ctx)
        }
    val peerCaps = PeerCapabilities.snapshot
    val slots =
        androidx.compose.runtime.remember(refreshTick, Settings.enabledAddons, peerCaps) {
            PluginBoundary.inspectSlots(ctx)
        }

    if (showGuide) {
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        ModalBottomSheet(
            onDismissRequest = { showGuide = false },
            sheetState = sheetState,
            shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
            containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
        ) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    FlClashShapeBadge(
                        icon = R.drawable.ic_shield_bolt,
                        active = elev.isElevated,
                        size = 44.dp,
                        iconSize = 22.dp,
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            "Unlock enhanced access",
                            style = MaterialTheme.typography.headlineSmall,
                        )
                        Text(
                            when {
                                elev.suiAvailable -> "Zygisk-Sui detected · Grant directly on this phone"
                                elev.shizukuRunning -> "Shizuku service running · Grant directly on this phone"
                                elev.lsposedActive -> "LSPosed active · System clipboard hook running"
                                else -> "Supports Zygisk-Sui, Shizuku, LSPosed, or PC ADB"
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = c.onSurfaceVariant,
                        )
                    }
                }
                Text(
                    if (elev.binderReady) {
                        "${elev.providerDisplayName} is active on this device. Tap below to grant verification code access, background clipboard, and unrestricted battery directly without a PC."
                    } else {
                        "Android hides verification codes and background clipboard by default. Grant via Zygisk-Sui / Shizuku on this phone, or click \"Unlock\" in Conduit on Windows."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = c.onSurface,
                )
                if (elev.binderReady) {
                    Button(
                        onClick = {
                            if (!grantingViaSui) {
                                grantingViaSui = true
                                ElevatedMode.grantViaSuiOrShizuku(ctx) { ok, msg ->
                                    grantingViaSui = false
                                    refreshTick++
                                    runCatching {
                                        ctx.startService(
                                            Intent(ctx, SyncService::class.java)
                                                .setAction(ACTION_REFRESH_CAPABILITIES),
                                        )
                                    }
                                    Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show()
                                    if (ok) showGuide = false
                                }
                            }
                        },
                        enabled = !grantingViaSui,
                        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                        shape = CircleShape,
                    ) {
                        Text(if (grantingViaSui) "Granting via ${elev.providerDisplayName}..." else "Grant via ${elev.providerDisplayName}")
                    }
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    FilledTonalButton(
                        onClick = {
                            showGuide = false
                            ElevatedMode.openDeveloperOptions(ctx)
                        },
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 12.dp),
                        shape = CircleShape,
                        colors =
                            ButtonDefaults.filledTonalButtonColors(
                                containerColor = c.secondaryContainer,
                                contentColor = c.onSecondaryContainer,
                            ),
                    ) {
                        Text(
                            "Developer options",
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    OutlinedButton(
                        onClick = {
                            refreshTick++
                            runCatching {
                                ctx.startService(
                                    Intent(ctx, SyncService::class.java)
                                        .setAction(ACTION_REFRESH_CAPABILITIES),
                                )
                            }
                            Toast.makeText(ctx, "Status updated", Toast.LENGTH_SHORT).show()
                        },
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 12.dp),
                        shape = CircleShape,
                    ) {
                        Text(
                            "Check status",
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if (elev.shizukuInstalled && !elev.suiAvailable) {
                    TextButton(
                        onClick = {
                            showGuide = false
                            ElevatedMode.openShizuku(ctx)
                        },
                        modifier = Modifier.align(Alignment.CenterHorizontally),
                    ) {
                        Text("Open Shizuku app")
                    }
                }
            }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(ExpressiveLayout.cardSpacing)) {
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.fillMaxWidth()) {
                PreferenceRow(
                    icon = R.drawable.ic_shield_bolt,
                    title = "Enhanced access",
                    subtitle =
                        when {
                            elev.isElevated && elev.suiAvailable ->
                                "Unlocked · Zygisk-Sui ready"
                            elev.isElevated && elev.lsposedActive ->
                                "Unlocked · LSPosed active"
                            elev.isElevated ->
                                "Verification codes and background clipboard unlocked"
                            elev.suiAvailable ->
                                "Zygisk-Sui detected · Tap to grant access"
                            elev.shizukuRunning ->
                                "Shizuku running · Tap to grant access"
                            elev.shizukuInstalled ->
                                "Shizuku available · Tap to finish setup"
                            elev.rootDetected ->
                                "Root (su) detected · Tap to grant access"
                            else ->
                                "Unlock verification codes and background clipboard"
                        },
                    onClick = { showGuide = true },
                    trailing = {
                        StatusPill(
                            text = if (elev.isElevated) "Active" else "Set up",
                            active = elev.isElevated,
                            showDot = elev.isElevated,
                        )
                    },
                )
                androidx.compose.foundation.layout.FlowRow(
                    Modifier
                        .fillMaxWidth()
                        .padding(start = 18.dp, end = 18.dp, bottom = 16.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    StatusPill(
                        text = "Verification codes",
                        active = elev.sensitiveNotificationsAllowed,
                        showDot = elev.sensitiveNotificationsAllowed,
                    )
                    StatusPill(
                        text = "Background clipboard",
                        active = elev.backgroundClipboardAllowed,
                        showDot = elev.backgroundClipboardAllowed,
                    )
                    StatusPill(
                        text = "Unrestricted battery",
                        active = elev.batteryOptimizationIgnored,
                        showDot = elev.batteryOptimizationIgnored,
                    )
                }
            }
        }

        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.fillMaxWidth()) {
                val enabledCount = slots.count { it.enabled }
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable { addonsExpanded = !addonsExpanded }
                        .padding(start = 18.dp, end = 18.dp, top = 16.dp, bottom = if (addonsExpanded) 8.dp else 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            "Optional add-ons",
                            style = MaterialTheme.typography.titleMedium,
                        )
                        Text(
                            if (enabledCount > 0) "$enabledCount active · Tap to ${if (addonsExpanded) "collapse" else "expand"}"
                            else "Extra features that stay off until you turn them on",
                            style = MaterialTheme.typography.bodySmall,
                            color = c.onSurfaceVariant,
                        )
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (enabledCount > 0) {
                            StatusPill("$enabledCount on", active = true)
                        }
                        StatusPill(
                            text = if (addonsExpanded) "Hide" else "Show",
                            active = addonsExpanded,
                        )
                    }
                }
                if (addonsExpanded) {
                    SettingsDivider()
                    slots.forEachIndexed { index, slot ->
                    val sendPluginCmd = { act: String, payload: String, toastMsg: String ->
                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        runCatching {
                            ctx.startService(
                                Intent(ctx, SyncService::class.java)
                                    .setAction(ACTION_PLUGIN_CONTROL)
                                    .putExtra(EXTRA_PLUGIN_ID, slot.spec.id)
                                    .putExtra(EXTRA_PLUGIN_ACTION, act)
                                    .putExtra(EXTRA_PLUGIN_PAYLOAD, payload),
                            )
                        }
                        Toast.makeText(ctx, toastMsg, Toast.LENGTH_SHORT).show()
                    }
                    val statusPrefix =
                        when {
                            slot.desktopRunning || slot.running -> "Running on PC · "
                            slot.enabled && slot.desktopReady -> "Ready · "
                            slot.desktopReady -> "Available on PC · "
                            else -> ""
                        }
                    SwitchPreferenceRow(
                        icon = addonIconRes(slot.spec.id),
                        title = slot.spec.name,
                        subtitle = statusPrefix + slot.spec.summary,
                        checked = slot.enabled,
                        onCheckedChange = { next ->
                            Settings.setAddonEnabled(slot.spec.id, next)
                            refreshTick++
                            runCatching {
                                if (!next) {
                                    ctx.startService(
                                        Intent(ctx, SyncService::class.java)
                                            .setAction(ACTION_PLUGIN_CONTROL)
                                            .putExtra(EXTRA_PLUGIN_ID, slot.spec.id)
                                            .putExtra(EXTRA_PLUGIN_ACTION, "stop"),
                                    )
                                } else if (slot.spec.id == "cloud-files") {
                                    ctx.startService(
                                        Intent(ctx, SyncService::class.java)
                                            .setAction(ACTION_PLUGIN_CONTROL)
                                            .putExtra(EXTRA_PLUGIN_ID, "cloud-files")
                                            .putExtra(EXTRA_PLUGIN_ACTION, "push_root"),
                                    )
                                } else {
                                    ctx.startService(
                                        Intent(ctx, SyncService::class.java)
                                            .setAction(ACTION_REFRESH_CAPABILITIES),
                                    )
                                }
                            }
                        },
                    )
                    if (slot.enabled) {
                        androidx.compose.foundation.layout.FlowRow(
                            Modifier
                                .fillMaxWidth()
                                .padding(start = 54.dp, end = 18.dp, bottom = 12.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            when (slot.spec.id) {
                                "audio-output" -> {
                                    Surface(
                                        onClick = { sendPluginCmd("start", "", "Streaming PC audio to this phone...") },
                                        shape = CircleShape,
                                        color = c.primaryContainer,
                                    ) {
                                        Text(
                                            "Play PC audio here",
                                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = c.onPrimaryContainer,
                                        )
                                    }
                                    if (slot.desktopRunning || slot.running || AudioOutputPlayer.active) {
                                        Surface(
                                            onClick = {
                                                AudioOutputPlayer.stop()
                                                sendPluginCmd("stop", "", "Stopping PC audio stream...")
                                            },
                                            shape = CircleShape,
                                            color = c.secondaryContainer,
                                        ) {
                                            Text(
                                                "Stop",
                                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                                style = MaterialTheme.typography.labelMedium,
                                                color = c.onSecondaryContainer,
                                            )
                                        }
                                    }
                                }

                                "virtual-webcam" -> {
                                    Surface(
                                        onClick = { sendPluginCmd("start", "", "Streaming back camera to PC...") },
                                        shape = CircleShape,
                                        color = c.primaryContainer,
                                    ) {
                                        Text(
                                            "Back camera -> PC",
                                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = c.onPrimaryContainer,
                                        )
                                    }
                                    Surface(
                                        onClick = { sendPluginCmd("camera_front", "", "Streaming front camera to PC...") },
                                        shape = CircleShape,
                                        color = c.secondaryContainer,
                                    ) {
                                        Text(
                                            "Front camera -> PC",
                                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = c.onSecondaryContainer,
                                        )
                                    }
                                    if (slot.desktopRunning || slot.running) {
                                        Surface(
                                            onClick = { sendPluginCmd("stop", "", "Stopping camera stream...") },
                                            shape = CircleShape,
                                            color = c.surfaceContainerHighest,
                                        ) {
                                            Text(
                                                "Stop",
                                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                                style = MaterialTheme.typography.labelMedium,
                                                color = c.onSurface,
                                            )
                                        }
                                    }
                                }

                                "telephony-sms" -> {
                                    val smsGranted =
                                        ctx.checkSelfPermission(Manifest.permission.SEND_SMS) ==
                                            PackageManager.PERMISSION_GRANTED
                                    val callGranted =
                                        ctx.checkSelfPermission(Manifest.permission.CALL_PHONE) ==
                                            PackageManager.PERMISSION_GRANTED
                                    if (!smsGranted || !callGranted) {
                                        Surface(
                                            onClick = {
                                                telephonyPermLauncher.launch(
                                                    arrayOf(
                                                        Manifest.permission.CALL_PHONE,
                                                        Manifest.permission.READ_PHONE_STATE,
                                                        Manifest.permission.ANSWER_PHONE_CALLS,
                                                        Manifest.permission.SEND_SMS,
                                                    ),
                                                )
                                            },
                                            shape = CircleShape,
                                            color = c.primaryContainer,
                                        ) {
                                            Text(
                                                "Grant direct call & SMS access",
                                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                                style = MaterialTheme.typography.labelMedium,
                                                color = c.onPrimaryContainer,
                                            )
                                        }
                                    } else {
                                        Surface(
                                            onClick = {
                                                PhoneQuickController.pushStateToConnectedPeers(ctx)
                                                Toast.makeText(ctx, "Direct calls & SMS ready on PC", Toast.LENGTH_SHORT).show()
                                            },
                                            shape = CircleShape,
                                            color = c.secondaryContainer,
                                        ) {
                                            Text(
                                                "Direct background SMS & calls active",
                                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                                style = MaterialTheme.typography.labelSmall,
                                                color = c.onSecondaryContainer,
                                            )
                                        }
                                    }
                                }

                                "remote-input" -> {
                                    Surface(
                                        onClick = { showAddonTrackpad = true },
                                        shape = CircleShape,
                                        color = c.primaryContainer,
                                    ) {
                                        Text(
                                            "Open PC trackpad & keyboard",
                                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = c.onPrimaryContainer,
                                        )
                                    }
                                    Surface(
                                        onClick = { sendPluginCmd("start", "", "Opening phone trackpad on PC...") },
                                        shape = CircleShape,
                                        color = c.secondaryContainer,
                                    ) {
                                        Text(
                                            "Control phone from PC",
                                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = c.onSecondaryContainer,
                                        )
                                    }
                                    if (slot.desktopRunning || slot.running) {
                                        Surface(
                                            onClick = { sendPluginCmd("stop", "", "Closing trackpad on PC...") },
                                            shape = CircleShape,
                                            color = c.surfaceContainerHighest,
                                        ) {
                                            Text(
                                                "Stop",
                                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                                style = MaterialTheme.typography.labelMedium,
                                                color = c.onSurface,
                                            )
                                        }
                                    }
                                }

                                "cloud-files" -> {
                                    val allFiles = PluginBoundary.hasAllFilesAccess()
                                    if (!allFiles && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                                        Surface(
                                            onClick = {
                                                runCatching {
                                                    ctx.startActivity(
                                                        Intent(
                                                            AndroidSettings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                                                            Uri.parse("package:${ctx.packageName}"),
                                                        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                                    )
                                                }
                                            },
                                            shape = CircleShape,
                                            color = c.primaryContainer,
                                        ) {
                                            Text(
                                                "Grant folder access",
                                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                                style = MaterialTheme.typography.labelMedium,
                                                color = c.onPrimaryContainer,
                                            )
                                        }
                                    } else {
                                        Surface(
                                            onClick = { sendPluginCmd("push_root", "", "Synced folder list to PC") },
                                            shape = CircleShape,
                                            color = c.primaryContainer,
                                        ) {
                                            Text(
                                                "Refresh folders on PC",
                                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                                style = MaterialTheme.typography.labelMedium,
                                                color = c.onPrimaryContainer,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if (index < slots.lastIndex) {
                        SettingsDivider()
                    }
                }
                }
            }
        }
    }
}

@Composable
private fun DeviceManagementCard(
    peerName: String?,
    pairedDeviceId: String?,
    pairing: Boolean,
    onPair: () -> Unit,
    onCancelPair: () -> Unit,
    onForget: () -> Unit,
    devices: List<ConnectedDevice> = emptyList(),
    selectedDeviceId: String? = null,
    onSelectDevice: (String) -> Unit = {},
    onForgetDevice: (String) -> Unit = {},
    onRenameDevice: (String, String) -> Unit = { _, _ -> },
    onSetDeviceEnabled: (String, Boolean) -> Unit = { _, _ -> },
    onSetDeviceFeature: (String, String, Boolean) -> Unit = { _, _, _ -> },
) {
    val c = MaterialTheme.colorScheme
    ExpressiveCard(Modifier.fillMaxWidth()) {
        Column {
            if (devices.isEmpty()) {
                PreferenceRow(
                    R.drawable.ic_desktop,
                    peerName ?: "No paired computers",
                    subtitle = "Pair your first computer",
                )
            } else {
                devices.forEach { device ->
                    val selected = device.id == selectedDeviceId
                    val paused = !device.enabled || device.state == LinkState.Paused
                    val connected = device.state == LinkState.Connected
                    val name = device.name.ifBlank { "computer" }
                    val routeClean = cleanRouteLabel(device.path)
                    PreferenceRow(
                        icon = R.drawable.ic_desktop,
                        title = device.name.ifBlank { "Computer" },
                        subtitle =
                            (if (selected) "Send target · " else "") +
                                when {
                                    paused -> "Paused"
                                    connected -> "Connected"
                                    isLinkRequestedState(device.state) -> "Connecting…"
                                    else -> "Offline"
                                } +
                                routeClean
                                    .takeIf { it.isNotBlank() && !paused }
                                    ?.let { " · $it" }
                                    .orEmpty(),
                        onClick = { onSelectDevice(device.id) },
                        trailing = {
                            val rowConnecting = !paused && !connected && isLinkRequestedState(device.state)
                            StatusPill(
                                text =
                                    when {
                                        paused -> "Paused"
                                        connected -> "Online"
                                        rowConnecting -> "Connecting…"
                                        else -> "Offline"
                                    },
                                active = connected || rowConnecting,
                                showDot = connected,
                                loading = rowConnecting,
                            )
                        },
                    )
                    if (!pairing) {
                        ExpressiveBlock(
                            modifier =
                                Modifier
                                    .fillMaxWidth()
                                    .padding(start = 16.dp, end = 16.dp, bottom = 14.dp),
                            corner = 18.dp,
                        ) {
                            Column(
                                Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Row(
                                    Modifier
                                        .fillMaxWidth()
                                        .horizontalScroll(rememberScrollState()),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    FilterChip(
                                        selected = device.notificationsEnabled,
                                        onClick = {
                                            onSetDeviceFeature(
                                                device.id,
                                                FEATURE_NOTIFICATIONS,
                                                !device.notificationsEnabled,
                                            )
                                        },
                                        shape = CircleShape,
                                        colors =
                                            FilterChipDefaults.filterChipColors(
                                                selectedContainerColor = c.secondaryContainer,
                                                selectedLabelColor = c.onSecondaryContainer,
                                            ),
                                        label = { Text("Notifications") },
                                    )
                                    FilterChip(
                                        selected = device.clipboardEnabled,
                                        onClick = {
                                            onSetDeviceFeature(
                                                device.id,
                                                FEATURE_CLIPBOARD,
                                                !device.clipboardEnabled,
                                            )
                                        },
                                        shape = CircleShape,
                                        colors =
                                            FilterChipDefaults.filterChipColors(
                                                selectedContainerColor = c.secondaryContainer,
                                                selectedLabelColor = c.onSecondaryContainer,
                                            ),
                                        label = { Text("Clipboard") },
                                    )
                                    FilterChip(
                                        selected = device.capturesEnabled,
                                        onClick = {
                                            onSetDeviceFeature(
                                                device.id,
                                                FEATURE_CAPTURES,
                                                !device.capturesEnabled,
                                            )
                                        },
                                        shape = CircleShape,
                                        colors =
                                            FilterChipDefaults.filterChipColors(
                                                selectedContainerColor = c.secondaryContainer,
                                                selectedLabelColor = c.onSecondaryContainer,
                                            ),
                                        label = { Text("Photos") },
                                    )
                                }
                                Row(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    TextButton(onClick = { onRenameDevice(device.id, device.name) }) {
                                        Text("Rename", color = c.onSurfaceVariant)
                                    }
                                    TextButton(onClick = { onForgetDevice(device.id) }) {
                                        Text("Forget $name", color = c.onSurfaceVariant)
                                    }
                                    FilledTonalButton(
                                        onClick = { onSetDeviceEnabled(device.id, paused) },
                                        shape = CircleShape,
                                        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 6.dp),
                                        colors =
                                            ButtonDefaults.filledTonalButtonColors(
                                                containerColor =
                                                    if (paused) {
                                                        c.primaryContainer
                                                    } else {
                                                        ExpressiveSurface.pillNeutral()
                                                    },
                                                contentColor =
                                                    if (paused) {
                                                        c.onPrimaryContainer
                                                    } else {
                                                        c.onSurface
                                                    },
                                            ),
                                    ) {
                                        Text(if (paused) "Connect" else "Pause")
                                    }
                                }
                            }
                        }
                    }
                    SettingsDivider()
                }
            }
            PreferenceRow(
                icon = R.drawable.ic_add,
                title = if (pairing) "Cancel pairing" else "Add another computer",
                subtitle = if (pairing) "Pairing is in progress" else "Keep existing computers paired and connected",
                onClick = if (pairing) onCancelPair else onPair,
            )
        }
    }
}

@Composable
private fun DeviceActionsCard(
    history: List<HistoryEntry>,
    onOpenHistory: () -> Unit,
) {
    val latest = history.firstOrNull()
    val c = MaterialTheme.colorScheme
    val view = LocalView.current
    val interaction =
        androidx.compose.runtime.remember {
            androidx.compose.foundation.interaction
                .MutableInteractionSource()
        }
    val pressed by interaction.collectIsPressedAsState()
    ExpressiveCard(
        Modifier
            .fillMaxWidth()
            .elasticPress(pressed, 0.975f)
            .clickable(
                interactionSource = interaction,
                indication = androidx.compose.foundation.LocalIndication.current,
                onClick = {
                    view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                    onOpenHistory()
                },
            ),
    ) {
        Column(
            Modifier.padding(horizontal = 18.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                FlClashShapeBadge(
                    icon = R.drawable.ic_clipboard,
                    active = latest != null,
                    size = 44.dp,
                    iconSize = 20.dp,
                )
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text("Clipboard", style = MaterialTheme.typography.titleMedium)
                    Text(
                        if (latest == null) {
                            "No clipboard items yet"
                        } else if (latest.direction == Direction.Sent) {
                            "Sent to desktop · ${latest.ago()}"
                        } else {
                            "Received from desktop · ${latest.ago()}"
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = c.onSurfaceVariant,
                    )
                }
                if (history.isNotEmpty()) StatusPill(history.size.toString(), active = true)
                Icon(
                    painterResource(R.drawable.ic_chevron),
                    "Open clipboard history",
                    Modifier.size(19.dp),
                    tint = c.onSurfaceVariant,
                )
            }
            if (latest != null) {
                ExpressiveBlock(
                    modifier = Modifier.fillMaxWidth(),
                    corner = 16.dp,
                ) {
                    Text(
                        latest.preview.ifBlank { "Image copied" },
                        modifier = Modifier.padding(horizontal = 14.dp, vertical = 11.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

@Composable
internal fun SettingsDivider() {
    HorizontalDivider(
        Modifier.padding(start = 74.dp, end = 18.dp),
        thickness = 0.5.dp,
        color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.35f),
    )
}

@Composable
internal fun PreferenceRow(
    icon: Int,
    title: String,
    subtitle: String? = null,
    onClick: (() -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
) {
    val c = MaterialTheme.colorScheme
    val view = LocalView.current
    val interaction =
        androidx.compose.runtime.remember {
            androidx.compose.foundation.interaction
                .MutableInteractionSource()
        }
    val pressed by interaction.collectIsPressedAsState()
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 64.dp)
            .then(
                if (onClick != null) {
                    Modifier
                        .elasticPress(pressed, 0.985f)
                        .clickable(
                            interactionSource = interaction,
                            indication = androidx.compose.foundation.LocalIndication.current,
                            onClick = {
                                view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                                onClick()
                            },
                        )
                } else {
                    Modifier
                },
            ).padding(start = 18.dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Box(
            Modifier
                .size(40.dp)
                .background(ExpressiveSurface.blockContainer(), RoundedCornerShape(13.dp)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(painterResource(icon), null, Modifier.size(20.dp), tint = c.primary)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(tr(title), style = MaterialTheme.typography.bodyLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
            subtitle?.takeIf(String::isNotBlank)?.let {
                Text(
                    tr(it),
                    style = MaterialTheme.typography.bodySmall,
                    color = c.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (trailing != null) {
            trailing()
        } else if (onClick != null) {
            Icon(painterResource(R.drawable.ic_chevron), null, Modifier.size(19.dp), tint = c.onSurfaceVariant)
        }
    }
}

@Composable
internal fun SwitchPreferenceRow(
    icon: Int,
    title: String,
    subtitle: String? = null,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    val c = MaterialTheme.colorScheme
    val view = LocalView.current
    val localizedTitle = tr(title)
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 66.dp)
            .toggleable(
                value = checked,
                role = Role.Switch,
                onValueChange = {
                    view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                    onCheckedChange(it)
                },
            )
            .semantics(mergeDescendants = true) { contentDescription = localizedTitle }
            .padding(horizontal = 18.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        FlClashShapeBadge(icon = icon, active = checked)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(localizedTitle, style = MaterialTheme.typography.bodyLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
            subtitle?.takeIf(String::isNotBlank)?.let {
                Text(
                    tr(it),
                    style = MaterialTheme.typography.bodySmall,
                    color = c.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Switch(checked = checked, onCheckedChange = null)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun HistoryScreen(
    history: List<HistoryEntry>,
    onBack: () -> Unit,
    onClear: () -> Unit,
) {
    var query by rememberSaveable { mutableStateOf("") }
    val filtered = filterHistory(history, query)
    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        "Clipboard history",
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.SemiBold,
                    )
                },
                colors =
                    TopAppBarDefaults.topAppBarColors(
                        containerColor = MaterialTheme.colorScheme.background,
                    ),
                navigationIcon = {
                    TextButton(onClick = onBack, modifier = Modifier.heightIn(min = 48.dp)) {
                        Text("Back")
                    }
                },
                actions = {
                    if (history.isNotEmpty()) {
                        TextButton(onClick = onClear, modifier = Modifier.heightIn(min = 48.dp)) {
                            Text("Clear")
                        }
                    }
                },
            )
        },
    ) { insets ->
        LazyColumn(
            modifier = Modifier.padding(insets),
            contentPadding =
                PaddingValues(
                    start = ExpressiveLayout.pageInset,
                    top = 12.dp,
                    end = ExpressiveLayout.pageInset,
                    bottom = 28.dp,
                ),
            verticalArrangement = Arrangement.spacedBy(ExpressiveLayout.cardSpacing),
        ) {
            item {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(24.dp),
                    singleLine = true,
                    label = { Text("Search") },
                )
            }
            if (history.isEmpty()) {
                item {
                    Text(
                        "No clipboard history",
                        modifier = Modifier.padding(vertical = 12.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            } else if (filtered.isEmpty()) {
                item {
                    Text(
                        "No matches",
                        modifier = Modifier.padding(vertical = 12.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            } else {
                items(filtered, key = { "${it.at}:${it.direction}:${it.preview.hashCode()}" }) { ClipRow(it) }
            }
        }
    }
}

internal fun filterHistory(
    entries: List<HistoryEntry>,
    query: String,
): List<HistoryEntry> {
    val needle = query.trim()
    if (needle.isEmpty()) return entries
    return entries.filter { entry ->
        entry.preview.contains(needle, ignoreCase = true) ||
            entry.direction.name.contains(needle, ignoreCase = true)
    }
}

private fun extractClipWebUrl(text: String): String? {
    val trimmed = text.trim()
    if (trimmed.isEmpty() || trimmed.length > 2048 || trimmed.any { it.isWhitespace() }) return null
    val lower = trimmed.lowercase()
    return if (lower.startsWith("http://") || lower.startsWith("https://")) trimmed else null
}

@Composable
internal fun ClipRow(entry: HistoryEntry) {
    val context = LocalContext.current
    val view = LocalView.current
    val sent = entry.direction == Direction.Sent
    val directionLabel = if (sent) "Sent" else "Received"
    val webUrl = if (!entry.image) extractClipWebUrl(entry.preview) else null
    val copyAction = {
        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
        val cm = context.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as? android.content.ClipboardManager
        cm?.setPrimaryClip(android.content.ClipData.newPlainText("Conduit", entry.preview))
        runCatching {
            context.startService(
                Intent(context, SyncService::class.java)
                    .setAction(ACTION_PUSH_CLIP_TEXT)
                    .putExtra("text", entry.preview),
            )
        }
        Toast.makeText(context, "Copied to clipboard", Toast.LENGTH_SHORT).show()
    }
    val interaction =
        androidx.compose.runtime.remember {
            androidx.compose.foundation.interaction
                .MutableInteractionSource()
        }
    val pressed by interaction.collectIsPressedAsState()
    ExpressiveCard(
        modifier =
            Modifier
                .fillMaxWidth()
                .then(
                    if (!entry.image) {
                        Modifier
                            .elasticPress(pressed, 0.98f)
                            .clickable(
                                interactionSource = interaction,
                                indication = androidx.compose.foundation.LocalIndication.current,
                                onClick = copyAction,
                            )
                    } else {
                        Modifier
                    },
                ),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 18.dp, vertical = 15.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Surface(
                    modifier = Modifier.semantics { contentDescription = entry.direction.name },
                    shape = CircleShape,
                    color = if (sent) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.secondaryContainer,
                ) {
                    Text(
                        directionLabel,
                        modifier = Modifier.padding(horizontal = 11.dp, vertical = 4.dp),
                        style = MaterialTheme.typography.labelMedium,
                        color = if (sent) MaterialTheme.colorScheme.onPrimaryContainer else MaterialTheme.colorScheme.onSecondaryContainer,
                    )
                }
                Text(
                    entry.ago().toString(),
                    modifier = Modifier.weight(1f),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (webUrl != null) {
                    Surface(
                        onClick = {
                            runCatching {
                                context.startActivity(
                                    Intent(Intent.ACTION_VIEW, android.net.Uri.parse(webUrl))
                                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                )
                            }.onFailure {
                                Toast.makeText(context, "No browser available", Toast.LENGTH_SHORT).show()
                            }
                        },
                        shape = CircleShape,
                        color = MaterialTheme.colorScheme.secondaryContainer,
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 11.dp, vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(
                                "Open link",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSecondaryContainer,
                            )
                        }
                    }
                }
            }
            Text(
                entry.preview,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 4,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun SettingsGroup(
    historyCount: Int,
    hideNotifications: Boolean,
    onHideNotifications: (Boolean) -> Unit,
    onOpenHistory: () -> Unit,
) {
    ExpressiveCard(Modifier.fillMaxWidth()) {
        Column {
            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .clickable(onClick = onOpenHistory)
                        .padding(horizontal = 16.dp, vertical = 14.dp)
                        .heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        "Clipboard history",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Medium,
                    )
                    Text(
                        if (historyCount == 0) "No saved items" else "$historyCount saved items",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Text(
                    "Open",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                )
            }

            SettingsDivider()

            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 14.dp)
                        .heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        "Hide notification content",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Medium,
                    )
                    Text(
                        "Mirror app names only",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Spacer(Modifier.size(12.dp))
                Switch(
                    checked = hideNotifications,
                    onCheckedChange = onHideNotifications,
                    modifier =
                        Modifier.semantics {
                            contentDescription = "Hide notification content on Windows"
                        },
                )
            }
        }
    }
}
private fun openReceivedTransfer(context: android.content.Context, transfer: FileTransfer) {
    val rawUri = transfer.contentUri
    if (rawUri.isNullOrBlank()) {
        openDownloadsFolder(context)
        return
    }
    val uri = runCatching { Uri.parse(rawUri) }.getOrNull()
    if (uri == null) {
        openDownloadsFolder(context)
        return
    }
    val mime = transfer.mimeType?.takeIf { it.isNotBlank() } ?: "*/*"
    val viewIntent =
        Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
    val started =
        runCatching {
            context.startActivity(Intent.createChooser(viewIntent, transfer.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        }.getOrDefault(false)
    if (!started) {
        openDownloadsFolder(context)
    }
}

private fun openDownloadsFolder(context: android.content.Context) {
    val downloadsIntent =
        Intent(android.app.DownloadManager.ACTION_VIEW_DOWNLOADS)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    val opened =
        runCatching {
            context.startActivity(downloadsIntent)
            true
        }.getOrDefault(false)
    if (!opened) {
        android.widget.Toast
            .makeText(context, "Files are saved in Downloads", android.widget.Toast.LENGTH_SHORT)
            .show()
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RelayServersSheet(
    initialEndpoints: List<RelayEndpoint>,
    onDismiss: () -> Unit,
    onSaved: () -> Unit,
) {
    val ctx = LocalContext.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var rawText by rememberSaveable { mutableStateOf(RelayCatalog.formatForEdit(initialEndpoints)) }
    var errorText by rememberSaveable { mutableStateOf<String?>(null) }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Relay servers", style = MaterialTheme.typography.headlineSmall)
                StatusPill(
                    text = if (initialEndpoints.isEmpty()) "Auto / Iroh" else "${initialEndpoints.size} configured",
                    active = initialEndpoints.isNotEmpty(),
                    showDot = initialEndpoints.isNotEmpty(),
                )
            }
            Text(
                "Self-hosted relays sync automatically from your paired Windows PC. Enter one host:port per line to override or pre-configure.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            OutlinedTextField(
                value = rawText,
                onValueChange = {
                    rawText = it
                    errorText = null
                },
                modifier = Modifier.fillMaxWidth(),
                label = { Text("Relays (host:port)") },
                placeholder = { Text("relay.example.com:41113") },
                minLines = 3,
                maxLines = 6,
                isError = errorText != null,
                supportingText = errorText?.let { msg -> { Text(msg) } },
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                OutlinedButton(
                    onClick = {
                        RelayCatalog.save(ctx.filesDir, emptyList())
                        ctx.startService(Intent(ctx, SyncService::class.java).setAction(ACTION_RELOAD_RELAYS))
                        Toast.makeText(ctx, "Relay list cleared", Toast.LENGTH_SHORT).show()
                        onSaved()
                    },
                    modifier = Modifier.weight(1f),
                ) {
                    Text("Clear")
                }
                Button(
                    onClick = {
                        val trimmed = rawText.trim()
                        if (trimmed.isEmpty()) {
                            RelayCatalog.save(ctx.filesDir, emptyList())
                            ctx.startService(Intent(ctx, SyncService::class.java).setAction(ACTION_RELOAD_RELAYS))
                            Toast.makeText(ctx, "Relay list cleared", Toast.LENGTH_SHORT).show()
                            onSaved()
                            return@Button
                        }
                        val parsed = RelayCatalog.parseTextList(trimmed, existing = initialEndpoints)
                        if (parsed.isEmpty()) {
                            errorText = "Enter valid host:port entries (e.g. relay.example.com:41113)"
                            return@Button
                        }
                        RelayCatalog.save(ctx.filesDir, parsed)
                        ctx.startService(Intent(ctx, SyncService::class.java).setAction(ACTION_RELOAD_RELAYS))
                        Toast.makeText(ctx, "Saved ${parsed.size} relay server(s)", Toast.LENGTH_SHORT).show()
                        onSaved()
                    },
                    modifier = Modifier.weight(1f),
                ) {
                    Text("Save")
                }
            }
        }
    }
}

private fun renderPairingQrBitmap(payload: String, sizePx: Int): Bitmap? =
    runCatching {
        val matrix = QRCodeWriter().encode(payload, BarcodeFormat.QR_CODE, sizePx, sizePx)
        val pixels = IntArray(sizePx * sizePx) { i ->
            val x = i % sizePx
            val y = i / sizePx
            if (matrix.get(x, y)) 0xFF000000.toInt() else 0xFFFFFFFF.toInt()
        }
        Bitmap.createBitmap(pixels, sizePx, sizePx, Bitmap.Config.ARGB_8888)
    }.getOrNull()
