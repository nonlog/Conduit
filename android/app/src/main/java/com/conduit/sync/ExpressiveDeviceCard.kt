@file:OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)

package com.conduit.sync

import android.view.HapticFeedbackConstants
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import kotlinx.coroutines.flow.distinctUntilChanged
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** Strips raw Java InetSocketAddress slashes and default daemon ports from user-facing route labels. */
internal fun cleanRouteLabel(raw: String?): String {
    val trimmed = raw?.trim().orEmpty()
    if (trimmed.isEmpty()) return ""
    return trimmed
        .split("·")
        .map { segment ->
            val part = segment.trim().removePrefix("/")
            val withoutPort =
                if (part.count { it == ':' } == 1 && part.substringAfter(':').all(Char::isDigit)) {
                    part.substringBefore(':')
                } else {
                    part
                }
            when {
                withoutPort.equals("Direct", ignoreCase = true) -> "LAN"
                withoutPort.startsWith("Direct ", ignoreCase = true) -> withoutPort.substring(7)
                else -> withoutPort
            }.trim()
        }.filter { it.isNotEmpty() }
        .joinToString(" · ")
}

/** Hero connection card + asymmetric Expressive quick-send button group. */
@Composable
internal fun ExpressiveDeviceCard(
    state: LinkState,
    peerName: String?,
    pairedDeviceId: String?,
    pairing: Boolean,
    path: String?,
    onConnect: () -> Unit,
    onDisconnect: () -> Unit,
    onPair: () -> Unit,
    onCancelPair: () -> Unit,
    onSendFiles: () -> Unit,
    onSendPhoto: () -> Unit,
    devices: List<ConnectedDevice> = emptyList(),
    onSelectDevice: (String) -> Unit = {},
) {
    val c = MaterialTheme.colorScheme
    val view = LocalView.current
    val motion = LocalConduitMotion.current
    val dark = LocalConduitDarkTheme.current
    val paired = pairedDeviceId != null
    val linked = state == LinkState.Connected
    val requested = isLinkRequestedState(state)
    val connecting = paired && requested && !linked && !pairing
    val online = devices.count { it.state == LinkState.Connected }
    val allPaused = devices.isNotEmpty() && devices.all { it.state == LinkState.Paused }
    val stateLabel =
        when {
            pairing -> "Pairing…"
            devices.size > 1 && online > 0 -> "Linked · $online/${devices.size}"
            allPaused -> "Paused"
            !paired -> "Not paired"
            linked -> "Linked"
            connecting -> "Connecting…"
            else -> "Not connected"
        }
    val cleanPath = cleanRouteLabel(path)
    val heroProgress by animateFloatAsState(
        targetValue = if (linked) 1f else 0f,
        animationSpec = if (motion) MaterialTheme.motionScheme.slowSpatialSpec() else snap(),
        label = "Hero cookie progress",
    )
    val toggleProgress by animateFloatAsState(
        targetValue = if (linked || requested || pairing) 1f else 0f,
        animationSpec = if (motion) MaterialTheme.motionScheme.defaultSpatialSpec() else snap(),
        label = "Start toggle morph",
    )
    val baseCard = ExpressiveSurface.cardContainer()
    val heroFill = lerp(baseCard, c.primaryContainer, (if (dark) 0.16f else 0.22f) * heroProgress)
    val heroBorder =
        lerp(
            c.outlineVariant.copy(alpha = if (dark) 0.24f else 0.18f),
            c.primary.copy(alpha = if (dark) 0.34f else 0.26f),
            heroProgress,
        )

    Column(verticalArrangement = Arrangement.spacedBy(ExpressiveLayout.cardSpacing)) {
        ExpressiveCard(
            modifier = Modifier.fillMaxWidth(),
            containerColor = heroFill,
            borderColor = heroBorder,
        ) {
            Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(ExpressiveLayout.cardCorner))) {
                Box(
                    Modifier
                        .align(Alignment.TopEnd)
                        .offset(x = 58.dp, y = (-64).dp)
                        .size(220.dp)
                        .graphicsLayer {
                            rotationZ = heroProgress * 32f
                            val s = 1f + 0.14f * heroProgress
                            scaleX = s
                            scaleY = s
                        }
                        .clip(FlClashScallopShape(lobes = 12, depth = 0.075f, progress = 1f))
                        .background(c.primary.copy(alpha = 0.05f + 0.07f * heroProgress)),
                )
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 18.dp),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Icon(
                            painterResource(R.drawable.ic_connection_status),
                            null,
                            Modifier.size(18.dp),
                            tint = if (linked) c.primary else c.onSurfaceVariant,
                        )
                        Text(
                            "Connection",
                            style = MaterialTheme.typography.titleMedium,
                            modifier = Modifier.weight(1f),
                        )
                        StatusPill(stateLabel, active = linked || connecting, showDot = !connecting, loading = connecting)
                    }
                    val canSwipe = devices.size > 1
                    val pagerState = if (canSwipe) {
                        val initialIndex = devices.indexOfFirst { it.id == pairedDeviceId }.coerceAtLeast(0)
                        rememberPagerState(initialPage = initialIndex, pageCount = { devices.size })
                    } else {
                        null
                    }
                    if (pagerState != null) {
                        val currentSelectedId by rememberUpdatedState(pairedDeviceId)
                        val deviceIds = devices.map { it.id }
                        LaunchedEffect(pairedDeviceId, deviceIds) {
                            val target = devices.indexOfFirst { it.id == pairedDeviceId }
                            if (target >= 0 && target != pagerState.currentPage && !pagerState.isScrollInProgress) {
                                if (motion) pagerState.animateScrollToPage(target)
                                else pagerState.scrollToPage(target)
                            }
                        }
                        LaunchedEffect(pagerState, deviceIds) {
                            snapshotFlow { pagerState.settledPage }
                                .distinctUntilChanged()
                                .collect { page ->
                                    val target = devices.getOrNull(page) ?: return@collect
                                    if (target.id != currentSelectedId) {
                                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                                        onSelectDevice(target.id)
                                    }
                                }
                        }
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        if (pagerState != null) {
                            HorizontalPager(
                                state = pagerState,
                                modifier = Modifier.weight(1f),
                                key = { index -> devices[index].id },
                            ) { index ->
                                val dev = devices[index]
                                val devLinked = dev.state == LinkState.Connected
                                val devPaused = dev.state == LinkState.Paused
                                val devRequested = isLinkRequestedState(dev.state)
                                val devCleanPath = cleanRouteLabel(dev.path)
                                val devSubStatus =
                                    when {
                                        devPaused -> "Paused"
                                        devLinked -> ""
                                        devRequested ->
                                            if (devCleanPath.isNotEmpty()) {
                                                "Connecting via $devCleanPath…"
                                            } else {
                                                "Connecting…"
                                            }
                                        else -> "Offline"
                                    }
                                Row(
                                    Modifier.fillMaxWidth().padding(end = 4.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                                ) {
                                    Box(
                                        Modifier
                                            .size(52.dp)
                                            .clip(FlClashScallopShape(lobes = 4, depth = 0.14f, progress = 1f))
                                            .background(if (devLinked) c.primaryContainer else ExpressiveSurface.blockContainer()),
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        Icon(
                                            painterResource(if (dev.isPhone) R.drawable.ic_smartphone else R.drawable.ic_desktop),
                                            null,
                                            Modifier.size(24.dp),
                                            tint = if (devLinked) c.onPrimaryContainer else c.onSurfaceVariant,
                                        )
                                    }
                                    Column(
                                        Modifier.weight(1f),
                                        verticalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        Text(
                                            dev.name.ifBlank { "Your desktop" },
                                            style = MaterialTheme.typography.headlineMedium,
                                            fontWeight = FontWeight.Bold,
                                            maxLines = 2,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        if (devCleanPath.isNotEmpty() || devSubStatus.isNotEmpty()) {
                                            Row(
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                if (devCleanPath.isNotEmpty()) {
                                                    StatusPill(devCleanPath, active = false)
                                                }
                                                if (devSubStatus.isNotEmpty()) {
                                                    Text(
                                                        devSubStatus,
                                                        style = MaterialTheme.typography.bodySmall,
                                                        color = c.onSurfaceVariant,
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            val singleIsPhone = devices.firstOrNull()?.isPhone == true
                            Box(
                                Modifier
                                    .size(52.dp)
                                    .clip(FlClashScallopShape(lobes = 4, depth = 0.14f, progress = 1f))
                                    .background(if (linked) c.primaryContainer else ExpressiveSurface.blockContainer()),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    painterResource(if (singleIsPhone) R.drawable.ic_smartphone else R.drawable.ic_desktop),
                                    null,
                                    Modifier.size(24.dp),
                                    tint = if (linked) c.onPrimaryContainer else c.onSurfaceVariant,
                                )
                            }
                            Column(
                                Modifier.weight(1f),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Text(
                                    peerName ?: if (paired) "Your desktop" else "Add a desktop",
                                    style = MaterialTheme.typography.headlineMedium,
                                    fontWeight = FontWeight.Bold,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                val subStatus =
                                    when {
                                        allPaused -> "Paused"
                                        linked -> ""
                                        pairing -> "Pairing…"
                                        connecting ->
                                            if (cleanPath.isNotEmpty()) {
                                                "Connecting via $cleanPath…"
                                            } else {
                                                "Connecting to desktop…"
                                            }
                                        paired -> "Offline"
                                        else -> "Tap + to pair"
                                    }
                                if ((paired && cleanPath.isNotEmpty()) || subStatus.isNotEmpty()) {
                                    Row(
                                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        if (paired && cleanPath.isNotEmpty()) {
                                            StatusPill(cleanPath, active = false)
                                        }
                                        if (subStatus.isNotEmpty()) {
                                            Text(
                                                subStatus,
                                                style = MaterialTheme.typography.bodySmall,
                                                color = c.onSurfaceVariant,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                        val description =
                            when {
                                pairing -> "Cancel pairing"
                                !paired -> "Pair desktop"
                                requested -> "Disconnect"
                                else -> "Connect"
                            }
                        val toggleInteraction = remember { MutableInteractionSource() }
                        val togglePressed by toggleInteraction.collectIsPressedAsState()
                        val toggleContainer by animateColorAsState(
                            targetValue =
                                if (linked) {
                                    c.primary
                                } else if (requested || pairing) {
                                    c.secondaryContainer
                                } else {
                                    c.primary
                                },
                            animationSpec = if (motion) tween(200) else snap(),
                            label = "Toggle container",
                        )
                        val toggleContent by animateColorAsState(
                            targetValue =
                                if (linked) {
                                    c.onPrimary
                                } else if (requested || pairing) {
                                    c.onSecondaryContainer
                                } else {
                                    c.onPrimary
                                },
                            animationSpec = if (motion) tween(200) else snap(),
                            label = "Toggle content",
                        )
                        FilledIconButton(
                            onClick = {
                                view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                                when {
                                    pairing -> onCancelPair()
                                    !paired -> onPair()
                                    requested -> onDisconnect()
                                    else -> onConnect()
                                }
                            },
                            interactionSource = toggleInteraction,
                            shapes =
                                IconButtonDefaults.shapes(
                                    shape = FlClashScallopShape(lobes = 9, depth = 0.095f, progress = toggleProgress),
                                    pressedShape = FlClashScallopShape(lobes = 9, depth = 0.045f, progress = toggleProgress),
                                ),
                            modifier =
                                Modifier
                                    .size(62.dp)
                                    .elasticPress(togglePressed, 0.90f)
                                    .graphicsLayer { rotationZ = toggleProgress * 40f }
                                    .semantics { contentDescription = description },
                            colors =
                                IconButtonDefaults.filledIconButtonColors(
                                    containerColor = toggleContainer,
                                    contentColor = toggleContent,
                                ),
                        ) {
                            Box(
                                Modifier.graphicsLayer { rotationZ = -toggleProgress * 40f },
                                contentAlignment = Alignment.Center,
                            ) {
                                if (connecting) {
                                    if (motion) {
                                        CircularProgressIndicator(
                                            modifier = Modifier.size(46.dp),
                                            strokeWidth = 2.5.dp,
                                            color = toggleContent.copy(alpha = 0.72f),
                                            trackColor = toggleContent.copy(alpha = 0.16f),
                                        )
                                    } else {
                                        CircularProgressIndicator(
                                            progress = { 0.65f },
                                            modifier = Modifier.size(46.dp),
                                            strokeWidth = 2.5.dp,
                                            color = toggleContent.copy(alpha = 0.72f),
                                            trackColor = toggleContent.copy(alpha = 0.16f),
                                        )
                                    }
                                }
                                Crossfade(
                                    targetState =
                                        when {
                                            pairing -> R.drawable.ic_close
                                            !paired -> R.drawable.ic_add
                                            requested -> R.drawable.ic_pause
                                            else -> R.drawable.ic_play
                                        },
                                    animationSpec = if (motion) tween(ConduitMotion.feedbackMillis) else snap(),
                                    label = "Connect control",
                                ) { glyph ->
                                    Icon(
                                        painterResource(glyph),
                                        contentDescription = null,
                                        modifier = Modifier.size(if (connecting) 20.dp else 25.dp),
                                    )
                                }
                            }
                        }
                    }
                    if (pagerState != null) {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.Center,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            repeat(devices.size) { index ->
                                val active = pagerState.currentPage == index
                                val dotW by animateDpAsState(
                                    targetValue = if (active) 16.dp else 5.dp,
                                    animationSpec = if (motion) tween(180) else snap(),
                                    label = "Hero pager dot width",
                                )
                                Box(
                                    Modifier
                                        .padding(horizontal = 3.dp)
                                        .height(5.dp)
                                        .width(dotW)
                                        .clip(CircleShape)
                                        .background(
                                            if (active) c.primary else c.outlineVariant.copy(alpha = 0.55f),
                                        ),
                                )
                            }
                        }
                    }
                    if (connecting) {
                        if (motion) {
                            LinearProgressIndicator(
                                modifier = Modifier.fillMaxWidth().height(3.dp).clip(CircleShape),
                                color = c.primary,
                                trackColor = ExpressiveSurface.pillNeutral(),
                            )
                        } else {
                            LinearProgressIndicator(
                                progress = { 0.45f },
                                modifier = Modifier.fillMaxWidth().height(3.dp).clip(CircleShape),
                                color = c.primary,
                                trackColor = ExpressiveSurface.pillNeutral(),
                            )
                        }
                    }
                }
            }
        }
        MotionReveal(visible = linked) {
            ExpressiveCard(Modifier.fillMaxWidth()) {
                Column(
                    Modifier.padding(horizontal = 18.dp, vertical = 16.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Icon(
                            painterResource(R.drawable.ic_stat_upload),
                            null,
                            Modifier.size(18.dp),
                            tint = c.primary,
                        )
                        Text(
                            "Quick send",
                            style = MaterialTheme.typography.titleMedium,
                            modifier = Modifier.weight(1f),
                        )
                        if (devices.size > 1) {
                            StatusPill("To ${peerName ?: "desktop"}", active = true)
                        } else {
                            StatusPill("Encrypted", active = false)
                        }
                    }
                    BoxWithConstraints(Modifier.fillMaxWidth()) {
                        if (maxWidth < 280.dp || LocalDensity.current.fontScale >= 1.35f) {
                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                SendAction(
                                    label = "Send files",
                                    icon = R.drawable.ic_file_outline,
                                    onClick = onSendFiles,
                                    slot = ConnectedSlot.Top,
                                    primaryAccent = true,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                                SendAction(
                                    label = "Send photo",
                                    icon = R.drawable.ic_photo,
                                    onClick = onSendPhoto,
                                    slot = ConnectedSlot.Bottom,
                                    primaryAccent = false,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            }
                        } else {
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                SendAction(
                                    label = "Send files",
                                    icon = R.drawable.ic_file_outline,
                                    onClick = onSendFiles,
                                    slot = ConnectedSlot.Leading,
                                    primaryAccent = true,
                                    modifier = Modifier.weight(1f),
                                )
                                SendAction(
                                    label = "Send photo",
                                    icon = R.drawable.ic_photo,
                                    onClick = onSendPhoto,
                                    slot = ConnectedSlot.Trailing,
                                    primaryAccent = false,
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

/** Multi-computer switcher card shown when 2 or more computers are paired. */
@Composable
internal fun ExpressiveComputersCard(
    devices: List<ConnectedDevice>,
    sendTargetId: String?,
    onSelectDevice: (String) -> Unit,
    onSetDeviceEnabled: (String, Boolean) -> Unit,
) {
    val c = MaterialTheme.colorScheme
    val online = devices.count { it.state == LinkState.Connected }
    ExpressiveCard(Modifier.fillMaxWidth().testTag("home-computers-card")) {
        Column(
            Modifier.padding(horizontal = 20.dp, vertical = 18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(9.dp),
            ) {
                Icon(
                    painterResource(R.drawable.ic_desktop),
                    null,
                    Modifier.size(19.dp),
                    tint = c.primary,
                )
                Text(
                    if (devices.any { it.isPhone }) "Devices" else "Computers",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f),
                )
                StatusPill("$online/${devices.size} online", active = online > 0, showDot = online > 0)
            }
            devices.forEach { device ->
                ExpressiveComputerRow(
                    device = device,
                    sendTarget = device.id == sendTargetId,
                    onSelect = { onSelectDevice(device.id) },
                    onSetEnabled = { onSetDeviceEnabled(device.id, it) },
                )
            }
        }
    }
}

@Composable
private fun ExpressiveComputerRow(
    device: ConnectedDevice,
    sendTarget: Boolean,
    onSelect: () -> Unit,
    onSetEnabled: (Boolean) -> Unit,
) {
    val c = MaterialTheme.colorScheme
    val view = LocalView.current
    val paused = !device.enabled || device.state == LinkState.Paused
    val connected = device.state == LinkState.Connected
    val name = device.name.ifBlank { if (device.isPhone) "Phone" else "Computer" }
    val routeClean = cleanRouteLabel(device.path)
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val toggleInteraction = remember { MutableInteractionSource() }
    val togglePressed by toggleInteraction.collectIsPressedAsState()
    ExpressiveBlock(Modifier.fillMaxWidth(), corner = 18.dp) {
        Row(
            Modifier
                .fillMaxWidth()
                .elasticPress(pressed, 0.98f)
                .clickable(
                    interactionSource = interaction,
                    indication = LocalIndication.current,
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        onSelect()
                    },
                )
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            FlClashShapeBadge(if (device.isPhone) R.drawable.ic_smartphone else R.drawable.ic_desktop, active = connected)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(
                    name,
                    style = MaterialTheme.typography.bodyLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    (if (sendTarget) "Send target · " else "") +
                        when {
                            paused -> "Paused"
                            connected ->
                                "Connected" +
                                    routeClean.takeIf { it.isNotBlank() }?.let { " · $it" }.orEmpty()
                            isLinkRequestedState(device.state) ->
                                "Connecting…" +
                                    routeClean.takeIf { it.isNotBlank() }?.let { " · $it" }.orEmpty()
                            else -> "Offline"
                        },
                    style = MaterialTheme.typography.bodySmall,
                    color = c.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            FilledTonalIconButton(
                onClick = {
                    view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                    onSetEnabled(paused)
                },
                interactionSource = toggleInteraction,
                shapes =
                    IconButtonDefaults.shapes(
                        shape = FlClashScallopShape(lobes = 9, depth = 0.095f, progress = 1f),
                        pressedShape = FlClashScallopShape(lobes = 9, depth = 0.05f, progress = 1f),
                    ),
                modifier =
                    Modifier
                        .size(42.dp)
                        .elasticPress(togglePressed, 0.92f)
                        .testTag("toggle-device-${device.id}")
                        .semantics {
                            contentDescription = if (paused) "Connect $name" else "Disconnect $name"
                        },
                colors =
                    IconButtonDefaults.filledTonalIconButtonColors(
                        containerColor = if (paused) c.secondaryContainer else ExpressiveSurface.pillNeutral(),
                        contentColor = if (paused) c.onSecondaryContainer else c.primary,
                    ),
            ) {
                Crossfade(
                    targetState = paused,
                    animationSpec =
                        if (LocalConduitMotion.current) {
                            tween(ConduitMotion.feedbackMillis)
                        } else {
                            snap()
                        },
                    label = "Device connect control",
                ) { isPaused ->
                    Icon(
                        painterResource(if (isPaused) R.drawable.ic_play else R.drawable.ic_pause),
                        contentDescription = null,
                        modifier = Modifier.size(19.dp),
                    )
                }
            }
        }
    }
}

private enum class ConnectedSlot { Leading, Trailing, Top, Bottom }

@Composable
internal fun StatusPill(
    text: String,
    active: Boolean = false,
    showDot: Boolean = false,
    loading: Boolean = false,
) {
    val c = MaterialTheme.colorScheme
    val motion = LocalConduitMotion.current
    val neutral = ExpressiveSurface.pillNeutral()
    val color by animateColorAsState(
        if (active) c.primaryContainer else neutral,
        animationSpec = if (motion) tween(200) else snap(),
        label = "Connection status color",
    )
    val contentColor by animateColorAsState(
        if (active) c.onPrimaryContainer else c.onSurfaceVariant,
        animationSpec = if (motion) tween(200) else snap(),
        label = "Connection status ink",
    )
    Surface(shape = CircleShape, color = color) {
        Row(
            modifier = Modifier.padding(horizontal = 11.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (loading) {
                if (motion) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(11.dp),
                        strokeWidth = 1.6.dp,
                        color = if (active) c.primary else contentColor,
                    )
                } else {
                    CircularProgressIndicator(
                        progress = { 0.65f },
                        modifier = Modifier.size(11.dp),
                        strokeWidth = 1.6.dp,
                        color = if (active) c.primary else contentColor,
                    )
                }
            } else if (showDot) {
                Box(
                    Modifier
                        .size(6.dp)
                        .clip(CircleShape)
                        .background(if (active) c.primary else contentColor),
                )
            }
            AnimatedContent(
                targetState = text,
                label = "Connection status",
                transitionSpec = {
                    fadeIn(tween(if (motion) 180 else 0)) togetherWith fadeOut(tween(if (motion) 120 else 0))
                },
            ) { label ->
                Text(
                    label,
                    style = MaterialTheme.typography.labelMedium,
                    color = contentColor,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun SendAction(
    label: String,
    icon: Int,
    onClick: () -> Unit,
    slot: ConnectedSlot,
    primaryAccent: Boolean,
    modifier: Modifier,
) {
    val c = MaterialTheme.colorScheme
    val view = LocalView.current
    val motion = LocalConduitMotion.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val outer = 26.dp
    val inner by animateDpAsState(
        targetValue = if (pressed) outer else 10.dp,
        animationSpec = if (motion) MaterialTheme.motionScheme.fastSpatialSpec() else snap(),
        label = "Connected button inner corner",
    )
    val shape =
        when (slot) {
            ConnectedSlot.Leading ->
                RoundedCornerShape(
                    topStart = outer,
                    bottomStart = outer,
                    topEnd = inner,
                    bottomEnd = inner,
                )
            ConnectedSlot.Trailing ->
                RoundedCornerShape(
                    topStart = inner,
                    bottomStart = inner,
                    topEnd = outer,
                    bottomEnd = outer,
                )
            ConnectedSlot.Top ->
                RoundedCornerShape(
                    topStart = outer,
                    topEnd = outer,
                    bottomStart = inner,
                    bottomEnd = inner,
                )
            ConnectedSlot.Bottom ->
                RoundedCornerShape(
                    topStart = inner,
                    topEnd = inner,
                    bottomStart = outer,
                    bottomEnd = outer,
                )
        }
    val containerColor: Color = if (primaryAccent) c.primaryContainer else c.secondaryContainer
    val contentColor: Color = if (primaryAccent) c.onPrimaryContainer else c.onSecondaryContainer
    FilledTonalButton(
        onClick = {
            view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
            onClick()
        },
        interactionSource = interaction,
        modifier =
            modifier
                .height(56.dp)
                .elasticPress(pressed, 0.96f)
                .semantics { contentDescription = label },
        shapes = ButtonDefaults.shapes(shape = shape, pressedShape = RoundedCornerShape(outer)),
        colors =
            ButtonDefaults.filledTonalButtonColors(
                containerColor = containerColor,
                contentColor = contentColor,
            ),
        contentPadding = PaddingValues(horizontal = 14.dp),
    ) {
        Icon(painterResource(icon), null, Modifier.size(20.dp), tint = contentColor)
        Spacer(Modifier.width(8.dp))
        Text(
            label,
            style = MaterialTheme.typography.labelLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
