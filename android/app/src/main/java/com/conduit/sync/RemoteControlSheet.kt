package com.conduit.sync

import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.view.HapticFeedbackConstants
import android.widget.Toast
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt

internal fun dispatchPcRemoteCommand(
    context: Context,
    pluginId: String,
    action: String,
    payload: String = "",
) {
    runCatching {
        context.startService(
            Intent(context, SyncService::class.java)
                .setAction(ACTION_PLUGIN_CONTROL)
                .putExtra(EXTRA_PLUGIN_ID, pluginId)
                .putExtra(EXTRA_PLUGIN_ACTION, action)
                .putExtra(EXTRA_PLUGIN_PAYLOAD, payload),
        )
    }
}

@Composable
internal fun HomeRemoteControlCard(
    connected: Boolean,
    peerName: String?,
    onOpenTrackpad: () -> Unit,
) {
    val ctx = LocalContext.current
    val view = LocalView.current
    val c = MaterialTheme.colorScheme
    val host = peerName?.takeIf { it.isNotBlank() } ?: "your PC"
    ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                FlClashShapeBadge(
                    icon = R.drawable.ic_touchpad,
                    active = connected,
                    size = 44.dp,
                    iconSize = 20.dp,
                )
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        "Remote control",
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        if (connected) "Control $host cursor, keyboard & media" else "Connect to control $host",
                        style = MaterialTheme.typography.bodySmall,
                        color = c.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                FilledTonalButton(
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        onOpenTrackpad()
                    },
                    enabled = connected,
                    shape = CircleShape,
                    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 8.dp),
                    colors =
                        ButtonDefaults.filledTonalButtonColors(
                            containerColor = c.primaryContainer,
                            contentColor = c.onPrimaryContainer,
                        ),
                ) {
                    Text("Trackpad", maxLines = 1)
                }
            }
            if (connected) {
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    QuickDeckChip("Mirror on PC", R.drawable.ic_cast_screen) {
                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        dispatchPcRemoteCommand(ctx, "screen-mirror", "start")
                        Toast.makeText(ctx, "Opening Screen Mirror on $host", Toast.LENGTH_SHORT).show()
                    }
                    QuickDeckChip("Camera -> PC", R.drawable.ic_webcam) {
                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        dispatchPcRemoteCommand(ctx, "virtual-webcam", "camera_back")
                        Toast.makeText(ctx, "Streaming camera to $host", Toast.LENGTH_SHORT).show()
                    }
                    QuickDeckChip("Play / Pause", R.drawable.ic_play) {
                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        dispatchPcRemoteCommand(ctx, "remote-input", "pc_key", "play_pause")
                    }
                    QuickDeckChip("Lock PC", R.drawable.ic_shield_bolt) {
                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        dispatchPcRemoteCommand(ctx, "remote-input", "pc_lock")
                        Toast.makeText(ctx, "Locked $host", Toast.LENGTH_SHORT).show()
                    }
                }
            }
        }
    }
}

@Composable
private fun QuickDeckChip(
    label: String,
    iconRes: Int,
    onClick: () -> Unit,
) {
    val c = MaterialTheme.colorScheme
    Surface(
        onClick = onClick,
        shape = CircleShape,
        color = ExpressiveSurface.blockContainer(),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                painterResource(iconRes),
                contentDescription = null,
                modifier = Modifier.size(16.dp),
                tint = c.primary,
            )
            Text(
                label,
                style = MaterialTheme.typography.labelMedium,
                color = c.onSurface,
                maxLines = 1,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun RemoteControlModalSheet(
    visible: Boolean,
    peerName: String?,
    onDismiss: () -> Unit,
) {
    if (!visible) return
    val ctx = LocalContext.current
    val view = LocalView.current
    val c = MaterialTheme.colorScheme
    val dark = LocalConduitDarkTheme.current
    val host = peerName?.takeIf { it.isNotBlank() } ?: "Desktop"
    var textBuffer by rememberSaveable { mutableStateOf("") }
    var sensitivity by rememberSaveable { mutableStateOf(1.65f) }
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
        containerColor = c.surfaceContainerLow,
    ) {
        Column(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(start = 20.dp, end = 20.dp, bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    FlClashShapeBadge(
                        icon = R.drawable.ic_touchpad,
                        active = true,
                        size = 42.dp,
                        iconSize = 20.dp,
                    )
                    Column {
                        Text(
                            "$host Trackpad & Keys",
                            style = MaterialTheme.typography.titleLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            "1-finger move/tap · 2-finger tap right-click & scroll",
                            style = MaterialTheme.typography.bodySmall,
                            color = c.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                TextButton(onClick = onDismiss) { Text("Done") }
            }

            // Multi-touch Gesture Trackpad Surface
            Surface(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .height(235.dp)
                        .semantics { contentDescription = "PC multi-touch trackpad" }
                        .pointerInput(sensitivity) {
                            awaitEachGesture {
                                val firstDown = awaitFirstDown(requireUnconsumed = false)
                                val downMs = SystemClock.uptimeMillis()
                                var maxPointers = 1
                                var totalDistance = 0f
                                var accumX = 0f
                                var accumY = 0f
                                var accumScroll = 0f
                                var lastSendMs = 0L

                                do {
                                    val event = awaitPointerEvent()
                                    val active = event.changes.filter { it.pressed }
                                    if (active.size > maxPointers) {
                                        maxPointers = active.size
                                    }
                                    if (active.size == 1 && maxPointers == 1) {
                                        val change = active[0]
                                        val delta = change.position - change.previousPosition
                                        val step = hypot(delta.x, delta.y)
                                        totalDistance += step
                                        val accel = (1f + (step / 24f).coerceAtMost(1.4f)) * sensitivity
                                        accumX += delta.x * accel
                                        accumY += delta.y * accel
                                        val now = SystemClock.uptimeMillis()
                                        if ((abs(accumX) >= 1.5f || abs(accumY) >= 1.5f) && now - lastSendMs >= 14L) {
                                            val sendDx = accumX.roundToInt()
                                            val sendDy = accumY.roundToInt()
                                            if (sendDx != 0 || sendDy != 0) {
                                                accumX -= sendDx
                                                accumY -= sendDy
                                                lastSendMs = now
                                                dispatchPcRemoteCommand(
                                                    ctx,
                                                    "remote-input",
                                                    "pc_mouse_move",
                                                    "$sendDx\t$sendDy",
                                                )
                                            }
                                        }
                                        change.consume()
                                    } else if (active.size >= 2) {
                                        val avgDy =
                                            active.map { it.position.y - it.previousPosition.y }.average().toFloat()
                                        totalDistance += abs(avgDy)
                                        accumScroll += avgDy * 2.6f
                                        val now = SystemClock.uptimeMillis()
                                        if (abs(accumScroll) >= 18f && now - lastSendMs >= 24L) {
                                            val wheel = accumScroll.roundToInt()
                                            accumScroll = 0f
                                            lastSendMs = now
                                            dispatchPcRemoteCommand(
                                                ctx,
                                                "remote-input",
                                                "pc_mouse_scroll",
                                                "$wheel\t0",
                                            )
                                        }
                                        active.forEach { it.consume() }
                                    }
                                } while (event.changes.any { it.pressed })

                                val elapsed = SystemClock.uptimeMillis() - downMs
                                if (elapsed < 280L && totalDistance < 22f) {
                                    view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                                    val btn = if (maxPointers >= 2) "right" else "left"
                                    dispatchPcRemoteCommand(ctx, "remote-input", "pc_mouse_click", btn)
                                }
                            }
                        },
                shape = RoundedCornerShape(24.dp),
                color = ExpressiveSurface.cardContainer(),
                border =
                    BorderStroke(
                        1.dp,
                        c.outlineVariant.copy(alpha = if (dark) 0.40f else 0.28f),
                    ),
            ) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Icon(
                            painterResource(R.drawable.ic_touchpad),
                            contentDescription = null,
                            modifier = Modifier.size(30.dp),
                            tint = c.primary.copy(alpha = 0.55f),
                        )
                        Text(
                            "Glide to move PC cursor",
                            style = MaterialTheme.typography.labelLarge,
                            color = c.onSurfaceVariant.copy(alpha = 0.72f),
                        )
                    }
                }
            }

            // Dedicated Tactile Mouse Buttons Row
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                FilledTonalButton(
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                        dispatchPcRemoteCommand(ctx, "remote-input", "pc_mouse_click", "left")
                    },
                    modifier = Modifier.weight(1.2f).height(46.dp),
                    shape = RoundedCornerShape(16.dp),
                ) {
                    Text("Left click", maxLines = 1)
                }
                OutlinedButton(
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                        dispatchPcRemoteCommand(ctx, "remote-input", "pc_mouse_scroll", "180\t0")
                    },
                    modifier = Modifier.weight(0.75f).height(46.dp),
                    shape = RoundedCornerShape(16.dp),
                    contentPadding = PaddingValues(horizontal = 6.dp),
                ) {
                    Text("▲", maxLines = 1)
                }
                OutlinedButton(
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                        dispatchPcRemoteCommand(ctx, "remote-input", "pc_mouse_scroll", "-180\t0")
                    },
                    modifier = Modifier.weight(0.75f).height(46.dp),
                    shape = RoundedCornerShape(16.dp),
                    contentPadding = PaddingValues(horizontal = 6.dp),
                ) {
                    Text("▼", maxLines = 1)
                }
                FilledTonalButton(
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                        dispatchPcRemoteCommand(ctx, "remote-input", "pc_mouse_click", "right")
                    },
                    modifier = Modifier.weight(1.2f).height(46.dp),
                    shape = RoundedCornerShape(16.dp),
                    colors =
                        ButtonDefaults.filledTonalButtonColors(
                            containerColor = c.secondaryContainer,
                            contentColor = c.onSecondaryContainer,
                        ),
                ) {
                    Text("Right click", maxLines = 1)
                }
            }

            // Type to PC input row
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedTextField(
                    value = textBuffer,
                    onValueChange = { textBuffer = it },
                    modifier = Modifier.weight(1f),
                    placeholder = { Text("Type text to $host...") },
                    singleLine = true,
                    shape = CircleShape,
                )
                Button(
                    onClick = {
                        val txt = textBuffer
                        if (txt.isNotEmpty()) {
                            view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                            dispatchPcRemoteCommand(ctx, "remote-input", "pc_type_text", txt)
                            textBuffer = ""
                        }
                    },
                    enabled = textBuffer.isNotEmpty(),
                    shape = CircleShape,
                    modifier = Modifier.height(48.dp),
                ) {
                    Text("Send")
                }
            }

            // Keyboard Special Keys Strip
            Row(
                modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                listOf(
                    "Bksp" to "backspace",
                    "Enter" to "enter",
                    "Space" to "space",
                    "Tab" to "tab",
                    "Esc" to "esc",
                    "Alt+Tab" to "alt_tab",
                    "Desktop" to "win_d",
                    "Slide ◀" to "slide_prev",
                    "Slide ▶" to "slide_next",
                ).forEach { (label, keyName) ->
                    AssistChip(
                        onClick = {
                            view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                            dispatchPcRemoteCommand(ctx, "remote-input", "pc_key", keyName)
                        },
                        label = { Text(label) },
                        shape = CircleShape,
                    )
                }
            }

            // PC Media & Power Deck
            Row(
                modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                listOf(
                    "⏮ Prev" to "prev",
                    "⏯ Play/Pause" to "play_pause",
                    "⏭ Next" to "next",
                    "🔉 Vol -" to "vol_down",
                    "🔇 Mute" to "vol_mute",
                    "🔊 Vol +" to "vol_up",
                ).forEach { (label, keyName) ->
                    FilledTonalButton(
                        onClick = {
                            view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                            dispatchPcRemoteCommand(ctx, "remote-input", "pc_key", keyName)
                        },
                        shape = CircleShape,
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                    ) {
                        Text(label, style = MaterialTheme.typography.labelMedium)
                    }
                }
                OutlinedButton(
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                        dispatchPcRemoteCommand(ctx, "remote-input", "pc_lock")
                        Toast.makeText(ctx, "Locked $host", Toast.LENGTH_SHORT).show()
                    },
                    shape = CircleShape,
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                ) {
                    Text("Lock PC", style = MaterialTheme.typography.labelMedium)
                }
            }
        }
    }
}
