use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    input::KeyEventKind,
    property::{with_property, IntoProperty, Property},
    reactive::Signal,
    style::{BoxStyle, CursorIcon},
    widget::{Widget, WidgetContext, WidgetId},
    widgets::Text,
};

/// Theme-aware reactive checkbox control driven by `Signal<bool>`.
pub struct Checkbox {
    checked: Signal<bool>,
    label: Option<Property<String>>,
}

impl Checkbox {
    pub fn new(checked: Signal<bool>) -> Self {
        Self {
            checked,
            label: None,
        }
    }

    pub fn label(mut self, label: impl IntoProperty<String>) -> Self {
        self.label = Some(label.into_property());
        self
    }
}

impl Widget for Checkbox {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: Some(AlignItems::Center),
            gap: Size {
                width: LengthPercentage::Length(8.0),
                height: LengthPercentage::Length(0.0),
            },
            flex_shrink: 0.0,
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);
        let id = ctx.add_node(Some(layout_node), None);

        let hovered = ctx.scope.create_signal(false);
        let focused = ctx.scope.create_signal(false);

        ctx.configure_node(id, |node| {
            node.focusable = true;
            node.cursor = CursorIcon::Pointer;
        });

        let checked_click = self.checked.clone();
        let checked_key = self.checked.clone();
        let hov_sig = hovered.clone();
        let foc_sig = focused.clone();

        ctx.set_event_handlers(id, |h| {
            h.on_hover_change = Some(Rc::new(move |v| {
                hov_sig.set_if_changed(v);
            }));
            h.on_focus_change = Some(Rc::new(move |v| {
                foc_sig.set_if_changed(v);
            }));
            h.on_click = Some(Rc::new(move || {
                checked_click.update(|v| *v = !*v);
            }));
            h.on_key_event = Some(Rc::new(move |ev| {
                if ev.kind == KeyEventKind::Down
                    && matches!(ev.key_code.0, WinitKeyCode::Space | WinitKeyCode::Enter)
                {
                    checked_key.update(|v| *v = !*v);
                    return true;
                }
                false
            }));
        });

        // Trigger redraw whenever checked / hover / focus / theme changes.
        {
            let checked = self.checked.clone();
            let hovered = hovered.clone();
            let focused = focused.clone();
            let theme = ctx.theme.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = (checked.get(), hovered.get(), focused.get(), theme.get());
                ui.request_redraw();
            });
        }

        // Child 1: 18x18 rounded checkbox box with custom inner check mark.
        {
            let box_style = Style {
                size: Size {
                    width: Dimension::Length(18.0),
                    height: Dimension::Length(18.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            };
            let box_layout = ctx.layout.new_node(box_style, &[]);
            let mut child_ctx = ctx.with_parent(id);
            let box_id = child_ctx.add_node(Some(box_layout), None);

            let checked = self.checked.clone();
            let hovered = hovered.clone();
            let focused = focused.clone();
            let theme = child_ctx.theme.clone();

            child_ctx.configure_node(box_id, |node| {
                node.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let t = theme.get();
                    let is_checked = checked.get();
                    let is_hov = hovered.get();
                    let is_foc = focused.get();

                    let bg = if is_checked {
                        if is_hov { t.accent_hover } else { t.accent }
                    } else if is_hov {
                        t.bg_hover
                    } else {
                        t.bg_input
                    };

                    let border_color = if is_foc {
                        t.border_focus
                    } else if is_checked {
                        bg
                    } else {
                        t.border
                    };

                    scene.push_box(
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                        &BoxStyle {
                            background: bg,
                            border_color,
                            border_width: if is_foc { 1.5 } else { 1.25 },
                            corner_radius: 4.5,
                            ..Default::default()
                        },
                        clip_phys,
                        scale,
                    );

                    // Crisp anti-aliased SDF vector checkmark (`✓`) when checked.
                    if is_checked {
                        scene.push_checkmark(
                            rect.x,
                            rect.y,
                            rect.width,
                            rect.height,
                            2.1,
                            t.text_on_accent,
                            clip_phys,
                            scale,
                        );
                    }
                }));
            });
        }

        // Child 2: optional reactive text label.
        if let Some(ref label_prop) = self.label {
            let show = !label_prop.is_constant() || !with_property(label_prop, |s| s.is_empty());
            if show {
                let mut child_ctx = ctx.with_parent(id);
                Text::new(label_prop.clone())
                    .size(14.0)
                    .nowrap()
                    .mount(&mut child_ctx);
            }
        }

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}
