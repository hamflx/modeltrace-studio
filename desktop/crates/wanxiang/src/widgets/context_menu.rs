use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    component::View,
    focus::FocusCommand,
    input::{KeyEventKind, MouseButton},
    property::{bind_visual_property, with_property, Property},
    reactive::Signal,
    style::{BoxStyle, Color, CursorIcon, Edges},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::{Divider, Empty, Text, When},
};

struct EmptyView;
impl View for EmptyView {
    type Body = Empty;
    fn body(&self) -> Self::Body {
        Empty
    }
}

/// Entry inside a right-click [`ContextMenu`].
#[derive(Clone)]
pub enum ContextMenuItem {
    Action {
        label: String,
        shortcut: Option<String>,
        danger: bool,
        on_select: Rc<dyn Fn() + 'static>,
    },
    Divider,
}

impl ContextMenuItem {
    pub fn action(label: impl Into<String>, on_select: impl Fn() + 'static) -> Self {
        Self::Action {
            label: label.into(),
            shortcut: None,
            danger: false,
            on_select: Rc::new(on_select),
        }
    }

    pub fn danger(label: impl Into<String>, on_select: impl Fn() + 'static) -> Self {
        Self::Action {
            label: label.into(),
            shortcut: None,
            danger: true,
            on_select: Rc::new(on_select),
        }
    }

    pub fn divider() -> Self {
        Self::Divider
    }

    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        if let Self::Action {
            shortcut: ref mut s,
            ..
        } = self
        {
            *s = Some(shortcut.into());
        }
        self
    }
}

/// Right-click context menu wrapper.
///
/// Opens a Liquid Glass / Fluent Acrylic floating popup menu (`z_index = 92`)
/// anchored at the exact right-click pointer location, escaping parent clipping
/// and dismissing automatically on outside click, item selection, or `Escape`.
pub struct ContextMenu {
    child: Box<dyn Widget>,
    items: Vec<ContextMenuItem>,
    min_width: f32,
}

impl ContextMenu {
    pub fn new<W: Widget + 'static>(child: W) -> Self {
        Self {
            child: Box::new(child),
            items: Vec::new(),
            min_width: 190.0,
        }
    }

    pub fn item(mut self, item: ContextMenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn action(self, label: impl Into<String>, on_select: impl Fn() + 'static) -> Self {
        self.item(ContextMenuItem::action(label, on_select))
    }

    pub fn divider(self) -> Self {
        self.item(ContextMenuItem::Divider)
    }

    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width.max(120.0);
        self
    }
}

impl Widget for ContextMenu {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let open = ctx.scope.create_signal(false);
        let anchor = ctx.scope.create_signal((0.0f32, 0.0f32));

        let root_layout = ctx.layout.new_node(
            Style {
                display: Display::Flex,
                position: Position::Relative,
                flex_direction: FlexDirection::Column,
                ..Default::default()
            },
            &[],
        );
        let root_id = ctx.add_node(Some(root_layout), None);

        // Open context menu on right-click anywhere inside child subtree.
        let open_rc = open.clone();
        let anchor_rc = anchor.clone();
        ctx.set_event_handlers(root_id, |h| {
            h.on_pointer_down = Some(Rc::new(move |ev, rect| {
                if ev.button == Some(MouseButton::Right) {
                    anchor_rc.set((ev.position.x - rect.x, ev.position.y - rect.y));
                    open_rc.set(true);
                    return true;
                }
                false
            }));
        });

        // Mount wrapped child
        {
            let mut cctx = ctx.with_parent(root_id);
            self.child.mount(&mut cctx);
        }

        // Mount floating menu overlay when open
        struct MenuOverlay {
            open: Signal<bool>,
            anchor: Signal<(f32, f32)>,
            items: Rc<Vec<ContextMenuItem>>,
            min_width: f32,
        }

        impl Widget for MenuOverlay {
            fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
                let host_id = ctx.add_node(None, None);

                // Full-screen invisible dismiss backdrop at z_index = 90
                let backdrop_layout = ctx.layout.new_node(
                    Style {
                        position: Position::Absolute,
                        inset: Rect {
                            left: LengthPercentageAuto::Length(-4000.0),
                            top: LengthPercentageAuto::Length(-4000.0),
                            right: LengthPercentageAuto::Auto,
                            bottom: LengthPercentageAuto::Auto,
                        },
                        size: Size {
                            width: Dimension::Length(10000.0),
                            height: Dimension::Length(10000.0),
                        },
                        ..Default::default()
                    },
                    &[],
                );
                let mut hctx = ctx.with_parent(host_id);
                let backdrop_id = hctx.add_node(Some(backdrop_layout), None);
                hctx.configure_node(backdrop_id, |n| {
                    n.z_index = 90;
                    n.escape_clip = true;
                    n.focusable = true;
                });
                hctx.focus_commands.push(FocusCommand::Focus(backdrop_id));

                let open_bg = self.open.clone();
                let open_esc = self.open.clone();
                hctx.set_event_handlers(backdrop_id, |h| {
                    h.on_pointer_down = Some(Rc::new(move |_, _| {
                        open_bg.set(false);
                        true
                    }));
                    h.on_key_event = Some(Rc::new(move |ev| {
                        if ev.kind == KeyEventKind::Down && ev.key_code.0 == WinitKeyCode::Escape {
                            open_esc.set(false);
                            return true;
                        }
                        false
                    }));
                });

                // Floating glass/elevated popup card anchored at right-click coordinates (z_index = 92)
                let (ax, ay) = hctx.runtime.untrack(|| self.anchor.get());
                let popup_layout = hctx.layout.new_node(
                    Style {
                        display: Display::Flex,
                        position: Position::Absolute,
                        flex_direction: FlexDirection::Column,
                        inset: Rect {
                            left: LengthPercentageAuto::Length(ax),
                            top: LengthPercentageAuto::Length(ay),
                            right: LengthPercentageAuto::Auto,
                            bottom: LengthPercentageAuto::Auto,
                        },
                        min_size: Size {
                            width: Dimension::Length(self.min_width),
                            height: Dimension::Auto,
                        },
                        padding: Edges::all(5.0).to_taffy_lp(),
                        gap: Size {
                            width: LengthPercentage::Length(0.0),
                            height: LengthPercentage::Length(2.0),
                        },
                        ..Default::default()
                    },
                    &[],
                );

                let theme = hctx.theme.clone();
                let t = hctx.runtime.untrack(|| theme.get());
                let popup_visual = if let Some(mat) = t.glass_overlay {
                    Visual::Glass {
                        material: mat,
                        corner_radius: t.radius_md,
                        border_color: t.glass_border,
                        border_width: 1.1,
                        shadow_blur: 20.0,
                        shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.42),
                        shadow_offset: [0.0, 8.0],
                    }
                } else {
                    Visual::Box(BoxStyle {
                        background: t.bg_elevated,
                        border_color: t.border,
                        border_width: 1.0,
                        corner_radius: t.radius_md,
                        shadow_blur: 18.0,
                        shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.40),
                        shadow_offset: [0.0, 8.0],
                    })
                };

                let popup_id = hctx.add_node(Some(popup_layout), Some(popup_visual));
                hctx.configure_node(popup_id, |n| {
                    n.z_index = 92;
                    n.escape_clip = true;
                });

                // Absorb clicks inside menu card so they don't fall through.
                hctx.set_event_handlers(popup_id, |h| {
                    h.on_pointer_down = Some(Rc::new(|_, _| false));
                });

                for item in self.items.iter() {
                    match item {
                        ContextMenuItem::Divider => {
                            let mut pctx = hctx.with_parent(popup_id);
                            Divider::horizontal().mount(&mut pctx);
                        }
                        ContextMenuItem::Action {
                            label,
                            shortcut,
                            danger,
                            on_select,
                        } => {
                            let row_layout = hctx.layout.new_node(
                                Style {
                                    display: Display::Flex,
                                    flex_direction: FlexDirection::Row,
                                    align_items: Some(AlignItems::Center),
                                    justify_content: Some(JustifyContent::SpaceBetween),
                                    gap: Size {
                                        width: LengthPercentage::Length(18.0),
                                        height: LengthPercentage::Length(0.0),
                                    },
                                    padding: Edges::xy(10.0, 6.0).to_taffy_lp(),
                                    size: Size {
                                        width: Dimension::Percent(1.0),
                                        height: Dimension::Auto,
                                    },
                                    ..Default::default()
                                },
                                &[],
                            );
                            let mut pctx = hctx.with_parent(popup_id);
                            let hov = pctx.scope.create_signal(false);
                            let is_danger = *danger;
                            let row_box = Property::derived({
                                let theme = theme.clone();
                                let hov = hov.clone();
                                move || {
                                    let t = theme.get();
                                    let bg = if hov.get() {
                                        if is_danger {
                                            t.danger.with_alpha(0.20)
                                        } else {
                                            t.accent.with_alpha(0.20)
                                        }
                                    } else {
                                        Color::TRANSPARENT
                                    };
                                    BoxStyle {
                                        background: bg,
                                        corner_radius: t.radius_sm,
                                        ..Default::default()
                                    }
                                }
                            });
                            let row_id = pctx.add_node(
                                Some(row_layout),
                                Some(Visual::Box(with_property(&row_box, |b| *b))),
                            );
                            bind_visual_property(
                                &pctx.scope,
                                &row_box,
                                row_id,
                                pctx.ui_updates.clone(),
                                |b, v| *v = Visual::Box(*b),
                            );
                            pctx.configure_node(row_id, |n| {
                                n.cursor = CursorIcon::Pointer;
                            });

                            let cb = on_select.clone();
                            let open_sel = self.open.clone();
                            let hov_cb = hov.clone();
                            pctx.set_event_handlers(row_id, |h| {
                                h.on_hover_change = Some(Rc::new(move |v| {
                                    hov_cb.set_if_changed(v);
                                }));
                                h.on_click = Some(Rc::new(move || {
                                    open_sel.set(false);
                                    cb();
                                }));
                            });

                            let fg = Property::derived({
                                let theme = theme.clone();
                                move || {
                                    let t = theme.get();
                                    if is_danger {
                                        t.danger
                                    } else {
                                        t.text_primary
                                    }
                                }
                            });
                            let mut rctx = pctx.with_parent(row_id);
                            Text::new(label.clone())
                                .size(13.0)
                                .weight(FontWeight::Medium)
                                .color(fg)
                                .nowrap()
                                .mount(&mut rctx);

                            if let Some(sc) = shortcut {
                                Text::new(sc.clone())
                                    .size(11.5)
                                    .muted()
                                    .nowrap()
                                    .mount(&mut rctx);
                            }
                            hctx.tree.sync_layout_children(row_id, hctx.layout);
                        }
                    }
                }

                hctx.tree.sync_layout_children(popup_id, hctx.layout);
                host_id
            }
        }

        struct MenuOverlayView {
            open: Signal<bool>,
            anchor: Signal<(f32, f32)>,
            items: Rc<Vec<ContextMenuItem>>,
            min_width: f32,
        }
        impl View for MenuOverlayView {
            type Body = MenuOverlay;
            fn body(&self) -> Self::Body {
                MenuOverlay {
                    open: self.open.clone(),
                    anchor: self.anchor.clone(),
                    items: self.items.clone(),
                    min_width: self.min_width,
                }
            }
        }

        let items_rc = Rc::new(self.items.clone());
        let min_width = self.min_width;
        {
            let mut octx = ctx.with_parent(root_id);
            When::new(
                open.clone(),
                move || MenuOverlayView {
                    open: open.clone(),
                    anchor: anchor.clone(),
                    items: items_rc.clone(),
                    min_width,
                },
                || EmptyView,
            )
            .mount(&mut octx);
        }

        ctx.tree.sync_layout_children(root_id, ctx.layout);
        root_id
    }
}
