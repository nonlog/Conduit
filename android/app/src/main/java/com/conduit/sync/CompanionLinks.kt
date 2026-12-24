package com.conduit.sync

import android.content.Context
import android.net.Network
import android.os.Handler
import android.os.Looper
import android.util.Log
import com.conduit.sync.proto.CapabilityManifest
import com.conduit.sync.proto.NotifAction
import com.conduit.sync.proto.NotifMuteApp
import com.conduit.sync.proto.NotifRemove
import com.conduit.sync.proto.PeerRoster
import com.conduit.sync.proto.PluginControl
import com.conduit.sync.proto.TaskNotify
import java.net.InetSocketAddress
import java.net.Socket

private const val EXTRA_TAG = "conduit.peers"

internal class CompanionLinks(
    private val context: Context,
    private val privateKey: ByteArray,
    private val localId: String,
    private val localName: String,
    private val lanNetwork: () -> Network?,
    private val relayEndpoints: () -> List<RelayEndpoint>,
    private val networkAvailable: () -> Boolean,
    private val localLanHint: () -> String = { "" },
    private val onChange: () -> Unit,
    private val onIncomingText: (String, String, String, Int) -> Unit,
    private val onIncomingImage: (String, ByteArray, Boolean, Boolean, String, Int) -> Unit,
    private val onTransferEvent: (String, FileTransfer) -> Unit,
    private val onError: (String) -> Unit,
    private val onAction: (NotifAction) -> Unit,
    private val onForgotten: (String) -> Unit,
    private val onWallpaper: (Link, ByteArray) -> Unit,
    private val onRemoveNotification: (NotifRemove) -> Unit = {},
    private val onMuteNotificationApp: (NotifMuteApp) -> Unit = {},
    private val onTaskNotify: (String, TaskNotify) -> Unit = { _, _ -> },
    private val onPeerConnected: (String, Link) -> Unit = { _, _ -> },
    private val onCapabilityManifest: (String, CapabilityManifest) -> Unit = { _, _ -> },
    private val onPluginControl: (String, Link, PluginControl) -> Unit = { _, _, _ -> },
    private val onPeerRoster: (String, PeerRoster) -> Unit = { _, _ -> },
    private val onPeerKind: (String, Boolean) -> Unit = { _, _ -> },
    private val resolveHintTarget: (String?, Network?, Boolean) -> Pair<InetSocketAddress, Network?>? = { _, _, _ -> null },
    private val presenceAvailable: () -> Boolean = { false },
    private val onPresenceWatchChanged: () -> Unit = {},
) {
    private val main = Handler(Looper.getMainLooper())
    private val peers = LinkedHashMap<String, Peer>()
    private var closed = false

    data class State(val id: String, val status: LinkState, val path: String, val linked: Boolean)

    fun states(): List<State> = peers.values.map {
        State(it.id, it.state, it.path, it.state == LinkState.Connected)
    }

    fun linkFor(id: String): Link? = peers[id]?.link

    fun liveLinks(): List<Pair<String, Link>> = peers.values
        .filter { it.state == LinkState.Connected }
        .map { it.id to it.link }

    fun hasActivePeers(): Boolean = peers.values.any { it.enabled }

    fun needsPhoneListener(): Boolean = peers.values.any {
        it.enabled && it.isPhone && !PhoneMeshPolicy.isPhoneInitiator(localId, it.id)
    }

    fun adoptIncomingPhoneSocket(remoteId: String, socket: Socket, live: WireSession): Boolean {
        if (closed || !Settings.linkWanted) return false
        val peer = peers[remoteId] ?: return false
        if (!peer.enabled || !peer.isPhone) return false
        return peer.adoptDirectSocket(socket, live)
    }

    fun reconcile(primaryId: String?) {
        if (closed) return
        val allowedList = PairedDesktops.list(context.filesDir)
            .filter { it.id != primaryId && it.enabled }
            .take(PairedDesktops.MAX_PEERS)
        val allowed = allowedList.associateBy { it.id }
        for ((id, session) in peers.toMap()) {
            val spec = allowed[id]
            val keep = spec != null
            session.enabled = keep
            if (!keep) {
                peers.remove(id)
                session.close()
            } else {
                session.isPhone = spec!!.isPhone
            }
        }
        for (spec in allowedList) {
            if (!peers.containsKey(spec.id)) {
                val created = Peer(spec.id, spec.isPhone)
                peers[spec.id] = created
                if (Settings.linkWanted && networkAvailable()) created.redial()
            }
        }
        onPresenceWatchChanged()
        onChange()
    }

    fun presenceWatchIds(): Set<String> =
        peers.values
            .asSequence()
            .filter { it.enabled && !it.isPhoneResponder() && it.sleepingForPresence && it.state != LinkState.Connected }
            .map { it.presenceRendezvousId() }
            .toSet()

    fun wakeByPresence(rendezvousId: String) {
        if (closed || !Settings.linkWanted || !networkAvailable()) return
        val target = peers.values.firstOrNull {
            it.enabled && !it.isPhoneResponder() && it.presenceRendezvousId() == rendezvousId &&
                it.state != LinkState.Connected && !it.link.hasOpenSocket
        } ?: return
        Log.i(EXTRA_TAG, "relay presence woke offline peer ${target.id.take(8)}")
        target.sleepingForPresence = false
        target.resetDirectRetryState()
        onPresenceWatchChanged()
        target.redial()
    }

    fun onPresenceAvailabilityChanged(available: Boolean) {
        if (closed || available || !Settings.linkWanted || !networkAvailable()) return
        for (peer in peers.values) {
            if (peer.enabled && !peer.isPhoneResponder() && peer.sleepingForPresence &&
                peer.state != LinkState.Connected && !peer.link.hasOpenSocket
            ) {
                peer.sleepingForPresence = false
                peer.scheduleFallbackRetry()
            }
        }
    }

    fun reconnectPeer(id: String) {
        if (closed || !Settings.linkWanted || !networkAvailable()) return
        val peer = peers[id] ?: return
        peer.resetDirectRetryState()
        if (!peer.enabled || peer.link.hasOpenSocket) return
        peer.redial()
    }

    fun reconnectAll() {
        if (closed || !Settings.linkWanted || !networkAvailable()) return
        peers.values.forEach { peer ->
            peer.resetDirectRetryState()
            if (peer.enabled && !peer.link.hasOpenSocket) peer.redial()
        }
    }

    fun onDefaultChanged(changed: Boolean, isVpn: Boolean, newNetwork: Network?) {
        if (closed || !Settings.linkWanted) return
        for (peer in peers.values) {
            if (shouldReconnectForDefaultNetworkChange(
                    networkChanged = changed,
                    hasOpenSocket = peer.link.hasOpenSocket,
                    usingPhysicalLan = peer.link.physicallyBoundNetwork != null,
                    boundToNewDefault = peer.link.physicallyBoundNetwork == newNetwork,
                    newDefaultIsVpn = isVpn,
                )
            ) {
                peer.link.disconnect()
            } else if (!peer.link.hasOpenSocket && networkAvailable()) {
                peer.redial()
            }
        }
    }

    fun onPhysicalLanReady(network: Network, addressChanged: Boolean) {
        if (closed || !Settings.linkWanted) return
        for (peer in peers.values) {
            peer.resetDirectRetryState()
            if (addressChanged && peer.link.isBoundTo(network)) {
                peer.link.disconnect()
            } else if (peer.isPhoneResponder()) {
                if (!peer.link.hasOpenSocket) peer.redial(network)
            } else if (peer.state == LinkState.Connected && peer.isUpgradeableRoute()) {
                if (!peer.tryHintHandoff(network)) peer.discover(network)
            } else if (peer.state != LinkState.Connected && !peer.link.hasOpenSocket) {
                peer.redial(network)
            }
        }
    }

    fun onPhysicalLanLost(network: Network) {
        if (closed) return
        for (peer in peers.values) {
            peer.resetDirectRetryState()
            if (peer.link.isBoundTo(network) || peer.path == "Relay" &&
                peer.link.hasOpenSocket && peer.networkClass in
                    setOf("wifi", "ethernet", "vpn-wifi", "vpn-ethernet")
            ) peer.link.disconnect()
        }
    }

    fun onTetherChanged() {
        if (closed || !Settings.linkWanted) return
        for (peer in peers.values) {
            peer.resetDirectRetryState()
            if (peer.isPhoneResponder()) {
                if (!peer.link.hasOpenSocket) peer.redial()
                continue
            }
            if (peer.state == LinkState.Connected && peer.isUpgradeableRoute()) {
                peer.tryHintHandoff()
            } else if (peer.state == LinkState.Connected && peer.path == "LAN" && peer.link.boundNetwork == null) {
                val hint = peer.relayLanHint ?: PairedDesktops.lanHint(context.filesDir, peer.id)
                if (hint != null && resolveHintTarget(hint, null, false) == null) peer.link.disconnect()
            } else if (peer.state != LinkState.Connected && !peer.link.hasOpenSocket) {
                peer.redial()
            }
        }
    }

    fun stopSockets() {
        peers.values.forEach {
            it.sleepingForPresence = false
            it.link.disconnect()
        }
        onPresenceWatchChanged()
    }

    fun cancelTransfer(id: String) {
        peers.values.forEach { it.link.cancelTransfer(id) }
    }

    fun pauseTransfer(id: String) {
        peers.values.forEach { it.link.pauseTransfer(id) }
    }

    fun resumeTransfer(id: String) {
        peers.values.forEach { it.link.resumeTransfer(id) }
    }

    fun close() {
        closed = true
        peers.values.forEach { it.close() }
        peers.clear()
        onChange()
    }

    private inner class Peer(val id: String, @Volatile var isPhone: Boolean) {
        var enabled = true
        var state: LinkState = LinkState.Idle
        var path = ""
        var networkClass = "other"
        var retryMs = 5_000L
        var pendingHandoff: Pair<InetSocketAddress, Network?>? = null
        var failedCrossSubnetHint: String? = null
        var relayLanRecheckDone = false
        var sleepingForPresence = false
        @Volatile private var handoffProbeInFlight = false
        private var lastDirectTarget: InetSocketAddress? = null
        private val failedDirectTargets = LinkedHashSet<InetSocketAddress>()
        private var connectedOnce = false
        private var connectedAtMs = 0L
        private var shortFlaps = 0
        @Volatile var relayLanHint: String? = null
        private val candidates = ArrayDeque<RelayEndpoint>()
        private val retry = Runnable {
            resetDirectRetryState()
            redial()
        }
        fun isUpgradeableRoute(): Boolean = path == "Relay" || path == "Tailscale"

        fun presenceRendezvousId(): String =
            if (isPhone) PhoneMeshPolicy.phonePairRendezvous(localId, id) else id

        private val relayLanRecheck = object : Runnable {
            override fun run() {
                if (closed || !Settings.linkWanted || !enabled || isPhoneResponder() ||
                    state != LinkState.Connected || !isUpgradeableRoute()
                ) return
                val lan = lanNetwork()
                if (lan != null) {
                    failedDirectTargets.clear()
                    failedCrossSubnetHint = null
                    if (!tryHintHandoff(lan)) {
                        discover(lan)
                    }
                }
                main.postDelayed(this, 20_000L)
            }
        }

        fun resetDirectRetryState() {
            failedCrossSubnetHint = null
            relayLanRecheckDone = false
            failedDirectTargets.clear()
            shortFlaps = 0
        }

        private fun connectDirect(address: InetSocketAddress, network: Network?) {
            lastDirectTarget = address
            path = LanDiscoveryPolicy.routeLabel(address)
            candidates.clear()
            connectedOnce = false
            link.connect(address, network)
        }

        fun isPhoneResponder(): Boolean = isPhone && !PhoneMeshPolicy.isPhoneInitiator(localId, id)

        fun adoptDirectSocket(socket: Socket, live: WireSession): Boolean {
            val route = runCatching {
                LanDiscoveryPolicy.routeLabel(InetSocketAddress(socket.inetAddress, socket.port))
            }.getOrDefault("LAN")
            val ok = link.adoptAcceptedSession(socket, live, viaRelay = false)
            if (ok) {
                main.post {
                    if (!closed && peers[id] === this@Peer) {
                        path = route
                        candidates.clear()
                        main.removeCallbacks(retry)
                        onChange()
                    }
                }
            }
            return ok
        }

        val link: Link by lazy { Link(
            privateKey, localId, localName,
            object : Link.Events {
                override fun authorizePeer(
                    deviceId: String, viaRelay: Boolean, remotePairing: Boolean,
                ): Boolean {
                    if (deviceId == id) return true
                    if (!viaRelay) {
                        // Direct LAN/Tailscale dial reached a different Conduit device (e.g. a
                        // previously cloned PC that rotated its identity at this IP). Forget the
                        // stale hint immediately so we stop hammering the wrong computer.
                        relayLanHint = null
                        PairedDesktops.forgetLanHint(context.filesDir, id)
                    }
                    return false
                }

                override fun pairingRequested(): Boolean = false

                override fun localLanHint(): String = if (isPhoneResponder()) this@CompanionLinks.localLanHint() else ""

                override fun onPeer(deviceId: String) {
                    if (deviceId != id) Log.w(EXTRA_TAG, "unexpected peer identity")
                }

                override fun onPeerName(name: String) {
                    PairedDesktops.rename(context.filesDir, id, name)
                    main.post { if (!closed && peers[id] === this@Peer) onChange() }
                }

                override fun onPeerKind(peerIsPhone: Boolean) {
                    isPhone = peerIsPhone
                    PairedDesktops.setIsPhone(context.filesDir, id, peerIsPhone)
                    main.post { if (!closed && peers[id] === this@Peer) onPeerKind(id, peerIsPhone) }
                }

                override fun onPeerForgotten() {
                    main.post {
                        if (!closed && peers[id] === this@Peer) onForgotten(id)
                    }
                }

                override fun onState(next: LinkState, fingerprint: String?) {
                    val generation = link.sessionGeneration
                    main.post {
                        if (closed || peers[id] !== this@Peer ||
                            generation != link.sessionGeneration) return@post
                        state = next
                        if (next == LinkState.Connected) {
                            connectedOnce = true
                            connectedAtMs = System.currentTimeMillis()
                            if (sleepingForPresence) {
                                sleepingForPresence = false
                                onPresenceWatchChanged()
                            }
                            main.removeCallbacks(retry)
                            main.removeCallbacks(relayLanRecheck)
                            if (!isPhoneResponder() && isUpgradeableRoute()) {
                                if (!relayLanRecheckDone) {
                                    relayLanRecheckDone = true
                                    if (!tryHintHandoff()) {
                                        lanNetwork()?.let(::discover)
                                    }
                                }
                                main.postDelayed(relayLanRecheck, 20_000L)
                            }
                            onPeerConnected(id, link)
                        } else if (next == LinkState.Idle && Settings.linkWanted && enabled &&
                            networkAvailable()
                        ) {
                            main.removeCallbacks(relayLanRecheck)
                            val wasConnected = connectedOnce
                            connectedOnce = false
                            val stayedUpMs = if (wasConnected) System.currentTimeMillis() - connectedAtMs else 0L
                            if (wasConnected && stayedUpMs >= 5_000L) {
                                retryMs = 5_000L
                                shortFlaps = 0
                            } else if (wasConnected) {
                                shortFlaps++
                            }
                            val directPath = !isPhoneResponder() && (path == "LAN" || path == "Tailscale")
                            if (directPath && (!wasConnected || stayedUpMs < 5_000L)) {
                                lastDirectTarget?.let { failedDirectTargets.add(it) }
                            }
                            if (!isPhoneResponder() && path == "LAN") {
                                val rawHint = relayLanHint ?: PairedDesktops.lanHint(context.filesDir, id)
                                if (!wasConnected && rawHint != null) {
                                    failedCrossSubnetHint = rawHint
                                }
                                val filteredHint = LanDiscoveryPolicy.filterHint(rawHint, failedDirectTargets)
                                val nextDirect = resolveHintTarget(
                                    filteredHint,
                                    lanNetwork(),
                                    rawHint != null && rawHint == failedCrossSubnetHint,
                                )
                                if (nextDirect != null && nextDirect.first !in failedDirectTargets) {
                                    connectDirect(nextDirect.first, nextDirect.second)
                                } else {
                                    val ts = LanDiscoveryPolicy.tailscaleTarget(filteredHint)
                                    if (ts != null && ts !in failedDirectTargets) {
                                        connectDirect(ts, null)
                                    } else {
                                        tryRelay()
                                    }
                                }
                            } else if (!isPhoneResponder() && path == "Tailscale") {
                                tryRelay()
                            } else if (shortFlaps >= 3) {
                                scheduleRetry()
                            } else if (candidates.isNotEmpty()) dialNextRelay()
                            else scheduleRetry()
                        }
                        onChange()
                    }
                }

                override fun onText(text: String, originId: String, hops: Int) =
                    onIncomingText(id, text, originId, hops)
                override fun onImage(png: ByteArray, photo: Boolean, screenshot: Boolean, originId: String, hops: Int) =
                    onIncomingImage(id, png, photo, screenshot, originId, hops)
                override fun onTransfer(transfer: FileTransfer) = onTransferEvent(id, transfer)
                override fun onSendRejected(reason: String) = onError(reason)
                override fun onTransfersIdle() {
                    main.post {
                        pendingHandoff?.let { target ->
                            pendingHandoff = null
                            handoff(target.first, target.second)
                        }
                    }
                }
                override fun onNotificationAction(action: NotifAction) = onAction(action)
                override fun onNotificationRemove(remove: NotifRemove) = onRemoveNotification(remove)
                override fun onNotificationMuteApp(mute: NotifMuteApp) = onMuteNotificationApp(mute)
                override fun onTaskNotify(task: TaskNotify) = onTaskNotify(id, task)
                override fun onWallpaperHash(hash: ByteArray) {
                    if (!isPhone) onWallpaper(link, hash)
                }
                override fun onCapabilityManifest(manifest: CapabilityManifest) = onCapabilityManifest(id, manifest)
                override fun onPluginControl(control: PluginControl) = onPluginControl(id, link, control)
                override fun onPeerRoster(roster: PeerRoster) = onPeerRoster(id, roster)
                override fun onPeerLanHint(hint: String) {
                    val normalized = hint.trim().takeIf { it.isNotEmpty() }
                    if (normalized != null) PairedDesktops.rememberLanHint(context.filesDir, id, normalized)
                    relayLanHint = normalized
                    if (normalized != null && !isPhoneResponder()) {
                        main.post {
                            if (!closed && peers[id] === this@Peer && state == LinkState.Connected && isUpgradeableRoute()) {
                                tryHintHandoff()
                            }
                        }
                    }
                }
                override fun onPeerIrohId(irohId: String) = PairedDesktops.rememberIrohId(context.filesDir, id, irohId)
                override fun onSessionLost() = Unit
            },
            openIncomingFile = { offer -> Files.Incoming.begin(context.contentResolver, offer, java.io.File(context.cacheDir, "partials")) },
            partialsDir = java.io.File(context.cacheDir, "partials"),
        ) }

        val discovery: Discovery by lazy { Discovery(context,
            onFound = { address ->
                val network = discovery.resolvedNetwork
                main.post {
                    if (closed || peers[id] !== this@Peer || isPhoneResponder()) return@post
                    if (address in failedDirectTargets) {
                        if (state != LinkState.Connected) {
                            val filtered = LanDiscoveryPolicy.filterHint(
                                relayLanHint ?: PairedDesktops.lanHint(context.filesDir, id),
                                failedDirectTargets,
                            )
                            val ts = LanDiscoveryPolicy.tailscaleTarget(filtered)
                            if (ts != null && ts !in failedDirectTargets) {
                                connectDirect(ts, null)
                            } else {
                                tryRelay()
                            }
                        }
                        return@post
                    }
                    if (state == LinkState.Connected) {
                        if (isUpgradeableRoute()) handoff(address, network)
                    } else {
                        link.disconnect()
                        connectDirect(address, network)
                    }
                    onChange()
                }
            },
            onEmpty = { main.post {
                if (!closed && peers[id] === this@Peer && enabled && state != LinkState.Connected) {
                    val filtered = LanDiscoveryPolicy.filterHint(
                        relayLanHint ?: PairedDesktops.lanHint(context.filesDir, id),
                        failedDirectTargets,
                    )
                    val ts = LanDiscoveryPolicy.tailscaleTarget(filtered)
                    if (ts != null && ts !in failedDirectTargets) {
                        connectDirect(ts, null)
                    } else {
                        tryRelay()
                    }
                }
            } },
            expectedPeerId = { id },
        ) }

        fun discover(network: Network) {
            if (!closed && enabled && !isPhoneResponder()) discovery.burst(network, FAST_LAN_BURST_MS)
        }

        fun tryHintHandoff(network: Network? = lanNetwork()): Boolean {
            if (closed || !enabled || isPhoneResponder()) return false
            val rawHint = relayLanHint ?: PairedDesktops.lanHint(context.filesDir, id) ?: return false
            val filtered = LanDiscoveryPolicy.filterHint(rawHint, failedDirectTargets) ?: return false
            val target = resolveHintTarget(filtered, network, rawHint == failedCrossSubnetHint) ?: return false
            if (path == "Tailscale" && LanDiscoveryPolicy.routeLabel(target.first) == "Tailscale") return false
            if (target.first in failedDirectTargets) return false
            handoff(target.first, target.second)
            return true
        }

        fun redial(preferredLan: Network? = lanNetwork()) {
            if (closed || !Settings.linkWanted || !enabled) return
            if (sleepingForPresence) {
                sleepingForPresence = false
                onPresenceWatchChanged()
            }
            main.removeCallbacks(retry)
            if (isPhoneResponder()) {
                if (networkAvailable() && !link.hasOpenSocket) tryRelay()
                return
            }
            if (preferredLan != null) {
                val rawHint = relayLanHint ?: PairedDesktops.lanHint(context.filesDir, id)
                val filtered = LanDiscoveryPolicy.filterHint(rawHint, failedDirectTargets)
                val direct = resolveHintTarget(filtered, preferredLan, rawHint != null && rawHint == failedCrossSubnetHint)
                if (direct != null && direct.first !in failedDirectTargets) {
                    connectDirect(direct.first, direct.second)
                    return
                }
                path = "LAN"
                discovery.burst(preferredLan, FAST_LAN_BURST_MS)
                return
            }
            val rawHint = relayLanHint ?: PairedDesktops.lanHint(context.filesDir, id)
            val filtered = LanDiscoveryPolicy.filterHint(rawHint, failedDirectTargets)
            val tether = resolveHintTarget(filtered, null, rawHint != null && rawHint == failedCrossSubnetHint)
            if (tether != null && tether.first !in failedDirectTargets) {
                connectDirect(tether.first, tether.second)
                return
            }
            if (networkAvailable()) tryRelay()
        }

        private fun tryRelay() {
            if (closed || !Settings.linkWanted || !enabled || !networkAvailable()) return
            networkClass = if (lanNetwork() != null) "wifi" else "cellular"
            candidates.clear()
            candidates.addAll(relayEndpoints().take(8))
            dialNextRelay()
        }

        private fun dialNextRelay() {
            val endpoint = candidates.removeFirstOrNull()
            if (endpoint == null) {
                scheduleRetry()
                return
            }
            path = "Relay"
            val rendezvous = presenceRendezvousId()
            val initiator = !isPhoneResponder()
            val waitMs = if (initiator && presenceAvailable()) PRESENCE_RELAY_WAIT_DEADLINE_MS else null
            link.connectVia(
                InetSocketAddress.createUnresolved(endpoint.host, endpoint.port),
                rendezvous,
                endpoint.fallbackIpv4,
                initiator = initiator,
                waitDeadlineMs = waitMs,
            )
        }

        private fun handoff(address: InetSocketAddress, network: Network?) {
            if (closed || !enabled || isPhoneResponder()) return
            if (link.hasActiveFileTransfers) {
                pendingHandoff = address to network
                return
            }
            if (path == "Tailscale" && LanDiscoveryPolicy.routeLabel(address) == "Tailscale") return
            if (state == LinkState.Connected && isUpgradeableRoute()) {
                if (handoffProbeInFlight) return
                handoffProbeInFlight = true
                Thread {
                    val reachable = probeDirectTcpReachable(address, network, 1_500)
                    main.post {
                        handoffProbeInFlight = false
                        if (closed || !enabled || isPhoneResponder() ||
                            state != LinkState.Connected || !isUpgradeableRoute()
                        ) return@post
                        if (!reachable) {
                            failedDirectTargets.add(address)
                            if (network != null) discover(network)
                            return@post
                        }
                        if (!link.disconnectIfTransfersIdle()) {
                            pendingHandoff = address to network
                            return@post
                        }
                        main.removeCallbacks(relayLanRecheck)
                        connectDirect(address, network)
                    }
                }.apply { isDaemon = true; name = "conduit-lan-probe" }.start()
                return
            }
            if (!link.disconnectIfTransfersIdle()) {
                pendingHandoff = address to network
                return
            }
            connectDirect(address, network)
        }

        private fun scheduleRetry() {
            if (closed || !Settings.linkWanted || !enabled || !networkAvailable()) return
            main.removeCallbacks(retry)
            if (!isPhoneResponder() && presenceAvailable() && relayEndpoints().isNotEmpty()) {
                if (!sleepingForPresence) {
                    Log.i(EXTRA_TAG, "peer ${id.take(8)} offline; sleeping quietly on relay presence")
                    sleepingForPresence = true
                    path = ""
                    onPresenceWatchChanged()
                    onChange()
                }
                return
            }
            main.postDelayed(retry, retryMs)
            retryMs = (retryMs * 2).coerceAtMost(300_000L)
        }

        fun scheduleFallbackRetry() {
            retryMs = 300_000L
            scheduleRetry()
        }

        fun close() {
            sleepingForPresence = false
            main.removeCallbacks(retry)
            main.removeCallbacks(relayLanRecheck)
            discovery.stop()
            link.close()
        }
    }
}
