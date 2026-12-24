package com.conduit.sync

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.util.Log
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.Executors

private const val PHONE_LISTEN_TAG = "conduit.p2p.listen"
private const val NSD_SERVICE_TYPE = "_conduit._tcp."
private const val HANDSHAKE_TIMEOUT_MS = 10_000

internal fun isLanCandidateInterface(name: String): Boolean {
    val lower = name.lowercase()
    return !(lower.startsWith("rmnet") ||
        lower.startsWith("r_rmnet") ||
        lower.startsWith("v4-rmnet") ||
        lower.startsWith("ccmni") ||
        lower.startsWith("pdp") ||
        lower.startsWith("tun") ||
        lower.startsWith("vgate") ||
        lower.startsWith("dummy") ||
        lower == "lo")
}

internal class PhonePeerListener(
    private val context: Context,
    private val privateKey: ByteArray,
    private val localId: String,
    private val onAccepted: (remoteId: String, socket: Socket, live: WireSession) -> Boolean,
) {
    private val lock = Any()
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)
    private val handshakePool = Executors.newCachedThreadPool { r ->
        Thread(r, "conduit-p2p-hs").apply { isDaemon = true }
    }

    @Volatile private var server: ServerSocket? = null
    @Volatile private var boundPort: Int = 0
    private var nsdListener: NsdManager.RegistrationListener? = null
    private var nsdRegisteredPort: Int = 0

    val isRunning: Boolean get() = server?.isClosed == false
    val port: Int get() = boundPort

    fun ensureStarted(lanNetwork: Network? = null) {
        val activePort: Int
        synchronized(lock) {
            val existing = server
            if (existing != null && !existing.isClosed) {
                activePort = existing.localPort
            } else {
                val ss = openServerSocket() ?: return
                server = ss
                boundPort = ss.localPort
                activePort = ss.localPort
                Thread({ acceptLoop(ss) }, "conduit-phone-listen").apply { isDaemon = true }.start()
                Log.i(PHONE_LISTEN_TAG, "direct phone listener active on port " + activePort)
            }
        }
        if (lanNetwork != null) {
            ensureNsdRegistered(activePort)
        }
    }

    fun refreshNsd(lanNetwork: Network?) {
        val currentPort = synchronized(lock) {
            if (server?.isClosed == false) boundPort else 0
        }
        if (currentPort <= 0 || lanNetwork == null) {
            unregisterNsd()
        } else {
            ensureNsdRegistered(currentPort)
        }
    }

    fun stop() {
        unregisterNsd()
        val toClose: ServerSocket?
        synchronized(lock) {
            toClose = server
            server = null
            boundPort = 0
        }
        if (toClose != null) {
            runCatching { toClose.close() }
            Log.i(PHONE_LISTEN_TAG, "direct phone listener stopped")
        }
    }

    fun localLanHint(): String {
        val currentPort = boundPort
        if (currentPort <= 0) return ""
        val addrs = ArrayList<InetAddress>()
        runCatching {
            connectivity.allNetworks.forEach { net ->
                val caps = connectivity.getNetworkCapabilities(net)
                val isCellularOrVpn =
                    caps?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true ||
                        caps?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true
                val props = connectivity.getLinkProperties(net) ?: return@forEach
                props.linkAddresses.forEach { la ->
                    val a = la.address
                    if (a is Inet4Address && (!isCellularOrVpn || LanDiscoveryPolicy.routeLabel(InetSocketAddress(a, 1)) == "Tailscale")) {
                        addrs.add(a)
                    }
                }
            }
        }
        runCatching {
            val ifaces = NetworkInterface.getNetworkInterfaces()
            while (ifaces != null && ifaces.hasMoreElements()) {
                val iface = ifaces.nextElement()
                if (!iface.isUp || iface.isLoopback) continue
                val lanIface = isLanCandidateInterface(iface.name.orEmpty())
                val e = iface.inetAddresses
                while (e.hasMoreElements()) {
                    val a = e.nextElement()
                    if (a is Inet4Address && (lanIface || LanDiscoveryPolicy.routeLabel(InetSocketAddress(a, 1)) == "Tailscale")) {
                        addrs.add(a)
                    }
                }
            }
        }
        return PhoneMeshPolicy.formatLanHints(addrs, currentPort)
    }

    private fun openServerSocket(): ServerSocket? {
        return runCatching {
            ServerSocket(PhoneMeshPolicy.PHONE_LAN_PORT).apply { reuseAddress = true }
        }.getOrElse {
            runCatching {
                ServerSocket(0).apply { reuseAddress = true }
            }.onFailure { err ->
                Log.w(PHONE_LISTEN_TAG, "could not bind direct phone listener", err)
            }.getOrNull()
        }
    }

    private fun acceptLoop(ss: ServerSocket) {
        try {
            while (!ss.isClosed) {
                val sock = ss.accept()
                handshakePool.execute { handleIncoming(sock) }
            }
        } catch (_: Throwable) {
        } finally {
            synchronized(lock) {
                if (server === ss) {
                    server = null
                    boundPort = 0
                }
            }
        }
    }

    private fun handleIncoming(sock: Socket) {
        var adopted = false
        try {
            sock.tcpNoDelay = true
            sock.keepAlive = true
            runCatching { sock.sendBufferSize = 256 * 1024 }
            sock.soTimeout = HANDSHAKE_TIMEOUT_MS
            val live = WireSession.handshake(
                sock.getInputStream(),
                sock.getOutputStream(),
                privateKey,
                initiator = false,
            )
            val remoteId = Identity.deviceId(live.peerStatic)
            adopted = onAccepted(remoteId, sock, live)
        } catch (err: Throwable) {
            Log.d(PHONE_LISTEN_TAG, "incoming direct phone handshake rejected: " + err.message)
        } finally {
            if (!adopted) runCatching { sock.close() }
        }
    }

    private fun ensureNsdRegistered(activePort: Int) {
        synchronized(lock) {
            if (nsdListener != null && nsdRegisteredPort == activePort) return
            unregisterNsdLocked()
            val info = NsdServiceInfo().apply {
                serviceName = "Conduit-" + localId.take(8)
                serviceType = NSD_SERVICE_TYPE
                port = activePort
                setAttribute("id", localId)
                setAttribute("kind", "phone")
            }
            val reg = object : NsdManager.RegistrationListener {
                override fun onServiceRegistered(serviceInfo: NsdServiceInfo) {
                    Log.i(PHONE_LISTEN_TAG, "NSD registered " + serviceInfo.serviceName + " on port " + activePort)
                }
                override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                    Log.w(PHONE_LISTEN_TAG, "NSD registration failed: " + errorCode)
                }
                override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) = Unit
                override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) = Unit
            }
            runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, context.mainExecutor, reg)
                } else {
                    @Suppress("DEPRECATION")
                    nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, reg)
                }
                nsdListener = reg
                nsdRegisteredPort = activePort
            }.onFailure { err ->
                Log.w(PHONE_LISTEN_TAG, "NSD registerService threw", err)
            }
        }
    }

    private fun unregisterNsd() {
        synchronized(lock) { unregisterNsdLocked() }
    }

    private fun unregisterNsdLocked() {
        val reg = nsdListener ?: return
        nsdListener = null
        nsdRegisteredPort = 0
        runCatching { nsd.unregisterService(reg) }
    }
}
