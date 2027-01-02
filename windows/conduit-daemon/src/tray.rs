//! Optional Windows notification-area icon for the already-resident daemon.
//!
//! Pre-warms `conduit-desktop.exe --background` once so clicking the tray icon reveals an already
//! initialized Win32/Direct2D window in `< 5 ms` with zero cold-start delay, while keeping idle
//! GPU/CPU usage at zero while hidden.

use anyhow::{bail, Context, Result};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, OnceLock};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject, PROCESS_INFORMATION,
    STARTF_FORCEOFFFEEDBACK, STARTF_USESHOWWINDOW, STARTUPINFOW,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CALLBACK_MESSAGE: u32 = WM_APP + 1;
const WM_CONDUIT_SHOW: u32 = WM_APP + 41;
const WM_CONDUIT_EXIT: u32 = WM_APP + 42;
const TRAY_ID: u32 = 1;
const MENU_OPEN: usize = 1001;
const MENU_EXIT: usize = 1002;
const MENU_DOWNLOADS: usize = 1003;
const MENU_SHARE_CLIP: usize = 1004;
const MENU_TOGGLE_LINK: usize = 1005;
const MENU_SHOW_FLYOUT: usize = 1099;
const TRAY_DARK_BYTES: &[u8] = include_bytes!("../assets/conduit-tray-dark.ico");
const TRAY_LIGHT_BYTES: &[u8] = include_bytes!("../assets/conduit-tray-light.ico");

static CONTROL_PATH: OnceLock<PathBuf> = OnceLock::new();
static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();
static EXIT_TX: OnceLock<tokio::sync::mpsc::UnboundedSender<()>> = OnceLock::new();
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static CONTROL_PROCESS: AtomicIsize = AtomicIsize::new(0);

pub struct Tray {
    thread: Option<thread::JoinHandle<()>>,
    hwnd: isize,
}

fn should_prewarm_control() -> bool {
    std::env::var_os("GITHUB_ACTIONS").is_none()
        && std::env::var_os("CONDUIT_WARM_UI").is_some_and(|value| value != "0")
}

impl Tray {
    pub fn start(
        config_dir: &Path,
        exit_tx: tokio::sync::mpsc::UnboundedSender<()>,
    ) -> Result<Self> {
        let control = control_path()?;
        let _ = CONTROL_PATH.set(control);
        let _ = CONFIG_DIR.set(config_dir.to_path_buf());
        let _ = EXIT_TX.set(exit_tx);
        ensure_tray_assets(config_dir)?;
        let (ready_tx, ready_rx) = mpsc::sync_channel::<std::result::Result<isize, String>>(1);
        let handle = thread::Builder::new()
            .name("conduit-tray".into())
            .spawn(move || unsafe {
                if let Err(e) = run(ready_tx.clone()) {
                    let _ = ready_tx.try_send(Err(format!("{e:#}")));
                }
            })
            .context("starting Conduit tray thread")?;
        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(hwnd)) => {
                if should_prewarm_control() {
                    unsafe {
                        warm_control_background();
                    }
                }
                Ok(Self {
                    thread: Some(handle),
                    hwnd,
                })
            }
            Ok(Err(message)) => bail!("starting Conduit tray: {message}"),
            Err(_) => bail!("timed out starting Conduit tray"),
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            shutdown_control_window();
            if self.hwnd != 0 {
                let _ = PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(thread) = self.thread.take() {
            crate::shutdown::join_native(thread, "tray");
        }
    }
}

fn ensure_tray_assets(config_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(config_dir)
        .with_context(|| format!("creating {}", config_dir.display()))?;
    for (name, bytes) in [
        ("conduit-tray-dark.ico", TRAY_DARK_BYTES),
        ("conduit-tray-light.ico", TRAY_LIGHT_BYTES),
    ] {
        let path = config_dir.join(name);
        let matches = std::fs::read(&path)
            .ok()
            .is_some_and(|current| current.as_slice() == bytes);
        if !matches {
            std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok(())
}

fn system_uses_light_theme() -> bool {
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .ok()
        .and_then(|key| key.get_u32("SystemUsesLightTheme").ok())
        .unwrap_or(1)
        != 0
}

fn tray_icon_path() -> Option<PathBuf> {
    let dir = CONFIG_DIR.get()?;
    Some(dir.join(if system_uses_light_theme() {
        "conduit-tray-light.ico"
    } else {
        "conduit-tray-dark.ico"
    }))
}

fn control_path() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("finding Conduit executable")?;
    let dir = exe.parent().context("Conduit executable has no parent")?;
    // Native Rust/Direct2D desktop is the only normal desktop. A missing payload is an install
    // error, never a reason to silently launch a retired frontend.
    Ok(dir.join("conduit-desktop.exe"))
}

fn wide(value: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    value
        .as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

unsafe fn data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = std::mem::zeroed();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_ID;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = CALLBACK_MESSAGE;
    data.hIcon = icon;
    let tip = wide("Conduit");
    let count = tip.len().min(data.szTip.len());
    data.szTip[..count].copy_from_slice(&tip[..count]);
    data
}

unsafe fn add_icon(hwnd: HWND, icon: HICON) -> bool {
    Shell_NotifyIconW(NIM_ADD, &data(hwnd, icon)) != 0
}

unsafe fn modify_icon(hwnd: HWND, icon: HICON) -> bool {
    Shell_NotifyIconW(NIM_MODIFY, &data(hwnd, icon)) != 0
}

unsafe fn set_modern_version(hwnd: HWND, icon: HICON) {
    let mut version = data(hwnd, icon);
    version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    let _ = Shell_NotifyIconW(NIM_SETVERSION, &version);
}

unsafe fn load_tray_icon() -> Result<HICON> {
    let path = tray_icon_path().context("Conduit tray icon directory is unavailable")?;
    let path = wide(path.as_os_str());
    let dpi = GetDpiForSystem().max(96);
    let size = (((16u32 * dpi) + 95) / 96).clamp(16, 64) as i32;
    let icon = LoadImageW(
        null_mut(),
        path.as_ptr(),
        IMAGE_ICON,
        size,
        size,
        LR_LOADFROMFILE,
    ) as HICON;
    if icon.is_null() {
        bail!(
            "loading tray icon failed: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(icon)
}

unsafe fn install_window_icon(hwnd: HWND, icon: HICON) {
    let _ = SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon as isize);
    let _ = SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon as isize);
}

unsafe fn refresh_tray_icon(hwnd: HWND) {
    let Ok(icon) = load_tray_icon() else { return };
    if !modify_icon(hwnd, icon) {
        DestroyIcon(icon);
        return;
    }
    install_window_icon(hwnd, icon);
    let old = TRAY_ICON.swap(icon as isize, Ordering::Relaxed) as HICON;
    if !old.is_null() && old != icon {
        DestroyIcon(old);
    }
}

unsafe fn run(ready: mpsc::SyncSender<std::result::Result<isize, String>>) -> Result<()> {
    let _ = SetThreadDpiAwarenessContext((-4isize) as DPI_AWARENESS_CONTEXT);
    let instance = GetModuleHandleW(null());
    let class = wide("ConduitTrayWindow");
    let icon = load_tray_icon()?;
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.style = CS_DBLCLKS;
    wc.lpfnWndProc = Some(wnd_proc);
    wc.hInstance = instance;
    wc.hIcon = icon;
    wc.lpszClassName = class.as_ptr();
    if RegisterClassW(&wc) == 0 && std::io::Error::last_os_error().raw_os_error() != Some(1410) {
        DestroyIcon(icon);
        bail!("RegisterClassW failed: {}", std::io::Error::last_os_error());
    }

    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        class.as_ptr(),
        0,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() {
        DestroyIcon(icon);
        bail!(
            "CreateWindowExW failed: {}",
            std::io::Error::last_os_error()
        );
    }
    install_window_icon(hwnd, icon);
    TRAY_ICON.store(icon as isize, Ordering::Relaxed);
    let taskbar_message = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
    TASKBAR_CREATED.store(taskbar_message, Ordering::Relaxed);

    if !add_icon(hwnd, icon) {
        DestroyIcon(icon);
        DestroyWindow(hwnd);
        bail!("Shell_NotifyIconW(NIM_ADD) failed");
    }
    set_modern_version(hwnd, icon);
    let _ = ready.send(Ok(hwnd as isize));

    let mut message: MSG = std::mem::zeroed();
    while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }

    crate::tray_menu::dismiss();
    let current = TRAY_ICON.swap(0, Ordering::Relaxed) as HICON;
    let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd, current));
    if !current.is_null() {
        DestroyIcon(current);
    }
    release_control_process_handle();
    Ok(())
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar = TASKBAR_CREATED.load(Ordering::Relaxed);
    if taskbar != 0 && msg == taskbar {
        let icon = TRAY_ICON.load(Ordering::Relaxed) as HICON;
        if !icon.is_null() {
            let _ = add_icon(hwnd, icon);
            set_modern_version(hwnd, icon);
        }
        refresh_tray_icon(hwnd);
        return 0;
    }

    match msg {
        CALLBACK_MESSAGE => {
            match (lparam as u32) & 0xffff {
                WM_LBUTTONDBLCLK => {
                    crate::tray_menu::dismiss();
                    open_control();
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_COMMAND => {
            match wparam & 0xffff {
                MENU_OPEN => open_control(),
                MENU_DOWNLOADS => open_downloads_folder(),
                MENU_SHARE_CLIP => share_clipboard_link(),
                MENU_TOGGLE_LINK => toggle_link_from_tray(),
                MENU_SHOW_FLYOUT => show_menu(hwnd),
                MENU_EXIT => request_exit(hwnd),
                _ => {}
            }
            0
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            crate::tray_menu::dismiss();
            refresh_tray_icon(hwnd);
            if let Err(e) = crate::explorer::refresh_icon() {
                tracing::warn!(error = %e, "could not refresh Explorer icon for theme change");
            }
            if let Some(dir) = CONFIG_DIR.get() {
                if let Err(e) = crate::toast::refresh_app_identity(dir) {
                    tracing::warn!(error = %e, "could not refresh notification identity icon for theme change");
                }
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn clipboard_http_url() -> Option<String> {
    let raw = clipboard_win::get_clipboard_string().ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 2048
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")).then(|| trimmed.to_owned())
}

fn is_link_paused() -> bool {
    CONFIG_DIR
        .get()
        .and_then(|dir| std::fs::read_to_string(dir.join("link-intent.txt")).ok())
        .is_some_and(|text| text.trim() == "paused")
}

fn spawn_daemon_background(args: &[&str]) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(exe)
        .args(args)
        .creation_flags(0x0800_0000)
        .spawn();
}

fn open_downloads_folder() {
    let configured = CONFIG_DIR
        .get()
        .and_then(|dir| crate::config::Config::load(dir).ok())
        .and_then(|cfg| cfg.receive_dir)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir());
    let folder = configured.unwrap_or_else(|| {
        std::env::var_os("USERPROFILE")
            .map(|home| PathBuf::from(home).join("Downloads"))
            .unwrap_or_else(|| PathBuf::from("."))
    });
    let _ = std::process::Command::new("explorer.exe")
        .arg(folder)
        .spawn();
}

fn share_clipboard_link() {
    if let Some(url) = clipboard_http_url() {
        spawn_daemon_background(&["share-url", &url]);
    }
}

fn toggle_link_from_tray() {
    let action = if is_link_paused() { "resume" } else { "pause" };
    spawn_daemon_background(&["link", action]);
}

unsafe fn show_menu(hwnd: HWND) {
    use crate::tray_menu::{read_peer_status, FlyoutItem, FlyoutModel, IconKind};
    let paused = is_link_paused();
    let cfg_dir = CONFIG_DIR.get().map(PathBuf::as_path);
    let (status_label, status_tone) = read_peer_status(cfg_dir, paused);
    let mut items = Vec::with_capacity(5);
    items.push(FlyoutItem {
        id: MENU_OPEN,
        label: "Open Conduit".into(),
        hint: "Double-click".into(),
        icon: IconKind::AppWindow,
        danger: false,
        separator_before: false,
    });
    items.push(FlyoutItem {
        id: MENU_DOWNLOADS,
        label: "Open Downloads".into(),
        hint: String::new(),
        icon: IconKind::Folder,
        danger: false,
        separator_before: false,
    });
    if clipboard_http_url().is_some() {
        items.push(FlyoutItem {
            id: MENU_SHARE_CLIP,
            label: "Send link to phone".into(),
            hint: String::new(),
            icon: IconKind::ShareLink,
            danger: false,
            separator_before: false,
        });
    }
    items.push(FlyoutItem {
        id: MENU_TOGGLE_LINK,
        label: if paused {
            "Resume connection".into()
        } else {
            "Pause connection".into()
        },
        hint: String::new(),
        icon: if paused {
            IconKind::Play
        } else {
            IconKind::Pause
        },
        danger: false,
        separator_before: false,
    });
    items.push(FlyoutItem {
        id: MENU_EXIT,
        label: "Exit Conduit".into(),
        hint: String::new(),
        icon: IconKind::Power,
        danger: true,
        separator_before: true,
    });
    let model = FlyoutModel {
        status_label,
        status_tone,
        light_theme: system_uses_light_theme(),
        items,
    };
    let icon = TRAY_ICON.load(Ordering::Relaxed) as HICON;
    crate::tray_menu::show(hwnd, icon, model);
}

unsafe fn find_control_window() -> HWND {
    let cls = wide("ConduitDesktopWindow");
    let primary = FindWindowW(cls.as_ptr(), wide("Conduit").as_ptr());
    if !primary.is_null() {
        return primary;
    }
    FindWindowW(cls.as_ptr(), null())
}

unsafe fn shutdown_control_window() {
    let existing = find_control_window();
    if !existing.is_null() {
        let _ = PostMessageW(existing, WM_CONDUIT_EXIT, 0, 0);
    }
    let handle = CONTROL_PROCESS.swap(0, Ordering::Relaxed) as HANDLE;
    if !handle.is_null() {
        if WaitForSingleObject(handle, 400) != 0 {
            let _ = TerminateProcess(handle, 0);
        }
        CloseHandle(handle);
    }
}

unsafe fn request_exit(hwnd: HWND) {
    crate::tray_menu::dismiss();
    shutdown_control_window();
    let icon = TRAY_ICON.load(Ordering::Relaxed) as HICON;
    if !icon.is_null() {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd, icon));
    }
    if let Some(tx) = EXIT_TX.get() {
        let _ = tx.send(());
    }
    DestroyWindow(hwnd);
}

unsafe fn release_control_process_handle() {
    let handle = CONTROL_PROCESS.swap(0, Ordering::Relaxed) as HANDLE;
    if !handle.is_null() {
        CloseHandle(handle);
    }
}

unsafe fn control_launch_in_progress() -> bool {
    let handle = CONTROL_PROCESS.load(Ordering::Relaxed) as HANDLE;
    if handle.is_null() {
        return false;
    }

    let mut exit_code = 0u32;
    if GetExitCodeProcess(handle, &mut exit_code) != 0 && exit_code == 259 {
        return true;
    }

    release_control_process_handle();
    false
}

unsafe fn remember_control_process(handle: HANDLE) {
    let previous = CONTROL_PROCESS.swap(handle as isize, Ordering::Relaxed) as HANDLE;
    if !previous.is_null() && previous != handle {
        CloseHandle(previous);
    }
}

unsafe fn warm_control_background() {
    let existing = find_control_window();
    if !existing.is_null() || control_launch_in_progress() {
        return;
    }
    if let Some(path) = CONTROL_PATH.get() {
        if path.is_file() {
            if let Ok(process) = launch_control(path, true) {
                remember_control_process(process);
            }
        }
    }
}

unsafe fn activate_existing_window(existing: HWND) {
    let mut pid = 0u32;
    let _ = GetWindowThreadProcessId(existing, &mut pid);
    if pid != 0 {
        let _ = AllowSetForegroundWindow(pid);
    }
    let _ = PostMessageW(existing, WM_CONDUIT_SHOW, 0, 0);
    if IsIconic(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
    } else {
        ShowWindow(existing, SW_SHOW);
    }
    let _ = BringWindowToTop(existing);
    let _ = SetForegroundWindow(existing);
}

/// Reveals or launches the native Conduit desktop window from outside the tray loop (for example,
/// when the user clicks a wake-up notification summary toast).
pub fn open_control_window() {
    if CONTROL_PATH.get().is_none() {
        if let Ok(path) = control_path() {
            let _ = CONTROL_PATH.set(path);
        }
    }
    unsafe {
        open_control();
    }
}

unsafe fn open_control() {
    // Reveal the warm resident desktop window instantaneously (`< 5 ms`).
    let existing = find_control_window();
    if !existing.is_null() {
        activate_existing_window(existing);
        return;
    }
    if control_launch_in_progress() {
        // Warm process is mid-boot; wait briefly for its HWND and activate immediately.
        for _ in 0..15 {
            thread::sleep(Duration::from_millis(20));
            let ready = find_control_window();
            if !ready.is_null() {
                activate_existing_window(ready);
                return;
            }
        }
        return;
    }
    if let Some(path) = CONTROL_PATH.get() {
        match launch_control(path, false) {
            Ok(process) => remember_control_process(process),
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "could not launch native Conduit; repair the installation"
                )
            }
        }
    }
}

unsafe fn launch_control(path: &Path, background: bool) -> Result<HANDLE> {
    let application = wide(path.as_os_str());
    let mut cmd_line = if background {
        wide(format!("\"{}\" --background", path.display()))
    } else {
        wide(format!("\"{}\"", path.display()))
    };
    let mut startup = STARTUPINFOW::default();
    startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    startup.dwFlags = STARTF_FORCEOFFFEEDBACK | if background { STARTF_USESHOWWINDOW } else { 0 };
    if background {
        startup.wShowWindow = SW_HIDE as u16;
    }
    let mut process = PROCESS_INFORMATION::default();
    if CreateProcessW(
        application.as_ptr(),
        cmd_line.as_mut_ptr(),
        null(),
        null(),
        0,
        0,
        null(),
        null(),
        &startup,
        &mut process,
    ) == 0
    {
        bail!(
            "CreateProcessW({}) failed: {}",
            path.display(),
            std::io::Error::last_os_error()
        );
    }
    if !process.hThread.is_null() {
        CloseHandle(process.hThread);
    }
    Ok(process.hProcess)
}
