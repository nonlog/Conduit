package com.conduit.sync

import java.net.InetAddress
import org.junit.Assert.*
import org.junit.Test

class LanDiscoveryPolicyTest {
    private fun ip(text: String) = InetAddress.getByName(text)
    private fun subnet(text: String, bits: Int = 24) = LanDiscoveryPolicy.Subnet(ip(text), bits)

    @Test fun hotspotAddressWinsOverEthernetAndIpv6() {
        val selected = LanDiscoveryPolicy.selectAddress(
            listOf(ip("2001:db8::1"), ip("198.51.100.1"), ip("192.0.2.1")),
            listOf(subnet("192.0.2.30")),
        )
        assertEquals(ip("192.0.2.1"), selected)
    }

    @Test fun neverSelectsLocalOrSubnetNetworkOrBroadcast() {
        assertNull(LanDiscoveryPolicy.selectAddress(
            listOf(ip("192.0.2.0"), ip("192.0.2.255"), ip("192.0.2.30")),
            listOf(subnet("192.0.2.30")),
        ))
    }

    @Test fun rejectsSyntheticMulticastLoopbackAndIpv6() {
        assertNull(LanDiscoveryPolicy.selectAddress(
            listOf(ip("198.18.0.1"), ip("198.19.255.254"), ip("224.0.0.251"),
                ip("127.0.0.1"), ip("0.0.0.0"), ip("::1"), ip("fe80::1234")),
            emptyList(),
        ))
    }

    @Test fun onlyConfiguredPeerPassesFilterUnlessPairingExplicitlyAllowsAny() {
        assertTrue(LanDiscoveryPolicy.acceptsPeer("paired-desktop", "paired-desktop"))
        assertFalse(LanDiscoveryPolicy.acceptsPeer("paired-desktop", "other-desktop"))
        assertFalse(LanDiscoveryPolicy.acceptsPeer("paired-desktop", null))
        assertTrue(LanDiscoveryPolicy.acceptsPeer(null, "new-desktop"))
    }

    @Test fun unsupportedOffLinkAddressesDoNotEndDiscovery() {
        assertNull(LanDiscoveryPolicy.selectAddress(
            listOf(ip("198.51.100.12")), listOf(subnet("192.0.2.30")),
        ))
        assertEquals(ip("192.0.2.12"), LanDiscoveryPolicy.selectAddress(
            listOf(ip("192.0.2.12")), listOf(subnet("192.0.2.30")),
        ))
    }

    @Test fun staleResolversAndDeadlinesCannotFinishNewBurst() {
        val epochs = DiscoveryEpoch()
        val old = epochs.begin()
        epochs.stop()
        val fresh = epochs.begin()
        assertFalse(epochs.isCurrent(old))
        assertFalse(epochs.finish(old))
        assertTrue(epochs.isCurrent(fresh))
        assertTrue(epochs.finish(fresh))
        assertFalse(epochs.finish(fresh))
        assertFalse(epochs.isCurrent(fresh))
    }

    @Test fun addressSelectionIsStableAcrossNsdOrdering() {
        val candidates = listOf(ip("192.0.2.20"), ip("192.0.2.10"), ip("192.0.2.20"))
        val networks = listOf(subnet("192.0.2.30"))
        assertEquals(ip("192.0.2.10"), LanDiscoveryPolicy.selectAddress(candidates, networks))
        assertEquals(ip("192.0.2.10"), LanDiscoveryPolicy.selectAddress(candidates.reversed(), networks))
    }

    @Test fun onLinkDesktopHintBecomesOneDirectDial() {
        val target = LanDiscoveryPolicy.hintTarget("192.0.2.5:45999", listOf(subnet("192.0.2.30")))
        assertEquals(ip("192.0.2.5"), target?.address)
        assertEquals(45999, target?.port)
    }

    @Test fun hintOffThePhysicalSubnetIsRefused() {
        // Tailscale/CGNAT and a routed foreign subnet are not the Wi-Fi the hint came in on.
        assertNull(LanDiscoveryPolicy.hintTarget("100.101.102.103:45999", listOf(subnet("192.0.2.30"))))
        assertNull(LanDiscoveryPolicy.hintTarget("198.51.100.5:45999", listOf(subnet("192.0.2.30"))))
    }

    @Test fun hintWithoutAProvableSubnetIsRefused() {
        assertNull(LanDiscoveryPolicy.hintTarget("192.0.2.5:45999", emptyList()))
        assertNull(LanDiscoveryPolicy.hintTarget("192.0.2.5:45999", listOf(subnet("2001:db8::1"))))
    }

    @Test fun malformedHintsAreRefused() {
        val networks = listOf(subnet("192.0.2.30"))
        assertNull(LanDiscoveryPolicy.hintTarget(null, networks))
        assertNull(LanDiscoveryPolicy.hintTarget("", networks))
        assertNull(LanDiscoveryPolicy.hintTarget("192.0.2.5", networks))
        assertNull(LanDiscoveryPolicy.hintTarget("192.0.2.5:", networks))
        assertNull(LanDiscoveryPolicy.hintTarget("192.0.2.5:45999:1", networks))
        assertNull(LanDiscoveryPolicy.hintTarget("192.0.2.300:45999", networks))
        assertNull(LanDiscoveryPolicy.hintTarget("desktop.local:45999", networks))
    }

    @Test fun hintPortMustBeDialable() {
        val networks = listOf(subnet("192.0.2.30"))
        assertNull(LanDiscoveryPolicy.hintTarget("192.0.2.5:0", networks))
        assertNull(LanDiscoveryPolicy.hintTarget("192.0.2.5:65536", networks))
        assertEquals(65535, LanDiscoveryPolicy.hintTarget("192.0.2.5:65535", networks)?.port)
    }

    @Test fun ipv6AndSyntheticHintsAreRefused() {
        assertNull(LanDiscoveryPolicy.hintTarget("[fd00::1]:45999", listOf(subnet("192.0.2.30"))))
        assertNull(LanDiscoveryPolicy.hintTarget("fd00::1:45999", listOf(subnet("192.0.2.30"))))
        assertNull(LanDiscoveryPolicy.hintTarget("198.18.0.1:45999", listOf(subnet("198.18.0.30"))))
    }

    @Test
    fun softApInterfaceFilterAcceptsHotspotAndRejectsCellularOrVpn() {
        assertFalse(LanDiscoveryPolicy.isNonLanInterfaceName("wlan2"))
        assertFalse(LanDiscoveryPolicy.isNonLanInterfaceName("ap0"))
        assertFalse(LanDiscoveryPolicy.isNonLanInterfaceName("swlan0"))
        assertFalse(LanDiscoveryPolicy.isNonLanInterfaceName("rndis0"))
        assertTrue(LanDiscoveryPolicy.isNonLanInterfaceName("rmnet_data5"))
        assertTrue(LanDiscoveryPolicy.isNonLanInterfaceName("tun0"))
        assertTrue(LanDiscoveryPolicy.isNonLanInterfaceName("tailscale0"))
        assertTrue(LanDiscoveryPolicy.isNonLanInterfaceName("vgate0"))
        assertTrue(LanDiscoveryPolicy.isNonLanInterfaceName("wg0"))
        val hotspot = listOf(subnet("192.168.43.1", 24))
        val target = LanDiscoveryPolicy.hintTarget("192.168.43.100:41112", hotspot)
        assertEquals(ip("192.168.43.100"), target?.address)
        assertEquals(41112, target?.port)
    }

    @Test
    fun commaSeparatedMultiAdapterHintsPickMatchingSubnet() {
        val usbTether = listOf(subnet("10.86.68.110", 24))
        val target =
            LanDiscoveryPolicy.hintTarget(
                "192.168.56.1:41112, 10.86.68.97:41112, 172.24.0.1:41112",
                usbTether,
            )
        assertEquals(ip("10.86.68.97"), target?.address)
        assertEquals(41112, target?.port)
    }

    @Test
    fun routedTetherTargetAcceptsUsbRndisSubnetWhenNetlinkIsBlocked() {
        val nonLan = setOf(ip("10.98.47.215"), ip("198.51.100.1"))
        val target =
            LanDiscoveryPolicy.routedTetherTarget(
                "192.168.56.1:41112,10.86.68.97:41112",
                nonLan,
            ) { dest, _ ->
                if (dest == ip("10.86.68.97")) ip("10.86.68.110") as java.net.Inet4Address
                else ip("10.98.47.215") as java.net.Inet4Address
            }
        assertEquals(ip("10.86.68.97"), target?.address)
        assertEquals(41112, target?.port)
    }

    @Test
    fun routedTetherTargetRejectsCellularAndOffSubnetRoutes() {
        val nonLan = setOf(ip("10.98.47.215"), ip("198.51.100.1"))
        assertNull(
            LanDiscoveryPolicy.routedTetherTarget("10.98.47.200:41112", nonLan) { _, _ ->
                ip("10.98.47.215") as java.net.Inet4Address
            },
        )
        assertNull(
            LanDiscoveryPolicy.routedTetherTarget("192.168.1.7:41112", nonLan) { _, _ ->
                ip("10.86.68.110") as java.net.Inet4Address
            },
        )
    }

    @Test
    fun crossSubnetLanAndTailscaleFallbackAndRouteLabels() {
        val wifi = listOf(LanDiscoveryPolicy.Subnet(ip("10.0.1.10"), 24))
        val hint = "10.0.2.20:41112,100.64.10.2:41112"
        val cross = LanDiscoveryPolicy.crossSubnetLanTarget(hint, wifi)
        assertEquals(ip("10.0.2.20"), cross?.address)
        assertEquals("LAN", LanDiscoveryPolicy.routeLabel(cross!!))
        val ts = LanDiscoveryPolicy.tailscaleTarget(
            hint,
            routeLocalAddress = { _, _ -> ip("100.64.10.1") as java.net.Inet4Address },
            localTailscaleAddresses = { emptyList() },
        )
        assertEquals(ip("100.64.10.2"), ts?.address)
        assertEquals("Tailscale", LanDiscoveryPolicy.routeLabel(ts!!))
        val fallback = LanDiscoveryPolicy.tailscaleTarget(
            hint,
            routeLocalAddress = { _, _ -> null },
            localTailscaleAddresses = { listOf(ip("100.64.10.1") as java.net.Inet4Address) },
        )
        assertEquals(ip("100.64.10.2"), fallback?.address)
    }

    @Test
    fun filterHintDropsFailedDirectTargetAndKeepsAlternates() {
        val failed = java.net.InetSocketAddress(ip("192.168.31.64"), 41112)
        val hint = "192.168.31.64:41112,192.168.31.105:41112,100.105.40.13:41112"
        assertEquals(
            "192.168.31.105:41112,100.105.40.13:41112",
            LanDiscoveryPolicy.filterHint(hint, setOf(failed)),
        )
        assertNull(LanDiscoveryPolicy.filterHint("192.168.31.64:41112", setOf(failed)))
    }
}
