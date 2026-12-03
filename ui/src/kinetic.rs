//! Scrolling with the feel of GTK's own lists (Nautilus): a flick keeps coasting after the
//! fingers leave the touchpad, a wheel click glides instead of jumping, and pulling past
//! either end stretches the list, which springs back.
//!
//! WebKitGTK scrolls by fixed steps and has no overscroll, so the wheel is taken over for
//! the lists that ask for it. Everything else (keys, the scroll bar, scrollIntoView) still
//! scrolls the element itself; the next wheel turn starts from wherever it is.
//!
//! `Motion` holds the physics and knows nothing of the page. While the fingers are on a
//! touchpad the list is exactly where they put it, with no smoothing that would make it
//! lag; when the events stop, their rate is the speed at which the coasting starts. Only a
//! mouse wheel's clicks are turned into a glide.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlIFrameElement, WheelEvent, WheelEventInit};

/// A first event smaller than this (px) comes from fingers; a wheel click is larger.
const CLICK_PX: f64 = 40.0;
/// Events closer together than this (ms, on average) are a stream from a touchpad.
const STREAM_GAP: f64 = 25.0;
/// The fingers have left once nothing arrived for this long.
const RELEASE_MS: f64 = 40.0;
/// The rate of a stream is measured over this long.
const WINDOW_MS: f64 = 100.0;
/// With no event for this long (and longer than the stream's usual gap), the list moves on
/// at the stream's rate, so it does not stand still before the coasting starts.
const LATE_MS: f64 = 18.0;
/// Fading of the speed: after a flick, after a slow drag, after a wheel click.
const COAST_MS: f64 = 325.0;
const SETTLE_MS: f64 = 90.0;
const CLICK_MS: f64 = 100.0;
/// Faster than this (px/ms) at release, the list coasts.
const FLICK: f64 = 0.35;
/// A pixel is 1/this of a wheel "line" in line mode.
const LINE_PX: f64 = 40.0;
/// The most a list stretches, in px; the stretch approaches it smoothly.
const STRETCH: f64 = 80.0;
/// Spring back: angular frequency in rad/ms and damping ratio.
const OMEGA: f64 = 0.012;
const ZETA: f64 = 0.9;

#[derive(Default)]
struct Motion {
    /// Position, in scrollTop units, possibly beyond 0..=max.
    u: f64,
    /// Speed in px/ms.
    v: f64,
    /// Recent events as (time, px).
    samples: VecDeque<(f64, f64)>,
    /// A touchpad is being followed.
    tracking: bool,
    /// Distance moved ahead of the events while one was late; the next ones owe it.
    lead: f64,
    /// How the speed fades once nothing is followed.
    fade: f64,
    /// May this movement stretch the list at its ends? A wheel click may not.
    bounce: bool,
}

impl Motion {
    fn start(position: f64) -> Motion {
        Motion { u: position, fade: CLICK_MS, ..Motion::default() }
    }

    fn last_input(&self) -> f64 {
        self.samples.back().map_or(f64::MIN, |s| s.0)
    }

    /// Take in a wheel event of `px`, in a list that scrolls 0..=max.
    fn input(&mut self, now: f64, px: f64, max: f64) {
        // Turning the other way, or coming after a pause, is a new movement.
        if self.v * px < 0.0 {
            self.v = 0.0;
            self.lead = 0.0;
            self.samples.clear();
            self.tracking = false;
        }
        if now - self.last_input() > WINDOW_MS {
            self.lead = 0.0;
            self.samples.clear();
            self.tracking = false;
        }
        self.samples.push_back((now, px));
        while self.samples.len() > 2 && now - self.samples[0].0 > WINDOW_MS {
            self.samples.pop_front();
        }
        if !self.tracking {
            let stream = self.samples.len() >= 2 && self.gap() < STREAM_GAP;
            if px.abs() >= CLICK_PX && !stream {
                // A wheel click: a push that fades, covering exactly `px`.
                self.v += px / CLICK_MS;
                self.fade = CLICK_MS;
                return;
            }
            // Fingers. Whatever was still to be glided is covered at once.
            if stream {
                self.follow(self.v * self.fade, max);
            }
            self.tracking = true;
            self.bounce = true;
        }
        let owed = if self.lead * px > 0.0 { self.lead.abs().min(px.abs()) * px.signum() } else { 0.0 };
        self.lead -= owed;
        self.follow(px - owed, max);
        self.v = self.rate();
    }

    /// Move with the fingers; beyond an end the pull meets resistance.
    fn follow(&mut self, px: f64, max: f64) {
        let past = self.u - self.u.clamp(0.0, max);
        self.u += if past * px > 0.0 { px * 0.3 } else { px };
        self.u = self.u.clamp(-4.0 * STRETCH, max + 4.0 * STRETCH);
    }

    /// The average time between the recent events.
    fn gap(&self) -> f64 {
        match (self.samples.front(), self.samples.back()) {
            (Some(first), Some(last)) if self.samples.len() > 1 => (last.0 - first.0) / (self.samples.len() - 1) as f64,
            _ => f64::MAX,
        }
    }

    /// Pixels per ms of the recent stream.
    fn rate(&self) -> f64 {
        let (Some(first), Some(last)) = (self.samples.front(), self.samples.back()) else { return 0.0 };
        let travelled: f64 = self.samples.iter().skip(1).map(|s| s.1).sum();
        travelled / (last.0 - first.0).max(16.0)
    }

    /// Advance by `dt` ms to time `now`, in a list that scrolls 0..=max.
    /// Returns true once everything has come to rest.
    fn frame(&mut self, now: f64, dt: f64, max: f64) -> bool {
        if self.tracking && now - self.last_input() > RELEASE_MS {
            self.tracking = false;
            self.lead = 0.0;
            // Two events are too few to tell how fast the fingers were.
            self.v = if self.samples.len() >= 3 { self.rate() } else { 0.0 };
            self.fade = if self.v.abs() > FLICK { COAST_MS } else { SETTLE_MS };
        }
        let past = self.u - self.u.clamp(0.0, max);
        if self.tracking {
            // The events have already moved the list; only a late one is anticipated.
            if self.samples.len() >= 3 && now - self.last_input() > LATE_MS.max(1.5 * self.gap()) {
                let ahead = self.rate() * dt;
                self.lead += ahead;
                self.follow(ahead, max);
            }
        } else if past == 0.0 {
            let kept = (-dt / self.fade).exp();
            self.u += self.v * self.fade * (1.0 - kept);
            self.v *= kept;
        } else {
            // In small steps, so a late frame cannot make the spring overshoot wildly.
            let steps = (dt / 4.0).ceil();
            for _ in 0..steps as u32 {
                let h = dt / steps;
                let past = self.u - self.u.clamp(0.0, max);
                self.v += (-OMEGA * OMEGA * past - 2.0 * ZETA * OMEGA * self.v) * h;
                self.u += self.v * h;
            }
            self.fade = SETTLE_MS;
        }
        if !self.bounce {
            let clamped = self.u.clamp(0.0, max);
            if clamped != self.u {
                self.u = clamped;
                self.v = 0.0;
            }
        }
        self.u = self.u.clamp(-4.0 * STRETCH, max + 4.0 * STRETCH);
        let inside = self.u.clamp(0.0, max);
        let done = !self.tracking
            && now - self.last_input() > RELEASE_MS
            && (self.u - inside).abs() < 0.3
            && self.v.abs() < if self.u == inside { 0.02 } else { 0.005 };
        if done {
            self.u = inside;
            self.v = 0.0;
        }
        done
    }
}

/// How far a pull of `e` px is drawn: it grows ever more slowly towards `STRETCH`.
fn rubber(e: f64) -> f64 {
    e.signum() * STRETCH * (1.0 - (-e.abs() / STRETCH).exp())
}

/// The clock of animation frames, in ms.
fn clock() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

#[derive(Default)]
struct Run {
    motion: Motion,
    last_frame: f64,
    running: bool,
    stretched: bool,
}

/// Take over the wheel on `el`. Its first child, `.scroll-body`, is what gets stretched.
pub fn attach(el: HtmlElement) {
    let reduced = web_sys::window()
        .and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten())
        .is_some_and(|m| m.matches());
    if reduced {
        return;
    }
    let body: Option<HtmlElement> = el
        .query_selector(":scope > .scroll-body")
        .ok()
        .flatten()
        .and_then(|b| b.dyn_into().ok());
    let run = Rc::new(RefCell::new(Run::default()));
    let frame: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
    let next = |frame: &Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>| {
        if let (Some(window), Some(callback)) = (web_sys::window(), frame.borrow().as_ref()) {
            let _ = window.request_animation_frame(callback.as_ref().unchecked_ref());
        }
    };

    let step = {
        let (el, run, frame) = (el.clone(), run.clone(), frame.clone());
        move |now: f64| {
            let mut r = run.borrow_mut();
            let dt = (now - r.last_frame).clamp(1.0, 50.0);
            r.last_frame = now;
            let max = f64::from((el.scroll_height() - el.client_height()).max(0));
            let done = r.motion.frame(now, dt, max);
            let inside = r.motion.u.clamp(0.0, max);
            // One write per frame, fractions included. The content is only transformed
            // while the list is stretched past an end.
            el.scroll_to_with_x_and_y(f64::from(el.scroll_left()), inside);
            if let Some(body) = &body {
                let past = r.motion.u - inside;
                if past != 0.0 {
                    let _ = body.style().set_property("transform", &format!("translate3d(0,{:.2}px,0)", -rubber(past)));
                    r.stretched = true;
                } else if r.stretched {
                    let _ = body.style().remove_property("transform");
                    r.stretched = false;
                }
            }
            r.running = !done;
            drop(r);
            if !done {
                next(&frame);
            }
        }
    };
    *frame.borrow_mut() = Some(Closure::new(step));

    let on_wheel = {
        let (el, run, frame) = (el.clone(), run.clone(), frame.clone());
        Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
            let (dx, dy) = (e.delta_x(), e.delta_y());
            // Zoom, sideways scrolling and events something else has handled are left alone.
            if e.ctrl_key() || e.default_prevented() || dy == 0.0 || dx.abs() > dy.abs() {
                return;
            }
            let px = match e.delta_mode() {
                1 => dy * LINE_PX,
                2 => dy * f64::from(el.client_height()),
                _ => dy,
            };
            e.prevent_default();
            let now = clock();
            let mut r = run.borrow_mut();
            let start = !r.running;
            if start {
                r.motion = Motion::start(f64::from(el.scroll_top()));
                r.last_frame = now;
                r.running = true;
            }
            let max = f64::from((el.scroll_height() - el.client_height()).max(0));
            r.motion.input(now, px, max);
            drop(r);
            if start {
                next(&frame);
            }
        })
    };
    let _ = el.add_event_listener_with_callback("wheel", on_wheel.as_ref().unchecked_ref());
    // The list lives as long as the window; its listeners go with it.
    on_wheel.forget();
    std::mem::forget(frame);
}

/// A wheel turned over a message's frame goes to the frame's own document, which does not
/// scroll (the frame is as tall as the message). Hand it to the frame element instead, so
/// the pane around it scrolls and stretches like the lists do.
pub fn forward_wheel(frame: &HtmlIFrameElement) {
    let Some(inner) = frame.content_document() else { return };
    let target = frame.clone();
    let hand_over = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
        if e.ctrl_key() {
            return;
        }
        let init = WheelEventInit::new();
        init.set_bubbles(true);
        init.set_cancelable(true);
        init.set_delta_x(e.delta_x());
        init.set_delta_y(e.delta_y());
        init.set_delta_mode(e.delta_mode());
        let Ok(copy) = WheelEvent::new_with_event_init_dict("wheel", &init) else { return };
        let _ = target.dispatch_event(&copy);
        if copy.default_prevented() {
            e.prevent_default();
        }
    });
    let _ = inner.add_event_listener_with_callback("wheel", hand_over.as_ref().unchecked_ref());
    // The listener belongs to the message's document and goes with it.
    hand_over.forget();
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1000.0 / 60.0;

    /// Run events (time, px) through the physics at 60 frames a second; the position of every frame.
    fn play(events: &[(f64, f64)], start: f64, max: f64) -> Vec<(f64, f64)> {
        let mut motion = Motion::start(start);
        let (mut pending, mut now, mut out) = (events.iter().peekable(), 0.0, Vec::new());
        loop {
            now += FRAME;
            while let Some(&&(at, px)) = pending.peek().filter(|e| e.0 <= now) {
                motion.input(at, px, max);
                pending.next();
            }
            let done = motion.frame(now, FRAME, max);
            out.push((now, motion.u));
            if (done && pending.peek().is_none()) || now > 10_000.0 {
                return out;
            }
        }
    }

    /// A touchpad moving at 1 px/ms, its events unevenly spaced.
    fn touchpad(until: f64, sign: f64) -> Vec<(f64, f64)> {
        let (mut at, mut out) = (0.0, Vec::new());
        for gap in [7.0, 11.0, 8.0, 13.0, 6.0].iter().cycle() {
            at += gap;
            if at > until {
                break;
            }
            out.push((at, sign * gap));
        }
        out
    }

    #[test]
    fn the_list_is_where_the_fingers_put_it() {
        let mut motion = Motion::start(0.0);
        let mut sent = 0.0;
        for (at, px) in touchpad(400.0, 1.0) {
            motion.input(at, px, 100_000.0);
            sent += px;
            // At once, from the very first event, and without waiting for a frame.
            assert!((motion.u - sent).abs() < 0.001, "{at}: {} instead of {sent}", motion.u);
        }
    }

    #[test]
    fn a_flick_coasts_on_without_a_hitch() {
        let frames = play(&touchpad(400.0, 1.0), 0.0, 100_000.0);
        let steps: Vec<(f64, f64)> = frames.windows(2).map(|w| (w[1].0, w[1].1 - w[0].1)).collect();
        // After the fingers leave: no standstill while that is noticed, then the speed only falls.
        let after: Vec<_> = steps.iter().filter(|s| s.0 > 420.0).collect();
        for step in after.iter().take(5) {
            assert!(step.1 > 0.6 * FRAME && step.1 < 1.3 * FRAME, "{}: {}", step.0, step.1);
        }
        for pair in after.windows(2) {
            assert!(pair[1].1 <= pair[0].1 * 1.15 + 0.01, "{}: speeds up {} -> {}", pair[1].0, pair[0].1, pair[1].1);
        }
        let total = frames.last().unwrap().1;
        assert!(total > 600.0 && total < 900.0, "{total}");
    }

    #[test]
    fn a_fast_flick_loses_none_of_its_first_event() {
        let mut motion = Motion::start(0.0);
        motion.input(0.0, 60.0, 10_000.0);
        motion.input(8.0, 60.0, 10_000.0);
        assert!((motion.u - 120.0).abs() < 0.001, "{}", motion.u);
    }

    #[test]
    fn a_wheel_click_covers_its_distance_and_stops_at_the_ends() {
        let end = play(&[(1.0, 100.0)], 500.0, 10_000.0).last().unwrap().1;
        assert!((end - 600.0).abs() < 3.0, "{end}");
        assert!(play(&[(1.0, -100.0)], 20.0, 10_000.0).iter().all(|f| f.1 >= 0.0));
    }

    #[test]
    fn a_flick_into_the_top_stretches_and_springs_back() {
        let frames = play(&touchpad(200.0, -1.0), 60.0, 10_000.0);
        let lowest = frames.iter().map(|f| f.1).fold(0.0, f64::min);
        assert!(lowest < -10.0 && lowest >= -4.0 * STRETCH, "{lowest}");
        assert_eq!(frames.last().unwrap().1, 0.0);
        assert!(frames.last().unwrap().0 < 2_000.0);
    }
}
