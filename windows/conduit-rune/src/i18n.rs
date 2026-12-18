//! Lightweight English / Simplified Chinese localization for Conduit desktop (Rune).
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
        "Computer" => "电脑",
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
