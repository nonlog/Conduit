package com.conduit.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ShareUrlTest {
    @Test fun accepts_bounded_http_and_https_pages() {
        assertEquals("https://rmpc.mierak.dev/", sharedWebUrl("  https://rmpc.mierak.dev/  "))
        assertEquals("http://example.com/a?b=1", sharedWebUrl("http://example.com/a?b=1"))
    }

    @Test fun ordinary_text_and_unsafe_schemes_stay_clipboard_text() {
        assertNull(sharedWebUrl("hello from Chrome"))
        assertNull(sharedWebUrl("file:///C:/secret.txt"))
        assertNull(sharedWebUrl("javascript:alert(1)"))
        assertNull(sharedWebUrl("https://example.com/\nnext"))
    }
    @Test fun chrome_page_share_prefers_url_over_auxiliary_preview_uri() {
        assertEquals(
            "https://example.com/article",
            sharedPageUrl(
                text = "https://example.com/article",
                title = "Example article",
                mimeType = "image/png",
                hasUris = true,
            ),
        )
        assertEquals(
            "https://example.com/article",
            sharedPageUrl(
                text = "https://example.com/article",
                title = null,
                mimeType = "text/plain",
                hasUris = true,
            ),
        )
    }

    @Test fun real_file_share_keeps_uri_precedence_without_page_signal() {
        assertNull(
            sharedPageUrl(
                text = "https://example.com/caption",
                title = null,
                mimeType = "image/jpeg",
                hasUris = true,
            ),
        )
    }

    @Test fun build_share_destinations_orders_primary_desktop_extra_connected_desktops_and_relay_phones() {
        val devices = listOf(
            ConnectedDevice("pc-1", "Log", LinkState.Connected, "LAN · 192.168.1.2:41300"),
            ConnectedDevice("pc-2", "Work", LinkState.Connected, "Tailscale"),
            ConnectedDevice("pc-3", "OfflinePC", LinkState.Idle, ""),
        )
        val phones = listOf(
            RelayPhone(id = "phone-2", name = "Marble", viaDesktopId = "pc-1", viaDesktopName = "Log"),
        )
        val list = buildShareDestinations(
            primaryDesktopId = "pc-1",
            primaryDesktopName = "Log",
            primaryConnected = true,
            devices = devices,
            relayPhones = phones,
        )
        assertEquals(3, list.size)
        assertEquals("Log", list[0].name)
        assertEquals(false, list[0].isPhone)
        assertEquals("Computer · LAN · 192.168.1.2", list[0].detail)
        assertEquals("Work", list[1].name)
        assertEquals(false, list[1].isPhone)
        assertEquals("Computer · Tailscale", list[1].detail)
        assertEquals("Marble", list[2].name)
        assertEquals(true, list[2].isPhone)
        assertEquals("phone-2", list[2].relayTargetPeerId)
        assertEquals("Phone · via Log", list[2].detail)
    }

    @Test fun share_payload_summary_formats_single_multi_and_capped_batches() {
        assertEquals("song.flac · 40.4 MB", sharePayloadSummary(1, 1, "song.flac", 42_362_470L))
        assertEquals("1 file", sharePayloadSummary(1, 1, null, null))
        assertEquals("3 files", sharePayloadSummary(3, 3, null, null))
        assertEquals("First 16 of 20 files", sharePayloadSummary(20, 16, null, null))
    }

    @Test fun build_share_destinations_prefers_direct_phone_peers_and_deduplicates_relay_phones() {
        val devices = listOf(
            ConnectedDevice("phone-2", "Marble", LinkState.Connected, "LAN · 192.168.1.9:41114", isPhone = true),
            ConnectedDevice("phone-3", "OfflinePhone", LinkState.Idle, "", isPhone = true),
        )
        val relay = listOf(
            RelayPhone(id = "phone-2", name = "Marble", viaDesktopId = "pc-1", viaDesktopName = "Log"),
            RelayPhone(id = "phone-4", name = "Pixel", viaDesktopId = "pc-1", viaDesktopName = "Log"),
        )
        val list = buildShareDestinations(
            primaryDesktopId = "",
            primaryDesktopName = "",
            primaryConnected = false,
            devices = devices,
            relayPhones = relay,
        )
        assertEquals(2, list.size)
        assertEquals("Marble", list[0].name)
        assertEquals(true, list[0].isPhone)
        assertNull(list[0].relayTargetPeerId)
        assertEquals("Phone · LAN · 192.168.1.9", list[0].detail)
        assertEquals("Pixel", list[1].name)
        assertEquals("phone-4", list[1].relayTargetPeerId)
        assertEquals("Phone · via Log", list[1].detail)
    }
}
