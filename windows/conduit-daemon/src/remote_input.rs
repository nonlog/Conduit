//! Authenticated mobile-to-desktop remote input execution (`SendInput` & `LockWorkStation`).
//!
//! Runs strictly on demand when an authenticated Noise XX peer sends a bounded `PluginControl`
//! frame (`plugin_id = "remote-input"`). Zero background threads, hooks, or timers.

use anyhow::{bail, Result};

const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;

const MOUSEEVENTF_MOVE: u32 = 0x0001;
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
const MOUSEEVENTF_WHEEL: u32 = 0x0800;
const MOUSEEVENTF_HWHEEL: u32 = 0x1000;

const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_UNICODE: u32 = 0x0004;

const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_MENU: u16 = 0x12;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_LWIN: u16 = 0x5B;
const VK_F5: u16 = 0x74;
const VK_VOLUME_MUTE: u16 = 0xAD;
const VK_VOLUME_DOWN: u16 = 0xAE;
const VK_VOLUME_UP: u16 = 0xAF;
const VK_MEDIA_NEXT_TRACK: u16 = 0xB0;
const VK_MEDIA_PREV_TRACK: u16 = 0xB1;
const VK_MEDIA_PLAY_PAUSE: u16 = 0xB3;
const VK_D: u16 = 0x44;

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeybdInput {
    w_vk: u16,
    w_scan: u16,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
union InputUnion {
    mi: MouseInput,
    ki: KeybdInput,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Input {
    kind: u32,
    u: InputUnion,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
    fn LockWorkStation() -> i32;
}

fn mouse_event(dx: i32, dy: i32, mouse_data: i32, dw_flags: u32) -> Input {
    Input {
        kind: INPUT_MOUSE,
        u: InputUnion {
            mi: MouseInput {
                dx,
                dy,
                mouse_data: mouse_data as u32,
                dw_flags,
                time: 0,
                dw_extra_info: 0,
            },
        },
    }
}

fn vk_event(vk: u16, up: bool) -> Input {
    Input {
        kind: INPUT_KEYBOARD,
        u: InputUnion {
            ki: KeybdInput {
                w_vk: vk,
                w_scan: 0,
                dw_flags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dw_extra_info: 0,
            },
        },
    }
}

fn unicode_event(unit: u16, up: bool) -> Input {
    Input {
        kind: INPUT_KEYBOARD,
        u: InputUnion {
            ki: KeybdInput {
                w_vk: 0,
                w_scan: unit,
                dw_flags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dw_extra_info: 0,
            },
        },
    }
}

fn send_inputs(inputs: &[Input]) -> Result<()> {
    if inputs.is_empty() {
        return Ok(());
    }
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<Input>() as i32,
        )
    };
    if sent == 0 {
        bail!("Windows refused synthetic input injection on the active desktop");
    }
    Ok(())
}

pub fn parse_xy_pair(payload: &str, limit: i32) -> Option<(i32, i32)> {
    let mut parts = payload.trim().split(['\t', ' ', ',', '\n']);
    let dx: f32 = parts.next()?.trim().parse().ok()?;
    let dy: f32 = parts
        .find(|s| !s.trim().is_empty())
        .unwrap_or("0")
        .trim()
        .parse()
        .ok()?;
    if !dx.is_finite() || !dy.is_finite() {
        return None;
    }
    Some((
        (dx.round() as i32).clamp(-limit, limit),
        (dy.round() as i32).clamp(-limit, limit),
    ))
}

pub fn execute(action: &str, payload: &str) -> Result<()> {
    match action {
        "pc_mouse_move" => {
            let Some((dx, dy)) = parse_xy_pair(payload, 2400) else {
                bail!("invalid mouse delta");
            };
            if dx == 0 && dy == 0 {
                return Ok(());
            }
            send_inputs(&[mouse_event(dx, dy, 0, MOUSEEVENTF_MOVE)])
        }
        "pc_mouse_click" => match payload.trim() {
            "left" | "" => send_inputs(&[
                mouse_event(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
                mouse_event(0, 0, 0, MOUSEEVENTF_LEFTUP),
            ]),
            "double" => send_inputs(&[
                mouse_event(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
                mouse_event(0, 0, 0, MOUSEEVENTF_LEFTUP),
                mouse_event(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
                mouse_event(0, 0, 0, MOUSEEVENTF_LEFTUP),
            ]),
            "right" => send_inputs(&[
                mouse_event(0, 0, 0, MOUSEEVENTF_RIGHTDOWN),
                mouse_event(0, 0, 0, MOUSEEVENTF_RIGHTUP),
            ]),
            "middle" => send_inputs(&[
                mouse_event(0, 0, 0, MOUSEEVENTF_MIDDLEDOWN),
                mouse_event(0, 0, 0, MOUSEEVENTF_MIDDLEUP),
            ]),
            other => bail!("unsupported mouse button {other:?}"),
        },
        "pc_mouse_down" => match payload.trim() {
            "right" => send_inputs(&[mouse_event(0, 0, 0, MOUSEEVENTF_RIGHTDOWN)]),
            _ => send_inputs(&[mouse_event(0, 0, 0, MOUSEEVENTF_LEFTDOWN)]),
        },
        "pc_mouse_up" => match payload.trim() {
            "right" => send_inputs(&[mouse_event(0, 0, 0, MOUSEEVENTF_RIGHTUP)]),
            _ => send_inputs(&[mouse_event(0, 0, 0, MOUSEEVENTF_LEFTUP)]),
        },
        "pc_mouse_scroll" => {
            let (dy, dx) = parse_xy_pair(payload, 2400).unwrap_or((0, 0));
            let mut events = Vec::with_capacity(2);
            if dy != 0 {
                events.push(mouse_event(0, 0, dy, MOUSEEVENTF_WHEEL));
            }
            if dx != 0 {
                events.push(mouse_event(0, 0, dx, MOUSEEVENTF_HWHEEL));
            }
            send_inputs(&events)
        }
        "pc_type_text" => {
            let capped: String = payload.chars().take(512).collect();
            let mut events = Vec::with_capacity(capped.len() * 2);
            for ch in capped.chars() {
                if ch == '\r' {
                    continue;
                }
                if ch == '\n' {
                    events.push(vk_event(VK_RETURN, false));
                    events.push(vk_event(VK_RETURN, true));
                    continue;
                }
                let mut utf16 = [0u16; 2];
                for unit in ch.encode_utf16(&mut utf16) {
                    events.push(unicode_event(*unit, false));
                    events.push(unicode_event(*unit, true));
                }
            }
            send_inputs(&events)
        }
        "pc_key" => {
            let key = payload.trim();
            match key {
                "win_d" => send_inputs(&[
                    vk_event(VK_LWIN, false),
                    vk_event(VK_D, false),
                    vk_event(VK_D, true),
                    vk_event(VK_LWIN, true),
                ]),
                "alt_tab" => send_inputs(&[
                    vk_event(VK_MENU, false),
                    vk_event(VK_TAB, false),
                    vk_event(VK_TAB, true),
                    vk_event(VK_MENU, true),
                ]),
                _ => {
                    let vk = match key {
                        "enter" => VK_RETURN,
                        "backspace" => VK_BACK,
                        "tab" => VK_TAB,
                        "esc" | "escape" => VK_ESCAPE,
                        "space" => VK_SPACE,
                        "up" => VK_UP,
                        "down" => VK_DOWN,
                        "left" => VK_LEFT,
                        "right" => VK_RIGHT,
                        "page_up" | "slide_prev" => VK_PRIOR,
                        "page_down" | "slide_next" => VK_NEXT,
                        "home" => VK_HOME,
                        "end" => VK_END,
                        "f5" => VK_F5,
                        "play_pause" => VK_MEDIA_PLAY_PAUSE,
                        "next" => VK_MEDIA_NEXT_TRACK,
                        "prev" => VK_MEDIA_PREV_TRACK,
                        "vol_up" => VK_VOLUME_UP,
                        "vol_down" => VK_VOLUME_DOWN,
                        "vol_mute" => VK_VOLUME_MUTE,
                        other => bail!("unsupported remote key {other:?}"),
                    };
                    send_inputs(&[vk_event(vk, false), vk_event(vk, true)])
                }
            }
        }
        "pc_lock" => {
            let ok = unsafe { LockWorkStation() };
            if ok == 0 {
                bail!("LockWorkStation failed");
            }
            Ok(())
        }
        other => bail!("unknown remote_input action {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_input_struct_matches_platform_abi() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<Input>(), 40);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(std::mem::size_of::<Input>(), 28);
    }

    #[test]
    fn parses_and_clamps_xy_deltas() {
        assert_eq!(parse_xy_pair("12.4\t-8.7", 2400), Some((12, -9)));
        assert_eq!(parse_xy_pair("99999 -99999", 2400), Some((2400, -2400)));
        assert_eq!(parse_xy_pair("120", 2400), Some((120, 0)));
        assert_eq!(parse_xy_pair("bad", 2400), None);
    }
}
