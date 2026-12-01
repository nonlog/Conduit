package com.conduit.sync

import android.view.HapticFeedbackConstants
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** Clean dashboard summary card without unnecessary double-boxed containers when idle. */
@Composable
internal fun HomeTransfersSummary(
    transfers: List<FileTransfer>,
    onOpenTransfers: () -> Unit,
) {
    val active = transfers.filterNot { it.phase.terminal }
    val highlighted = active.firstOrNull()
    val subtitle =
        when {
            active.isNotEmpty() -> "${active.size} in progress · Tap to manage"
            transfers.isEmpty() -> "No transfers yet"
            else -> "Recent files sent and received"
        }
    val view = LocalView.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    ExpressiveCard(
        modifier =
            Modifier
                .fillMaxWidth()
                .elasticPress(pressed, 0.975f)
                .clickable(
                    interactionSource = interaction,
                    indication = LocalIndication.current,
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        onOpenTransfers()
                    },
                )
                .semantics(mergeDescendants = true) { contentDescription = "Open transfer history" },
    ) {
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
                    icon = R.drawable.ic_transfer,
                    active = active.isNotEmpty(),
                    size = 44.dp,
                    iconSize = 20.dp,
                )
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        "File transfers",
                        style = MaterialTheme.typography.titleMedium,
                    )
                    Text(
                        subtitle,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                StatusPill(
                    transfers.size.toString(),
                    active = active.isNotEmpty(),
                    showDot = active.isNotEmpty(),
                )
                Icon(
                    painterResource(R.drawable.ic_chevron),
                    null,
                    modifier = Modifier.size(19.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (highlighted != null) {
                ExpressiveBlock(
                    modifier = Modifier.fillMaxWidth(),
                    corner = 16.dp,
                ) {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 11.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            "${highlighted.name} · ${highlighted.percent}%",
                            style = MaterialTheme.typography.labelLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        LinearProgressIndicator(
                            progress = { highlighted.fraction },
                            modifier = Modifier.fillMaxWidth().height(6.dp).clip(CircleShape),
                            color = MaterialTheme.colorScheme.primary,
                            trackColor = ExpressiveSurface.pillNeutral(),
                        )
                    }
                }
            }
        }
    }
}

@Composable
internal fun TransfersTab(
    modifier: Modifier,
    transfers: List<FileTransfer>,
    peerName: String?,
    onCancel: (String) -> Unit,
    onClearHistory: () -> Unit = {},
    onOpenTransfer: (FileTransfer) -> Unit = {},
    onOpenFolder: () -> Unit = {},
    onPause: (String) -> Unit = {},
    onResume: (String) -> Unit = {},
    offlineQueue: List<OfflineItem> = emptyList(),
    onRemoveQueued: (String) -> Unit = {},
    onClearQueued: () -> Unit = {},
) {
    val active = transfers.filter { !it.phase.terminal }
    val finished = transfers.filter { it.phase.terminal }
    var confirmClear by rememberSaveable { mutableStateOf(false) }
    MotionAlertDialog(
        visible = confirmClear,
        onDismissRequest = { confirmClear = false },
        title = { Text("Clear transfer history?") },
        text = { Text("This clears finished transfer records from this screen. Downloaded files are kept.") },
        confirmButton = {
            Button(
                onClick = {
                    confirmClear = false
                    onClearHistory()
                },
            ) { Text("Clear") }
        },
        dismissButton = {
            TextButton(onClick = { confirmClear = false }) { Text("Cancel") }
        },
    )
    LazyColumn(
        modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 16.dp, top = 8.dp, end = 16.dp, bottom = 26.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (offlineQueue.isNotEmpty()) {
            item {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Box(Modifier.weight(1f)) {
                        ExpressiveSectionTitle("Waiting to send", offlineQueue.size.toString())
                    }
                    TextButton(onClick = onClearQueued) { Text("Clear") }
                }
            }
            items(offlineQueue, key = { "queued:${it.id}" }) { item ->
                ExpressiveCard(Modifier.fillMaxWidth()) {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        StatusPill(item.kind.wire.replaceFirstChar { it.uppercase() }, active = false)
                        Column(Modifier.weight(1f)) {
                            Text(
                                item.displayLabel(),
                                style = MaterialTheme.typography.bodyMedium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                "Will send automatically when connected",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        TextButton(onClick = { onRemoveQueued(item.id) }) { Text("Remove") }
                    }
                }
            }
        }
        if (transfers.isEmpty() && offlineQueue.isEmpty()) {
            item {
                ExpressiveCard(Modifier.fillMaxWidth()) {
                    Column(
                        Modifier.padding(22.dp),
                        verticalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(16.dp),
                        ) {
                            FlClashShapeBadge(
                                icon = R.drawable.ic_transfer,
                                active = false,
                                size = 48.dp,
                                iconSize = 24.dp,
                            )
                            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text("No transfers yet", style = MaterialTheme.typography.titleMedium)
                                Text(
                                    "Files and photos you send or receive appear here.",
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                        FilledTonalButton(
                            onClick = onOpenFolder,
                            shape = CircleShape,
                            colors =
                                ButtonDefaults.filledTonalButtonColors(
                                    containerColor = MaterialTheme.colorScheme.secondaryContainer,
                                    contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                                ),
                        ) {
                            Text("Open Downloads folder")
                        }
                    }
                }
            }
        }
        if (active.isNotEmpty()) {
            item { ExpressiveSectionTitle("In progress", active.size.toString()) }
            items(active, key = { "${it.direction}:${it.id}" }) {
                ExpressiveTransferCard(it, peerName, onCancel, onOpenTransfer, onOpenFolder, onPause, onResume)
            }
        }
        if (finished.isNotEmpty()) {
            item {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Box(Modifier.weight(1f)) {
                        ExpressiveSectionTitle("Recent transfers")
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        TextButton(onClick = onOpenFolder) { Text("Folder") }
                        TextButton(onClick = { confirmClear = true }) { Text("Clear history") }
                    }
                }
            }
            items(finished, key = { "${it.direction}:${it.id}" }) {
                ExpressiveTransferCard(it, peerName, onCancel, onOpenTransfer, onOpenFolder)
            }
        }
    }
}

@Composable
internal fun ClipboardTab(
    modifier: Modifier,
    history: List<HistoryEntry>,
    onClear: () -> Unit,
) {
    var query by rememberSaveable { mutableStateOf("") }
    var confirmClear by rememberSaveable { mutableStateOf(false) }
    val c = MaterialTheme.colorScheme
    val dark = LocalConduitDarkTheme.current
    MotionAlertDialog(
        visible = confirmClear,
        onDismissRequest = { confirmClear = false },
        title = { Text("Clear clipboard history?") },
        text = { Text("This removes saved items from this phone. Your pairing and settings are kept.") },
        confirmButton = {
            Button(
                onClick = {
                    confirmClear = false
                    onClear()
                },
            ) { Text("Clear") }
        },
        dismissButton = {
            TextButton(onClick = { confirmClear = false }) { Text("Cancel") }
        },
    )
    val filtered = filterHistory(history, query)
    LazyColumn(
        modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 16.dp, top = 8.dp, end = 16.dp, bottom = 26.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Surface(
                modifier = Modifier.fillMaxWidth(),
                shape = CircleShape,
                color = ExpressiveSurface.cardContainer(),
                border =
                    BorderStroke(
                        0.5.dp,
                        c.outlineVariant.copy(alpha = if (dark) 0.28f else 0.20f),
                    ),
            ) {
                TextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text("Search clipboard") },
                    leadingIcon = {
                        Icon(
                            painterResource(R.drawable.ic_clipboard),
                            contentDescription = null,
                            modifier = Modifier.size(19.dp),
                            tint = c.onSurfaceVariant,
                        )
                    },
                    trailingIcon =
                        if (query.isNotEmpty()) {
                            {
                                IconButton(onClick = { query = "" }) {
                                    Icon(
                                        painterResource(R.drawable.ic_close),
                                        contentDescription = "Clear search",
                                        modifier = Modifier.size(18.dp),
                                    )
                                }
                            }
                        } else {
                            null
                        },
                    modifier = Modifier.fillMaxWidth(),
                    shape = CircleShape,
                    singleLine = true,
                    colors =
                        TextFieldDefaults.colors(
                            focusedContainerColor = Color.Transparent,
                            unfocusedContainerColor = Color.Transparent,
                            disabledContainerColor = Color.Transparent,
                            focusedIndicatorColor = Color.Transparent,
                            unfocusedIndicatorColor = Color.Transparent,
                            disabledIndicatorColor = Color.Transparent,
                        ),
                )
            }
        }
        if (history.isNotEmpty()) {
            item {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 4.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    StatusPill("${history.size} saved", active = false)
                    TextButton(onClick = { confirmClear = true }) { Text("Clear history") }
                }
            }
        }
        if (filtered.isEmpty()) {
            item {
                ExpressiveCard(Modifier.fillMaxWidth()) {
                    Row(
                        Modifier.padding(22.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(16.dp),
                    ) {
                        FlClashShapeBadge(
                            icon = R.drawable.ic_clipboard,
                            active = false,
                            size = 48.dp,
                            iconSize = 22.dp,
                        )
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(
                                if (history.isEmpty()) "No clipboard items yet" else "No matches",
                                style = MaterialTheme.typography.titleMedium,
                            )
                            Text(
                                if (history.isEmpty()) {
                                    "Copy text or images on either device and they appear here."
                                } else {
                                    "Try another keyword."
                                },
                                style = MaterialTheme.typography.bodyMedium,
                                color = c.onSurfaceVariant,
                            )
                        }
                    }
                }
            }
        } else {
            items(filtered, key = { "${it.at}:${it.direction}:${it.preview.hashCode()}" }) { ClipRow(it) }
        }
    }
}
