//! Native UTF-8 & CJK safe text editing state with selection, Win32 clipboard, and IME support.

use std::ops::Range;

#[derive(Clone, Debug, Default)]
pub struct TextInput {
    pub value: String,
    pub cursor: usize,
    pub anchor: usize,
    pub ime_preedit: String,
}

impl TextInput {
    pub fn new(initial: impl Into<String>) -> Self {
        let value = initial.into();
        let len = value.len();
        Self {
            value,
            cursor: len,
            anchor: len,
            ime_preedit: String::new(),
        }
    }

    pub fn set_text(&mut self, next: impl Into<String>) {
        self.value = next.into();
        let len = self.value.len();
        self.cursor = len;
        self.anchor = len;
        self.ime_preedit.clear();
    }

    pub fn selection(&self) -> Range<usize> {
        let a = self.anchor.min(self.value.len());
        let b = self.cursor.min(self.value.len());
        if a <= b { a..b } else { b..a }
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.cursor
    }

    pub fn selected_text(&self) -> &str {
        let range = self.selection();
        &self.value[range]
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.value.len();
    }

    pub fn set_cursor(&mut self, byte_idx: usize, keep_anchor: bool) {
        let clamped = self.snap_boundary(byte_idx);
        self.cursor = clamped;
        if !keep_anchor {
            self.anchor = clamped;
        }
    }

    fn snap_boundary(&self, mut idx: usize) -> usize {
        idx = idx.min(self.value.len());
        while idx > 0 && !self.value.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    fn prev_char_boundary(&self, idx: usize) -> usize {
        let idx = self.snap_boundary(idx);
        if idx == 0 {
            return 0;
        }
        self.value[..idx]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn next_char_boundary(&self, idx: usize) -> usize {
        let idx = self.snap_boundary(idx);
        if idx >= self.value.len() {
            return self.value.len();
        }
        let ch_len = self.value[idx..].chars().next().map_or(0, char::len_utf8);
        (idx + ch_len).min(self.value.len())
    }

    pub fn delete_selection(&mut self) -> bool {
        if !self.has_selection() {
            return false;
        }
        let range = self.selection();
        self.value.replace_range(range.clone(), "");
        self.cursor = range.start;
        self.anchor = range.start;
        true
    }

    pub fn insert_str(&mut self, s: &str) -> bool {
        if s.is_empty() {
            return false;
        }
        self.delete_selection();
        let idx = self.snap_boundary(self.cursor);
        self.value.insert_str(idx, s);
        self.cursor = idx + s.len();
        self.anchor = self.cursor;
        true
    }

    pub fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let cur = self.snap_boundary(self.cursor);
        if cur == 0 {
            return false;
        }
        let prev = self.prev_char_boundary(cur);
        self.value.replace_range(prev..cur, "");
        self.cursor = prev;
        self.anchor = prev;
        true
    }

    pub fn delete_forward(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let cur = self.snap_boundary(self.cursor);
        if cur >= self.value.len() {
            return false;
        }
        let next = self.next_char_boundary(cur);
        self.value.replace_range(cur..next, "");
        self.cursor = cur;
        self.anchor = cur;
        true
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend && self.has_selection() {
            let start = self.selection().start;
            self.cursor = start;
            self.anchor = start;
            return;
        }
        let next = self.prev_char_boundary(self.cursor);
        self.set_cursor(next, extend);
    }

    pub fn move_right(&mut self, extend: bool) {
        if !extend && self.has_selection() {
            let end = self.selection().end;
            self.cursor = end;
            self.anchor = end;
            return;
        }
        let next = self.next_char_boundary(self.cursor);
        self.set_cursor(next, extend);
    }

    pub fn move_home(&mut self, extend: bool) {
        self.set_cursor(0, extend);
    }

    pub fn move_end(&mut self, extend: bool) {
        self.set_cursor(self.value.len(), extend);
    }

    pub fn display_text_with_ime(&self) -> (String, usize, usize) {
        if self.ime_preedit.is_empty() {
            return (self.value.clone(), self.cursor, self.cursor);
        }
        let idx = self.snap_boundary(self.cursor);
        let mut combined = String::with_capacity(self.value.len() + self.ime_preedit.len());
        combined.push_str(&self.value[..idx]);
        combined.push_str(&self.ime_preedit);
        combined.push_str(&self.value[idx..]);
        (combined, idx, idx + self.ime_preedit.len())
    }
}

#[cfg(windows)]
pub fn read_clipboard_text() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let result = if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                None
            } else {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 65536 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = String::from_utf16_lossy(slice);
                let _ = GlobalUnlock(handle);
                Some(text)
            }
        } else {
            None
        };
        let _ = CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
pub fn read_clipboard_text() -> Option<String> {
    None
}

#[cfg(windows)]
pub mod ime {
    use windows_sys::Win32::Foundation::{HWND, POINT};

    const CFS_POINT: u32 = 0x0002;
    const GCS_COMPSTR: u32 = 0x0008;

    #[repr(C)]
    struct CompositionForm {
        dw_style: u32,
        pt_current_pos: POINT,
        rc_area: [i32; 4],
    }

    #[link(name = "imm32")]
    unsafe extern "system" {
        fn ImmGetContext(hwnd: HWND) -> isize;
        fn ImmReleaseContext(hwnd: HWND, himc: isize) -> i32;
        fn ImmSetCompositionWindow(himc: isize, lpcompform: *const CompositionForm) -> i32;
        fn ImmGetCompositionStringW(
            himc: isize,
            dwindex: u32,
            lpbuf: *mut core::ffi::c_void,
            dwbuflen: u32,
        ) -> i32;
    }

    pub fn position_candidate_window(hwnd: HWND, x_px: i32, y_px: i32) {
        unsafe {
            let himc = ImmGetContext(hwnd);
            if himc == 0 {
                return;
            }
            let form = CompositionForm {
                dw_style: CFS_POINT,
                pt_current_pos: POINT { x: x_px, y: y_px },
                rc_area: [0; 4],
            };
            let _ = ImmSetCompositionWindow(himc, &form);
            let _ = ImmReleaseContext(hwnd, himc);
        }
    }

    pub fn read_composition_string(hwnd: HWND) -> Option<String> {
        unsafe {
            let himc = ImmGetContext(hwnd);
            if himc == 0 {
                return None;
            }
            let bytes = ImmGetCompositionStringW(himc, GCS_COMPSTR, std::ptr::null_mut(), 0);
            let res = if bytes > 0 {
                let mut buf = vec![0u16; (bytes as usize) / 2];
                let read = ImmGetCompositionStringW(
                    himc,
                    GCS_COMPSTR,
                    buf.as_mut_ptr().cast(),
                    bytes as u32,
                );
                if read > 0 {
                    buf.truncate((read as usize) / 2);
                    Some(String::from_utf16_lossy(&buf))
                } else {
                    Some(String::new())
                }
            } else {
                Some(String::new())
            };
            let _ = ImmReleaseContext(hwnd, himc);
            res
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_input_handles_cjk_selection_and_backspace_safely() {
        let mut ti = TextInput::new("你好Conduit");
        ti.backspace();
        assert_eq!(ti.value, "你好Condui");
        ti.move_home(false);
        ti.move_right(true);
        assert_eq!(ti.selected_text(), "你");
        ti.insert_str("您");
        assert_eq!(ti.value, "您好Condui");
        ti.select_all();
        ti.delete_selection();
        assert!(ti.value.is_empty());
    }
}
