use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    component::View,
    input::KeyEventKind,
    property::{with_property, IntoProperty, Property},
    reactive::Signal,
    style::{Align, BoxStyle, Color, Edges, Justify},
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::{Button, Column, Divider, Empty, Row, Spacer, Text, When},
};

struct EmptyView;
impl View for EmptyView {
    type Body = Empty;
    fn body(&self) -> Self::Body {
        Empty
    }
}

/// Centered floating modal dialog with dimmed backdrop (`z_index = 100`),
/// pointer blocking, optional backdrop-click dismissal, and `Escape` close.
///
/// Attach via [`Scaffold::overlay`](crate::widgets::Scaffold::overlay) or a
/// root [`Stack`](crate::widgets::Stack).
pub struct Modal<F> {
    open: Signal<bool>,
    title: Property<String>,
    width: f32,
    dismiss_on_backdrop: bool,
    make_body: F,
}

impl<F, V> Modal<F>
where
    F: Fn() -> V + Clone + 'static,
    V: View + 'static,
{
    pub fn new(open: Signal<bool>, title: impl IntoProperty<String>, make_body: F) -> Self {
        Self {
            open,
            title: title.into_property(),
            width: 440.0,
            dismiss_on_backdrop: true,
            make_body,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(240.0);
        self
    }

    pub fn dismiss_on_backdrop(mut self, dismiss: bool) -> Self {
        self.dismiss_on_backdrop = dismiss;
        self
    }
}

impl<F, V> Widget for Modal<F>
where
    F: Fn() -> V + Clone + 'static,
    V: View + 'static,
{
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let open = self.open.clone();
        let title = self.title.clone();
        let width = self.width;
        let dismiss_on_backdrop = self.dismiss_on_backdrop;
        let make_body = self.make_body.clone();

        struct OpenModalWidget<F> {
            open: Signal<bool>,
            title: Property<String>,
            width: f32,
            dismiss_on_backdrop: bool,
            make_body: F,
        }

        impl<F, V> Widget for OpenModalWidget<F>
        where
            F: Fn() -> V + Clone + 'static,
            V: View + 'static,
        {
            fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
                // Full-viewport absolute dimmed backdrop at z_index = 100.
                let backdrop_style = Style {
                    display: Display::Flex,
                    position: Position::Absolute,
                    inset: Rect {
                        left: LengthPercentageAuto::Length(0.0),
                        right: LengthPercentageAuto::Length(0.0),
                        top: LengthPercentageAuto::Length(0.0),
                        bottom: LengthPercentageAuto::Length(0.0),
                    },
                    align_items: Some(AlignItems::Center),
                    justify_content: Some(JustifyContent::Center),
                    ..Default::default()
                };
                let backdrop_layout = ctx.layout.new_node(backdrop_style, &[]);
                let backdrop_id = ctx.add_node(
                    Some(backdrop_layout),
                    Some(Visual::Box(BoxStyle::fill(Color::rgba(0.0, 0.0, 0.0, 0.56)))),
                );
                ctx.configure_node(backdrop_id, |n| {
                    n.z_index = 100;
                    n.escape_clip = true;
                    n.focusable = true;
                    n.trap_focus = true;
                    n.tab_index = Some(-1);
                });

                let open_bg = self.open.clone();
                let open_esc = self.open.clone();
                let dismiss_bg = self.dismiss_on_backdrop;
                ctx.set_event_handlers(backdrop_id, |h| {
                    h.on_click = Some(Rc::new(move || {
                        if dismiss_bg {
                            open_bg.set(false);
                        }
                    }));
                    h.on_wheel = Some(Rc::new(|_, _| true)); // Block wheel scrolling behind modal.
                    h.on_key_event = Some(Rc::new(move |ev| {
                        if ev.kind == KeyEventKind::Down && ev.key_code.0 == WinitKeyCode::Escape {
                            open_esc.set(false);
                            return true;
                        }
                        false
                    }));
                });

                // Centered elevated modal card.
                let card_style = Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    align_items: Some(AlignItems::Stretch),
                    size: Size {
                        width: Dimension::Length(self.width),
                        height: Dimension::Auto,
                    },
                    padding: Edges::all(20.0).to_taffy_lp(),
                    gap: Size {
                        width: LengthPercentage::Length(0.0),
                        height: LengthPercentage::Length(14.0),
                    },
                    ..Default::default()
                };
                let card_layout = ctx.layout.new_node(card_style, &[]);
                let t = ctx.runtime.untrack(|| ctx.theme.get());
                let mut bctx = ctx.with_parent(backdrop_id);
                let card_visual = if let Some(mat) = t.glass_overlay {
                    Visual::Glass {
                        material: mat,
                        corner_radius: t.radius_lg,
                        border_color: t.glass_border,
                        border_width: 1.2,
                        shadow_blur: 28.0,
                        shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.50),
                        shadow_offset: [0.0, 12.0],
                    }
                } else {
                    Visual::Box(BoxStyle {
                        background: t.bg_surface,
                        border_color: t.border,
                        border_width: 1.0,
                        corner_radius: t.radius_lg,
                        shadow_blur: 24.0,
                        shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.50),
                        shadow_offset: [0.0, 10.0],
                    })
                };
                let card_id = bctx.add_node(Some(card_layout), Some(card_visual));
                // Absorb clicks inside the dialog card so they don't bubble to backdrop dismiss.
                bctx.set_event_handlers(card_id, |h| {
                    h.on_click = Some(Rc::new(|| {}));
                });

                let close_x = self.open.clone();
                let title_str = with_property(&self.title, |s| s.clone());
                let body_widget = (self.make_body)().body();
                let mut cctx = bctx.with_parent(card_id);
                Column::new()
                    .spacing(14.0)
                    .align_items(Align::Stretch)
                    .push(
                        Row::new()
                            .justify_content(Justify::SpaceBetween)
                            .push(Text::new(title_str).size(17.0).bold())
                            .push(Spacer::new())
                            .push(
                                Button::new("Close")
                                    .ghost()
                                    .padding(Edges::xy(8.0, 4.0))
                                    .on_click(move || close_x.set(false)),
                            ),
                    )
                    .push(Divider::horizontal())
                    .push(body_widget)
                    .mount(&mut cctx);

                ctx.tree.sync_layout_children(card_id, ctx.layout);
                ctx.tree.sync_layout_children(backdrop_id, ctx.layout);
                backdrop_id
            }
        }

        struct OpenModalView<F> {
            open: Signal<bool>,
            title: Property<String>,
            width: f32,
            dismiss_on_backdrop: bool,
            make_body: F,
        }
        impl<F, V> View for OpenModalView<F>
        where
            F: Fn() -> V + Clone + 'static,
            V: View + 'static,
        {
            type Body = OpenModalWidget<F>;
            fn body(&self) -> Self::Body {
                OpenModalWidget {
                    open: self.open.clone(),
                    title: self.title.clone(),
                    width: self.width,
                    dismiss_on_backdrop: self.dismiss_on_backdrop,
                    make_body: self.make_body.clone(),
                }
            }
        }

        When::new(
            open.clone(),
            move || OpenModalView {
                open: open.clone(),
                title: title.clone(),
                width,
                dismiss_on_backdrop,
                make_body: make_body.clone(),
            },
            || EmptyView,
        )
        .mount(ctx)
    }
}
