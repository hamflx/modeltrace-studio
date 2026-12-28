use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    input::KeyEventKind,
    layout::LayoutRect,
    reactive::Signal,
    style::{BoxStyle, Color, CursorIcon, Length},
    widget::{Widget, WidgetContext, WidgetId},
};

/// Continuous or stepped horizontal slider control driven by `Signal<f32>`.
///
/// Supports click-to-seek, smooth pointer-capture dragging (even when the cursor
/// leaves the slider's bounds), and keyboard arrow adjustments when focused.
pub struct Slider {
    value: Signal<f32>,
    min: f32,
    max: f32,
    step: Option<f32>,
    width: Length,
}

impl Slider {
    pub fn new(value: Signal<f32>) -> Self {
        Self {
            value,
            min: 0.0,
            max: 1.0,
            step: None,
            width: Length::Percent(100.0),
        }
    }

    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.min = min;
        self.max = max.max(min + f32::EPSILON);
        self
    }

    pub fn step(mut self, step: f32) -> Self {
        if step > 0.0 {
            self.step = Some(step);
        }
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }
}

fn value_from_pointer(px: f32, rect: LayoutRect, min: f32, max: f32, step: Option<f32>) -> f32 {
    let pad = 9.0;
    let usable_w = (rect.width - pad * 2.0).max(1.0);
    let frac = ((px - (rect.x + pad)) / usable_w).clamp(0.0, 1.0);
    let raw = min + frac * (max - min);
    match step {
        Some(s) if s > 0.0 => {
            let snapped = ((raw - min) / s).round() * s + min;
            snapped.clamp(min, max)
        }
        _ => raw.clamp(min, max),
    }
}

impl Widget for Slider {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            size: Size {
                width: self.width.to_taffy(),
                height: Dimension::Length(24.0),
            },
            min_size: Size {
                width: Dimension::Length(60.0),
                height: Dimension::Length(24.0),
            },
            flex_shrink: 1.0,
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);
        let id = ctx.add_node(Some(layout_node), None);

        let hovered = ctx.scope.create_signal(false);
        let dragging = ctx.scope.create_signal(false);
        let focused = ctx.scope.create_signal(false);
        let min = self.min;
        let max = self.max;
        let step = self.step;

        ctx.configure_node(id, |node| {
            node.focusable = true;
            node.cursor = CursorIcon::Grab;
        });

        // Update cursor & trigger redraw on state/value/theme changes.
        {
            let value = self.value.clone();
            let hovered = hovered.clone();
            let dragging = dragging.clone();
            let focused = focused.clone();
            let theme = ctx.theme.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = (value.get(), hovered.get(), focused.get(), theme.get());
                let is_drag = dragging.get();
                let cursor = if is_drag {
                    CursorIcon::Grabbing
                } else {
                    CursorIcon::Grab
                };
                ui.update_node(id, move |n| n.cursor = cursor);
            });
        }

        // Custom paint: track + filled progress + shadowed circular thumb.
        {
            let value = self.value.clone();
            let hovered = hovered.clone();
            let dragging = dragging.clone();
            let focused = focused.clone();
            let theme = ctx.theme.clone();

            ctx.configure_node(id, |node| {
                node.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let t = theme.get();
                    let val = value.get().clamp(min, max);
                    let frac = ((val - min) / (max - min).max(f32::EPSILON)).clamp(0.0, 1.0);
                    let pad = 9.0;
                    let track_x = rect.x + pad;
                    let track_w = (rect.width - pad * 2.0).max(1.0);
                    let track_h = 6.0;
                    let track_y = rect.y + (rect.height - track_h) * 0.5;

                    // Background track
                    scene.push_box(
                        track_x,
                        track_y,
                        track_w,
                        track_h,
                        &BoxStyle {
                            background: t.bg_elevated,
                            border_color: t.border,
                            border_width: 1.0,
                            corner_radius: track_h * 0.5,
                            ..Default::default()
                        },
                        clip_phys,
                        scale,
                    );

                    // Filled range
                    let fill_w = track_w * frac;
                    if fill_w > 0.5 {
                        scene.push_box(
                            track_x,
                            track_y,
                            fill_w,
                            track_h,
                            &BoxStyle {
                                background: t.accent,
                                corner_radius: track_h * 0.5,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                    }

                    // Circular thumb
                    let thumb_d = if dragging.get() {
                        18.0
                    } else if hovered.get() || focused.get() {
                        17.0
                    } else {
                        15.0
                    };
                    let thumb_cx = track_x + fill_w;
                    let thumb_cy = rect.y + rect.height * 0.5;
                    scene.push_box(
                        thumb_cx - thumb_d * 0.5,
                        thumb_cy - thumb_d * 0.5,
                        thumb_d,
                        thumb_d,
                        &BoxStyle {
                            background: Color::WHITE,
                            border_color: if focused.get() || dragging.get() {
                                t.accent
                            } else {
                                t.border
                            },
                            border_width: if focused.get() || dragging.get() {
                                2.0
                            } else {
                                1.25
                            },
                            corner_radius: thumb_d * 0.5,
                            shadow_blur: 4.0,
                            shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.28),
                            shadow_offset: [0.0, 1.5],
                        },
                        clip_phys,
                        scale,
                    );
                }));
            });
        }

        // Pointer capture drag + keyboard stepping.
        let val_down = self.value.clone();
        let drag_down = dragging.clone();
        let val_move = self.value.clone();
        let drag_move = dragging.clone();
        let drag_up = dragging.clone();
        let hov_sig = hovered.clone();
        let foc_sig = focused.clone();
        let val_key = self.value.clone();

        ctx.set_event_handlers(id, |h| {
            h.on_hover_change = Some(Rc::new(move |v| {
                hov_sig.set_if_changed(v);
            }));
            h.on_focus_change = Some(Rc::new(move |v| {
                foc_sig.set_if_changed(v);
            }));
            h.on_pointer_down = Some(Rc::new(move |ev, rect| {
                drag_down.set_if_changed(true);
                let next = value_from_pointer(ev.position.x, rect, min, max, step);
                val_down.set_if_changed(next);
                true // Capture pointer for smooth dragging outside bounds!
            }));
            h.on_pointer_move = Some(Rc::new(move |ev, rect| {
                if drag_move.get() {
                    let next = value_from_pointer(ev.position.x, rect, min, max, step);
                    val_move.set_if_changed(next);
                }
            }));
            h.on_pointer_up = Some(Rc::new(move |_ev, _rect| {
                drag_up.set_if_changed(false);
            }));
            h.on_key_event = Some(Rc::new(move |ev| {
                if ev.kind != KeyEventKind::Down {
                    return false;
                }
                let delta = step.unwrap_or((max - min) * 0.05);
                match ev.key_code.0 {
                    WinitKeyCode::ArrowLeft | WinitKeyCode::ArrowDown => {
                        val_key.set_if_changed((val_key.get() - delta).clamp(min, max));
                        true
                    }
                    WinitKeyCode::ArrowRight | WinitKeyCode::ArrowUp => {
                        val_key.set_if_changed((val_key.get() + delta).clamp(min, max));
                        true
                    }
                    WinitKeyCode::Home => {
                        val_key.set_if_changed(min);
                        true
                    }
                    WinitKeyCode::End => {
                        val_key.set_if_changed(max);
                        true
                    }
                    _ => false,
                }
            }));
        });

        id
    }
}
