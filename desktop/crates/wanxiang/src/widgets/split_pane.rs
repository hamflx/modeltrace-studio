use std::cell::Cell;
use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    component::View,
    reactive::Signal,
    style::{BoxStyle, CursorIcon},
    widget::{Widget, WidgetContext, WidgetId},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitDirection {
    /// Side-by-side left & right panes separated by a vertical handle.
    Horizontal,
    /// Stacked top & bottom panes separated by a horizontal handle.
    Vertical,
}

/// Resizable two-pane layout container with a pointer-captured draggable divider
/// and configurable min/max constraints.
pub struct SplitPane {
    direction: SplitDirection,
    first: Box<dyn Widget>,
    second: Box<dyn Widget>,
    initial_size: f32,
    external_size: Option<Signal<f32>>,
    min_size: f32,
    max_size: f32,
    min_second_size: f32,
    divider_thickness: f32,
}

impl SplitPane {
    pub fn horizontal<A: Widget + 'static, B: Widget + 'static>(first: A, second: B) -> Self {
        Self {
            direction: SplitDirection::Horizontal,
            first: Box::new(first),
            second: Box::new(second),
            initial_size: 240.0,
            external_size: None,
            min_size: 120.0,
            max_size: 640.0,
            min_second_size: 140.0,
            divider_thickness: 6.0,
        }
    }

    pub fn vertical<A: Widget + 'static, B: Widget + 'static>(first: A, second: B) -> Self {
        Self {
            direction: SplitDirection::Vertical,
            first: Box::new(first),
            second: Box::new(second),
            initial_size: 200.0,
            external_size: None,
            min_size: 80.0,
            max_size: 640.0,
            min_second_size: 100.0,
            divider_thickness: 6.0,
        }
    }

    pub fn horizontal_views<A: View + 'static, B: View + 'static>(first: A, second: B) -> Self {
        Self::horizontal(first.body(), second.body())
    }

    pub fn vertical_views<A: View + 'static, B: View + 'static>(first: A, second: B) -> Self {
        Self::vertical(first.body(), second.body())
    }

    pub fn min_second_size(mut self, px: f32) -> Self {
        self.min_second_size = px.max(20.0);
        self
    }

    pub fn initial_size(mut self, px: f32) -> Self {
        self.initial_size = px;
        self
    }

    /// Bind the first pane's size to an external `Signal<f32>`.
    pub fn size_signal(mut self, size: Signal<f32>) -> Self {
        self.external_size = Some(size);
        self
    }

    pub fn min_size(mut self, px: f32) -> Self {
        self.min_size = px.max(20.0);
        self
    }

    pub fn max_size(mut self, px: f32) -> Self {
        self.max_size = px.max(self.min_size);
        self
    }

    pub fn divider_thickness(mut self, px: f32) -> Self {
        self.divider_thickness = px.max(3.0);
        self
    }
}

impl Widget for SplitPane {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let is_horiz = self.direction == SplitDirection::Horizontal;

        let root_style = Style {
            display: Display::Flex,
            flex_direction: if is_horiz {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            },
            align_items: Some(AlignItems::Stretch),
            flex_grow: 1.0,
            flex_shrink: 1.0,
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Percent(1.0),
            },
            min_size: Size {
                width: Dimension::Length(0.0),
                height: Dimension::Length(0.0),
            },
            ..Default::default()
        };

        let root_layout = ctx.layout.new_node(root_style, &[]);
        let root_id = ctx.add_node(Some(root_layout), None);

        let pane_size = match &self.external_size {
            Some(sig) => sig.clone(),
            None => ctx
                .scope
                .create_signal(self.initial_size.clamp(self.min_size, self.max_size)),
        };
        let parent_extent = Rc::new(Cell::new(0.0f32));
        let min_second = self.min_second_size;
        let div_thick = self.divider_thickness;
        {
            let parent_ext = parent_extent.clone();
            let pane_clamp = pane_size.clone();
            let min_s = self.min_size;
            let max_s = self.max_size;
            ctx.configure_node(root_id, |node| {
                node.custom_paint = Some(Rc::new(move |rect, _clip, _scale, _ts, _scene| {
                    let ext = if is_horiz { rect.width } else { rect.height };
                    if ext > 1.0 {
                        parent_ext.set(ext);
                        let dynamic_max = (ext - min_second - div_thick).max(min_s).min(max_s);
                        let cur = pane_clamp.get();
                        if cur > dynamic_max + 0.5 {
                            pane_clamp.set(dynamic_max);
                        }
                    }
                }));
            });
        }

        // 1. First pane container.
        let initial = ctx
            .runtime
            .untrack(|| pane_size.get().clamp(self.min_size, self.max_size));
        let first_style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: if is_horiz {
                Size {
                    width: Dimension::Length(initial),
                    height: Dimension::Percent(1.0),
                }
            } else {
                Size {
                    width: Dimension::Percent(1.0),
                    height: Dimension::Length(initial),
                }
            },
            min_size: Size {
                width: Dimension::Length(0.0),
                height: Dimension::Length(0.0),
            },
            ..Default::default()
        };
        let first_layout = ctx.layout.new_node(first_style, &[]);
        let mut first_parent_ctx = ctx.with_parent(root_id);
        let first_id = first_parent_ctx.add_node(Some(first_layout), None);
        first_parent_ctx.configure_node(first_id, |n| n.clip = true);

        {
            let mut first_child_ctx = first_parent_ctx.with_parent(first_id);
            self.first.mount(&mut first_child_ctx);
        }
        ctx.tree.sync_layout_children(first_id, ctx.layout);

        // Bind pane_size signal -> first pane Taffy layout dimension.
        {
            let pane_size_eff = pane_size.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let sz = pane_size_eff.get();
                ui.update_layout_style(first_layout, move |style| {
                    if is_horiz {
                        style.size.width = Dimension::Length(sz);
                    } else {
                        style.size.height = Dimension::Length(sz);
                    }
                });
            });
        }

        // 2. Draggable splitter handle.
        let handle_style = Style {
            flex_shrink: 0.0,
            size: if is_horiz {
                Size {
                    width: Dimension::Length(self.divider_thickness),
                    height: Dimension::Percent(1.0),
                }
            } else {
                Size {
                    width: Dimension::Percent(1.0),
                    height: Dimension::Length(self.divider_thickness),
                }
            },
            ..Default::default()
        };
        let handle_layout = ctx.layout.new_node(handle_style, &[]);
        let mut handle_ctx = ctx.with_parent(root_id);
        let handle_id = handle_ctx.add_node(Some(handle_layout), None);

        let hovered = handle_ctx.scope.create_signal(false);
        let dragging = handle_ctx.scope.create_signal(false);
        let drag_start_coord = Rc::new(Cell::new(0.0f32));
        let drag_start_size = Rc::new(Cell::new(initial));
        let min_size = self.min_size;
        let max_size = self.max_size;

        {
            let hov = hovered.clone();
            let drg = dragging.clone();
            let theme = handle_ctx.theme.clone();
            let ui = handle_ctx.ui_updates.clone();
            handle_ctx.scope.create_effect(move || {
                let _ = (hov.get(), drg.get(), theme.get());
                ui.request_redraw();
            });
        }

        let theme_paint = handle_ctx.theme.clone();
        let hov_paint = hovered.clone();
        let drg_paint = dragging.clone();

        handle_ctx.configure_node(handle_id, |node| {
            node.cursor = if is_horiz {
                CursorIcon::ColResize
            } else {
                CursorIcon::RowResize
            };
            node.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let t = theme_paint.get();
                let active = drg_paint.get();
                let is_hov = hov_paint.get();
                let line_w = if active {
                    2.5
                } else if is_hov {
                    2.0
                } else {
                    1.0
                };
                let color = if active || is_hov {
                    t.accent
                } else {
                    t.border_subtle
                };

                if is_horiz {
                    let cx = rect.x + (rect.width - line_w) * 0.5;
                    scene.push_box(
                        cx,
                        rect.y,
                        line_w,
                        rect.height,
                        &BoxStyle::fill(color),
                        clip_phys,
                        scale,
                    );
                } else {
                    let cy = rect.y + (rect.height - line_w) * 0.5;
                    scene.push_box(
                        rect.x,
                        cy,
                        rect.width,
                        line_w,
                        &BoxStyle::fill(color),
                        clip_phys,
                        scale,
                    );
                }
            }));
        });

        let hov_cb = hovered.clone();
        let drg_down = dragging.clone();
        let drg_move = dragging.clone();
        let drg_up = dragging.clone();
        let coord_down = drag_start_coord.clone();
        let size_down = drag_start_size.clone();
        let pane_down = pane_size.clone();
        let coord_move = drag_start_coord.clone();
        let size_move = drag_start_size.clone();
        let pane_move = pane_size.clone();
        let parent_move = parent_extent.clone();

        handle_ctx.set_event_handlers(handle_id, |h| {
            h.on_hover_change = Some(Rc::new(move |v| {
                hov_cb.set_if_changed(v);
            }));
            h.on_pointer_down = Some(Rc::new(move |ev, _rect| {
                drg_down.set_if_changed(true);
                let c = if is_horiz { ev.position.x } else { ev.position.y };
                coord_down.set(c);
                size_down.set(pane_down.get());
                true // Capture pointer for smooth dragging!
            }));
            h.on_pointer_move = Some(Rc::new(move |ev, _rect| {
                if drg_move.get() {
                    let c = if is_horiz { ev.position.x } else { ev.position.y };
                    let delta = c - coord_move.get();
                    let ext = parent_move.get();
                    let effective_max = if ext > 1.0 {
                        (ext - min_second - div_thick).max(min_size).min(max_size)
                    } else {
                        max_size
                    };
                    let next = (size_move.get() + delta).clamp(min_size, effective_max);
                    pane_move.set_if_changed(next);
                }
            }));
            h.on_pointer_up = Some(Rc::new(move |_ev, _rect| {
                drg_up.set_if_changed(false);
            }));
        });

        // 3. Second pane container (fills remaining space).
        let second_style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            flex_shrink: 1.0,
            min_size: Size {
                width: Dimension::Length(0.0),
                height: Dimension::Length(0.0),
            },
            ..Default::default()
        };
        let second_layout = ctx.layout.new_node(second_style, &[]);
        let mut second_parent_ctx = ctx.with_parent(root_id);
        let second_id = second_parent_ctx.add_node(Some(second_layout), None);
        second_parent_ctx.configure_node(second_id, |n| n.clip = true);

        {
            let mut second_child_ctx = second_parent_ctx.with_parent(second_id);
            self.second.mount(&mut second_child_ctx);
        }
        ctx.tree.sync_layout_children(second_id, ctx.layout);
        ctx.tree.sync_layout_children(root_id, ctx.layout);

        root_id
    }
}
