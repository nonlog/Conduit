@file:OptIn(
    androidx.compose.material3.ExperimentalMaterial3Api::class,
    androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class,
)

package com.conduit.sync

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.Color as AndroidColor
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import android.util.Log
import android.view.HapticFeedbackConstants
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.util.Locale

private const val TAG = "conduit.share"

/**
 * How many files one share may carry.
 *
 * The bulk lane is bounded separately from controls. Excess files are named in the toast;
 * Link also reports queue-admission failures by transfer ID.
 */
internal const val MAX_SHARE_FILES = 16

internal fun <T> boundedShare(items: List<T>): List<T> = items.distinct().take(MAX_SHARE_FILES)

/** A deliberate web-page share, not arbitrary clipboard text. */
internal fun sharedWebUrl(text: String): String? = HandoffLinks.validateUrl(text)

/**
 * Chrome can attach a preview image to an otherwise normal page share. That preview is auxiliary:
 * when the intent also carries a real http(s) URL plus page metadata, the URL is the user's payload.
 * Explicit image/file shares still win when there is no page signal.
 */
internal fun sharedPageUrl(
    text: String?,
    title: String?,
    mimeType: String?,
    hasUris: Boolean,
): String? {
    val url = text?.let(::sharedWebUrl) ?: return null
    if (!hasUris) return url
    val textShare = mimeType?.startsWith("text/", ignoreCase = true) == true
    return url.takeIf { textShare || !title.isNullOrBlank() }
}

internal data class ShareDestination(
    val id: String,
    val name: String,
    val desktopId: String,
    val relayTargetPeerId: String? = null,
    val isPhone: Boolean = false,
    val online: Boolean = true,
    val detail: String,
    val viaDesktopName: String? = null,
)

internal fun desktopShareDetail(device: ConnectedDevice?, connected: Boolean): String {
    if (!connected) return "Computer · Queued"
    val route = cleanRouteLabel(device?.path)
    return if (route.isNotEmpty()) "Computer · $route" else "Computer · Connected"
}

internal fun phoneShareDetail(device: ConnectedDevice): String {
    val route = cleanRouteLabel(device.path)
    return if (route.isNotEmpty()) "Phone · $route" else "Phone · Direct"
}

internal fun buildShareDestinations(
    primaryDesktopId: String,
    primaryDesktopName: String,
    primaryConnected: Boolean,
    devices: List<ConnectedDevice>,
    relayPhones: List<RelayPhone>,
): List<ShareDestination> {
    val result = ArrayList<ShareDestination>(1 + devices.size + relayPhones.size)
    val primaryDevice = devices.firstOrNull { it.id == primaryDesktopId }
    if (primaryDesktopId.isNotBlank() && primaryDevice?.isPhone != true) {
        result.add(
            ShareDestination(
                id = "desktop:$primaryDesktopId",
                name = primaryDesktopName,
                desktopId = primaryDesktopId,
                relayTargetPeerId = null,
                isPhone = false,
                online = primaryConnected,
                detail = desktopShareDetail(primaryDevice, primaryConnected),
            ),
        )
    }
    devices
        .filter { !it.isPhone && it.id != primaryDesktopId && it.state == LinkState.Connected }
        .forEach { desktop ->
            result.add(
                ShareDestination(
                    id = "desktop:${desktop.id}",
                    name = desktop.name.ifBlank { "Computer" },
                    desktopId = desktop.id,
                    relayTargetPeerId = null,
                    isPhone = false,
                    online = true,
                    detail = desktopShareDetail(desktop, true),
                ),
            )
        }
    val directPhoneIds = HashSet<String>()
    devices
        .filter { it.isPhone && it.state == LinkState.Connected }
        .forEach { phone ->
            directPhoneIds.add(phone.id)
            result.add(
                ShareDestination(
                    id = "phone:direct:${phone.id}",
                    name = phone.name.ifBlank { "Phone" },
                    desktopId = phone.id,
                    relayTargetPeerId = null,
                    isPhone = true,
                    online = true,
                    detail = phoneShareDetail(phone),
                ),
            )
        }
    relayPhones
        .filterNot { it.id in directPhoneIds }
        .forEach { phone ->
            result.add(
                ShareDestination(
                    id = "phone:${phone.viaDesktopId}:${phone.id}",
                    name = phone.name.ifBlank { "Phone" },
                    desktopId = phone.viaDesktopId,
                    relayTargetPeerId = phone.id,
                    isPhone = true,
                    online = true,
                    detail = "Phone · via ${phone.viaDesktopName}",
                    viaDesktopName = phone.viaDesktopName,
                ),
            )
        }
    return result
}

internal fun formatShareSize(bytes: Long): String? {
    if (bytes <= 0L) return null
    return when {
        bytes < 1024L -> "$bytes B"
        bytes < 1024L * 1024L -> String.format(Locale.US, "%.1f KB", bytes / 1024.0)
        bytes < 1024L * 1024L * 1024L -> String.format(Locale.US, "%.1f MB", bytes / (1024.0 * 1024.0))
        else -> String.format(Locale.US, "%.2f GB", bytes / (1024.0 * 1024.0 * 1024.0))
    }
}

internal fun sharePayloadSummary(
    totalCount: Int,
    sendingCount: Int,
    singleName: String? = null,
    singleSizeBytes: Long? = null,
): String {
    if (totalCount > sendingCount) return "First $sendingCount of $totalCount files"
    if (sendingCount == 1) {
        val cleanName = singleName?.trim()?.takeIf(String::isNotEmpty)
        val sizeLabel = singleSizeBytes?.let(::formatShareSize)
        return when {
            cleanName != null && sizeLabel != null -> "$cleanName · $sizeLabel"
            cleanName != null -> cleanName
            sizeLabel != null -> "1 file · $sizeLabel"
            else -> "1 file"
        }
    }
    return "$sendingCount files"
}

private data class PendingSharePicker(
    val sending: List<Uri>,
    val totalCount: Int,
    val destinations: List<ShareDestination>,
)

private data class SharePreviewMeta(
    val name: String? = null,
    val sizeBytes: Long? = null,
)

/**
 * Conduit's entry in the system share sheet.
 *
 * For single-target shares, no UI is inflated: it reads the intent, hands the work to [SyncService]
 * and finishes immediately. When relayed phones are available and no explicit target was chosen,
 * it presents a Material 3 Expressive bottom sheet directly over the calling app.
 *
 * The one subtle part is the URI permission. A share grants read access to *this* app for
 * the URIs on the intent, and that grant is tied to the component that received it. The
 * service is what actually opens the stream, possibly seconds later on its sender thread, so
 * the URIs are forwarded in a [ClipData] with [Intent.FLAG_GRANT_READ_URI_PERMISSION] — that
 * re-grants them to the service and ties the grant to its lifetime instead of to this
 * activity, which is gone by then.
 */
class ShareActivity : ComponentActivity() {

    private var pendingPicker by mutableStateOf<PendingSharePicker?>(null)
    private var composeMounted = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Settings.load(this)
        dispatchShare(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        dispatchShare(intent)
    }

    private fun dispatchShare(intent: Intent) {
        val uris = uris(intent).distinct()
        val text = intent.getStringExtra(Intent.EXTRA_TEXT)
        val title = intent.getCharSequenceExtra(Intent.EXTRA_TITLE)?.toString()?.trim()?.takeIf(String::isNotEmpty)
            ?: intent.getStringExtra(Intent.EXTRA_SUBJECT)?.trim()?.takeIf(String::isNotEmpty)
        val trusted = PairedDesktops.list(filesDir)
        val shortcut = intent.getStringExtra("android.intent.extra.shortcut.ID")
        val fromShortcut = PairedDesktops.targetFromShortcut(trusted, shortcut)
        val explicit = intent.getStringExtra(EXTRA_PEER_ID)
        if (shortcut != null && fromShortcut == null ||
            explicit != null && trusted.none { it.id == explicit }
        ) {
            toast("This computer is no longer trusted; select a paired target")
            finishSilently()
            return
        }
        val explicitTarget = fromShortcut ?: explicit
        val livePeerIds = SyncService.connectedLinks().map { it.first }
        val target = explicitTarget ?: resolveActiveDeviceId(
            LinkStatus.devices,
            PairedDesktops.selected(filesDir),
            Identity.peer(filesDir),
        ) ?: livePeerIds.firstOrNull()
        val device = trusted.firstOrNull { it.id == target }
        val peer = device?.name?.ifBlank { "the desktop" } ?: "the desktop"

        // A share with no session would be queued onto a link that drops it, so the honest
        // answer is to say so and start a connection the next share can use. Use the service's
        // authenticated snapshot as the final authority: the UI device list is published on
        // the main thread and can lag a companion reconnect by one frame.
        val targetConnected = target != null && (
            target in livePeerIds || LinkStatus.devices.any {
                it.id == target && it.state == LinkState.Connected
            }
        )
        if (target == null) {
            Log.w(TAG, "share arrived with no paired desktop")
            toast("Pair a desktop in Conduit first")
            finishSilently()
            return
        }
        val pageUrl = sharedPageUrl(text, title, intent.type, uris.isNotEmpty())
        when {
            pageUrl != null -> {
                startForegroundService(
                    Intent(this, SyncService::class.java)
                        .setAction(ACTION_SHARE)
                        .putExtra(EXTRA_PEER_ID, target)
                        .putExtra(Intent.EXTRA_TEXT, pageUrl)
                        .putExtra(Intent.EXTRA_TITLE, title),
                )
                Log.i(
                    TAG,
                    "sharing web page instead of ${uris.size} auxiliary URI(s); type=${intent.type}",
                )
                toast(if (targetConnected) "Sent link to $peer" else "Queued link for $peer")
            }
            uris.isNotEmpty() -> {
                val sending = boundedShare(uris)
                if (uris.size > sending.size) {
                    Log.w(TAG, "share had ${uris.size} files, sending the first $MAX_SHARE_FILES")
                }
                val explicitRelayTarget = intent.getStringExtra(EXTRA_TARGET_PEER_ID)?.trim()?.takeIf(String::isNotEmpty)
                val relayPhones = LinkStatus.relayPhones
                val hasMultipleTargets = relayPhones.isNotEmpty() || LinkStatus.devices.count { it.state == LinkState.Connected } > 1
                if (explicitTarget == null && explicitRelayTarget == null && hasMultipleTargets) {
                    val destinations = buildShareDestinations(
                        primaryDesktopId = target,
                        primaryDesktopName = peer,
                        primaryConnected = targetConnected,
                        devices = LinkStatus.devices,
                        relayPhones = relayPhones,
                    )
                    showDestinationSheet(
                        PendingSharePicker(
                            sending = sending,
                            totalCount = uris.size,
                            destinations = destinations,
                        ),
                    )
                    return
                }
                toast(
                    when {
                        !send(sending, target, explicitRelayTarget) -> "Can't read what was shared"
                        uris.size > sending.size ->
                            if (targetConnected) "Sending ${sending.size} of ${uris.size} files to $peer" else "Queued ${sending.size} files for $peer"
                        sending.size == 1 -> if (targetConnected) "Sending file to $peer" else "Queued file for $peer"
                        else -> if (targetConnected) "Sending ${sending.size} files to $peer" else "Queued ${sending.size} files for $peer"
                    },
                )
            }
            // Sharing text is a share of a clip, which this app already knows how to do.
            // Handling it costs three lines and the alternative is a share-sheet entry that
            // silently does nothing when the user picks it for a link.
            !text.isNullOrBlank() -> {
                startForegroundService(
                    Intent(this, SyncService::class.java)
                        .setAction(ACTION_SHARE)
                        .putExtra(EXTRA_PEER_ID, target)
                        .putExtra(Intent.EXTRA_TEXT, text)
                        .putExtra(Intent.EXTRA_TITLE, title),
                )
                toast(if (targetConnected) "Sent text to $peer" else "Queued text for $peer")
            }
            else -> {
                Log.w(TAG, "share intent ${intent.action} carried nothing we can send")
                toast("Nothing in that share for Conduit")
            }
        }
        finishSilently()
    }

    private fun showDestinationSheet(picker: PendingSharePicker) {
        Settings.load(this)
        pendingPicker = picker
        if (composeMounted) return
        composeMounted = true
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.auto(AndroidColor.TRANSPARENT, AndroidColor.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.auto(AndroidColor.TRANSPARENT, AndroidColor.TRANSPARENT),
        )
        setContent {
            ConduitTheme {
                val current = pendingPicker
                if (current != null) {
                    ShareDestinationSheet(
                        picker = current,
                        onResolvePreview = { uri -> querySharePreview(this@ShareActivity, uri) },
                        onSelect = { destination ->
                            pendingPicker = null
                            val ok = send(current.sending, destination.desktopId, destination.relayTargetPeerId)
                            toast(shareToastMessage(ok, current.totalCount, current.sending.size, destination))
                            finishSilently()
                        },
                        onDismiss = {
                            pendingPicker = null
                            finishSilently()
                        },
                    )
                }
            }
        }
    }

    private fun shareToastMessage(
        ok: Boolean,
        totalCount: Int,
        sendingCount: Int,
        destination: ShareDestination,
    ): String {
        if (!ok) return "Cannot read what was shared"
        if (destination.isPhone) {
            val via = destination.viaDesktopName
            val suffix = if (via.isNullOrBlank()) destination.name else "${destination.name} via $via"
            return when {
                totalCount > sendingCount -> "Sending $sendingCount of $totalCount files to $suffix"
                sendingCount == 1 -> "Sending to $suffix"
                else -> "Sending $sendingCount files to $suffix"
            }
        }
        return when {
            totalCount > sendingCount ->
                if (destination.online) "Sending $sendingCount of $totalCount files to ${destination.name}"
                else "Queued $sendingCount files for ${destination.name}"
            sendingCount == 1 ->
                if (destination.online) "Sending file to ${destination.name}"
                else "Queued file for ${destination.name}"
            else ->
                if (destination.online) "Sending $sendingCount files to ${destination.name}"
                else "Queued $sendingCount files for ${destination.name}"
        }
    }

    /**
     * Hands the URIs to the service, or false if the grant cannot be passed on.
     *
     * A share is an intent from any app on the phone, so it is a trust boundary: an app may
     * name a URI it never actually granted us — or one its own provider refuses to let anyone
     * re-grant — and re-granting what we do not hold throws. Uncaught that would take this
     * process down, and [SyncService]'s live session with it, which is the one outcome a share
     * must never have.
     */
    private fun send(uris: List<Uri>, target: String?, targetPeerId: String? = null): Boolean {
        // The first item builds the ClipData; the rest are added to it. The URIs have to
        // travel this way rather than as extras — a plain extra carries no grant.
        //
        // `newRawUri`, never `newUri`: the latter asks the provider for the URI's stream
        // types, which acquires the provider over binder — on the main thread, and it throws
        // SecurityException for any provider this app has no blanket access to (a document
        // picked out of Files, say). The MIME type it would have fetched is not even wanted
        // here: `Files.meta` asks for the real one on the sender thread.
        val clip = ClipData.newRawUri("conduit", uris.first())
        uris.drop(1).forEach { clip.addItem(ClipData.Item(it)) }
        return runCatching {
            startForegroundService(
                // `setClipData` returns void, so this is an `apply` rather than a chain.
                Intent(this, SyncService::class.java).apply {
                    action = ACTION_SHARE
                    putExtra(EXTRA_PEER_ID, target)
                    if (!targetPeerId.isNullOrBlank()) putExtra(EXTRA_TARGET_PEER_ID, targetPeerId)
                    clipData = clip
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                },
            )
        }.onFailure { Log.w(TAG, "cannot pass ${uris.size} shared URIs to the service", it) }
            .isSuccess
    }

    /**
     * Every place a share can hide a URI.
     *
     * `EXTRA_STREAM` is the documented one, but plenty of apps put the URI only in the
     * intent's own [ClipData], and a share sheet entry that works for some apps and not
     * others is worse than one that does not exist.
     */
    @Suppress("DEPRECATION")
    private fun uris(intent: Intent): List<Uri> {
        val streams = when (intent.action) {
            Intent.ACTION_SEND -> listOfNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
            Intent.ACTION_SEND_MULTIPLE ->
                intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.filterNotNull()
                    ?: emptyList()
            else -> emptyList()
        }
        val clip = intent.clipData
        val fromClip = (0 until (clip?.itemCount ?: 0)).mapNotNull { clip?.getItemAt(it)?.uri }
        return streams + fromClip
    }

    private fun toast(message: String) =
        Toast.makeText(this, tr(resolveConduitLang(Settings.language), message), Toast.LENGTH_SHORT).show()

    private fun finishSilently() {
        finish()
        if (Build.VERSION.SDK_INT >= 34) {
            overrideActivityTransition(OVERRIDE_TRANSITION_CLOSE, 0, 0)
        } else {
            @Suppress("DEPRECATION")
            overridePendingTransition(0, 0)
        }
    }
}

private fun querySharePreview(context: Context, uri: Uri): SharePreviewMeta =
    runCatching {
        context.contentResolver.query(
            uri,
            arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE),
            null,
            null,
            null,
        )?.use { cursor ->
            if (!cursor.moveToFirst()) return@use SharePreviewMeta()
            val nameIdx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            val sizeIdx = cursor.getColumnIndex(OpenableColumns.SIZE)
            val name = if (nameIdx >= 0 && !cursor.isNull(nameIdx)) cursor.getString(nameIdx) else null
            val size = if (sizeIdx >= 0 && !cursor.isNull(sizeIdx)) cursor.getLong(sizeIdx) else null
            SharePreviewMeta(name = name, sizeBytes = size)
        } ?: SharePreviewMeta()
    }.getOrDefault(SharePreviewMeta())

private fun segmentedDestinationShape(index: Int, count: Int): RoundedCornerShape =
    when {
        count <= 1 -> RoundedCornerShape(22.dp)
        index == 0 -> RoundedCornerShape(topStart = 22.dp, topEnd = 22.dp, bottomStart = 8.dp, bottomEnd = 8.dp)
        index == count - 1 -> RoundedCornerShape(topStart = 8.dp, topEnd = 8.dp, bottomStart = 22.dp, bottomEnd = 22.dp)
        else -> RoundedCornerShape(8.dp)
    }

@Composable
private fun ShareDestinationSheet(
    picker: PendingSharePicker,
    onResolvePreview: (Uri) -> SharePreviewMeta,
    onSelect: (ShareDestination) -> Unit,
    onDismiss: () -> Unit,
) {
    val c = MaterialTheme.colorScheme
    val view = LocalView.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var preview by remember(picker.sending) { mutableStateOf(SharePreviewMeta()) }
    var dispatched by remember(picker) { mutableStateOf(false) }

    LaunchedEffect(picker.sending) {
        if (picker.sending.size == 1 && picker.totalCount == 1) {
            val single = picker.sending.first()
            preview = withContext(Dispatchers.IO) { onResolvePreview(single) }
        }
    }

    val subtitle =
        sharePayloadSummary(
            totalCount = picker.totalCount,
            sendingCount = picker.sending.size,
            singleName = preview.name,
            singleSizeBytes = preview.sizeBytes,
        )

    ModalBottomSheet(
        onDismissRequest = {
            if (!dispatched) {
                dispatched = true
                onDismiss()
            }
        },
        sheetState = sheetState,
        shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
        containerColor = c.surfaceContainerLow,
        scrimColor = Color.Black.copy(alpha = 0.42f),
        dragHandle = { BottomSheetDefaults.DragHandle() },
    ) {
        Column(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .navigationBarsPadding()
                    .padding(start = 20.dp, end = 20.dp, bottom = 22.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(
                    modifier =
                        Modifier
                            .size(40.dp)
                            .clip(CircleShape)
                            .background(c.primaryContainer),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        painter = painterResource(R.drawable.ic_brand_sync),
                        contentDescription = null,
                        modifier = Modifier.size(20.dp),
                        tint = c.onPrimaryContainer,
                    )
                }
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(
                        text = tr("Send with Conduit"),
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.SemiBold,
                        color = c.onSurface,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = tr(subtitle),
                        style = MaterialTheme.typography.bodySmall,
                        color = c.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Surface(
                    onClick = {
                        if (!dispatched) {
                            dispatched = true
                            view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                            onDismiss()
                        }
                    },
                    shape = CircleShape,
                    color = ExpressiveSurface.pillNeutral(),
                    modifier = Modifier.size(36.dp).testTag("share-picker-close"),
                ) {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Icon(
                            painter = painterResource(R.drawable.ic_close),
                            contentDescription = tr("Cancel"),
                            modifier = Modifier.size(18.dp),
                            tint = c.onSurfaceVariant,
                        )
                    }
                }
            }

            Column(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                picker.destinations.forEachIndexed { index, destination ->
                    ShareDestinationRow(
                        destination = destination,
                        shape = segmentedDestinationShape(index, picker.destinations.size),
                        onClick = {
                            if (!dispatched) {
                                dispatched = true
                                view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                                onSelect(destination)
                            }
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun ShareDestinationRow(
    destination: ShareDestination,
    shape: RoundedCornerShape,
    onClick: () -> Unit,
) {
    val c = MaterialTheme.colorScheme
    val dark = LocalConduitDarkTheme.current
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val badgeShape =
        if (destination.online) {
            FlClashScallopShape(lobes = 6, depth = 0.085f)
        } else {
            RoundedCornerShape(14.dp)
        }
    val badgeContainer =
        when {
            !destination.online -> ExpressiveSurface.pillNeutral()
            destination.isPhone -> c.tertiaryContainer
            else -> c.primaryContainer
        }
    val badgeTint =
        when {
            !destination.online -> c.onSurfaceVariant
            destination.isPhone -> c.onTertiaryContainer
            else -> c.onPrimaryContainer
        }
    val dotColor =
        when {
            !destination.online -> c.outline
            destination.isPhone -> c.tertiary
            else -> c.primary
        }
    val trailingContainer =
        when {
            !destination.online -> ExpressiveSurface.pillNeutral()
            destination.isPhone -> c.tertiaryContainer.copy(alpha = 0.55f)
            else -> c.primaryContainer.copy(alpha = 0.55f)
        }
    val iconRes = if (destination.isPhone) R.drawable.ic_smartphone else R.drawable.ic_desktop

    Surface(
        onClick = onClick,
        interactionSource = interactionSource,
        modifier =
            Modifier
                .fillMaxWidth()
                .elasticPress(pressed, pressedScale = 0.975f)
                .testTag("share-target-${destination.id}"),
        shape = shape,
        color = ExpressiveSurface.cardContainer(),
        border =
            BorderStroke(
                width = 0.5.dp,
                color = c.outlineVariant.copy(alpha = if (dark) 0.24f else 0.18f),
            ),
        shadowElevation = 0.dp,
    ) {
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Box(
                modifier =
                    Modifier
                        .size(44.dp)
                        .clip(badgeShape)
                        .background(badgeContainer),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    painter = painterResource(iconRes),
                    contentDescription = null,
                    modifier = Modifier.size(21.dp),
                    tint = badgeTint,
                )
            }
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Text(
                    text = destination.name,
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = c.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Box(
                        modifier =
                            Modifier
                                .size(6.dp)
                                .clip(CircleShape)
                                .background(dotColor),
                    )
                    Text(
                        text = tr(destination.detail),
                        style = MaterialTheme.typography.bodySmall,
                        color = c.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            Box(
                modifier =
                    Modifier
                        .size(32.dp)
                        .clip(CircleShape)
                        .background(trailingContainer),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    painter = painterResource(R.drawable.ic_chevron),
                    contentDescription = null,
                    modifier = Modifier.size(16.dp),
                    tint = badgeTint,
                )
            }
        }
    }
}
