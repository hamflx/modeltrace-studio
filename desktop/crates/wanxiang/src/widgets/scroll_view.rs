use std::cell::Cell;
use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    property::{bind_layout_property, with_property, IntoProperty, Property},
    reactive::{ReactiveRuntime, Signal},
    style::{BoxStyle, Edges, Length},
    widget::{Widget, WidgetContext, WidgetId},
};

/// Scrollable axes for [`ScrollView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollAxis {
    #[default]
    Vertical,
    Horizontal,
    Both,
}

/// Programmatic scroll controller bound to a [`ScrollView`].
#[derive(Clone)]
pub struct ScrollController {
    scroll_x: Signal<f32>,
    scroll_y: Signal<f32>,
    content_size: Rc<Cell<(f32, f32)>>,
    viewport_size: Rc<Cell<(f32, f32)>>,
}

impl ScrollController {
    pub fn new(runtime: &ReactiveRuntime) -> Self {
        Self {
            scroll_x: runtime.create_signal(0.0f32),
            scroll_y: runtime.create_signal(0.0f32),
            content_size: Rc::new(Cell::new((0.0, 0.0))),
            viewport_size: Rc::new(Cell::new((0.0, 0.0))),
        }
    }

    pub fn scroll_x_signal(&self) -> Signal<f32> {
        self.scroll_x.clone()
    }

    pub fn scroll_y_signal(&self) -> Signal<f32> {
        self.scroll_y.clone()
    }

    pub fn scroll_x(&self) -> f32 {
        self.scroll_x.get()
    }

    pub fn scroll_y(&self) -> f32 {
        self.scroll_y.get()
    }

    pub fn viewport_width(&self) -> f32 {
        self.viewport_size.get().0
    }

    pub fn viewport_height(&self) -> f32 {
        self.viewport_size.get().1
    }

    pub fn content_height(&self) -> f32 {
        self.content_size.get().1
    }

    pub fn max_scroll_x(&self) -> f32 {
        let (cw, _) = self.content_size.get();
        let (vw, _) = self.viewport_size.get();
        (cw - vw).max(0.0)
    }

    pub fn max_scroll_y(&self) -> f32 {
        let (_, ch) = self.content_size.get();
        let (_, vh) = self.viewport_size.get();
        (ch - vh).max(0.0)
    }

    pub fn scroll_to_top(&self) {
        self.scroll_y.set(0.0);
    }

    pub fn scroll_to_bottom(&self) {
        self.scroll_y.set(self.max_scroll_y());
    }

    pub fn scroll_to_y(&self, y: f32) {
        let max_y = self.max_scroll_y();
        let clamped = if max_y > 0.0 {
            y.clamp(0.0, max_y)
        } else {
            y.max(0.0)
        };
        self.scroll_y.set(clamped);
    }

    pub fn scroll_to_x(&self, x: f32) {
        let max_x = self.max_scroll_x();
        let clamped = if max_x > 0.0 {
            x.clamp(0.0, max_x)
        } else {
            x.max(0.0)
        };
        self.scroll_x.set(clamped);
    }

    pub fn scroll_by_y(&self, delta: f32) {
        self.scroll_to_y(self.scroll_y.get() + delta);
    }
}

/// Scrollable container with hierarchical clipping, mouse-wheel scrolling,
/// dynamic shrink-clamping, optional horizontal axis, programmatic [`ScrollController`],
/// and smooth grab-offset overlay scrollbar dragging.
pub struct ScrollView {
    child: Box<dyn Widget>,
    width: Property<Length>,
    height: Property<Length>,
    flex_grow: f32,
    padding: Edges,
    axis: ScrollAxis,
    controller: Option<ScrollController>,
}

impl ScrollView {
    pub fn new<W: Widget + 'static>(child: W) -> Self {
        Self {
            child: Box::new(child),
            width: Property::Constant(Length::Percent(100.0)),
            height: Property::Constant(Length::Auto),
            flex_grow: 1.0,
            padding: Edges::ZERO,
            axis: ScrollAxis::Vertical,
            controller: None,
        }
    }

    pub fn width(mut self, width: impl IntoProperty<Length>) -> Self {
        self.width = width.into_property();
        self
    }

    pub fn height(mut self, height: impl IntoProperty<Length>) -> Self {
        self.height = height.into_property();
        self.flex_grow = 0.0;
        self
    }

    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = grow;
        self
    }

    pub fn padding(mut self, padding: impl Into<Edges>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn axis(mut self, axis: ScrollAxis) -> Self {
        self.axis = axis;
        self
    }

    pub fn horizontal(mut self) -> Self {
        self.axis = ScrollAxis::Horizontal;
        self
    }

    pub fn both_axes(mut self) -> Self {
        self.axis = ScrollAxis::Both;
        self
    }

    pub fn controller(mut self, controller: ScrollController) -> Self {
        self.controller = Some(controller);
        self
    }
}

impl Widget for ScrollView {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let allow_v = matches!(self.axis, ScrollAxis::Vertical | ScrollAxis::Both);
        let allow_h = matches!(self.axis, ScrollAxis::Horizontal | ScrollAxis::Both);

        let init_w = with_property(&self.width, |l| *l);
        let init_h = with_property(&self.height, |l| *l);
        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_grow: self.flex_grow,
            flex_shrink: 1.0,
            flex_basis: if self.flex_grow > 0.0 && matches!(init_h, Length::Auto) {
                Dimension::Length(0.0)
            } else {
                Dimension::Auto
            },
            overflow: taffy::Point {
                x: taffy::Overflow::Hidden,
                y: taffy::Overflow::Hidden,
            },
            size: Size {
                width: init_w.to_taffy(),
                height: init_h.to_taffy(),
            },
            min_size: Size {
                width: Dimension::Length(0.0),
                height: Dimension::Length(0.0),
            },
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);
        let id = ctx.add_node(Some(layout_node), None);

        if !self.width.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.width,
                layout_node,
                ctx.ui_updates.clone(),
                |w, style| style.size.width = w.to_taffy(),
            );
        }
        if !self.height.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.height,
                layout_node,
                ctx.ui_updates.clone(),
                |h, style| style.size.height = h.to_taffy(),
            );
        }

        let (scroll_x, scroll_y, content_size, viewport_size) = match &self.controller {
            Some(c) => (
                c.scroll_x.clone(),
                c.scroll_y.clone(),
                c.content_size.clone(),
                c.viewport_size.clone(),
            ),
            None => (
                ctx.scope.create_signal(0.0f32),
                ctx.scope.create_signal(0.0f32),
                Rc::new(Cell::new((0.0f32, 0.0f32))),
                Rc::new(Cell::new((0.0f32, 0.0f32))),
            ),
        };

        let dragging_v = Rc::new(Cell::new(false));
        let dragging_h = Rc::new(Cell::new(false));
        let drag_grab_offset = Rc::new(Cell::new(0.0f32));
        let hover_v_bar = Rc::new(Cell::new(false));
        let hover_h_bar = Rc::new(Cell::new(false));
        let theme = ctx.theme.clone();
        let ui = ctx.ui_updates.clone();

        // Sync scroll_x / scroll_y signals into WidgetNode::scroll_offset.
        {
            let sx = scroll_x.clone();
            let sy = scroll_y.clone();
            let ui = ui.clone();
            ctx.scope.create_effect(move || {
                let ox = if allow_h { sx.get() } else { 0.0 };
                let oy = if allow_v { sy.get() } else { 0.0 };
                ui.update_node(id, move |node| {
                    node.scroll_offset = (ox, oy);
                });
            });
        }

        // Overlay paint: clamp stale scroll offsets when content shrinks & draw scrollbar thumb(s).
        let ov_content = content_size.clone();
        let ov_viewport = viewport_size.clone();
        let ov_sx = scroll_x.clone();
        let ov_sy = scroll_y.clone();
        let ov_drag_v = dragging_v.clone();
        let ov_drag_h = dragging_h.clone();
        let ov_hov_v = hover_v_bar.clone();
        let ov_hov_h = hover_h_bar.clone();
        let ov_theme = theme.clone();
        let ov_ui = ui.clone();

        ctx.configure_node(id, |node| {
            node.clip = true;
            node.overlay_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                ov_viewport.set((rect.width, rect.height));
                let (cw, ch) = ov_content.get();
                let vw = rect.width;
                let vh = rect.height;
                let t = ov_theme.get();

                if allow_v {
                    let max_sy = (ch - vh).max(0.0);
                    let cur_sy = ov_sy.get();
                    if cur_sy > max_sy + 0.5 || cur_sy < -0.5 {
                        let clamped = cur_sy.clamp(0.0, max_sy);
                        ov_sy.set(clamped);
                        ov_ui.update_node(id, move |n| n.scroll_offset.1 = clamped);
                    }
                    if ch > vh + 1.0 && vh > 8.0 {
                        let sy = ov_sy.get().clamp(0.0, max_sy.max(1.0));
                        let track_margin = 4.0;
                        let track_h = (vh - track_margin * 2.0).max(16.0);
                        let thumb_h = ((vh / ch) * track_h).clamp(24.0, track_h);
                        let ratio = sy / max_sy.max(1.0);
                        let thumb_y = rect.y + track_margin + ratio * (track_h - thumb_h);
                        let active = ov_drag_v.get();
                        let hovered = ov_hov_v.get();
                        let thumb_w = if active {
                            7.0
                        } else if hovered {
                            6.5
                        } else {
                            5.0
                        };
                        let thumb_x = rect.x + rect.width - thumb_w - 3.0;
                        let color = if active {
                            t.accent.with_alpha(0.90)
                        } else if hovered {
                            t.text_secondary.with_alpha(0.68)
                        } else {
                            t.text_muted.with_alpha(0.45)
                        };
                        scene.push_box(
                            thumb_x,
                            thumb_y,
                            thumb_w,
                            thumb_h,
                            &BoxStyle {
                                background: color,
                                corner_radius: thumb_w * 0.5,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                    }
                }

                if allow_h {
                    let max_sx = (cw - vw).max(0.0);
                    let cur_sx = ov_sx.get();
                    if cur_sx > max_sx + 0.5 || cur_sx < -0.5 {
                        let clamped = cur_sx.clamp(0.0, max_sx);
                        ov_sx.set(clamped);
                        ov_ui.update_node(id, move |n| n.scroll_offset.0 = clamped);
                    }
                    if cw > vw + 1.0 && vw > 8.0 {
                        let sx = ov_sx.get().clamp(0.0, max_sx.max(1.0));
                        let track_margin = 4.0;
                        let right_reserve = if allow_v && ch > vh + 1.0 { 12.0 } else { 4.0 };
                        let track_w = (vw - track_margin - right_reserve).max(16.0);
                        let thumb_w = ((vw / cw) * track_w).clamp(24.0, track_w);
                        let ratio = sx / max_sx.max(1.0);
                        let thumb_x = rect.x + track_margin + ratio * (track_w - thumb_w);
                        let active = ov_drag_h.get();
                        let hovered = ov_hov_h.get();
                        let thumb_h = if active {
                            7.0
                        } else if hovered {
                            6.5
                        } else {
                            5.0
                        };
                        let thumb_y = rect.y + rect.height - thumb_h - 3.0;
                        let color = if active {
                            t.accent.with_alpha(0.90)
                        } else if hovered {
                            t.text_secondary.with_alpha(0.68)
                        } else {
                            t.text_muted.with_alpha(0.45)
                        };
                        scene.push_box(
                            thumb_x,
                            thumb_y,
                            thumb_w,
                            thumb_h,
                            &BoxStyle {
                                background: color,
                                corner_radius: thumb_h * 0.5,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                    }
                }
            }));
        });

        // Wheel + smooth grab-offset scrollbar dragging.
        let wh_content = content_size.clone();
        let wh_sx = scroll_x.clone();
        let wh_sy = scroll_y.clone();

        let dn_content = content_size.clone();
        let dn_sx = scroll_x.clone();
        let dn_sy = scroll_y.clone();
        let dn_drag_v = dragging_v.clone();
        let dn_drag_h = dragging_h.clone();
        let dn_grab = drag_grab_offset.clone();

        let mv_content = content_size.clone();
        let mv_sx = scroll_x.clone();
        let mv_sy = scroll_y.clone();
        let mv_drag_v = dragging_v.clone();
        let mv_drag_h = dragging_h.clone();
        let mv_grab = drag_grab_offset.clone();
        let mv_hov_v = hover_v_bar.clone();
        let mv_hov_h = hover_h_bar.clone();
        let mv_ui = ui.clone();

        let up_drag_v = dragging_v.clone();
        let up_drag_h = dragging_h.clone();
        let up_ui = ui.clone();

        let lv_hov_v = hover_v_bar.clone();
        let lv_hov_h = hover_h_bar.clone();
        let lv_ui = ui.clone();

        ctx.set_event_handlers(id, |h| {
            h.on_wheel = Some(Rc::new(move |event, rect| {
                let (cw, ch) = wh_content.get();
                let mut consumed = false;

                if allow_h {
                    let max_sx = (cw - rect.width).max(0.0);
                    let dx = if event.delta_x.abs() > 0.01 {
                        event.delta_x
                    } else if event.modifiers.shift || !allow_v {
                        event.delta_y
                    } else {
                        0.0
                    };
                    if max_sx > 0.5 && dx.abs() > 0.01 {
                        let cur = wh_sx.get();
                        let next = (cur - dx).clamp(0.0, max_sx);
                        if (next - cur).abs() > 0.01 {
                            wh_sx.set(next);
                        }
                        consumed = true;
                    }
                }

                if allow_v && !(allow_h && event.modifiers.shift) {
                    let max_sy = (ch - rect.height).max(0.0);
                    if max_sy > 0.5 && event.delta_y.abs() > 0.01 {
                        let cur = wh_sy.get();
                        let next = (cur - event.delta_y).clamp(0.0, max_sy);
                        if (next - cur).abs() > 0.01 {
                            wh_sy.set(next);
                        }
                        consumed = true;
                    }
                }

                consumed
            }));

            h.on_pointer_down = Some(Rc::new(move |event, rect| {
                let (cw, ch) = dn_content.get();
                if allow_v && ch > rect.height + 1.0 && event.position.x >= rect.x + rect.width - 14.0
                {
                    let max_sy = (ch - rect.height).max(1.0);
                    let track_margin = 4.0;
                    let track_h = (rect.height - track_margin * 2.0).max(16.0);
                    let thumb_h = ((rect.height / ch) * track_h).clamp(24.0, track_h);
                    let cur_ratio = dn_sy.get().clamp(0.0, max_sy) / max_sy;
                    let thumb_y = rect.y + track_margin + cur_ratio * (track_h - thumb_h);

                    dn_drag_v.set(true);
                    if event.position.y >= thumb_y && event.position.y <= thumb_y + thumb_h {
                        dn_grab.set(event.position.y - thumb_y);
                    } else {
                        dn_grab.set(thumb_h * 0.5);
                        let travel = (track_h - thumb_h).max(1.0);
                        let frac = ((event.position.y - rect.y - track_margin - thumb_h * 0.5)
                            / travel)
                            .clamp(0.0, 1.0);
                        dn_sy.set(frac * max_sy);
                    }
                    return true;
                }
                if allow_h
                    && cw > rect.width + 1.0
                    && event.position.y >= rect.y + rect.height - 14.0
                {
                    let max_sx = (cw - rect.width).max(1.0);
                    let track_margin = 4.0;
                    let track_w = (rect.width - track_margin * 2.0).max(16.0);
                    let thumb_w = ((rect.width / cw) * track_w).clamp(24.0, track_w);
                    let cur_ratio = dn_sx.get().clamp(0.0, max_sx) / max_sx;
                    let thumb_x = rect.x + track_margin + cur_ratio * (track_w - thumb_w);

                    dn_drag_h.set(true);
                    if event.position.x >= thumb_x && event.position.x <= thumb_x + thumb_w {
                        dn_grab.set(event.position.x - thumb_x);
                    } else {
                        dn_grab.set(thumb_w * 0.5);
                        let travel = (track_w - thumb_w).max(1.0);
                        let frac = ((event.position.x - rect.x - track_margin - thumb_w * 0.5)
                            / travel)
                            .clamp(0.0, 1.0);
                        dn_sx.set(frac * max_sx);
                    }
                    return true;
                }
                false
            }));

            h.on_pointer_move = Some(Rc::new(move |event, rect| {
                let (cw, ch) = mv_content.get();
                if mv_drag_v.get() {
                    let max_sy = (ch - rect.height).max(0.0);
                    if max_sy > 0.0 {
                        let track_margin = 4.0;
                        let track_h = (rect.height - track_margin * 2.0).max(16.0);
                        let thumb_h = ((rect.height / ch) * track_h).clamp(24.0, track_h);
                        let travel = (track_h - thumb_h).max(1.0);
                        let frac = ((event.position.y - rect.y - track_margin - mv_grab.get())
                            / travel)
                            .clamp(0.0, 1.0);
                        mv_sy.set(frac * max_sy);
                    }
                    return;
                }
                if mv_drag_h.get() {
                    let max_sx = (cw - rect.width).max(0.0);
                    if max_sx > 0.0 {
                        let track_margin = 4.0;
                        let track_w = (rect.width - track_margin * 2.0).max(16.0);
                        let thumb_w = ((rect.width / cw) * track_w).clamp(24.0, track_w);
                        let travel = (track_w - thumb_w).max(1.0);
                        let frac = ((event.position.x - rect.x - track_margin - mv_grab.get())
                            / travel)
                            .clamp(0.0, 1.0);
                        mv_sx.set(frac * max_sx);
                    }
                    return;
                }

                let over_v = allow_v
                    && ch > rect.height + 1.0
                    && event.position.x >= rect.x + rect.width - 14.0;
                let over_h = allow_h
                    && cw > rect.width + 1.0
                    && event.position.y >= rect.y + rect.height - 14.0;
                if mv_hov_v.replace(over_v) != over_v || mv_hov_h.replace(over_h) != over_h {
                    mv_ui.request_redraw();
                }
            }));

            h.on_hover_change = Some(Rc::new(move |inside| {
                if !inside {
                    let changed = lv_hov_v.replace(false) || lv_hov_h.replace(false);
                    if changed {
                        lv_ui.request_redraw();
                    }
                }
            }));

            h.on_pointer_up = Some(Rc::new(move |_event, _rect| {
                let was = up_drag_v.replace(false) | up_drag_h.replace(false);
                if was {
                    up_ui.request_redraw();
                }
            }));
        });

        // Inner un-squashed content wrapper that reports its natural size.
        let wrapper_style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: Size {
                width: if allow_h {
                    Dimension::Auto
                } else {
                    Dimension::Percent(1.0)
                },
                height: if allow_v {
                    Dimension::Auto
                } else {
                    Dimension::Percent(1.0)
                },
            },
            min_size: Size {
                width: if allow_h {
                    Dimension::Percent(1.0)
                } else {
                    Dimension::Auto
                },
                height: Dimension::Auto,
            },
            padding: self.padding.to_taffy_lp(),
            ..Default::default()
        };
        let wrapper_layout = ctx.layout.new_node(wrapper_style, &[]);
        let mut inner_ctx = ctx.with_parent(id);
        let wrapper_id = inner_ctx.add_node(Some(wrapper_layout), None);

        let measure_content = content_size.clone();
        inner_ctx.configure_node(wrapper_id, |node| {
            node.custom_paint = Some(Rc::new(move |rect, _clip, _scale, _ts, _scene| {
                measure_content.set((rect.width, rect.height));
            }));
        });

        let mut child_ctx = inner_ctx.with_parent(wrapper_id);
        self.child.mount(&mut child_ctx);

        ctx.tree.sync_layout_children(wrapper_id, ctx.layout);
        ctx.tree.sync_layout_children(id, ctx.layout);

        id
    }
}
