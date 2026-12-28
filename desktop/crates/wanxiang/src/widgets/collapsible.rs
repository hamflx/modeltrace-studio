use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    component::View,
    input::KeyEventKind,
    property::{bind_visual_property, with_property, IntoProperty, Property},
    reactive::Signal,
    style::{BoxStyle, Color, CursorIcon, Edges},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::{Empty, Text, When},
};

struct EmptyView;

impl View for EmptyView {
    type Body = Empty;
    fn body(&self) -> Self::Body {
        Empty
    }
}

/// Expandable / collapsible disclosure section with a crisp SDF vector chevron
/// header and conditionally mounted body (`When`).
pub struct Collapsible<F> {
    title: Property<String>,
    open: Option<Signal<bool>>,
    default_open: bool,
    make_content: F,
}

impl<F, V> Collapsible<F>
where
    F: Fn() -> V + Clone + 'static,
    V: View + 'static,
{
    pub fn new(title: impl IntoProperty<String>, make_content: F) -> Self {
        Self {
            title: title.into_property(),
            open: None,
            default_open: false,
            make_content,
        }
    }

    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
}

impl<F, V> Widget for Collapsible<F>
where
    F: Fn() -> V + Clone + 'static,
    V: View + 'static,
{
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let open = match &self.open {
            Some(sig) => sig.clone(),
            None => ctx.scope.create_signal(self.default_open),
        };
        let hovered = ctx.scope.create_signal(false);
        let theme = ctx.theme.clone();

        let root_style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: Some(AlignItems::Stretch),
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Auto,
            },
            ..Default::default()
        };
        let root_layout = ctx.layout.new_node(root_style, &[]);

        let card_prop = Property::derived({
            let theme = theme.clone();
            move || {
                let t = theme.get();
                BoxStyle {
                    background: t.bg_surface,
                    border_color: t.border,
                    border_width: 1.0,
                    corner_radius: t.radius_md,
                    ..Default::default()
                }
            }
        });
        let root_id = ctx.add_node(
            Some(root_layout),
            Some(Visual::Box(with_property(&card_prop, |b| *b))),
        );
        bind_visual_property(&ctx.scope, &card_prop, root_id, ctx.ui_updates.clone(), |b, v| {
            *v = Visual::Box(*b);
        });

        // Header button row
        let header_style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: Some(AlignItems::Center),
            gap: Size {
                width: LengthPercentage::Length(8.0),
                height: LengthPercentage::Length(0.0),
            },
            padding: Edges::xy(12.0, 10.0).to_taffy_lp(),
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Auto,
            },
            ..Default::default()
        };
        let header_layout = ctx.layout.new_node(header_style, &[]);
        let header_bg_prop = Property::derived({
            let theme = theme.clone();
            let hovered = hovered.clone();
            move || {
                let t = theme.get();
                BoxStyle {
                    background: if hovered.get() {
                        t.bg_hover
                    } else {
                        Color::TRANSPARENT
                    },
                    corner_radius: t.radius_md,
                    ..Default::default()
                }
            }
        });

        let mut root_ctx = ctx.with_parent(root_id);
        let header_id = root_ctx.add_node(
            Some(header_layout),
            Some(Visual::Box(with_property(&header_bg_prop, |b| *b))),
        );
        bind_visual_property(
            &root_ctx.scope,
            &header_bg_prop,
            header_id,
            root_ctx.ui_updates.clone(),
            |b, v| *v = Visual::Box(*b),
        );

        root_ctx.configure_node(header_id, |n| {
            n.focusable = true;
            n.cursor = CursorIcon::Pointer;
        });

        let open_click = open.clone();
        let open_key = open.clone();
        let hov_cb = hovered.clone();
        root_ctx.set_event_handlers(header_id, |h| {
            h.on_hover_change = Some(Rc::new(move |v| {
                hov_cb.set_if_changed(v);
            }));
            h.on_click = Some(Rc::new(move || {
                open_click.update(|v| *v = !*v);
            }));
            h.on_key_event = Some(Rc::new(move |ev| {
                if ev.kind == KeyEventKind::Down
                    && matches!(ev.key_code.0, WinitKeyCode::Enter | WinitKeyCode::Space)
                {
                    open_key.update(|v| *v = !*v);
                    return true;
                }
                false
            }));
        });

        // Chevron indicator box
        {
            let chev_style = Style {
                size: Size {
                    width: Dimension::Length(14.0),
                    height: Dimension::Length(14.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            };
            let chev_layout = root_ctx.layout.new_node(chev_style, &[]);
            let mut hctx = root_ctx.with_parent(header_id);
            let chev_id = hctx.add_node(Some(chev_layout), None);

            let open_paint = open.clone();
            let theme_paint = theme.clone();
            let ui_watch = hctx.ui_updates.clone();
            {
                let ow = open.clone();
                let tw = theme.clone();
                hctx.scope.create_effect(move || {
                    let _ = (ow.get(), tw.get());
                    ui_watch.request_redraw();
                });
            }

            hctx.configure_node(chev_id, |n| {
                n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let t = theme_paint.get();
                    scene.push_chevron(
                        rect.x + rect.width * 0.5,
                        rect.y + rect.height * 0.5,
                        8.0,
                        open_paint.get(),
                        1.75,
                        t.text_secondary,
                        clip_phys,
                        scale,
                    );
                }));
            });

            Text::new(self.title.clone())
                .size(14.0)
                .weight(FontWeight::SemiBold)
                .mount(&mut hctx);
        }
        ctx.tree.sync_layout_children(header_id, ctx.layout);

        // Conditional body wrapped cleanly in padding.
        let make_content = self.make_content.clone();
        struct PaddedBody<V: View + 'static> {
            inner: V,
        }
        impl<V: View + 'static> View for PaddedBody<V> {
            type Body = crate::widgets::Container;
            fn body(&self) -> Self::Body {
                crate::widgets::Container::new(self.inner.body())
                    .padding(Edges::trbl(0.0, 14.0, 14.0, 14.0))
                    .width(crate::style::Length::Percent(100.0))
            }
        }

        {
            let mut body_ctx = ctx.with_parent(root_id);
            When::new(
                open,
                move || PaddedBody {
                    inner: make_content(),
                },
                || EmptyView,
            )
            .mount(&mut body_ctx);
        }

        ctx.tree.sync_layout_children(root_id, ctx.layout);
        root_id
    }
}
