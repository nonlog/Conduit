//! Lightweight English / Simplified Chinese localization for Conduit desktop (Win32 + Direct2D).
//!
//! Follows Windows UI language by default (`system`) and supports instant switching
//! without restarting the daemon or window.

use std::borrow::Cow;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Zh,
}

thread_local! {
    static ACTIVE_LANG: Cell<Lang> = const { Cell::new(Lang::En) };
}

pub fn set_active_lang(lang: Lang) {
    ACTIVE_LANG.with(|slot| slot.set(lang));
}

pub fn active_lang() -> Lang {
    ACTIVE_LANG.with(Cell::get)
}

#[cfg(windows)]
pub fn detect_system_lang() -> Lang {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    // Primary language ID 0x04 is LANG_CHINESE.
    if (lang_id & 0x03ff) == 0x04 {
        Lang::Zh
    } else {
        Lang::En
    }
}

#[cfg(not(windows))]
pub fn detect_system_lang() -> Lang {
    if let Ok(lang) = std::env::var("LANG")
        && lang.to_ascii_lowercase().starts_with("zh")
    {
        return Lang::Zh;
    }
    Lang::En
}

pub fn resolve_lang(pref: &str) -> Lang {
    match pref.trim() {
        "zh" | "zh-CN" | "zh_CN" => Lang::Zh,
        "en" | "en-US" | "en_US" => Lang::En,
        _ => detect_system_lang(),
    }
}

pub fn translate_active(s: &str) -> Cow<'_, str> {
    translate(active_lang(), s)
}

pub fn translate(lang: Lang, s: &str) -> Cow<'_, str> {
    if lang == Lang::En || s.is_empty() {
        return Cow::Borrowed(s);
    }
    if let Some(exact) = exact_zh(s) {
        return Cow::Borrowed(exact);
    }
    if let Some(dynamic) = dynamic_zh(s) {
        return Cow::Owned(dynamic);
    }
    Cow::Borrowed(s)
}

fn exact_zh(s: &str) -> Option<&'static str> {
    Some(match s {
        // Navigation & pages
        "Overview" => "概览",
        "Transfers" => "传输",
        "Notifications" => "通知",
        "Shared links" => "网页链接",
        "Clipboard" => "剪贴板",
        "Extensions" => "扩展",
        "Pairing" => "配对",
        "Settings" => "设置",
        "About" => "关于",

        // Connection states & route labels
        "Connected" => "已连接",
        "Linked" => "已连接",
        "Connecting" => "连接中",
        "Connecting…" => "连接中…",
        "Paused" => "已暂停",
        "Disconnected" => "未连接",
        "Not connected" => "未连接",
        "Not paired" => "未配对",
        "Offline" => "离线",
        "Online" => "在线",
        "Online via phone" => "经手机在线",
        "Relay" => "中继",
        "Direct" => "直连",
        "LAN" => "局域网",
        "USB" => "USB",
        "Tailscale" => "Tailscale",
        "Waiting for phone" => "等待手机连接",
        "Ready" => "就绪",
        "Active" => "活跃",
        "Inactive" => "未启用",
        "Paired" => "已配对",
        "Trusted phone" => "已信任手机",
        "Other computers" => "其他电脑",
        "Paired devices" => "已配对设备",
        "Devices" => "设备",
        "Phone" => "手机",
        "Phones" => "手机",
        "Computer" => "电脑",
        "Computers" => "电脑",
        "Selected" => "当前目标",
        "Current target" => "当前目标",

        // Primary actions & common buttons
        "Connect" => "连接",
        "Reconnect" => "重新连接",
        "Disconnect" => "断开",
        "Pause" => "暂停",
        "Resume" => "继续",
        "Cancel" => "取消",
        "Retry" => "重试",
        "Confirm" => "确认",
        "Done" => "完成",
        "Close" => "关闭",
        "Clear" => "清空",
        "Clear all" => "全部清空",
        "Clear history" => "清空记录",
        "Delete" => "删除",
        "Remove" => "移除",
        "Forget" => "忘记设备",
        "Rename" => "重命名",
        "Copy" => "复制",
        "Open" => "打开",
        "Show in folder" => "在文件夹中显示",
        "Refresh" => "刷新",
        "Save" => "保存",
        "Save settings" => "保存设置",
        "Discard" => "放弃更改",
        "Send" => "发送",
        "Send file" => "发送文件",
        "Send files" => "发送文件",
        "Send folder" => "发送文件夹",
        "Send a link" => "发送链接",
        "Send link" => "发送链接",
        "Open downloads" => "打开下载文件夹",
        "Choose folder" => "选择文件夹",
        "Ring phone" => "响铃找手机",
        "Stop ringing" => "停止响铃",
        "Find phone" => "查找手机",
        "Mute notifications" => "关闭通知同步",
        "Sync notifications" => "开启通知同步",
        "Notifications muted" => "已关闭通知同步",
        "Notifications enabled" => "已开启通知同步",
        "Notifications off" => "通知已关闭",
        "Pair phone" => "配对手机",
        "Pair new phone" => "配对新手机",
        "Start pairing" => "开始配对",
        "Cancel pairing" => "取消配对",
        "Undo" => "撤销",
        "Reply" => "回复",
        "Dismiss" => "忽略",
        "Mark read" => "标为已读",
        "Group by app" => "按应用分组",
        "All" => "全部",
        "Completed" => "已完成",
        "Failed" => "失败",
        "Text" => "文本",
        "Images" => "图片",
        "Search" => "搜索",
        "Download file" => "下载文件",
        "Open folder" => "打开文件夹",
        "Run check" => "运行诊断",
        "Open release" => "查看版本",
        "Check updates" => "检查更新",

        // Overview & cards
        "Recent transfers" => "最近传输",
        "Recent notifications" => "最近通知",
        "Recent clipboard" => "最近剪贴板",
        "Drop files or folders anywhere to send to your phone" => {
            "拖放文件或文件夹到窗口任意位置即可发送到手机"
        }
        "No transfers yet" => "暂无传输记录",
        "No notifications yet" => "暂无通知",
        "No shared links yet" => "暂无网页链接",
        "No clipboard history yet" => "暂无剪贴板记录",
        "Share a web address with the selected device." => "向当前选中的设备发送网页地址。",
        "No matching commands or links." => "没有匹配的命令或链接。",
        "No diagnostics run yet." => "尚未运行诊断检查。",
        "Double-click name to rename" => "双击设备名称可重命名",

        // Settings - Appearance
        "Appearance" => "外观",
        "Theme" => "主题",
        "Follow Windows or pick light/dark" => "跟随系统或手动选择浅色/深色",
        "System" => "跟随系统",
        "Light" => "浅色",
        "Dark" => "深色",
        "Language" => "语言",
        "Follow Windows language or choose manually" => "跟随 Windows 系统语言或手动切换",
        "English" => "English",
        "Window material" => "窗口材质",
        "Native Windows backdrop" => "Windows 原生背景模糊",
        "Solid fallback when transparency is unavailable" => "透明度不可用时回退为纯色背景",
        "Acrylic" => "亚克力",
        "Mica" => "云母",
        "Solid" => "纯色",
        "Background transparency" => "背景透明度",
        "Adjust backdrop opacity" => "调整背景不透明度",

        // Settings - Connection & Network
        "Connection & network" => "连接与网络",
        "Relay servers" => "中继服务器",
        "Auto" => "自动",
        "Custom" => "自定义",
        "Off" => "关闭",
        "Self-hosted relays sync automatically to paired Android phones" => {
            "自建中继会自动同步到已配对的 Android 手机"
        }
        "Custom relays (host:port)" => "自定义中继（host:port）",
        "Separate multiple servers with commas or semicolons, e.g. relay.example.com:41113" => {
            "多个服务器用逗号或分号分隔，例如 relay.example.com:41113"
        }
        "Relay parking disabled (LAN / Tailscale / iroh only)" => {
            "已关闭自建 TCP 中继（仅使用局域网 / Tailscale / iroh）"
        }
        "Proxy route" => "代理路由",
        "LAN on the same network; off-LAN uses Tailscale or relay" => {
            "同网络优先局域网直连；跨网络自动使用 Tailscale 或中继"
        }
        "No proxy" => "直连",
        "System proxy" => "系统代理",
        "SOCKS5" => "SOCKS5",
        "SOCKS5 URL" => "SOCKS5 地址",

        // Settings - Files & background
        "Files & background" => "文件与后台",
        "Receive folder" => "接收文件夹",
        "System tray icon" => "系统托盘图标",
        "Keep Conduit available in the background" => "保持 Conduit 在后台常驻运行",
        "Clipboard file bridge (Ctrl+C)" => "剪贴板文件桥接（Ctrl+C）",
        "Send copied Explorer files automatically to your connected phone" => {
            "在资源管理器中复制文件时自动发送到已连接手机"
        }
        "LocalSend nearby sharing" => "LocalSend 局域网互传",
        "Discover and share files with nearby LocalSend devices on local Wi-Fi" => {
            "在本地 Wi-Fi 下发现附近的 LocalSend 设备并互传文件"
        }
        "Ready on local Wi-Fi — no nearby LocalSend devices found yet" => {
            "本地 Wi-Fi 已就绪，暂未发现附近的 LocalSend 设备"
        }
        "Start with Windows" => "随 Windows 开机自启",
        "Explorer Send to phone" => "资源管理器右键发送",
        "Add Conduit to the Windows context menu" => "将 Conduit 添加到 Windows 右键菜单",
        "Auto-copy verification codes" => "自动复制验证码",
        "Keep desktop history" => "保留桌面历史记录",
        "You have unsaved changes" => "有未保存的更改",
        "All changes saved" => "所有更改已保存",

        // Pairing
        "Or enter this code" => "或输入此配对码",
        "Valid for two minutes" => "两分钟内有效",
        "Scan with Conduit on Android" => "在 Android 端打开 Conduit 扫码配对",

        // Extensions & Companion Studio
        "Companion studio" => "互联工作台",
        "Phone access" => "手机高级权限",
        "Built-in sync" => "内置同步能力",
        "Manage extensions" => "管理扩展",
        "Turn extensions on or off anytime" => "随时开启或关闭扩展功能",
        "Audio output" => "音频输出",
        "Native zero-window audio output" => "原生零窗口音频输出",
        "Now playing & quick controls" => "正在播放与快捷控制",
        "Camera" => "相机",
        "Input & media" => "输入与媒体",
        "Messages & calls" => "短信与通话",
        "Phone storage" => "手机存储",
        "Connection Doctor" => "连接诊断",
        "USB cable connection" => "USB 数据线连接",
        "Set up USB link" => "建立 USB 连接",
        "Disconnect USB" => "断开 USB",
        "LAN, Relay & USB" => "局域网、中继与 USB",

        // About
        "Conduit for Windows" => "Conduit Windows 版",
        "Local data" => "本地数据目录",
        "Open Conduit configuration and log files" => "打开 Conduit 配置与日志文件目录",

        // Notices & operations
        "Saving settings…" => "正在保存设置…",
        "Settings saved" => "设置已保存",
        "Copied to clipboard" => "已复制到剪贴板",
        "Copied notification text" => "已复制通知内容",
        "Copied verification code" => "已复制验证码",
        "Link copied" => "已复制链接",
        "Opening downloads" => "正在打开下载文件夹",
        "Opening file" => "正在打开文件",
        "Opening file picker" => "正在打开文件选择器",
        "Opening folder picker" => "正在打开文件夹选择器",
        "Opening GitHub" => "正在打开 GitHub",
        "Opening link" => "正在打开链接",
        "Showing in folder" => "正在文件夹中显示",
        "Queueing files" => "正在加入传输队列",
        "Sharing link…" => "正在发送链接…",
        "Pausing transfer…" => "正在暂停传输…",
        "Resuming transfer…" => "正在继续传输…",
        "Cancelling transfer…" => "正在取消传输…",
        "Clearing links" => "正在清空链接",
        "Clearing notifications" => "正在清空通知",
        "Starting pairing" => "正在开始配对",
        "Cancelling pairing" => "正在取消配对",
        "Phone paired" => "手机配对成功",
        "Forgetting device" => "正在移除设备",
        "Updating Explorer" => "正在更新右键菜单",
        "Updating startup" => "正在更新开机自启",
        "Checking phone access..." => "正在检测手机权限…",
        "Device name cannot be empty" => "设备名称不能为空",
        "Enter a folder name" => "请输入文件夹名称",
        "Enter a phone number first" => "请先输入电话号码",
        "Enter a reply message" => "请输入回复内容",
        "Enter text to type onto your phone" => "请输入要发送到手机的文字",
        "Ignored untrusted release URL" => "已忽略不受信任的发布链接",
        "Connect to this device before sending folders." => "请先连接该设备再发送文件夹。",
        "Enter a custom Relay node, or explicitly choose Disabled" => {
            "请输入自定义中继地址，或选择关闭"
        }
        "Relay endpoints must be host:port" => "中继地址格式必须为 host:port",

        // Win11 Fluent 2 desktop UI strings
        "↑↓ Navigate · Enter Run · Esc Close" => "↑↓ 选择 · Enter 执行 · Esc 关闭",
        "6-digit code" => "6 位配对码",
        "Answer" => "接听",
        "Answered call" => "已接听来电",
        "App notifications muted" => "已静音该应用通知",
        "App notifications unmuted" => "已取消静音该应用通知",
        "App theme" => "应用主题",
        "Appearance & material" => "外观与材质",
        "Audio stream started" => "已开启音频串流",
        "Audio stream stopped" => "已停止音频串流",
        "Auto-copy OTP codes" => "自动复制验证码",
        "Automatically copy incoming verification codes from phone notifications" => {
            "收到手机通知中的验证码时自动复制到剪贴板"
        }
        "Backdrop transparency" => "背景透明度",
        "Background daemon is currently offline" => "后台守护进程当前未运行",
        "Background daemon running" => "后台守护进程运行中",
        "Behavior & Windows integration" => "行为与 Windows 集成",
        "Browse" => "浏览",
        "Built with Rust, Win32, and Direct2D / DirectWrite · Fluent 2 design" => {
            "基于 Rust、Win32 与 Direct2D / DirectWrite 构建 · Fluent 2 设计规范"
        }
        "Calls & SMS from desktop" => "在电脑上处理通话与短信",
        "Capture a photo or screenshot from your phone directly into your received folder." => {
            "从手机直接拍照或截屏并保存到接收文件夹。"
        }
        "Check USB" => "检测 USB",
        "Checking for updates..." => "正在检查更新…",
        "Clear all notifications?" => "清空所有通知？",
        "Clear clipboard history?" => "清空剪贴板历史？",
        "Clear queue" => "清空队列",
        "Clear shared links?" => "清空网页链接历史？",
        "Clear transfer history?" => "清空传输记录？",
        "Clear tunnel" => "清除隧道",
        "Click Load to browse files on your paired phone." => "点击加载以浏览已配对手机上的文件。",
        "Clipboard history cleared" => "剪贴板历史已清空",
        "Clipboard history is empty" => "剪贴板历史为空",
        "Companion add-ons" => "互联扩展组件",
        "Conduit daemon" => "Conduit 后台服务",
        "Connect your phone on the same Wi-Fi or enable a relay in Settings." => {
            "请将手机连接到同一 Wi-Fi，或在设置中启用中继。"
        }
        "Connection & firewall doctor" => "连接与防火墙诊断",
        "Connection paused" => "连接已暂停",
        "Connection resumed" => "连接已恢复",
        "Reconnecting..." => "正在重新连接…",
        "Waiting for phone to reconnect..." => "正在等待手机重新连接…",
        "Still offline — retrying in background" => "仍处于离线，正在后台持续重试",
        "Still offline — open Conduit on the phone to reconnect" => {
            "仍处于离线，请在手机端打开 Conduit 或手动重连"
        }
        "Copied OTP:" => "已复制验证码：",
        "Copied text and images synced between your devices appear here." => {
            "设备间同步的文本和图片剪贴板记录将显示在这里。"
        }
        "Copy code" => "复制配对码",
        "Custom relay addresses (one per line or comma-separated)" => {
            "自定义中继地址（每行一个或用逗号分隔）"
        }
        "Data dir" => "数据目录",
        "Decline" => "挂断",
        "Declined call" => "已拒接来电",
        r"Default Downloads\Conduit" => r"默认 Downloads\Conduit",
        "Device name" => "设备名称",
        "Device renamed" => "设备已重命名",
        "Device unpaired" => "设备已取消配对",
        "Diagnostics" => "诊断",
        "Diagnostics complete" => "诊断完成",
        "Dial phone" => "拨打电话",
        "Dialing on phone..." => "正在手机上拨号…",
        "Discover and send files to nearby LocalSend devices on LAN" => {
            "在局域网内发现附近的 LocalSend 设备并互传文件"
        }
        "Dismissed items can be restored with Undo right after clearing." => {
            "清空后可立即点击撤销恢复通知。"
        }
        "Display language for Conduit desktop" => "选择 Conduit 桌面端显示语言",
        "Download" => "下载",
        "Downloading from phone..." => "正在从手机下载…",
        "Drag slider to tune glass tint" => "拖动滑块调节毛玻璃透光度",
        "Drop files to send to phone" => "松开鼠标以发送文件到手机",
        "Enable USB tunnel" => "启用 USB 隧道",
        "Enabled" => "已启用",
        "Enhanced access grant finished" => "高级权限授予已完成",
        "Explorer context menu" => "资源管理器右键菜单",
        "Filter transfers..." => "筛选传输记录…",
        "Folder created" => "文件夹已创建",
        "Follow Windows 11 system theme or pick Light / Dark" => {
            "跟随 Windows 11 系统主题或手动选择浅色 / 深色"
        }
        "Forward Conduit over USB cable for zero-latency transfers when Wi-Fi is isolated." => {
            "当 Wi-Fi 隔离时，通过 USB 数据线转发连接实现零延迟高速传输。"
        }
        "From PC" => "来自电脑",
        "From phone" => "来自手机",
        "Grant sensitive notifications and background clipboard via USB or Wireless ADB." => {
            "通过 USB 或无线 ADB 授予敏感通知与后台剪贴板权限。"
        }
        "Grant via ADB" => "通过 ADB 授权",
        "Image" => "图片",
        "Incoming call" => "来电",
        "Inspect firewall ports, LAN reachability, ADB, and daemon health" => {
            "检查防火墙端口、局域网可达性、ADB 及后台服务状态"
        }
        "Installed version" => "当前已安装版本",
        "Jump to a page, action, link, or notification..." => "跳转到页面、快捷操作、链接或通知…",
        "Keep Conduit icon in the Windows notification area" => {
            "在 Windows 任务栏托盘区保留 Conduit 图标"
        }
        "LAN only" => "仅局域网",
        "Launch on sign-in" => "开机自动启动",
        "Link sent to phone" => "链接已发送到手机",
        "Load" => "加载",
        "Local folders & diagnostics" => "本地目录与诊断",
        "LocalSend discovery" => "LocalSend 局域网发现",
        "Manual" => "手动",
        "Manual proxy URL (used when Proxy mode is Manual)" => {
            "手动代理地址（代理模式设为手动时生效）"
        }
        "Mirror copied screenshots and small files between PC and phone" => {
            "在电脑与手机间自动同步复制的截图和文件"
        }
        "Mute app" => "静音应用",
        "Native DWM Acrylic, Mica, or opaque Solid backdrop" => {
            "Windows 原生 DWM 亚克力、云母或纯色背景"
        }
        "Native Windows 11 companion for instant file transfers, notifications, clipboard sync, and phone control." => {
            "原生 Windows 11 跨设备互联伴侣，支持极速传文件、通知镜像、剪贴板同步与手机控制。"
        }
        "Nearby LocalSend devices" => "附近的 LocalSend 设备",
        "Network & relay" => "网络与中继",
        "New folder" => "新建文件夹",
        "New folder name..." => "输入新文件夹名称…",
        "No active media session" => "当前没有正在播放的媒体",
        "No active route" => "无活跃通道",
        "No matching commands" => "没有匹配的命令",
        "No notifications right now." => "当前暂无通知。",
        "No paired devices yet. Start pairing above to connect your phone." => {
            "尚未配对任何设备，请在上方开始配对以连接手机。"
        }
        "No phone linked" => "未连接手机",
        "No transfers yet. Drop files anywhere in this window or click Send file." => {
            "暂无传输记录，将文件拖入窗口或点击“发送文件”开始传输。"
        }
        "No USB ADB device detected" => "未检测到 USB ADB 设备",
        "Nothing here yet" => "此处暂无内容",
        "Notification retention (days)" => "通知保留天数",
        "Notifications cleared" => "通知已清空",
        "Notifications restored" => "通知已恢复",
        "Number of days to retain notification history locally" => "本地保留手机通知历史记录的天数",
        "Offline queue" => "离线等待队列",
        "Offline queue cleared" => "离线队列已清空",
        "Open received" => "打开接收目录",
        "Open release page" => "打开发布页面",
        "Open your received files folder, Conduit data directory, or run diagnostics." => {
            "快速打开接收文件目录、Conduit 数据目录或运行连接诊断。"
        }
        "Pair" => "配对",
        "Pair a new device" => "配对新设备",
        "paired device(s)" => "台已配对设备",
        "Pairing started" => "已开始配对",
        "Pairing stopped" => "已停止配对",
        "Paste a URL above or share a link from your phone to open it here." => {
            "在上方粘贴网址，或从手机分享链接即可在此打开。"
        }
        "Path:" => "路径：",
        "Phone number (e.g. +1 555 0100)" => "输入电话号码（例如 13800138000）",
        "Phone screenshot" => "手机截屏",
        "Phone studio" => "手机工作台",
        "Proxy mode" => "代理模式",
        "Ready on phone" => "手机端已就绪",
        "Ready to transfer files, sync clipboard, and mirror notifications." => {
            "已就绪，可随时传输文件、同步剪贴板与镜像通知。"
        }
        "Ready to transfer files, sync clipboard, and share links." => {
            "已就绪，可随时传输文件、同步剪贴板与共享链接。"
        }
        "Received" => "已接收",
        "Received files folder" => "接收文件保存目录",
        "Relay mode" => "中继模式",
        "Remote shutter & phone screenshot" => "远程快门与手机截屏",
        "Removed clipboard entry" => "已删除剪贴板记录",
        "Removed from offline queue" => "已从离线队列移除",
        "Reply sent" => "回复已发送",
        "Requested phone camera snap" => "已请求手机拍照",
        "Requested phone screenshot" => "已请求手机截屏",
        "Reset" => "重置",
        "Reveal" => "定位",
        "Reverted unsaved changes" => "已还原未保存的更改",
        "Ring" => "响铃",
        "Ringing phone..." => "正在让手机响铃…",
        "Route Windows system audio to your phone over LAN using the Conduit Audio add-on." => {
            "通过 Conduit 音频扩展在局域网内将 Windows 系统音频串流到手机。"
        }
        "Run doctor" => "运行诊断",
        "Running" => "运行中",
        "Running diagnostics..." => "正在运行连接诊断…",
        "Scan this QR code in Conduit on Android, or enter the pairing code below." => {
            "在 Android 版 Conduit 中扫描此二维码，或输入下方配对码。"
        }
        "Search clipboard history..." => "搜索剪贴板历史…",
        "Search commands..." => "搜索命令…",
        "Search notifications..." => "搜索通知…",
        "Send a link to your phone" => "发送网页链接到手机",
        "Send SMS" => "发送短信",
        "Send text" => "发送文本",
        "Sending dropped files..." => "正在发送拖放的文件…",
        "Sent" => "已发送",
        "Sent text to phone" => "文本已发送到手机",
        "Sent via LocalSend" => "已通过 LocalSend 发送",
        "Shared links cleared" => "网页链接历史已清空",
        "Show Send with Conduit when right-clicking files in File Explorer" => {
            "在资源管理器右键文件时显示“通过 Conduit 发送”"
        }
        "SMS message body..." => "输入短信正文…",
        "SMS sent" => "短信已发送",
        "Snap photo" => "远程拍照",
        "Standard" => "标准模式",
        "Standby" => "待机",
        "Start a temporary pairing session to link a phone over LAN or relay." => {
            "开启临时配对会话，通过局域网或中继连接你的手机。"
        }
        "Start audio stream" => "开启音频串流",
        "Start Conduit background daemon automatically when Windows starts" => {
            "登录 Windows 时自动启动 Conduit 后台服务"
        }
        "Stop" => "停止",
        "Stop pairing" => "停止配对",
        "Stop stream" => "停止串流",
        "Stopped ringing" => "已停止响铃",
        "Storage & history" => "存储与历史记录",
        "Stream PC audio to phone" => "串流电脑音频到手机",
        "Switching target device..." => "正在切换目标设备…",
        "Sync clipboard images & files" => "同步剪贴板图片与文件",
        "System tray resident" => "托盘常驻图标",
        "Target device updated" => "目标设备已切换",
        "Text to send to phone keyboard..." => "输入要发送到手机键盘的文字…",
        "This removes completed transfer records from Conduit. Received files on disk are kept." => {
            "仅清除 Conduit 中的已完成传输记录，磁盘上已接收的文件不会被删除。"
        }
        "This removes saved clipboard entries from Conduit history." => {
            "将清空 Conduit 中保存的所有剪贴板历史记录。"
        }
        "This removes saved link history from this PC." => "将清空此电脑上保存的所有网页链接记录。",
        "Torch: Off" => "手电筒：关",
        "Torch: On" => "手电筒：开",
        "Transfer canceled" => "传输已取消",
        "Transfer history cleared" => "传输记录已清空",
        "Transfer paused" => "传输已暂停",
        "Transfer queued" => "已加入传输队列",
        "Transfer resumed" => "传输已继续",
        "Type a quick reply..." => "输入快捷回复内容…",
        "Type on phone & quick toggles" => "手机远程输入与快捷开关",
        "Unpair" => "取消配对",
        "Up" => "上一级",
        "Update available:" => "发现新版本：",
        "Update check complete" => "更新检查完成",
        "Updates" => "软件更新",
        "USB device detected" => "已检测到 USB 设备",
        "USB direct tunnel (ADB)" => "USB 直连隧道（ADB）",
        "USB tunnel active" => "USB 隧道已激活",
        "USB tunnel cleared" => "USB 隧道已清除",
        "USB tunnel enabled" => "USB 隧道已开启",
        "Volume" => "音量",
        "Wireless ADB" => "无线 ADB",
        "Wireless ADB connected" => "无线 ADB 已连接",
        "Wireless ADB paired" => "无线 ADB 已配对",
        "Wireless ADB pairing & connect" => "无线 ADB 配对与连接",
        "You are up to date" => "当前已是最新版本",
        "You have unsaved settings changes" => "你有尚未保存的设置更改",
        "You will need to scan a new QR code to reconnect this phone." => {
            "取消配对后，重新连接此手机需要再次扫描二维码。"
        }
        "connected" => "已连接",
        "connecting" => "连接中",
        "disconnected" => "未连接",
        "offline" => "离线",
        "paused" => "已暂停",
        "completed" => "已完成",
        "failed" => "失败",
        "canceled" => "已取消",
        "queued" => "排队中",
        "transferring" => "传输中",
        "192.168.1.x:port" => "192.168.1.x:端口",
        "ADB not found" => "未检测到 ADB",
        "ADB ready" => "ADB 已就绪",
        "Clear USB" => "清除 USB 通道",
        "Clear clipboard" => "清空剪贴板",
        "Clear completed transfer history from the list?" => "确定清空列表中已完成的传输记录吗？",
        "Clear links" => "清空网页链接",
        "Clear notifications" => "清空通知",
        "Clear saved clipboard history?" => "确定清空已保存的剪贴板历史吗？",
        "Clear saved link history?" => "确定清空已保存的网页链接历史吗？",
        "Clear transfers" => "清空传输记录",
        "Connect your phone on the same Wi-Fi or pair a device." => {
            "请将手机连接到同一 Wi-Fi，或先配对设备。"
        }
        "Copied text and images synced between devices will appear here." => {
            "设备间同步复制的文本和图片会显示在这里。"
        }
        "Data directory" => "数据目录",
        "Desktop image preview notifications" => "电脑同步图片预览通知",
        "Show a Conduit preview toast when another computer syncs an image to your clipboard" => {
            "当其他电脑同步图片到剪贴板时，弹出 Conduit 预览通知"
        }
        "Dismiss all active notifications from phone?" => "确定清除手机上所有活跃通知吗？",
        "Drop files anywhere in this window or use Send file above." => {
            "可将文件拖放到窗口任意位置，或点击上方发送按钮。"
        }
        "Enhanced" => "增强模式",
        "Links shared between your PC and phone will appear here." => {
            "电脑与手机间分享的网页链接会显示在这里。"
        }
        "Local folders" => "本地目录",
        "Nearby LocalSend" => "附近 LocalSend 设备",
        "No active notifications" => "暂无活跃通知",
        "No notifications" => "暂无通知",
        "No paired devices" => "暂无已配对设备",
        "No paired phone" => "未配对手机",
        "No recent transfers" => "暂无近期传输",
        "No shared links" => "暂无网页链接",
        "Open GitHub" => "打开 GitHub",
        "Open received files or Conduit configuration data directory" => {
            "打开接收文件目录或 Conduit 配置数据目录"
        }
        "Pair a new phone" => "配对新手机",
        "Pair device" => "配对设备",
        "Paste a URL to send to phone..." => "粘贴网址以发送到手机…",
        "Pause sync" => "暂停同步",
        "Phone notifications will mirror here in real time." => "手机通知将实时镜像到这里。",
        "Plug in your phone over USB with debugging enabled for low-latency transfers." => {
            "开启 USB 调试并接入数据线，即可享受低延迟直连传输。"
        }
        "Refresh USB" => "刷新 USB 状态",
        "Generate a new unique device ID for this PC without affecting other computers. Phones will need to pair with this PC again." => {
            "为本机生成全新唯一设备 ID，不会影响其他电脑。手机需重新与本机配对。"
        }
        "PC identity reset" => "本机身份已重置",
        "Remove paired device and revoke trust" => "移除已配对设备并撤销双方信任",
        "Reset this PC's identity" => "重置本机身份",
        "Resume sync" => "恢复同步",
        "Run diagnostics" => "运行诊断",
        "Run local connection & daemon diagnostics" => "检查本地连接、防火墙端口与后台服务状态",
        "Scan this QR code in the Conduit Android app to link securely." => {
            "在手机端 Conduit 应用中扫描此二维码以安全连接。"
        }
        "Send reply" => "发送回复",
        "Setup USB link" => "配置 USB 直连",
        "Start a short-lived pairing session to generate a QR code and pairing code." => {
            "开启临时配对会话以生成二维码和配对码。"
        }
        "Start pairing above to connect your Android phone." => {
            "点击上方开始配对以连接你的 Android 手机。"
        }
        "Storage" => "文件存储",
        "Toggle navigation" => "折叠 / 展开导航栏",
        "Type a reply..." => "输入回复内容…",
        "USB fast link" => "USB 高速直连",
        "Unpair device" => "取消配对设备",
        "View all" => "查看全部",
        "checks passed" => "项检查通过",
        "http://127.0.0.1:7890" => "http://127.0.0.1:7890",
        "relay.example.com:443" => "relay.example.com:443",
        _ => return None,
    })
}

fn dynamic_zh(s: &str) -> Option<String> {
    if let Some(rest) = s.strip_prefix("LocalSend peers (")
        && let Some(count) = rest.strip_suffix(')')
    {
        return Some(format!("附近 LocalSend 设备 ({count})"));
    }
    if let Some(rest) = s.strip_prefix("Active relays: ") {
        return Some(format!("当前生效中继：{rest}"));
    }
    if let Some(rest) = s.strip_prefix("Connected · ") {
        return Some(format!("已连接 · {}", translate_route(rest)));
    }
    if let Some(rest) = s.strip_prefix("Linked · ") {
        return Some(format!("已连接 · {}", translate_route(rest)));
    }
    if let Some(rest) = s.strip_prefix("Version ") {
        return Some(format!("版本 {rest}"));
    }
    None
}

fn translate_route(route: &str) -> String {
    route
        .replace("Direct", "直连")
        .replace("LAN", "局域网")
        .replace("Relay", "中继")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_explicit_language_preferences() {
        assert_eq!(resolve_lang("en"), Lang::En);
        assert_eq!(resolve_lang("zh"), Lang::Zh);
        assert_eq!(resolve_lang("zh-CN"), Lang::Zh);
    }

    #[test]
    fn translates_static_and_dynamic_strings_for_chinese_only() {
        assert_eq!(
            translate(Lang::En, "Relay servers").as_ref(),
            "Relay servers"
        );
        assert_eq!(translate(Lang::Zh, "Relay servers").as_ref(), "中继服务器");
        assert_eq!(
            translate(Lang::Zh, "LocalSend peers (2)").as_ref(),
            "附近 LocalSend 设备 (2)"
        );
        assert_eq!(
            translate(Lang::Zh, "Connected · LAN").as_ref(),
            "已连接 · 局域网"
        );
        // Arbitrary user text must never be altered.
        assert_eq!(
            translate(Lang::Zh, "My custom note 123").as_ref(),
            "My custom note 123"
        );
    }
}
