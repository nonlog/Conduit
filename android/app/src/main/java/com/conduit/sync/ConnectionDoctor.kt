package com.conduit.sync

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import java.net.InetSocketAddress
import java.net.Socket

enum class DoctorSeverity {
    Ok,
    Warn,
    Fail,
}

data class DoctorCheck(
    val id: String,
    val severity: DoctorSeverity,
    val title: String,
    val detail: String,
    val hint: String = "",
)

/** Strictly on-demand Connection Doctor. Zero background timers or periodic probes. */
object ConnectionDoctor {
    const val USB_ADB_PORT = 41112

    fun probeLoopbackPort(port: Int = USB_ADB_PORT, timeoutMs: Int = 350): Boolean =
        runCatching {
            Socket().use { sock ->
                sock.connect(InetSocketAddress("127.0.0.1", port), timeoutMs)
                true
            }
        }.getOrDefault(false)

    internal fun evaluate(
        linkState: LinkState,
        linkPath: String?,
        paired: Boolean,
        hasWifi: Boolean,
        hasCellular: Boolean,
        hasVpn: Boolean,
        hasValidatedInternet: Boolean,
        usbLoopbackReachable: Boolean,
        batteryOptimizationIgnored: Boolean,
        notificationAccessGranted: Boolean,
        clipboardMode: ClipboardSyncMode,
    ): List<DoctorCheck> {
        val out = mutableListOf<DoctorCheck>()
        out += when {
            !paired -> DoctorCheck("link", DoctorSeverity.Warn, "Desktop link", "No desktop paired yet", "Open Devices in Settings to pair with your Windows PC")
            linkState == LinkState.Connected -> DoctorCheck("link", DoctorSeverity.Ok, "Desktop link", "Connected via " + (linkPath ?: "LAN"))
            linkState == LinkState.Paused -> DoctorCheck("link", DoctorSeverity.Warn, "Desktop link", "Link is paused", "Resume the link on Home to reconnect")
            else -> DoctorCheck("link", DoctorSeverity.Warn, "Desktop link", "Not connected (" + linkState.name + ")", "Make sure Conduit is open on your Windows PC, or connect via a USB cable")
        }
        out += when {
            hasVpn -> DoctorCheck("network", DoctorSeverity.Warn, "Network & VPN", "VPN active" + if (hasWifi) " over Wi-Fi" else if (hasCellular) " over Cellular" else "", "Turn on LAN bypass in your VPN app if local Wi-Fi discovery is blocked")
            hasWifi -> DoctorCheck("network", DoctorSeverity.Ok, "Network & VPN", if (hasValidatedInternet) "Wi-Fi connected with internet" else "Wi-Fi connected (local network)")
            hasCellular -> DoctorCheck("network", DoctorSeverity.Ok, "Network & VPN", "Mobile data active · Encrypted cloud relay ready")
            else -> DoctorCheck("network", if (usbLoopbackReachable) DoctorSeverity.Ok else DoctorSeverity.Fail, "Network & VPN", "No Wi-Fi or mobile data", "Connect to Wi-Fi, mobile data, or a USB cable")
        }
        out += if (usbLoopbackReachable) {
            DoctorCheck("usb", DoctorSeverity.Ok, "USB cable link", "Direct USB cable link is ready", "Tap USB cable connection below to sync directly")
        } else {
            DoctorCheck("usb", DoctorSeverity.Ok, "USB cable link", "Not connected over USB", "Optional: plug in a USB cable and click Set up USB link in Conduit on your PC")
        }
        out += if (batteryOptimizationIgnored) {
            DoctorCheck("battery", DoctorSeverity.Ok, "Battery optimization", "Unrestricted · Stays connected when screen is off")
        } else {
            DoctorCheck("battery", DoctorSeverity.Warn, "Battery optimization", "Restricted in background", "Allow unrestricted battery so notifications arrive reliably")
        }
        out += if (notificationAccessGranted) {
            DoctorCheck("notifications", DoctorSeverity.Ok, "Notification access", "Granted")
        } else {
            DoctorCheck("notifications", DoctorSeverity.Warn, "Notification access", "Not granted", "Enable Conduit in Notification Access to forward phone alerts")
        }
        out +=
            when (clipboardMode) {
                ClipboardSyncMode.Unavailable ->
                    DoctorCheck(
                        "clipboard",
                        DoctorSeverity.Warn,
                        "Clipboard sync",
                        clipboardMode.label,
                        "Unlock Enhanced access in Settings or enable Conduit in Accessibility",
                    )

                else ->
                    DoctorCheck(
                        "clipboard",
                        DoctorSeverity.Ok,
                        "Clipboard sync",
                        clipboardMode.label,
                    )
            }
        return out
    }

    internal fun runAsync(
        context: Context,
        linkState: LinkState,
        linkPath: String?,
        paired: Boolean,
        batteryOptimizationIgnored: Boolean,
        notificationAccessGranted: Boolean,
        clipboardMode: ClipboardSyncMode,
        onComplete: (List<DoctorCheck>) -> Unit,
    ) {
        val appCtx = context.applicationContext
        val main = Handler(Looper.getMainLooper())
        Thread({
            val cm = appCtx.getSystemService(ConnectivityManager::class.java)
            val activeCaps = cm?.getNetworkCapabilities(cm.activeNetwork)
            val allCaps = cm?.allNetworks?.mapNotNull { cm.getNetworkCapabilities(it) }.orEmpty()
            val hasWifi = activeCaps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true || allCaps.any { it.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) }
            val hasCellular = activeCaps?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true || allCaps.any { it.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) }
            val hasVpn = activeCaps?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true || allCaps.any { it.hasTransport(NetworkCapabilities.TRANSPORT_VPN) }
            val hasValidated = activeCaps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) == true
            val usbReachable = probeLoopbackPort(USB_ADB_PORT, 350)
            val checks = evaluate(linkState, linkPath, paired, hasWifi, hasCellular, hasVpn, hasValidated, usbReachable, batteryOptimizationIgnored, notificationAccessGranted, clipboardMode)
            main.post { onComplete(checks) }
        }, "conduit-doctor").start()
    }
}
