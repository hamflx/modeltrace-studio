use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    input::KeyEventKind,
    property::{with_property, IntoProperty, Property},
    reactive::Signal,
    style::{BoxStyle, Color, CursorIcon},
    widget::{Widget, WidgetContext, WidgetId},
    widgets::Text,
};

/// Pill-shaped on/off toggle switch with spring-animated thumb glide and smooth
/// track color interpolation, driven by `Signal<bool>`.
pub struct Toggle {
    checked: Signal<bool>,
    label: Option<Property<String>>,
}

impl Toggle {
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

impl Widget for Toggle {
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
        let initial_t = if ctx.runtime.untrack(|| self.checked.get()) {
            1.0
        } else {
            0.0
        };
        let progress = ctx.animations.create_spring(&ctx.scope, initial_t, 420.0, 28.0);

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

        // Drive spring animation target whenever `checked` changes.
        {
            let checked = self.checked.clone();
            let anim = progress.clone();
            ctx.scope.create_effect(move || {
                let target = if checked.get() { 1.0 } else { 0.0 };
                anim.set_target(target);
            });
        }

        // Request paint-only redraws as animation / hover / focus / theme change.
        {
            let anim = progress.clone();
            let hovered = hovered.clone();
            let focused = focused.clone();
            let theme = ctx.theme.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = (anim.get(), hovered.get(), focused.get(), theme.get());
                ui.request_redraw();
            });
        }

        // Switch pill track + spring-gliding circular thumb.
        {
            let pill_style = Style {
                size: Size {
                    width: Dimension::Length(42.0),
                    height: Dimension::Length(22.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            };
            let pill_layout = ctx.layout.new_node(pill_style, &[]);
            let mut child_ctx = ctx.with_parent(id);
            let pill_id = child_ctx.add_node(Some(pill_layout), None);

            let anim = progress.clone();
            let hovered = hovered.clone();
            let focused = focused.clone();
            let theme = child_ctx.theme.clone();

            child_ctx.configure_node(pill_id, |node| {
                node.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let t_theme = theme.get();
                    let p = anim.get().clamp(0.0, 1.0);
                    let is_hov = hovered.get();
                    let is_foc = focused.get();

                    let off_bg = if is_hov {
                        t_theme.bg_active
                    } else {
                        t_theme.bg_elevated
                    };
                    let on_bg = if is_hov {
                        t_theme.switch_on.lighten(0.10)
                    } else {
                        t_theme.switch_on
                    };
                    let track_bg = off_bg.lerp(on_bg, p);

                    let border_color = if is_foc {
                        t_theme.border_focus
                    } else {
                        t_theme.border.lerp(on_bg, p)
                    };

                    scene.push_box(
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                        &BoxStyle {
                            background: track_bg,
                            border_color,
                            border_width: if is_foc { 1.5 } else { 1.0 },
                            corner_radius: rect.height * 0.5,
                            ..Default::default()
                        },
                        clip_phys,
                        scale,
                    );

                    let pad = 3.0;
                    let thumb_d = (rect.height - pad * 2.0).max(8.0);
                    let travel = (rect.width - pad * 2.0 - thumb_d).max(0.0);
                    let thumb_x = rect.x + pad + travel * p;
                    let thumb_y = rect.y + pad;

                    scene.push_box(
                        thumb_x,
                        thumb_y,
                        thumb_d,
                        thumb_d,
                        &BoxStyle {
                            background: Color::WHITE,
                            corner_radius: thumb_d * 0.5,
                            shadow_blur: 3.0,
                            shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.25),
                            shadow_offset: [0.0, 1.0],
                            ..Default::default()
                        },
                        clip_phys,
                        scale,
                    );
                }));
            });
        }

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
