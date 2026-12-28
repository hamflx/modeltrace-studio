use std::cell::RefCell;
use std::rc::Rc;

use crate::reactive::{ReactiveRuntime, Scope, Signal};
use crate::style::Color;
use crate::ui_update::UiUpdateHost;

/// Curated spring physics presets for common UI interactions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpringPreset {
    /// Crisp interactive switches, buttons, and focus indicators.
    Snappy,
    /// Smooth panels, progress bars, and modal transitions.
    Smooth,
    /// Playful slight overshoot for badges/popovers.
    Bouncy,
    /// Slow, gentle ambient motion.
    Gentle,
}

impl SpringPreset {
    pub const fn params(self) -> (f32, f32) {
        match self {
            SpringPreset::Snappy => (420.0, 30.0),
            SpringPreset::Smooth => (260.0, 26.0),
            SpringPreset::Bouncy => (340.0, 18.0),
            SpringPreset::Gentle => (140.0, 20.0),
        }
    }
}

/// Easing curves for time-based tween animations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Linear,
    EaseOutCubic,
    EaseInOutCubic,
    EaseOutBack,
}

impl Easing {
    pub fn eval(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseOutCubic => {
                let u = 1.0 - t;
                1.0 - u * u * u
            }
            Easing::EaseInOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
                }
            }
            Easing::EaseOutBack => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2)
            }
        }
    }
}

enum AnimKind {
    Spring {
        stiffness: f32,
        damping: f32,
        velocity: f32,
    },
    Tween {
        duration: f32,
        elapsed: f32,
        start: f32,
        easing: Easing,
    },
}

struct AnimEntry {
    signal: Signal<f32>,
    current: f32,
    target: f32,
    active: bool,
    kind: AnimKind,
}

struct ClockInner {
    entries: Vec<Option<AnimEntry>>,
    free: Vec<usize>,
}

/// On-demand frame-driven animation engine supporting damped springs and eased tweens.
///
/// Only requests redraws while at least one animation is actively converging,
/// keeping idle CPU usage at 0%.
#[derive(Clone)]
pub struct AnimationClock {
    inner: Rc<RefCell<ClockInner>>,
    runtime: ReactiveRuntime,
    ui_updates: UiUpdateHost,
}

/// A reactive animated `f32` value backed by a `Signal<f32>`.
#[derive(Clone)]
pub struct AnimatedValue {
    id: usize,
    signal: Signal<f32>,
    clock: AnimationClock,
}

impl AnimationClock {
    pub fn new(runtime: ReactiveRuntime, ui_updates: UiUpdateHost) -> Self {
        Self {
            inner: Rc::new(RefCell::new(ClockInner {
                entries: Vec::new(),
                free: Vec::new(),
            })),
            runtime,
            ui_updates,
        }
    }

    /// Create a spring-driven animated value owned by `scope`.
    ///
    /// Typical snappy UI values: `stiffness = 380.0, damping = 28.0`.
    pub fn create_spring(
        &self,
        scope: &Scope,
        initial: f32,
        stiffness: f32,
        damping: f32,
    ) -> AnimatedValue {
        self.insert_entry(
            scope,
            initial,
            AnimKind::Spring {
                stiffness: stiffness.max(1.0),
                damping: damping.max(1.0),
                velocity: 0.0,
            },
        )
    }

    /// Create a spring using a curated [`SpringPreset`].
    pub fn create_spring_preset(
        &self,
        scope: &Scope,
        initial: f32,
        preset: SpringPreset,
    ) -> AnimatedValue {
        let (stiffness, damping) = preset.params();
        self.create_spring(scope, initial, stiffness, damping)
    }

    /// Create a smoothly animated [`Color`] driven by four synchronized springs.
    pub fn create_color_spring(
        &self,
        scope: &Scope,
        initial: Color,
        preset: SpringPreset,
    ) -> AnimatedColor {
        let (s, d) = preset.params();
        AnimatedColor {
            r: self.create_spring(scope, initial.r, s, d),
            g: self.create_spring(scope, initial.g, s, d),
            b: self.create_spring(scope, initial.b, s, d),
            a: self.create_spring(scope, initial.a, s, d),
        }
    }

    /// Create an eased duration tween owned by `scope`.
    pub fn create_tween(
        &self,
        scope: &Scope,
        initial: f32,
        duration_secs: f32,
        easing: Easing,
    ) -> AnimatedValue {
        self.insert_entry(
            scope,
            initial,
            AnimKind::Tween {
                duration: duration_secs.max(0.001),
                elapsed: 0.0,
                start: initial,
                easing,
            },
        )
    }

    fn insert_entry(&self, scope: &Scope, initial: f32, kind: AnimKind) -> AnimatedValue {
        let signal = scope.create_signal(initial);
        let entry = AnimEntry {
            signal: signal.clone(),
            current: initial,
            target: initial,
            active: false,
            kind,
        };

        let id = {
            let mut inner = self.inner.borrow_mut();
            if let Some(idx) = inner.free.pop() {
                inner.entries[idx] = Some(entry);
                idx
            } else {
                let idx = inner.entries.len();
                inner.entries.push(Some(entry));
                idx
            }
        };

        let inner_cleanup = self.inner.clone();
        scope.on_cleanup(move || {
            let mut inner = inner_cleanup.borrow_mut();
            if let Some(slot) = inner.entries.get_mut(id) {
                if slot.take().is_some() {
                    inner.free.push(id);
                }
            }
        });

        AnimatedValue {
            id,
            signal,
            clock: self.clone(),
        }
    }

    /// Advance all active animations by `dt_secs`.
    ///
    /// Returns `true` if any animation is still running and needs another frame.
    pub fn tick(&self, dt_secs: f32) -> bool {
        let dt = dt_secs.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return self.has_active();
        }

        let mut updates: Vec<(Signal<f32>, f32)> = Vec::new();
        let mut any_active = false;

        {
            let mut inner = self.inner.borrow_mut();
            for slot in inner.entries.iter_mut() {
                let Some(entry) = slot.as_mut() else {
                    continue;
                };
                if !entry.active {
                    continue;
                }

                match &mut entry.kind {
                    AnimKind::Spring {
                        stiffness,
                        damping,
                        velocity,
                    } => {
                        // Sub-step integration for unconditionally smooth high-stiffness springs.
                        let steps = 2;
                        let h = dt / steps as f32;
                        for _ in 0..steps {
                            let force = -(*stiffness) * (entry.current - entry.target);
                            let damper = -(*damping) * (*velocity);
                            *velocity += (force + damper) * h;
                            entry.current += (*velocity) * h;
                        }

                        if (entry.current - entry.target).abs() < 0.0015
                            && velocity.abs() < 0.01
                        {
                            entry.current = entry.target;
                            *velocity = 0.0;
                            entry.active = false;
                        } else {
                            any_active = true;
                        }
                    }
                    AnimKind::Tween {
                        duration,
                        elapsed,
                        start,
                        easing,
                    } => {
                        *elapsed += dt;
                        let frac = (*elapsed / *duration).clamp(0.0, 1.0);
                        let eased = easing.eval(frac);
                        entry.current = *start + (entry.target - *start) * eased;
                        if frac >= 1.0 {
                            entry.current = entry.target;
                            entry.active = false;
                        } else {
                            any_active = true;
                        }
                    }
                }

                updates.push((entry.signal.clone(), entry.current));
            }
        }

        if !updates.is_empty() {
            self.runtime.batch(|| {
                for (sig, val) in updates {
                    sig.set_if_changed(val);
                }
            });
        }

        any_active
    }

    pub fn has_active(&self) -> bool {
        self.inner
            .borrow()
            .entries
            .iter()
            .flatten()
            .any(|e| e.active)
    }

    pub fn active_count(&self) -> usize {
        self.inner
            .borrow()
            .entries
            .iter()
            .flatten()
            .filter(|e| e.active)
            .count()
    }

    pub fn live_count(&self) -> usize {
        self.inner.borrow().entries.iter().flatten().count()
    }
}

impl AnimatedValue {
    /// Read the current interpolated value, subscribing the active effect.
    pub fn get(&self) -> f32 {
        self.signal.get()
    }

    /// Access the backing `Signal<f32>`.
    pub fn signal(&self) -> Signal<f32> {
        self.signal.clone()
    }

    /// Animate smoothly toward `target`.
    pub fn set_target(&self, target: f32) {
        let started = {
            let mut inner = self.clock.inner.borrow_mut();
            let Some(Some(entry)) = inner.entries.get_mut(self.id) else {
                return;
            };
            if (entry.target - target).abs() < 1e-5 && !entry.active {
                return;
            }
            if (entry.current - target).abs() < 1e-4 && !entry.active {
                entry.target = target;
                entry.current = target;
                false
            } else {
                entry.target = target;
                entry.active = true;
                if let AnimKind::Tween { elapsed, start, .. } = &mut entry.kind {
                    *start = entry.current;
                    *elapsed = 0.0;
                }
                true
            }
        };

        if started {
            self.clock.ui_updates.request_redraw();
        }
    }

    /// Immediately jump to `value` without animation.
    pub fn snap_to(&self, value: f32) {
        {
            let mut inner = self.clock.inner.borrow_mut();
            if let Some(Some(entry)) = inner.entries.get_mut(self.id) {
                entry.current = value;
                entry.target = value;
                entry.active = false;
                if let AnimKind::Spring { velocity, .. } = &mut entry.kind {
                    *velocity = 0.0;
                }
            }
        }
        self.signal.set_if_changed(value);
    }
}

/// Smoothly animated reactive RGBA color.
#[derive(Clone)]
pub struct AnimatedColor {
    r: AnimatedValue,
    g: AnimatedValue,
    b: AnimatedValue,
    a: AnimatedValue,
}

impl AnimatedColor {
    pub fn get(&self) -> Color {
        Color::rgba(self.r.get(), self.g.get(), self.b.get(), self.a.get())
    }

    pub fn set_target(&self, target: Color) {
        self.r.set_target(target.r);
        self.g.set_target(target.g);
        self.b.set_target(target.b);
        self.a.set_target(target.a);
    }

    pub fn snap_to(&self, value: Color) {
        self.r.snap_to(value.r);
        self.g.snap_to(value.g);
        self.b.snap_to(value.b);
        self.a.snap_to(value.a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_update::UiUpdateQueue;
    use crate::window::WindowHandle;

    fn make_clock() -> (ReactiveRuntime, AnimationClock) {
        let rt = ReactiveRuntime::new();
        let queue = Rc::new(RefCell::new(UiUpdateQueue::new()));
        let host = UiUpdateHost::new(queue, WindowHandle::headless(400, 300, 1.0));
        let clock = AnimationClock::new(rt.clone(), host);
        (rt, clock)
    }

    #[test]
    fn spring_converges_and_goes_idle() {
        let (rt, clock) = make_clock();
        let scope = rt.root_scope();
        let anim = clock.create_spring(&scope, 0.0, 400.0, 30.0);

        assert_eq!(clock.active_count(), 0);
        anim.set_target(1.0);
        assert_eq!(clock.active_count(), 1);

        for _ in 0..120 {
            if !clock.tick(1.0 / 60.0) {
                break;
            }
        }

        assert!((anim.get() - 1.0).abs() < 1e-4);
        assert_eq!(clock.active_count(), 0);
    }

    #[test]
    fn tween_eases_and_scope_disposal_frees_entry() {
        let (rt, clock) = make_clock();
        let child = rt.create_child_scope(rt.root_scope().id());
        let anim = clock.create_tween(&child, 0.0, 0.2, Easing::EaseOutCubic);
        assert_eq!(clock.live_count(), 1);

        anim.set_target(100.0);
        clock.tick(0.05);
        assert!(anim.get() > 25.0 && anim.get() < 100.0);

        for _ in 0..20 {
            clock.tick(0.02);
        }
        assert!((anim.get() - 100.0).abs() < 1e-3);
        assert_eq!(clock.active_count(), 0);

        rt.dispose_scope(child.id());
        assert_eq!(clock.live_count(), 0);
    }
}
