package com.conduit.sync

import android.os.Looper
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Pure address selection: the desktop LAN listener currently accepts IPv4 only. */
internal object LanDiscoveryPolicy {
    data class Subnet(val address: InetAddress, val prefixLength: Int)

    /**
     * The desktop's own "ip:port" (or comma-separated multi-NIC "ip1:port,ip2:port") for its LAN
     * listener. It arrived over the Noise-authenticated session, so the pairing is trusted; each
     * address is still checked, because a stale interface must cost at most one failed dial rather
     * than a wrong subnet or a synthetic VPN address.
     */
    fun filterHint(hint: String?, excluded: Set<InetSocketAddress>): String? {
        val raw = hint?.trim().orEmpty()
        if (raw.isEmpty()) return null
        if (excluded.isEmpty()) return raw
        val kept = parseHintCandidates(raw)
            .filterNot { it in excluded }
            .map { it.address.hostAddress + ':' + it.port }
            .toList()
        return kept.takeIf { it.isNotEmpty() }?.joinToString(separator = ",")
    }

    fun hintTarget(
        hint: String?,
        subnets: List<Subnet>,
    ): InetSocketAddress? {
        val local = subnets.filter { it.address is Inet4Address && it.prefixLength in 1..32 }
        if (local.isEmpty()) return null
        for (candidate in parseHintCandidates(hint)) {
            val address = candidate.address as? Inet4Address ?: continue
            if (local.any { onLinkHost(address, it) }) return candidate
        }
        return null
    }

    private fun parseHintCandidates(hint: String?): Sequence<InetSocketAddress> {
        val raw = hint?.trim().orEmpty()
        if (raw.isEmpty()) return emptySequence()
        return raw
            .splitToSequence(',')
            .take(8)
            .mapNotNull { token ->
                val text = token.trim()
                val colon = text.lastIndexOf(':')
                if (colon <= 0) return@mapNotNull null
                val port = text.substring(colon + 1).toIntOrNull() ?: return@mapNotNull null
                if (port !in 1..65535) return@mapNotNull null
                val address = parseIpv4(text.substring(0, colon)) ?: return@mapNotNull null
                if (address.isAnyLocalAddress || address.isLoopbackAddress || address.isMulticastAddress) {
                    return@mapNotNull null
                }
                if (isSynthetic(address)) return@mapNotNull null
                InetSocketAddress(address, port)
            }
    }

    /** Numeric only: a hinted hostname would be a DNS lookup on the main thread, so it is refused. */
    private fun parseIpv4(text: String): Inet4Address? {
        val parts = text.split('.')
        if (parts.size != 4) return null
        val bytes = ByteArray(4)
        parts.forEachIndexed { index, part ->
            val value = part.toIntOrNull() ?: return null
            if (value !in 0..255) return null
            bytes[index] = value.toByte()
        }
        return InetAddress.getByAddress(bytes) as Inet4Address
    }

    fun acceptsPeer(expected: String?, advertised: String?): Boolean =
        expected == null || expected == advertised

    fun selectAddress(candidates: List<InetAddress>, subnets: List<Subnet>): InetAddress? {
        val local = subnets.filter { it.address is Inet4Address && it.prefixLength in 1..32 }
        return candidates.asSequence()
            .filterIsInstance<Inet4Address>()
            .filter { !it.isAnyLocalAddress && !it.isLoopbackAddress && !it.isMulticastAddress }
            .filterNot(::isSynthetic)
            .filter { address -> local.none { it.address == address } }
            // Never pick a desktop's Ethernet/VPN address when discovering it over a hotspot.
            .filter { address -> local.isEmpty() || local.any { onLinkHost(address, it) } }
            .distinct()
            .sortedBy { ipv4(it) }
            .firstOrNull()
    }

    private fun isSynthetic(address: Inet4Address): Boolean {
        val bytes = address.address
        return (bytes[0].toInt() and 255) == 198 && (bytes[1].toInt() and 255) in 18..19
    }

    /** Tailscale / CGNAT IPv4 range (100.64.0.0/10). */
    fun isTailscaleIpv4(address: InetAddress?): Boolean {
        val v4 = address as? Inet4Address ?: return false
        val bytes = v4.address
        return (bytes[0].toInt() and 255) == 100 && ((bytes[1].toInt() and 255) and 0xC0) == 64
    }

    /* Clean user-facing route label for a direct socket target. */
    fun routeLabel(address: InetSocketAddress): String {
        val ip = address.address
        if (ip != null && ip.isLoopbackAddress) return "USB"
        if (isTailscaleIpv4(ip)) return "Tailscale"
        return "LAN"
    }

    /**
     * Cross-subnet private IPv4 target reachable over an active physical LAN/hotspot interface
     * (e.g. Wi-Fi hotspot 10.131.251.0/24 routed to USB tether 10.194.208.0/24 without Tailscale).
     */
    fun crossSubnetLanTarget(
        hint: String?,
        subnets: List<Subnet>,
    ): InetSocketAddress? {
        val local = subnets.filter { it.address is Inet4Address && it.prefixLength in 1..32 }
        if (local.isEmpty()) return null
        for (candidate in parseHintCandidates(hint)) {
            val address = candidate.address as? Inet4Address ?: continue
            if (!address.isSiteLocalAddress) continue
            if (local.any { it.address == address }) continue
            if (local.none { onLinkHost(address, it) }) return candidate
        }
        return null
    }

    /**
     * Direct Tailscale (100.64.0.0/10) target when the desktop advertised its Tailscale IP and
     * the Android kernel routes it through a local 100.64.0.0/10 Tailscale address.
     */
    private val routeProbeExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "conduit-route-probe").apply { isDaemon = true }
    }

    private fun localTailscaleIpv4s(): List<Inet4Address> =
        runCatching {
            val out = ArrayList<Inet4Address>()
            val interfaces = NetworkInterface.getNetworkInterfaces() ?: return emptyList()
            while (interfaces.hasMoreElements()) {
                val nif = interfaces.nextElement()
                if (!nif.isUp || nif.isLoopback) continue
                for (ia in nif.interfaceAddresses) {
                    val addr = ia.address as? Inet4Address ?: continue
                    if (isTailscaleIpv4(addr)) out.add(addr)
                }
            }
            out
        }.getOrDefault(emptyList())

    fun tailscaleTarget(
        hint: String?,
        routeLocalAddress: (Inet4Address, Int) -> Inet4Address? = ::udpRouteLocalIpv4,
        localTailscaleAddresses: () -> List<Inet4Address> = ::localTailscaleIpv4s,
    ): InetSocketAddress? {
        var fallbackLocals: List<Inet4Address>? = null
        for (candidate in parseHintCandidates(hint)) {
            val target = candidate.address as? Inet4Address ?: continue
            if (!isTailscaleIpv4(target)) continue
            val local = routeLocalAddress(target, candidate.port)
            if (local != null) {
                if (isTailscaleIpv4(local) && local != target) {
                    return candidate
                }
                continue
            }
            val locals = fallbackLocals ?: localTailscaleAddresses().also { fallbackLocals = it }
            if (locals.any { it != target }) {
                return candidate
            }
        }
        return null
    }

    private fun onLinkHost(address: Inet4Address, subnet: Subnet): Boolean {
        val mask = (0xffff_ffffL shl (32 - subnet.prefixLength)) and 0xffff_ffffL
        val candidate = ipv4(address)
        if ((candidate and mask) != (ipv4(subnet.address) and mask)) return false
        if (subnet.prefixLength >= 31) return true
        val host = candidate and (mask xor 0xffff_ffffL)
        return host != 0L && host != (mask xor 0xffff_ffffL)
    }

    private fun ipv4(address: InetAddress): Long =
        address.address.fold(0L) { value, byte -> (value shl 8) or (byte.toLong() and 255) }

    /** Excludes cellular, VPN, tunnel, and synthetic interfaces from local SoftAP/tether scans. */
    fun isNonLanInterfaceName(name: String): Boolean {
        val lower = name.lowercase()
        return lower.startsWith("rmnet") ||
            lower.startsWith("ccmni") ||
            lower.startsWith("pdp") ||
            lower.startsWith("epdg") ||
            lower.startsWith("ipsec") ||
            lower.startsWith("v4-") ||
            lower.startsWith("tun") ||
            lower.startsWith("tap") ||
            lower.startsWith("wg") ||
            lower.startsWith("tailscale") ||
            lower.startsWith("vgate") ||
            lower.startsWith("dummy") ||
            lower.startsWith("clat") ||
            lower == "lo"
    }

    /**
     * Discovers private IPv4 subnets hosted on local Wi-Fi Hotspot (SoftAP) or USB tethering
     * interfaces (e.g. `wlan2`, `ap0`, `swlan0`, `rndis0`) that Android does not expose as a
     * `TRANSPORT_WIFI` Network in `ConnectivityManager`.
     */
    fun localSoftApSubnets(): List<Subnet> =
        runCatching {
            val out = ArrayList<Subnet>()
            val interfaces = NetworkInterface.getNetworkInterfaces() ?: return emptyList()
            while (interfaces.hasMoreElements()) {
                val nif = interfaces.nextElement()
                if (!nif.isUp || nif.isLoopback || nif.isPointToPoint || nif.isVirtual) continue
                if (isNonLanInterfaceName(nif.name)) continue
                for (ia in nif.interfaceAddresses) {
                    val addr = ia.address as? Inet4Address ?: continue
                    val prefix = ia.networkPrefixLength.toInt()
                    if (!addr.isSiteLocalAddress || ia.broadcast == null || prefix !in 8..29) continue
                    if (isSynthetic(addr)) continue
                    out.add(Subnet(addr, prefix))
                }
            }
            out
        }.getOrDefault(emptyList())

    private fun probeUdpRouteLocalIpv4(target: Inet4Address, port: Int): Inet4Address? =
        runCatching {
            DatagramSocket().use { socket ->
                socket.connect(target, port)
                socket.localAddress as? Inet4Address
            }
        }.getOrNull()

    /*
     * Zero-packet kernel route lookup. Android enforces StrictMode NetworkOnMainThreadException
     * even on UDP DatagramSocket.connect(), so main-thread callers hop to a single daemon worker.
     */
    fun udpRouteLocalIpv4(target: Inet4Address, port: Int): Inet4Address? {
        val onMain = runCatching {
            val main = Looper.getMainLooper()
            main != null && Looper.myLooper() === main
        }.getOrDefault(false)
        if (!onMain) return probeUdpRouteLocalIpv4(target, port)
        return runCatching {
            routeProbeExecutor.submit<Inet4Address?> { probeUdpRouteLocalIpv4(target, port) }
                .get(150L, TimeUnit.MILLISECONDS)
        }.getOrNull()
    }

    /**
     * SELinux on Android 11+ (`targetSdk >= 30`) blocks `NETLINK_ROUTE` (`getifaddrs`), which makes
     * [localSoftApSubnets] empty even when USB tethering (`rndis0` / `ncm0`) or Mobile Hotspot is
     * active. Connecting a UDP socket sends zero packets and asks the kernel routing table which
     * local IPv4 interface reaches [hint]. We accept the candidate only when the chosen source IPv4
     * is RFC1918 private, is not owned by any non-LAN `ConnectivityManager` network (cellular/VPN),
     * and shares the same local `/24` (or interface prefix) subnet as the hinted desktop.
     */
    fun routedTetherTarget(
        hint: String?,
        nonLanAddresses: Set<InetAddress>,
        routeLocalAddress: (Inet4Address, Int) -> Inet4Address? = ::udpRouteLocalIpv4,
    ): InetSocketAddress? {
        for (candidate in parseHintCandidates(hint)) {
            val target = candidate.address as? Inet4Address ?: continue
            if (!target.isSiteLocalAddress) continue
            val local = routeLocalAddress(target, candidate.port) ?: continue
            if (!local.isSiteLocalAddress || local.isLoopbackAddress || local.isAnyLocalAddress ||
                local.isMulticastAddress || isSynthetic(local) || local == target
            ) {
                continue
            }
            if (local in nonLanAddresses) continue
            val nif = runCatching { NetworkInterface.getByInetAddress(local) }.getOrNull()
            if (nif != null && isNonLanInterfaceName(nif.name)) continue
            val prefix =
                runCatching {
                    nif?.interfaceAddresses
                        ?.firstOrNull { it.address == local }
                        ?.networkPrefixLength
                        ?.toInt()
                }.getOrNull()?.takeIf { it in 8..30 } ?: 24
            if (onLinkHost(target, Subnet(local, prefix))) {
                return candidate
            }
        }
        return null
    }
}

/** Stops late resolve/deadline callbacks from completing or cancelling a newer burst. */
internal class DiscoveryEpoch {
    private var next = 0L
    private var active: Long? = null

    @Synchronized fun begin(): Long = (++next).also { active = it }
    @Synchronized fun isCurrent(epoch: Long): Boolean = active == epoch
    @Synchronized fun finish(epoch: Long): Boolean {
        if (active != epoch) return false
        active = null
        return true
    }
    @Synchronized fun stop() { active = null }
}
