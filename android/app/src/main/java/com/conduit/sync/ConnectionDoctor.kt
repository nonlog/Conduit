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
            else -> DoctorCheck("link", DoctorSeverity.Warn, "Desktop link", "Not connected (" + linkState.name + ")", "Confirm conduit-daemon is running on Windows, or use USB ADB tunnel")
        }
        out += when {
            hasVpn -> DoctorCheck("network", DoctorSeverity.Warn, "Network & VPN", "VPN active" + if (hasWifi) " over Wi-Fi" else if (hasCellular) " over Cellular" else "", "Enable LAN bypass in your VPN app if LAN discovery falls back to Relay")
            hasWifi -> DoctorCheck("network", DoctorSeverity.Ok, "Network & VPN", if (hasValidatedInternet) "Wi-Fi connected with internet" else "Wi-Fi connected (LAN only)")
            hasCellular -> DoctorCheck("network", DoctorSeverity.Ok, "Network & VPN", "Cellular active (uses WAN Relay / iroh)")
            else -> DoctorCheck("network", if (usbLoopbackReachable) DoctorSeverity.Ok else DoctorSeverity.Fail, "Network & VPN", "No Wi-Fi or cellular transport", "Connect to Wi-Fi/cellular or use the offline USB ADB tunnel")
        }
        out += if (usbLoopbackReachable) {
            DoctorCheck("usb", DoctorSeverity.Ok, "USB ADB tunnel", "127.0.0.1:" + USB_ADB_PORT + " is reachable over USB", "Tap Connect via USB tunnel for zero-radio direct transfer")
        } else {
            DoctorCheck("usb", DoctorSeverity.Ok, "USB ADB tunnel", "No active USB reverse tunnel detected", "Optional: run conduit-daemon usb setup (adb reverse tcp:41112 tcp:41112) on PC")
        }
        out += if (batteryOptimizationIgnored) {
            DoctorCheck("battery", DoctorSeverity.Ok, "Battery optimization", "Ignored — screen-off delivery allowed")
        } else {
            DoctorCheck("battery", DoctorSeverity.Warn, "Battery optimization", "Restricted by Android Doze", "Allow unrestricted background battery for reliable notifications")
        }
        out += if (notificationAccessGranted) {
            DoctorCheck("notifications", DoctorSeverity.Ok, "Notification access", "Granted")
        } else {
            DoctorCheck("notifications", DoctorSeverity.Warn, "Notification access", "Not granted", "Enable Conduit in Android Notification Access to mirror notifications")
        }
        out +=
            when (clipboardMode) {
                ClipboardSyncMode.Unavailable ->
                    DoctorCheck(
                        "clipboard",
                        DoctorSeverity.Warn,
                        "Clipboard sync",
                        clipboardMode.label,
                        "Run `conduit-daemon elevated grant` over ADB or enable Conduit in Accessibility",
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
