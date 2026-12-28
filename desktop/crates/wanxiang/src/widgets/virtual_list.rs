use std::cell::Cell;
use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    component::View,
    property::{bind_layout_property, with_property, IntoProperty, Property},
    reactive::Signal,
    style::{BoxStyle, Length},
    widget::{Widget, WidgetContext, WidgetId},
    widgets::ForEachKeyed,
};

/// High-performance virtualized vertical list capable of rendering 100,000+ rows
/// while mounting only the visible viewport window (+ configurable overscan rows).
///
/// Reuses surviving row subtrees via keyed diffing as the user scrolls, and
/// automatically disposes scopes, layout nodes, and text buffers for scrolled-out rows.
pub struct VirtualList<F> {
    item_count: Property<usize>,
    item_height: f32,
    overscan: usize,
    width: Property<Length>,
    height: Property<Length>,
    flex_grow: f32,
    external_scroll_y: Option<Signal<f32>>,
    render_item: Rc<F>,
}

impl<F, V> VirtualList<F>
where
    F: Fn(usize) -> V + 'static,
    V: View + 'static,
{
    pub fn new(
        item_count: impl IntoProperty<usize>,
        item_height: f32,
        render_item: F,
    ) -> Self {
        Self {
            item_count: item_count.into_property(),
            item_height: item_height.max(12.0),
            overscan: 3,
            width: Property::Constant(Length::Percent(100.0)),
            height: Property::Constant(Length::Auto),
            flex_grow: 1.0,
            external_scroll_y: None,
            render_item: Rc::new(render_item),
        }
    }

    /// Bind vertical scroll offset to an external `Signal<f32>` for programmatic
    /// scroll-to-index (`scroll_y.set(index as f32 * item_height)`).
    pub fn scroll_signal(mut self, scroll_y: Signal<f32>) -> Self {
        self.external_scroll_y = Some(scroll_y);
        self
    }

    /// Number of extra rows to keep mounted above and below the visible viewport.
    pub fn overscan(mut self, rows: usize) -> Self {
        self.overscan = rows;
        self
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
}

impl<F, V> Widget for VirtualList<F>
where
    F: Fn(usize) -> V + 'static,
    V: View + 'static,
{
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let initial_h_dim = with_property(&self.height, |l| *l);
        let initial_vh = match initial_h_dim {
            Length::Px(px) if px > 0.0 => px,
            _ => 420.0,
        };

        let viewport_style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_grow: self.flex_grow,
            flex_shrink: 1.0,
            overflow: taffy::Point {
                x: taffy::Overflow::Hidden,
                y: taffy::Overflow::Hidden,
            },
            size: Size {
                width: with_property(&self.width, |l| l.to_taffy()),
                height: initial_h_dim.to_taffy(),
            },
            min_size: Size {
                width: Dimension::Length(0.0),
                height: Dimension::Length(0.0),
            },
            ..Default::default()
        };

        let viewport_layout = ctx.layout.new_node(viewport_style, &[]);
        let viewport_id = ctx.add_node(Some(viewport_layout), None);

        if !self.width.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.width,
                viewport_layout,
                ctx.ui_updates.clone(),
                |w, style| style.size.width = w.to_taffy(),
            );
        }
        if !self.height.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.height,
                viewport_layout,
                ctx.ui_updates.clone(),
                |h, style| style.size.height = h.to_taffy(),
            );
        }

        let scroll_y = match &self.external_scroll_y {
            Some(sig) => sig.clone(),
            None => ctx.scope.create_signal(0.0f32),
        };
        let viewport_h = ctx.scope.create_signal(initial_vh);
        let dragging_scrollbar = Rc::new(Cell::new(false));
        let item_height = self.item_height;
        let overscan = self.overscan;
        let item_count = self.item_count.clone();
        let theme = ctx.theme.clone();
        let ui = ctx.ui_updates.clone();

        // Sync scroll_y signal into viewport WidgetNode::scroll_offset.
        {
            let sy = scroll_y.clone();
            let ui = ui.clone();
            ctx.scope.create_effect(move || {
                let offset = sy.get();
                ui.update_node(viewport_id, move |n| n.scroll_offset.1 = offset);
            });
        }

        // Clamp scroll_y if item_count shrinks or viewport grows.
        {
            let sy = scroll_y.clone();
            let vh = viewport_h.clone();
            let ic = item_count.clone();
            ctx.scope.create_effect(move || {
                let total_h = with_property(&ic, |c| *c) as f32 * item_height;
                let max_s = (total_h - vh.get()).max(0.0);
                let cur = sy.get();
                if cur > max_s {
                    sy.set(max_s);
                }
            });
        }

        // Measure actual laid-out viewport height & paint interactive scrollbar overlay.
        let vh_measure = viewport_h.clone();
        let ic_overlay = item_count.clone();
        let sy_overlay = scroll_y.clone();
        let drag_overlay = dragging_scrollbar.clone();
        let theme_overlay = theme.clone();

        ctx.configure_node(viewport_id, |n| {
            n.clip = true;
            n.custom_paint = Some(Rc::new(move |rect, _clip, _scale, _ts, _scene| {
                if rect.height > 1.0 && (rect.height - vh_measure.get()).abs() > 0.5 {
                    vh_measure.set(rect.height);
                }
            }));
            n.overlay_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let total_h = with_property(&ic_overlay, |c| *c) as f32 * item_height;
                let vh = rect.height;
                if total_h <= vh + 1.0 || vh <= 8.0 {
                    return;
                }
                let max_scroll = (total_h - vh).max(1.0);
                let sy = sy_overlay.get().clamp(0.0, max_scroll);
                let track_margin = 4.0;
                let track_h = (vh - track_margin * 2.0).max(16.0);
                let thumb_h = ((vh / total_h) * track_h).clamp(26.0, track_h);
                let ratio = sy / max_scroll;
                let thumb_y = rect.y + track_margin + ratio * (track_h - thumb_h);
                let thumb_w = if drag_overlay.get() { 7.0 } else { 5.0 };
                let thumb_x = rect.x + rect.width - thumb_w - 3.0;

                let t = theme_overlay.get();
                let color = if drag_overlay.get() {
                    t.accent.with_alpha(0.85)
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
            }));
        });

        // Wheel scroll + scrollbar scrub drag
        let ic_wheel = item_count.clone();
        let sy_wheel = scroll_y.clone();
        let ic_down = item_count.clone();
        let sy_down = scroll_y.clone();
        let drag_down = dragging_scrollbar.clone();
        let ic_move = item_count.clone();
        let sy_move = scroll_y.clone();
        let drag_move = dragging_scrollbar.clone();
        let drag_up = dragging_scrollbar.clone();
        let ui_up = ui.clone();

        let map_y = |py: f32, rect: crate::layout::LayoutRect, total_h: f32| -> f32 {
            let max_s = (total_h - rect.height).max(0.0);
            if max_s <= 0.0 {
                return 0.0;
            }
            ((py - rect.y) / rect.height.max(1.0)).clamp(0.0, 1.0) * max_s
        };

        ctx.set_event_handlers(viewport_id, |h| {
            h.on_wheel = Some(Rc::new(move |ev, rect| {
                let total_h = with_property(&ic_wheel, |c| *c) as f32 * item_height;
                let max_s = (total_h - rect.height).max(0.0);
                if max_s <= 0.5 {
                    return false;
                }
                let cur = sy_wheel.get();
                let next = (cur - ev.delta_y).clamp(0.0, max_s);
                if (next - cur).abs() > 0.01 {
                    sy_wheel.set(next);
                }
                true
            }));
            h.on_pointer_down = Some(Rc::new(move |ev, rect| {
                let total_h = with_property(&ic_down, |c| *c) as f32 * item_height;
                if total_h > rect.height + 1.0 && ev.position.x >= rect.x + rect.width - 14.0 {
                    drag_down.set(true);
                    sy_down.set(map_y(ev.position.y, rect, total_h));
                    return true;
                }
                false
            }));
            h.on_pointer_move = Some(Rc::new(move |ev, rect| {
                if drag_move.get() {
                    let total_h = with_property(&ic_move, |c| *c) as f32 * item_height;
                    sy_move.set(map_y(ev.position.y, rect, total_h));
                }
            }));
            h.on_pointer_up = Some(Rc::new(move |_, _| {
                if drag_up.get() {
                    drag_up.set(false);
                    ui_up.request_redraw();
                }
            }));
        });

        // Inner virtual canvas sized to full logical scroll height.
        let initial_total_h = ctx
            .runtime
            .untrack(|| with_property(&item_count, |c| *c)) as f32
            * item_height;
        let inner_layout = ctx.layout.new_node(
            Style {
                display: Display::Flex,
                position: Position::Relative,
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                size: Size {
                    width: Dimension::Percent(1.0),
                    height: Dimension::Length(initial_total_h),
                },
                ..Default::default()
            },
            &[],
        );

        let mut vctx = ctx.with_parent(viewport_id);
        let inner_id = vctx.add_node(Some(inner_layout), None);

        if !item_count.is_constant() {
            let ic = item_count.clone();
            let ui_h = vctx.ui_updates.clone();
            vctx.scope.create_effect(move || {
                let h = with_property(&ic, |c| *c) as f32 * item_height;
                ui_h.update_layout_style(inner_layout, move |s| {
                    s.size.height = Dimension::Length(h);
                });
            });
        }

        // Memoized visible index slice: only triggers diffing when row indices actually change!
        let visible_indices = {
            let ic = item_count.clone();
            let sy = scroll_y.clone();
            let vh = viewport_h.clone();
            vctx.scope.create_memo_eq(move || {
                let total = with_property(&ic, |c| *c);
                if total == 0 {
                    return Vec::new();
                }
                let h = vh.get().max(item_height);
                let max_s = (total as f32 * item_height - h).max(0.0);
                let offset = sy.get().clamp(0.0, max_s);
                let first_vis = (offset / item_height).floor() as usize;
                let start = first_vis.saturating_sub(overscan);
                let count_in_view = (h / item_height).ceil() as usize + 1;
                let end = (first_vis + count_in_view + overscan).min(total);
                (start..end).collect::<Vec<usize>>()
            })
        };

        struct PositionedRow<F> {
            index: usize,
            item_height: f32,
            render_item: Rc<F>,
        }
        impl<F, V> Widget for PositionedRow<F>
        where
            F: Fn(usize) -> V + 'static,
            V: View + 'static,
        {
            fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
                let row_layout = ctx.layout.new_node(
                    Style {
                        display: Display::Flex,
                        position: Position::Absolute,
                        flex_direction: FlexDirection::Row,
                        align_items: Some(AlignItems::Center),
                        inset: Rect {
                            left: LengthPercentageAuto::Length(0.0),
                            right: LengthPercentageAuto::Length(0.0),
                            top: LengthPercentageAuto::Length(self.index as f32 * self.item_height),
                            bottom: LengthPercentageAuto::Auto,
                        },
                        size: Size {
                            width: Dimension::Percent(1.0),
                            height: Dimension::Length(self.item_height),
                        },
                        ..Default::default()
                    },
                    &[],
                );
                let row_id = ctx.add_node(Some(row_layout), None);
                let view = (self.render_item.as_ref())(self.index);
                let body = view.body();
                let mut rctx = ctx.with_parent(row_id);
                body.mount(&mut rctx);
                ctx.tree.sync_layout_children(row_id, ctx.layout);
                row_id
            }
        }
        struct PositionedRowView<F> {
            index: usize,
            item_height: f32,
            render_item: Rc<F>,
        }
        impl<F, V> View for PositionedRowView<F>
        where
            F: Fn(usize) -> V + 'static,
            V: View + 'static,
        {
            type Body = PositionedRow<F>;
            fn body(&self) -> Self::Body {
                PositionedRow {
                    index: self.index,
                    item_height: self.item_height,
                    render_item: self.render_item.clone(),
                }
            }
        }

        let render_item = self.render_item.clone();
        let mut ictx = vctx.with_parent(inner_id);
        ForEachKeyed::new(
            visible_indices,
            |&idx| idx,
            move |&idx| PositionedRowView {
                index: idx,
                item_height,
                render_item: render_item.clone(),
            },
        )
        .mount(&mut ictx);

        ctx.tree.sync_layout_children(inner_id, ctx.layout);
        ctx.tree.sync_layout_children(viewport_id, ctx.layout);
        viewport_id
    }
}
