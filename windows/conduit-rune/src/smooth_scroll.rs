//! Smooth only notched-wheel steps. Trackpads keep their native precise deltas.
//! Rune's bounded glide owns frames and becomes completely idle at its destination.
//! Provides a Fluent-styled interactive vertical scrollbar for fast dragging and track jumps.

use rune::{Color, Cx, Drag, El, Live, Phase, ScrollPos, Tx, WheelEvent, col, el};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TRACK_WIDTH: f32 = 12.0;
const THUMB_WIDTH: f32 = 5.0;
const THUMB_X: f32 = 3.5;
const TRACK_INSET_Y: f32 = 6.0;
const MIN_THUMB_HEIGHT: f32 = 30.0;
const FALLBACK_TRACK_HEIGHT: f32 = 360.0;

#[derive(Clone, Copy)]
pub struct ScrollbarStyle {
    pub thumb: Color,
    pub thumb_hover: Color,
    pub thumb_press: Color,
    pub track_hover: Color,
}

struct Position {
    current: ScrollPos,
    track_h: f32,
    target: Option<f32>,
    last_input: Option<Instant>,
    direction: f32,
    drag_start_offset: f32,
    thumb_rect: Live<[f32; 4]>,
    thumb_opacity: Live<f32>,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            current: ScrollPos::default(),
            track_h: 0.0,
            target: None,
            last_input: None,
            direction: 0.0,
            drag_start_offset: 0.0,
            thumb_rect: Live::new([THUMB_X, 0.0, THUMB_WIDTH, 0.0]),
            thumb_opacity: Live::new(0.0),
        }
    }
}

fn wheel_delta_y(event: WheelEvent) -> f32 {
    // winit on Windows reports 1.0 LineDelta per wheel notch and rune scales LineDelta by 40pt;
    // multiply notched steps up to standard 3-line (120pt) Windows wheel distance.
    if !event.precise && event.dy.abs() <= 80.0 {
        event.dy * 3.0
    } else {
        event.dy
    }
}

impl Position {
    fn cancel_glide(&mut self) {
        self.target = None;
        self.last_input = None;
    }

    fn metrics(&self, explicit_track_h: f32) -> Option<(f32, f32, f32, f32)> {
        let max_y = self.current.max[1].max(0.0);
        let track_h = if explicit_track_h > 0.0 {
            explicit_track_h
        } else if self.track_h > 0.0 {
            self.track_h
        } else {
            FALLBACK_TRACK_HEIGHT
        };
        if max_y <= 0.5 || track_h <= 12.0 {
            return None;
        }
        let view_h = track_h + TRACK_INSET_Y * 2.0;
        let content_h = (view_h + max_y).max(view_h + 1.0);
        let min_thumb = MIN_THUMB_HEIGHT.min(track_h * 0.5).max(12.0);
        let thumb_h = ((view_h / content_h) * track_h).clamp(min_thumb, track_h);
        let travel = (track_h - thumb_h).max(0.0);
        let ratio = (self.current.offset[1] / max_y).clamp(0.0, 1.0);
        let thumb_y = ratio * travel;
        Some((thumb_y, thumb_h, travel, max_y))
    }

    fn sync_thumb(&self) {
        if let Some((thumb_y, thumb_h, _, _)) = self.metrics(self.track_h) {
            self.thumb_rect
                .set([THUMB_X, thumb_y, THUMB_WIDTH, thumb_h]);
            self.thumb_opacity.set(1.0);
        } else {
            self.thumb_rect.set([THUMB_X, 0.0, THUMB_WIDTH, 0.0]);
            self.thumb_opacity.set(0.0);
        }
    }

    fn target_for(&mut self, event: WheelEvent, now: Instant) -> Option<f32> {
        if event.precise
            || event.mods.ctrl
            || event.mods.cmd
            || event.mods.shift
            || !event.dy.is_finite()
            || event.dy == 0.0
            || event.dx.abs() > event.dy.abs()
        {
            self.cancel_glide();
            return None;
        }
        let max = self.current.max[1].max(0.0);
        if max == 0.0 {
            return None;
        }
        let dy = wheel_delta_y(event);
        let direction = -dy.signum();
        let continuing = self.direction == direction
            && (self.target.is_some()
                || self.last_input.is_some_and(|last| {
                    now.saturating_duration_since(last) < Duration::from_millis(500)
                }));
        // A reversal starts from the presented offset, not the unconsumed old target.
        let from = if continuing {
            self.target.unwrap_or(self.current.offset[1])
        } else {
            self.current.offset[1]
        };
        let next = (from - dy).clamp(0.0, max);
        self.last_input = Some(now);
        self.direction = direction;
        self.target = Some(next);
        Some(next)
    }
}

#[derive(Clone, Default)]
pub struct SmoothScroll(Arc<Mutex<BTreeMap<String, Position>>>);

impl SmoothScroll {
    pub fn reset(&self) {
        if let Ok(mut state) = self.0.lock() {
            for pos in state.values_mut() {
                pos.cancel_glide();
            }
        }
    }

    pub fn viewport<S: 'static>(&self, element: El, key: String, enabled: bool) -> El {
        let observe = self.0.clone();
        let observe_key = key.clone();
        let input = self.0.clone();
        element
            .on_scroll_offset(move |pos: ScrollPos| {
                if let Ok(mut state) = observe.lock() {
                    let entry = state.entry(observe_key.clone()).or_default();
                    entry.current = pos;
                    if let Some(target) = entry.target {
                        let target = target.clamp(0.0, pos.max[1].max(0.0));
                        entry.target = ((target - pos.offset[1]).abs() > 0.5).then_some(target);
                    }
                    entry.sync_thumb();
                }
            })
            .on_wheel(move |_: &mut S, event, tx| {
                if !enabled {
                    return false;
                }
                let Ok(mut state) = input.lock() else {
                    return false;
                };
                let entry = state.entry(key.clone()).or_default();
                let Some(target) = entry.target_for(event, Instant::now()) else {
                    return false;
                };
                // The runtime respects reduced motion and clamps after layout/content changes.
                tx.scroll_to(key.clone(), 0.0, target);
                tx.live_only();
                true
            })
    }

    pub fn viewport_with_scrollbar<S: 'static>(
        &self,
        element: El,
        key: String,
        enabled: bool,
        cx: &mut Cx<S>,
        style: ScrollbarStyle,
    ) -> El {
        let track_key = format!("{key}-scrollbar");
        let thumb_key = format!("{key}-scrollbar-thumb");
        let measured_track_h = cx.layout_size(&track_key).map(|s| s[1]).unwrap_or(0.0);
        let (thumb_rect, thumb_opacity) = if let Ok(mut state) = self.0.lock() {
            let entry = state.entry(key.clone()).or_default();
            if measured_track_h > 0.0 && (entry.track_h - measured_track_h).abs() > 0.25 {
                entry.track_h = measured_track_h;
                entry.sync_thumb();
            }
            (entry.thumb_rect.clone(), entry.thumb_opacity.clone())
        } else {
            (Live::new([THUMB_X, 0.0, THUMB_WIDTH, 0.0]), Live::new(0.0))
        };
        let initial_rect = thumb_rect.get();
        let initial_opacity = thumb_opacity.get();

        let scrollable = self.viewport::<S>(element, key.clone(), enabled);
        let thumb = el()
            .key(thumb_key)
            .absolute(initial_rect[0], initial_rect[1])
            .size(
                initial_rect[2].max(THUMB_WIDTH),
                initial_rect[3].max(MIN_THUMB_HEIGHT),
            )
            .opacity(initial_opacity)
            .radius(THUMB_WIDTH * 0.5)
            .continuous_corners()
            .fill(style.thumb)
            .hover(style.thumb_hover)
            .press(style.thumb_press)
            .live_rect(&thumb_rect)
            .live_opacity(&thumb_opacity);

        let drag_state = self.0.clone();
        let drag_key = key.clone();
        let track = el()
            .key(track_key)
            .pin(None, Some(TRACK_INSET_Y), Some(2.0), Some(TRACK_INSET_Y))
            .w(TRACK_WIDTH)
            .radius(TRACK_WIDTH * 0.5)
            .continuous_corners()
            .hover(style.track_hover)
            .role("scrollbar")
            .label("Vertical scroll bar")
            .child(thumb)
            .on_drag(move |_: &mut S, drag: &mut Drag, tx: &mut Tx| {
                tx.live_only();
                let Ok(mut state) = drag_state.lock() else {
                    return;
                };
                let entry = state.entry(drag_key.clone()).or_default();
                if drag.h > 0.0 {
                    entry.track_h = drag.h;
                }
                let Some((thumb_y, thumb_h, travel, max_y)) = entry.metrics(drag.h) else {
                    return;
                };
                match drag.phase {
                    Phase::Down => {
                        entry.drag_start_offset = entry.current.offset[1];
                        if drag.y >= thumb_y - 6.0 && drag.y <= thumb_y + thumb_h + 6.0 {
                            drag.data = drag.y - thumb_y;
                        } else {
                            drag.data = thumb_h * 0.5;
                            let target = if travel > 0.0 {
                                ((drag.y - drag.data).clamp(0.0, travel) / travel) * max_y
                            } else {
                                0.0
                            };
                            entry.cancel_glide();
                            entry.current.offset[1] = target;
                            entry.sync_thumb();
                            tx.scroll_to_y(drag_key.clone(), target);
                            tx.instant();
                        }
                    }
                    Phase::Move => {
                        let target = if travel > 0.0 {
                            ((drag.y - drag.data).clamp(0.0, travel) / travel) * max_y
                        } else {
                            0.0
                        };
                        entry.cancel_glide();
                        entry.current.offset[1] = target;
                        entry.sync_thumb();
                        tx.scroll_to_y(drag_key.clone(), target);
                        tx.instant();
                    }
                    Phase::Up => {
                        if drag.cancelled() {
                            let target = entry.drag_start_offset;
                            entry.cancel_glide();
                            entry.current.offset[1] = target;
                            entry.sync_thumb();
                            tx.scroll_to_y(drag_key.clone(), target);
                            tx.instant();
                        }
                    }
                }
            });

        col()
            .key(format!("{key}-container"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(scrollable)
            .child(track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime, ScrollSpec, col, el};

    struct State {
        scroll: SmoothScroll,
        enabled: bool,
        content_h: f32,
        with_bar: bool,
    }
    fn test_style() -> ScrollbarStyle {
        ScrollbarStyle {
            thumb: Color::WHITE.alpha(0.35),
            thumb_hover: Color::WHITE.alpha(0.24),
            thumb_press: Color::WHITE.alpha(0.55),
            track_hover: Color::WHITE.alpha(0.05),
        }
    }
    fn view(s: &State, cx: &mut Cx<State>) -> El {
        let inner = col()
            .key("viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(el().key("content").w_full().h(s.content_h));
        if s.with_bar {
            col()
                .size(300.0, 200.0)
                .child(s.scroll.viewport_with_scrollbar::<State>(
                    inner,
                    "viewport".into(),
                    s.enabled,
                    cx,
                    test_style(),
                ))
        } else {
            col().size(300.0, 200.0).child(s.scroll.viewport::<State>(
                inner,
                "viewport".into(),
                s.enabled,
            ))
        }
    }
    fn rig(enabled: bool) -> Runtime<State> {
        let mut rt = Runtime::new(
            State {
                scroll: SmoothScroll::default(),
                enabled,
                content_h: 1200.0,
                with_bar: false,
            },
            view,
            (300.0, 200.0),
            Env::default(),
        );
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        rt
    }
    fn offset(rt: &Runtime<State>) -> f32 {
        rt.state.scroll.0.lock().unwrap()["viewport"].current.offset[1]
    }

    #[test]
    fn notched_wheel_moves_over_multiple_frames_then_settles() {
        let mut rt = rig(true);
        rt.wheel_event(WheelEvent::new(0.0, -40.0).at(100.0, 100.0));
        rt.frame(1.0 / 60.0);
        let first = offset(&rt);
        assert!(first > 0.0 && first < 120.0, "first offset {first}");
        rt.frame(1.0 / 60.0);
        assert!(offset(&rt) > first && offset(&rt) < 120.0);
        for _ in 0..90 {
            rt.frame(1.0 / 60.0);
        }
        assert!((offset(&rt) - 120.0).abs() < 0.2);
        let end = offset(&rt);
        for _ in 0..5 {
            rt.frame(1.0 / 60.0);
            assert_eq!(offset(&rt), end);
        }
    }

    #[test]
    fn reset_preserves_scroll_bounds_when_returning_to_page() {
        let mut rt = rig(true);
        rt.state.scroll.reset();
        rt.wheel_event(WheelEvent::new(0.0, -40.0).at(100.0, 100.0));
        rt.frame(1.0 / 60.0);
        let first = offset(&rt);
        assert!(
            first > 0.0 && first < 120.0,
            "expected smooth glide after reset, got {first}"
        );
    }

    #[test]
    fn precise_input_and_disabled_smoothing_are_not_double_smoothed() {
        for (enabled, precise) in [(true, true), (false, false)] {
            let mut rt = rig(enabled);
            rt.wheel_event(
                WheelEvent::new(0.0, -75.0)
                    .at(100.0, 100.0)
                    .precise(precise),
            );
            rt.frame(1.0 / 60.0);
            assert!((offset(&rt) - 75.0).abs() < 0.1);
        }
    }

    #[test]
    fn reversal_uses_presented_position_and_targets_are_bounded() {
        let now = Instant::now();
        let mut position = ScrollPos::default();
        position.offset = [0.0, 200.0];
        position.max = [0.0, 1000.0];
        let mut p = Position {
            current: position,
            ..Default::default()
        };
        assert_eq!(p.target_for(WheelEvent::new(0.0, -120.0), now), Some(320.0));
        assert_eq!(p.target_for(WheelEvent::new(0.0, -120.0), now), Some(440.0));
        assert_eq!(p.target_for(WheelEvent::new(0.0, 120.0), now), Some(80.0));
        assert_eq!(p.target_for(WheelEvent::new(0.0, 5000.0), now), Some(0.0));
        assert_eq!(
            p.target_for(WheelEvent::new(0.0, -5000.0), now),
            Some(1000.0)
        );
    }

    #[test]
    fn scrollbar_renders_on_overflow_and_drags_instantly() {
        let mut rt = Runtime::new(
            State {
                scroll: SmoothScroll::default(),
                enabled: true,
                content_h: 1200.0,
                with_bar: true,
            },
            view,
            (300.0, 200.0),
            Env::default(),
        );
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let track = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("viewport-scrollbar"))
            .expect("scrollbar track");
        let thumb = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("viewport-scrollbar-thumb"))
            .expect("scrollbar thumb");
        assert!(thumb.rect[3] >= MIN_THUMB_HEIGHT && thumb.rect[3] < track.rect[3]);

        // Grab the thumb near its top and drag to the bottom of the track.
        let x = track.rect[0] + track.rect[2] * 0.5;
        let y0 = thumb.rect[1] + 8.0;
        let y1 = track.rect[1] + track.rect[3] - 2.0;
        rt.pointer_down(x, y0);
        rt.pointer_move(x, y1);
        rt.pointer_up(x, y1);
        rt.frame(1.0 / 60.0);
        assert!(
            offset(&rt) > 950.0,
            "expected fast jump near 1000, got {}",
            offset(&rt)
        );
    }

    #[test]
    fn scrollbar_hides_when_content_fits_viewport() {
        let mut rt = Runtime::new(
            State {
                scroll: SmoothScroll::default(),
                enabled: true,
                content_h: 120.0,
                with_bar: true,
            },
            view,
            (300.0, 200.0),
            Env::default(),
        );
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let thumb = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("viewport-scrollbar-thumb"))
            .expect("scrollbar thumb node");
        assert_eq!(thumb.rect[3], 0.0);
    }
}
