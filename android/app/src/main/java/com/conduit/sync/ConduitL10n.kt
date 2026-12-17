package com.conduit.sync

import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import java.util.Locale

enum class ConduitLang {
    En,
    Zh,
}

internal val LocalConduitLang = staticCompositionLocalOf { ConduitLang.En }

internal fun resolveConduitLang(pref: String, locale: Locale = Locale.getDefault()): ConduitLang =
    when (pref.trim().lowercase(Locale.ROOT)) {
        "zh", "zh-cn", "zh_cn" -> ConduitLang.Zh
        "en", "en-us", "en_us" -> ConduitLang.En
        else -> if (locale.language.equals("zh", ignoreCase = true)) ConduitLang.Zh else ConduitLang.En
    }

@Composable
internal fun tr(en: String): String = tr(LocalConduitLang.current, en)

internal fun tr(lang: ConduitLang, en: String): String {
    if (lang == ConduitLang.En || en.isEmpty()) return en
    EXACT_ZH[en]?.let { return it }
    return dynamicZh(en) ?: en
}

private val EXACT_ZH: Map<String, String> = mapOf(
    // Navigation & tabs
    "Home" to "首页",
    "Transfers" to "传输",
    "Notifications" to "通知",
    "Activity" to "动态",
    "Settings" to "设置",
    "Clipboard" to "剪贴板",
    "Devices" to "设备",

    // Common actions
    "Cancel" to "取消",
    "Close" to "关闭",
    "Save" to "保存",
    "Apply" to "应用",
    "Done" to "完成",
    "OK" to "确定",
    "Reset" to "重置",
    "Clear" to "清空",
    "Copy" to "复制",
    "Open" to "打开",
    "Share" to "分享",
    "Send" to "发送",
    "Send file" to "发送文件",
    "Send files" to "发送文件",
    "Send photo" to "发送图片",
    "Send text" to "发送文本",
    "Disconnect" to "断开连接",
    "Reconnect" to "重新连接",
    "Connect" to "连接",
    "Pause" to "暂停",
    "Resume" to "继续",
    "Retry" to "重试",
    "Forget" to "移除",
    "Remove" to "移除",
    "Add" to "添加",
    "Enable" to "开启",
    "Disable" to "关闭",
    "Pair PC" to "配对电脑",
    "Pair a PC" to "配对电脑",
    "Pair another PC" to "配对更多电脑",
    "Pair another phone" to "配对另一台手机",
    "Pair phone directly" to "直接配对手机",
    "Scan this QR code or enter the six-digit code on the other phone. Direct phone sync works over LAN, Tailscale, or Relay without a PC." to "在另一台手机上扫描此二维码或输入 6 位配对码。手机间可通过局域网、Tailscale 或中继直连同步，无需电脑在线。",
    "Scan QR" to "扫码配对",
    "Scan QR code" to "扫描二维码",
    "Enter code" to "输入配对码",
    "Remote control" to "远程控制",

    // Status & routes
    "Connected" to "已连接",
    "Online" to "在线",
    "Offline" to "离线",
    "Connecting" to "正在连接",
    "Connecting…" to "正在连接…",
    "Paused" to "已暂停",
    "Disconnected" to "已断开",
    "Desktop relay offline" to "电脑中转离线",
    "LAN" to "局域网",
    "Relay" to "中继",
    "USB" to "USB",
    "Direct" to "直连",
    "Computer" to "电脑",
    "Phone" to "手机",
    "Paired PCs" to "已配对电脑",
    "Paired devices" to "已配对设备",
    "Other phones" to "其他手机",
    "Paired via this PC" to "经由此电脑中转",
    "No paired devices yet" to "尚未配对设备",
    "Open Conduit to pair a PC first." to "请先打开 Conduit 配对一台电脑。",

    // Share sheet
    "Send with Conduit" to "通过 Conduit 发送",
    "Send via Conduit" to "通过 Conduit 发送",
    "Choose a device to send this content to" to "选择要接收此内容的设备",
    "Nothing to share" to "没有可分享的内容",
    "Nothing in that share for Conduit" to "没有可供 Conduit 发送的内容",
    "Cannot read what was shared" to "无法读取分享的内容",
    "Can't read what was shared" to "无法读取分享的内容",
    "Pair a desktop in Conduit first" to "请先在 Conduit 中配对电脑",
    "This computer is no longer trusted; select a paired target" to "此电脑已不再受信任，请选择已配对设备",
    "Shared text" to "分享文本",
    "Shared item" to "分享内容",
    "Shared link" to "分享链接",
    "1 file" to "1 个文件",
    "1 item" to "1 项内容",
    "Sending…" to "正在发送…",

    // Settings - Appearance
    "Appearance" to "外观",
    "Theme" to "主题",
    "Follow system" to "跟随系统",
    "Light" to "浅色",
    "Dark" to "深色",
    "Language" to "语言",
    "English" to "English",
    "简体中文" to "简体中文",
    "Wallpaper accent" to "壁纸取色",
    "Match your phone's Material You wallpaper colors" to "跟随手机壁纸的 Material You 动态主题色",
    "Wallpaper colors" to "壁纸取色",
    "Dynamic Material You accent from your wallpaper" to "从当前壁纸自动提取 Material You 动态主题色",
    "Liquid glass" to "液态玻璃",
    "Frosted dock and sheet surfaces" to "毛玻璃底部导航栏与弹窗材质",
    "Rename device" to "重命名设备",
    "Display name" to "显示名称",

    // Settings - Sync & privacy
    "Sync & privacy" to "同步与隐私",
    "Clipboard history" to "剪贴板历史",
    "No saved items" to "暂无记录",
    "Clipboard sync mode" to "剪贴板同步模式",
    "Auto" to "自动",
    "Enhanced" to "增强权限",
    "Accessibility" to "无障碍服务",
    "LSPosed" to "LSPosed",
    "Relay servers" to "中继服务器",
    "Synced automatically from PC · Tap to configure" to "自动从电脑同步 · 点击配置",
    "Hide notification content" to "隐藏通知内容",
    "Show app names only on Windows" to "在 Windows 端仅显示应用名称",
    "Muted notification apps" to "已屏蔽的通知应用",
    "Connection Doctor" to "连接诊断",
    "Run diagnostics" to "运行诊断",
    "System & permissions" to "系统与权限",
    "Permissions" to "权限",
    "Add-ons" to "扩展功能",
    "About" to "关于",
    "About Conduit" to "关于 Conduit",
    "Version" to "版本",
    "Device name" to "设备名称",
    "Background sync" to "后台同步",
    "Notification access" to "通知访问权限",
    "Battery optimization" to "电池优化",
    "Granted" to "已授权",
    "Not granted" to "未授权",
    "Unrestricted" to "无限制",
    "Optimized" to "受系统优化",
    "Add server" to "添加服务器",
    "Reset to defaults" to "恢复默认",
    "Save servers" to "保存服务器",
    "Active" to "已激活",
    "Inactive" to "未激活",
    "No transfers yet" to "暂无传输记录",
    "No notifications yet" to "暂无通知记录",
    "Completed" to "已完成",
    "Failed" to "失败",
    "Cancelled" to "已取消",
    "Queued" to "排队中",
    "In progress" to "传输中",
    "Sent" to "已发送",
    "Received" to "已接收",
    "Clear history" to "清空历史",
    "File transfer progress" to "文件传输进度",
    "Transfer completed" to "传输完成提醒",
    "Cannot read selected file" to "无法读取所选文件",
)

private fun dynamicZh(s: String): String? {
    if (s.startsWith("Computer · ")) {
        return "电脑 · " + translateRouteFragment(s.removePrefix("Computer · "))
    }
    if (s.startsWith("Phone · via ")) {
        val rest = s.removePrefix("Phone · via ")
        return "手机 · 经由 " + rest.replace(" · Offline", " · 离线")
    }
    if (s.startsWith("Phone · ")) {
        return "手机 · " + translateRouteFragment(s.removePrefix("Phone · "))
    }
    if (s.startsWith("Online · ")) {
        return "在线 · " + translateRouteFragment(s.removePrefix("Online · "))
    }
    if (s.startsWith("Connected · ")) {
        return "已连接 · " + translateRouteFragment(s.removePrefix("Connected · "))
    }
    if (s.startsWith("Sending to ")) {
        val target = s.removePrefix("Sending to ")
        return if (target.contains(" via ")) {
            val parts = target.split(" via ", limit = 2)
            "正在发送到 " + parts[0] + "（经由 " + parts[1] + "）"
        } else {
            "正在发送到 " + target
        }
    }
    if (s.startsWith("Sent to ")) {
        val target = s.removePrefix("Sent to ")
        return "已发送到 " + target
    }
    if (s.startsWith("Sent ") && s.contains(" to ")) {
        val body = s.removePrefix("Sent ")
        val idx = body.lastIndexOf(" to ")
        if (idx > 0) {
            val what = body.substring(0, idx)
            val target = body.substring(idx + 4)
            val whatZh =
                when {
                    what == "file" -> "文件"
                    what == "files" -> "文件"
                    what == "text" -> "文本"
                    what == "link" -> "链接"
                    what.endsWith(" files") -> what.removeSuffix(" files") + " 个文件"
                    else -> what
                }
            return "已发送" + whatZh + "到 " + target
        }
    }
    if (s.startsWith("Sending ") && s.contains(" to ")) {
        val body = s.removePrefix("Sending ")
        val idx = body.lastIndexOf(" to ")
        if (idx > 0) {
            val what = body.substring(0, idx)
            val target = body.substring(idx + 4)
            val whatZh =
                when {
                    what == "file" -> "文件"
                    what == "files" -> "文件"
                    what == "text" -> "文本"
                    what == "link" -> "链接"
                    what.endsWith(" files") -> what.removeSuffix(" files") + " 个文件"
                    else -> what
                }
            return "正在发送" + whatZh + "到 " + target
        }
    }
    if (s.startsWith("Queued ") && s.contains(" for ")) {
        val body = s.removePrefix("Queued ")
        val idx = body.lastIndexOf(" for ")
        if (idx > 0) {
            val what = body.substring(0, idx)
            val target = body.substring(idx + 5)
            val whatZh =
                when {
                    what == "file" -> "文件"
                    what == "text" -> "文本"
                    what == "link" -> "链接"
                    what.endsWith(" files") -> what.removeSuffix(" files") + " 个文件"
                    else -> what
                }
            return "已加入离线队列（" + whatZh + " → " + target + "）"
        }
    }
    if (s.startsWith("First ") && s.contains(" of ") && s.endsWith(" files")) {
        val inner = s.removePrefix("First ").removeSuffix(" files")
        val parts = inner.split(" of ", limit = 2)
        if (parts.size == 2) return "共 " + parts[1] + " 个文件（发送前 " + parts[0] + " 个）"
    }
    if (s.startsWith("1 file · ")) {
        return "1 个文件 · " + s.removePrefix("1 file · ")
    }
    if (s.endsWith(" files")) {
        val n = s.removeSuffix(" files")
        if (n.all { it.isDigit() }) return n + " 个文件"
    }
    if (s.endsWith(" items")) {
        val n = s.removeSuffix(" items")
        if (n.all { it.isDigit() }) return n + " 项内容"
    }
    if (s.endsWith(" saved items")) {
        val n = s.removeSuffix(" saved items")
        if (n.all { it.isDigit() }) return "已保存 " + n + " 条记录"
    }
    if (s.contains(" server(s) · ")) {
        val parts = s.split(" server(s) · ", limit = 2)
        if (parts.size == 2) return parts[0] + " 个中继节点 · " + parts[1]
    }
    if (s.endsWith(" · LSPosed hook active")) {
        val pref = tr(ConduitLang.Zh, s.removeSuffix(" · LSPosed hook active"))
        return pref + " · LSPosed 钩子已生效"
    }
    if (s.endsWith(" · Enhanced access active")) {
        val pref = tr(ConduitLang.Zh, s.removeSuffix(" · Enhanced access active"))
        return pref + " · 增强权限已生效"
    }
    if (s.endsWith(" · Accessibility active")) {
        val pref = tr(ConduitLang.Zh, s.removeSuffix(" · Accessibility active"))
        return pref + " · 无障碍服务已生效"
    }
    if (s.endsWith(" · Not active yet — tap to configure")) {
        val pref = tr(ConduitLang.Zh, s.removeSuffix(" · Not active yet — tap to configure"))
        return pref + " · 尚未启用 — 点击配置"
    }
    if (s.startsWith("Could not send")) {
        return s.replaceFirst("Could not send", "无法发送")
    }
    return null
}

private fun translateRouteFragment(fragment: String): String =
    when (fragment) {
        "Online" -> "在线"
        "Offline" -> "离线"
        "LAN" -> "局域网"
        "Relay" -> "中继"
        "USB" -> "USB"
        "Direct" -> "直连"
        "Connecting" -> "正在连接"
        "Paused" -> "已暂停"
        else -> fragment
    }
