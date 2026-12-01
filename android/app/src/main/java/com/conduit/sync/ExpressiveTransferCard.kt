@file:OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)

package com.conduit.sync

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** All transfer states remain independent: this composable never starts/stops a sender. */
@Composable
internal fun ExpressiveTransferCard(
    transfer: FileTransfer,
    peerName: String?,
    onCancel: (String) -> Unit,
    onOpen: ((FileTransfer) -> Unit)? = null,
    onOpenFolder: (() -> Unit)? = null,
    onPause: ((String) -> Unit)? = null,
    onResume: ((String) -> Unit)? = null,
) {
    val colors = MaterialTheme.colorScheme
    val motion = LocalConduitMotion.current
    val active = !transfer.phase.terminal
    val displayedProgress by animateFloatAsState(
        targetValue = transfer.fraction,
        animationSpec = if (motion) MaterialTheme.motionScheme.defaultEffectsSpec() else snap(),
        label = "Transfer progress",
    )
    val badgeMorph by animateFloatAsState(
        targetValue = if (active) 1f else 0f,
        animationSpec = if (motion) MaterialTheme.motionScheme.defaultSpatialSpec() else snap(),
        label = "Transfer badge morph",
    )
    val peer = peerName ?: "desktop"
    val label =
        when (transfer.direction) {
            FileTransferDirection.ToDesktop -> "To $peer"
            FileTransferDirection.ToPhone -> "From $peer"
        }
    val icon =
        if (transfer.direction == FileTransferDirection.ToDesktop) {
            R.drawable.ic_stat_upload
        } else {
            R.drawable.ic_stat_download
        }
    ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(
                    modifier =
                        Modifier
                            .size(44.dp)
                            .graphicsLayer { rotationZ = badgeMorph * 30f }
                            .clip(FlClashScallopShape(lobes = 6, depth = 0.11f, progress = badgeMorph))
                            .background(if (active) colors.primaryContainer else ExpressiveSurface.blockContainer()),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        painter = painterResource(icon),
                        contentDescription = label,
                        tint = if (active) colors.onPrimaryContainer else colors.onSurfaceVariant,
                        modifier = Modifier.size(21.dp).graphicsLayer { rotationZ = -badgeMorph * 30f },
                    )
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        text = transfer.name,
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text =
                            label +
                                " · " +
                                formatBytes(transfer.transferred) +
                                " of " +
                                formatBytes(transfer.total) +
                                if (transfer.phase == TransferPhase.Completed && transfer.verified) " · Verified" else "",
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                StatusPill(
                    text = if (active) "${transfer.percent}%" else transfer.phase.label,
                    active = active,
                )
            }
            if (active) {
                ExpressiveBlock(
                    modifier = Modifier.fillMaxWidth(),
                    corner = 16.dp,
                ) {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        LinearProgressIndicator(
                            progress = { displayedProgress },
                            modifier = Modifier.fillMaxWidth().height(7.dp).clip(CircleShape),
                            color = colors.primary,
                            trackColor = ExpressiveSurface.pillNeutral(),
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Text(
                                text = transfer.phase.label,
                                style = MaterialTheme.typography.labelLarge,
                                color = colors.onSurface,
                            )
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (transfer.canPause) {
                                    val paused = transfer.phase == TransferPhase.Paused
                                    val action = if (paused) onResume else onPause
                                    if (action != null) {
                                        FilledTonalButton(
                                            onClick = { action(transfer.id) },
                                            modifier =
                                                Modifier.heightIn(min = 42.dp).semantics {
                                                    contentDescription = (if (paused) "Resume " else "Pause ") + transfer.name
                                                },
                                            shape = CircleShape,
                                            colors =
                                                ButtonDefaults.filledTonalButtonColors(
                                                    containerColor = colors.secondaryContainer,
                                                    contentColor = colors.onSecondaryContainer,
                                                ),
                                        ) {
                                            Text(if (paused) "Resume" else "Pause")
                                        }
                                    }
                                }
                                if (transfer.canCancel) {
                                    FilledTonalButton(
                                        onClick = { onCancel(transfer.id) },
                                        modifier =
                                            Modifier.heightIn(min = 42.dp).semantics {
                                                contentDescription = "Cancel " + transfer.name
                                            },
                                        shape = CircleShape,
                                        colors =
                                            ButtonDefaults.filledTonalButtonColors(
                                                containerColor = ExpressiveSurface.pillNeutral(),
                                                contentColor = colors.onSurface,
                                            ),
                                    ) {
                                        Text("Cancel")
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                if (transfer.error.isNotBlank()) {
                    Text(
                        text = transfer.error,
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.error,
                    )
                }
                if (transfer.phase == TransferPhase.Completed &&
                    transfer.direction == FileTransferDirection.ToPhone &&
                    (onOpen != null || onOpenFolder != null)
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                    ) {
                        if (onOpenFolder != null) {
                            FilledTonalButton(
                                onClick = onOpenFolder,
                                modifier = Modifier.heightIn(min = 38.dp),
                                shape = CircleShape,
                                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 6.dp),
                                colors =
                                    ButtonDefaults.filledTonalButtonColors(
                                        containerColor = ExpressiveSurface.pillNeutral(),
                                        contentColor = colors.onSurface,
                                    ),
                            ) {
                                Text("Folder")
                            }
                        }
                        if (onOpen != null) {
                            FilledTonalButton(
                                onClick = { onOpen(transfer) },
                                modifier =
                                    Modifier.heightIn(min = 38.dp).semantics {
                                        contentDescription = "Open " + transfer.name
                                    },
                                shape = CircleShape,
                                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 6.dp),
                                colors =
                                    ButtonDefaults.filledTonalButtonColors(
                                        containerColor = colors.secondaryContainer,
                                        contentColor = colors.onSecondaryContainer,
                                    ),
                            ) {
                                Text("Open")
                            }
                        }
                    }
                }
            }
        }
    }
}
