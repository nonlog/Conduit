//! Bounded, cancellable desktop Find My PC audible chime (zero resident threads).

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MIN_DURATION_SECS: u32 = 3;
pub const MAX_DURATION_SECS: u32 = 20;
pub const DEFAULT_DURATION_SECS: u32 = 12;

#[derive(Clone, Default)]
pub struct DesktopRinger {
    active_stop: Arc<std::sync::Mutex<Option<Arc<AtomicBool>>>>,
}

impl DesktopRinger {
    pub fn start(&self, duration_secs: u32) {
        self.stop();
        let secs = clamp_duration(duration_secs);
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.active_stop.lock() {
            *guard = Some(Arc::clone(&stop));
        }
        let _ = std::thread::Builder::new()
            .name("conduit-ring".into())
            .spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(u64::from(secs));
                while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
                    play_chime();
                    for _ in 0..8 {
                        if stop.load(Ordering::Acquire) || Instant::now() >= deadline {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(125));
                    }
                }
            });
    }

    pub fn stop(&self) {
        if let Ok(mut guard) = self.active_stop.lock() {
            if let Some(flag) = guard.take() {
                flag.store(true, Ordering::Release);
            }
        }
    }
}

pub fn clamp_duration(requested: u32) -> u32 {
    if requested == 0 {
        DEFAULT_DURATION_SECS
    } else {
        requested.clamp(MIN_DURATION_SECS, MAX_DURATION_SECS)
    }
}

#[cfg(windows)]
fn play_chime() {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBeep(utype: u32) -> i32;
    }
    const MB_ICONEXCLAMATION: u32 = 0x0000_0030;
    unsafe {
        let _ = MessageBeep(MB_ICONEXCLAMATION);
    }
}

#[cfg(not(windows))]
fn play_chime() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_ring_duration() {
        assert_eq!(clamp_duration(0), DEFAULT_DURATION_SECS);
        assert_eq!(clamp_duration(1), MIN_DURATION_SECS);
        assert_eq!(clamp_duration(99), MAX_DURATION_SECS);
        assert_eq!(clamp_duration(10), 10);
    }
}
