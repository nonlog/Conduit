//! Zero-poll Windows display and system sleep watcher.
//!
//! Windows delivers `WM_POWERBROADCAST` only to top-level windows (never `HWND_MESSAGE`), so this
//! module hosts a tiny hidden top-level window on one dedicated thread and registers for
//! `GUID_SESSION_DISPLAY_STATUS` (falling back to `GUID_CONSOLE_DISPLAY_STATE`). That lets the
//! toast pump suppress individual notifications while the monitor or system is asleep and emit one
//! summary toast when the screen turns back on.

use anyhow::{bail, Context, Result};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tracing::{debug, info, warn};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassW, SetWindowLongPtrW,
    TranslateMessage, GWLP_USERDATA, MSG, WM_CLOSE, WM_DESTROY, WNDCLASSW,
};

const WM_POWERBROADCAST: u32 = 0x0218;
const PBT_APMSUSPEND: usize = 0x0004;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const PBT_POWERSETTINGCHANGE: usize = 0x8013;
const DEVICE_NOTIFY_WINDOW_HANDLE: u32 = 0x0000_0000;

const DISPLAY_OFF: u32 = 0;
const DISPLAY_ON: u32 = 1;
const DISPLAY_DIMMED: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

/// `GUID_SESSION_DISPLAY_STATUS`: `{2B84C20E-AD23-4DDF-93DB-05FFBD7EFCA5}`.
const GUID_SESSION_DISPLAY_STATUS: Guid = Guid {
    data1: 0x2B84_C20E,
    data2: 0xAD23,
    data3: 0x4DDF,
    data4: [0x93, 0xDB, 0x05, 0xFF, 0xBD, 0x7E, 0xFC, 0xA5],
};

/// `GUID_CONSOLE_DISPLAY_STATE`: `{6FE69556-704A-47A0-8F24-C28D936FDA47}`.
const GUID_CONSOLE_DISPLAY_STATE: Guid = Guid {
    data1: 0x6FE6_9556,
    data2: 0x704A,
    data3: 0x47A0,
    data4: [0x8F, 0x24, 0xC2, 0x8D, 0x93, 0x6F, 0xDA, 0x47],
};

#[repr(C)]
struct PowerBroadcastSetting {
    power_setting: Guid,
    data_length: u32,
    data: [u8; 1],
}

#[link(name = "user32")]
extern "system" {
    fn RegisterPowerSettingNotification(
        hrecipient: *mut c_void,
        powersettingguid: *const Guid,
        flags: u32,
    ) -> *mut c_void;
    fn UnregisterPowerSettingNotification(handle: *mut c_void) -> i32;
}

/// Pure state machine combining monitor power state and system suspend state so Modern Standby
/// background wakes (`PBT_APMRESUMEAUTOMATIC` while the display stays off) never flush the wake
/// summary prematurely.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PowerStateTracker {
    display_off: bool,
    system_suspended: bool,
}

impl PowerStateTracker {
    pub(crate) fn is_sleeping(&self) -> bool {
        self.display_off || self.system_suspended
    }

    pub(crate) fn on_display_state(&mut self, state: u32) -> Option<bool> {
        let before = self.is_sleeping();
        match state {
            DISPLAY_OFF => self.display_off = true,
            DISPLAY_ON => {
                self.display_off = false;
                // A physically lit display proves the machine is awake even if a resume broadcast
                // arrived out of order or was skipped during Modern Standby transitions.
                self.system_suspended = false;
            }
            DISPLAY_DIMMED => {}
            _ => return None,
        }
        let after = self.is_sleeping();
        (before != after).then_some(after)
    }

    pub(crate) fn on_suspend(&mut self) -> Option<bool> {
        let before = self.is_sleeping();
        self.system_suspended = true;
        let after = self.is_sleeping();
        (before != after).then_some(after)
    }

    pub(crate) fn on_resume(&mut self) -> Option<bool> {
        let before = self.is_sleeping();
        self.system_suspended = false;
        let after = self.is_sleeping();
        (before != after).then_some(after)
    }
}

struct WatcherState {
    tracker: PowerStateTracker,
    on_sleep_change: Box<dyn Fn(bool) + Send>,
}

pub struct PowerWatcher {
    thread: Option<JoinHandle<()>>,
    hwnd: isize,
}

impl PowerWatcher {
    pub fn start(on_sleep_change: impl Fn(bool) + Send + 'static) -> Result<Self> {
        let (ready_tx, ready_rx) = mpsc::sync_channel::<std::result::Result<isize, String>>(1);
        let callback: Box<dyn Fn(bool) + Send> = Box::new(on_sleep_change);
        let handle = thread::Builder::new()
            .name("conduit-power".into())
            .spawn(move || unsafe {
                if let Err(e) = run(ready_tx.clone(), callback) {
                    let _ = ready_tx.try_send(Err(format!("{e:#}")));
                }
            })
            .context("starting display power watcher thread")?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(hwnd)) => {
                info!("display power watcher up");
                Ok(Self {
                    thread: Some(handle),
                    hwnd,
                })
            }
            Ok(Err(message)) => {
                crate::shutdown::join_native(handle, "power");
                bail!("starting display power watcher: {message}")
            }
            Err(_) => {
                crate::shutdown::join_native(handle, "power");
                bail!("timed out starting display power watcher")
            }
        }
    }
}

impl Drop for PowerWatcher {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(thread) = self.thread.take() {
            crate::shutdown::join_native(thread, "power");
        }
        debug!("display power watcher down");
    }
}

fn wide(value: &str) -> Vec<u16> {
    std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

unsafe fn run(
    ready: mpsc::SyncSender<std::result::Result<isize, String>>,
    on_sleep_change: Box<dyn Fn(bool) + Send>,
) -> Result<()> {
    let instance = GetModuleHandleW(null());
    let class = wide("ConduitDisplayPowerWindow");
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.lpfnWndProc = Some(wnd_proc);
    wc.hInstance = instance;
    wc.lpszClassName = class.as_ptr();
    if RegisterClassW(&wc) == 0 && std::io::Error::last_os_error().raw_os_error() != Some(1410) {
        bail!("RegisterClassW failed: {}", std::io::Error::last_os_error());
    }

    // Top-level (null parent) is required: Windows does not broadcast WM_POWERBROADCAST to
    // HWND_MESSAGE windows.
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
        bail!(
            "CreateWindowExW failed: {}",
            std::io::Error::last_os_error()
        );
    }

    let state_ptr = Box::into_raw(Box::new(WatcherState {
        tracker: PowerStateTracker::default(),
        on_sleep_change,
    }));
    // Install per-window state before registering power notifications because Windows delivers an
    // immediate initial WM_POWERBROADCAST with the current display state.
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

    let mut reg = RegisterPowerSettingNotification(
        hwnd as *mut c_void,
        &GUID_SESSION_DISPLAY_STATUS,
        DEVICE_NOTIFY_WINDOW_HANDLE,
    );
    if reg.is_null() {
        warn!(
            error = %std::io::Error::last_os_error(),
            "GUID_SESSION_DISPLAY_STATUS registration failed; falling back to console display state"
        );
        reg = RegisterPowerSettingNotification(
            hwnd as *mut c_void,
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );
    }
    if reg.is_null() {
        let err = std::io::Error::last_os_error();
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
        drop(Box::from_raw(state_ptr));
        bail!("RegisterPowerSettingNotification failed: {err}");
    }

    let _ = ready.send(Ok(hwnd as isize));

    let mut message: MSG = std::mem::zeroed();
    while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }

    let _ = UnregisterPowerSettingNotification(reg);
    drop(Box::from_raw(state_ptr));
    Ok(())
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_POWERBROADCAST => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WatcherState;
            if !ptr.is_null() {
                let state = &mut *ptr;
                let transition = match wparam {
                    PBT_APMSUSPEND => state.tracker.on_suspend(),
                    PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => state.tracker.on_resume(),
                    PBT_POWERSETTINGCHANGE if lparam != 0 => {
                        let setting = &*(lparam as *const PowerBroadcastSetting);
                        if (setting.power_setting == GUID_SESSION_DISPLAY_STATUS
                            || setting.power_setting == GUID_CONSOLE_DISPLAY_STATE)
                            && setting.data_length >= 4
                        {
                            let value =
                                std::ptr::read_unaligned(setting.data.as_ptr().cast::<u32>());
                            state.tracker.on_display_state(value)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(sleeping) = transition {
                    (state.on_sleep_change)(sleeping);
                }
            }
            1
        }
        WM_DESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_handles_display_off_dimmed_and_on() {
        let mut tracker = PowerStateTracker::default();
        assert!(!tracker.is_sleeping());
        assert_eq!(tracker.on_display_state(DISPLAY_ON), None);
        assert_eq!(tracker.on_display_state(DISPLAY_DIMMED), None);
        assert_eq!(tracker.on_display_state(DISPLAY_OFF), Some(true));
        assert!(tracker.is_sleeping());
        // Dimmed while off must not count as waking up.
        assert_eq!(tracker.on_display_state(DISPLAY_DIMMED), None);
        assert!(tracker.is_sleeping());
        assert_eq!(tracker.on_display_state(DISPLAY_ON), Some(false));
        assert!(!tracker.is_sleeping());
    }

    #[test]
    fn tracker_keeps_sleeping_across_modern_standby_background_resume() {
        let mut tracker = PowerStateTracker::default();
        assert_eq!(tracker.on_display_state(DISPLAY_OFF), Some(true));
        assert_eq!(tracker.on_suspend(), None);
        // Background network wake fires PBT_APMRESUMEAUTOMATIC while display remains off.
        assert_eq!(tracker.on_resume(), None);
        assert!(tracker.is_sleeping());
        // Only lighting up the display transitions back to awake.
        assert_eq!(tracker.on_display_state(DISPLAY_ON), Some(false));
        assert!(!tracker.is_sleeping());
    }

    #[test]
    fn tracker_clears_suspend_when_display_turns_on() {
        let mut tracker = PowerStateTracker::default();
        assert_eq!(tracker.on_suspend(), Some(true));
        assert_eq!(tracker.on_display_state(DISPLAY_ON), Some(false));
        assert!(!tracker.is_sleeping());
    }

    #[test]
    fn power_watcher_starts_and_stops_cleanly() -> Result<()> {
        let watcher = PowerWatcher::start(|_| {})?;
        drop(watcher);
        Ok(())
    }
}
