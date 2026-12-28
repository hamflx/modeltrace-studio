use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    input::KeyEventKind,
    property::{bind_visual_property, with_property, Property},
    reactive::Signal,
    style::{BoxStyle, Color, CursorIcon, Edges},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::Text,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabsStyle {
    #[default]
    Segmented,
    Underline,
}

/// Reactive tab strip / segmented control driven by `Signal<usize>`.
pub struct Tabs {
    selected: Signal<usize>,
    labels: Vec<String>,
    style: TabsStyle,
}

impl Tabs {
    pub fn new(selected: Signal<usize>, labels: Vec<impl Into<String>>) -> Self {
        Self {
            selected,
            labels: labels.into_iter().map(Into::into).collect(),
            style: TabsStyle::Segmented,
        }
    }

    pub fn segmented(mut self) -> Self {
        self.style = TabsStyle::Segmented;
        self
    }

    pub fn underline(mut self) -> Self {
        self.style = TabsStyle::Underline;
        self
    }
}

impl Widget for Tabs {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let is_segmented = self.style == TabsStyle::Segmented;
        let container_style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: Some(AlignItems::Center),
            gap: Size {
                width: LengthPercentage::Length(if is_segmented { 4.0 } else { 12.0 }),
                height: LengthPercentage::Length(0.0),
            },
            padding: if is_segmented {
                Edges::all(4.0).to_taffy_lp()
            } else {
                Edges::ZERO.to_taffy_lp()
            },
            flex_shrink: 0.0,
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(container_style, &[]);

        let theme = ctx.theme.clone();
        let container_visual = if is_segmented {
            let t = ctx.runtime.untrack(|| theme.get());
            Some(Visual::Box(BoxStyle {
                background: t.bg_elevated,
                border_color: t.border_subtle,
                border_width: 1.0,
                corner_radius: t.radius_md,
                ..Default::default()
            }))
        } else {
            None
        };

        let id = ctx.add_node(Some(layout_node), container_visual);

        if is_segmented {
            let t_prop = Property::derived({
                let theme = theme.clone();
                move || {
                    let t = theme.get();
                    BoxStyle {
                        background: t.bg_elevated,
                        border_color: t.border_subtle,
                        border_width: 1.0,
                        corner_radius: t.radius_md,
                        ..Default::default()
                    }
                }
            });
            bind_visual_property(&ctx.scope, &t_prop, id, ctx.ui_updates.clone(), |b, v| {
                *v = Visual::Box(*b);
            });
        }

        let count = self.labels.len();
        for (idx, label) in self.labels.iter().enumerate() {
            let tab_style = Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                align_items: Some(AlignItems::Center),
                justify_content: Some(JustifyContent::Center),
                padding: if is_segmented {
                    Edges::xy(12.0, 6.0).to_taffy_lp()
                } else {
                    Edges::xy(6.0, 8.0).to_taffy_lp()
                },
                flex_shrink: 0.0,
                ..Default::default()
            };

            let tab_layout = ctx.layout.new_node(tab_style, &[]);
            let hovered = ctx.scope.create_signal(false);
            let selected = self.selected.clone();

            let tab_box_prop = Property::derived({
                let theme = theme.clone();
                let selected = selected.clone();
                let hovered = hovered.clone();
                move || {
                    let t = theme.get();
                    let active = selected.get() == idx;
                    let hov = hovered.get();
                    if is_segmented {
                        let bg = if active {
                            t.bg_surface
                        } else if hov {
                            t.bg_hover
                        } else {
                            Color::TRANSPARENT
                        };
                        BoxStyle {
                            background: bg,
                            border_color: if active { t.border } else { Color::TRANSPARENT },
                            border_width: if active { 1.0 } else { 0.0 },
                            corner_radius: t.radius_sm,
                            shadow_blur: if active { 3.0 } else { 0.0 },
                            shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.14),
                            shadow_offset: [0.0, 1.0],
                        }
                    } else {
                        BoxStyle::default()
                    }
                }
            });

            let mut parent_ctx = ctx.with_parent(id);
            let tab_id = parent_ctx.add_node(
                Some(tab_layout),
                if is_segmented {
                    Some(Visual::Box(with_property(&tab_box_prop, |b| *b)))
                } else {
                    None
                },
            );

            parent_ctx.configure_node(tab_id, |n| {
                n.focusable = true;
                n.cursor = CursorIcon::Pointer;
            });

            if is_segmented {
                bind_visual_property(
                    &parent_ctx.scope,
                    &tab_box_prop,
                    tab_id,
                    parent_ctx.ui_updates.clone(),
                    |b, v| *v = Visual::Box(*b),
                );
            } else {
                // Draw bottom accent underline for active underline tab.
                let sel_paint = selected.clone();
                let hov_paint = hovered.clone();
                let theme_paint = theme.clone();
                let ui_watch = parent_ctx.ui_updates.clone();
                {
                    let sel_w = selected.clone();
                    let hov_w = hovered.clone();
                    let th_w = theme.clone();
                    parent_ctx.scope.create_effect(move || {
                        let _ = (sel_w.get(), hov_w.get(), th_w.get());
                        ui_watch.request_redraw();
                    });
                }
                parent_ctx.configure_node(tab_id, |n| {
                    n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                        let t = theme_paint.get();
                        let active = sel_paint.get() == idx;
                        if active || hov_paint.get() {
                            scene.push_box(
                                rect.x,
                                rect.y + rect.height - 2.0,
                                rect.width,
                                2.0,
                                &BoxStyle {
                                    background: if active { t.accent } else { t.border },
                                    corner_radius: 1.0,
                                    ..Default::default()
                                },
                                clip_phys,
                                scale,
                            );
                        }
                    }));
                });
            }

            let sel_click = selected.clone();
            let sel_key = selected.clone();
            let hov_cb = hovered.clone();
            parent_ctx.set_event_handlers(tab_id, |h| {
                h.on_hover_change = Some(Rc::new(move |v| {
                    hov_cb.set_if_changed(v);
                }));
                h.on_click = Some(Rc::new(move || {
                    sel_click.set_if_changed(idx);
                }));
                h.on_key_event = Some(Rc::new(move |ev| {
                    if ev.kind != KeyEventKind::Down || count == 0 {
                        return false;
                    }
                    match ev.key_code.0 {
                        WinitKeyCode::Enter | WinitKeyCode::Space => {
                            sel_key.set_if_changed(idx);
                            true
                        }
                        WinitKeyCode::ArrowRight => {
                            let cur = sel_key.get();
                            sel_key.set_if_changed((cur + 1) % count);
                            true
                        }
                        WinitKeyCode::ArrowLeft => {
                            let cur = sel_key.get();
                            sel_key.set_if_changed(if cur == 0 { count - 1 } else { cur - 1 });
                            true
                        }
                        _ => false,
                    }
                }));
            });

            let text_color = Property::derived({
                let theme = theme.clone();
                let selected = selected.clone();
                let hovered = hovered.clone();
                move || {
                    let t = theme.get();
                    if selected.get() == idx {
                        if is_segmented {
                            t.text_primary
                        } else {
                            t.accent
                        }
                    } else if hovered.get() {
                        t.text_primary
                    } else {
                        t.text_secondary
                    }
                }
            });

            let mut text_ctx = parent_ctx.with_parent(tab_id);
            Text::new(label.clone())
                .size(13.0)
                .weight(FontWeight::Medium)
                .color(text_color)
                .nowrap()
                .mount(&mut text_ctx);
            ctx.tree.sync_layout_children(tab_id, ctx.layout);
        }

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}
