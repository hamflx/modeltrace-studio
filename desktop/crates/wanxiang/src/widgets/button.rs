use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    focus::{FocusCommand, FocusHandle},
    input::KeyEventKind,
    property::{bind_layout_property, bind_property, bind_visual_property, with_property, IntoProperty, Property},
    style::{BoxStyle, Color, CursorIcon, Edges, Length},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::Text,
};

/// Semantic visual variants for [`Button`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// Interactive button supporting reactive labels, semantic variants, hover / active /
/// focus / disabled visual states, and keyboard activation (`Enter` / `Space`).
pub struct Button {
    label: Property<String>,
    variant: ButtonVariant,
    background: Option<Property<Color>>,
    text_color: Option<Property<Color>>,
    width: Property<Length>,
    height: Property<Length>,
    padding: Edges,
    font_size: f32,
    disabled: Property<bool>,
    on_click: Option<Rc<dyn Fn() + 'static>>,
    focus_handle: Option<FocusHandle>,
    autofocus: bool,
    tab_index: Option<i32>,
}

impl Button {
    pub fn new(label: impl IntoProperty<String>) -> Self {
        Self {
            label: label.into_property(),
            variant: ButtonVariant::Primary,
            background: None,
            text_color: None,
            width: Property::Constant(Length::Auto),
            height: Property::Constant(Length::Auto),
            padding: Edges::xy(14.0, 8.0),
            font_size: 13.5,
            disabled: Property::Constant(false),
            on_click: None,
            focus_handle: None,
            autofocus: false,
            tab_index: None,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    pub fn secondary(self) -> Self {
        self.variant(ButtonVariant::Secondary)
    }

    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    pub fn background(mut self, color: impl IntoProperty<Color>) -> Self {
        self.background = Some(color.into_property());
        self
    }

    pub fn text_color(mut self, color: impl IntoProperty<Color>) -> Self {
        self.text_color = Some(color.into_property());
        self
    }

    pub fn width(mut self, width: impl IntoProperty<Length>) -> Self {
        self.width = width.into_property();
        self
    }

    pub fn height(mut self, height: impl IntoProperty<Length>) -> Self {
        self.height = height.into_property();
        self
    }

    pub fn padding(mut self, padding: impl Into<Edges>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = size.max(9.0);
        self
    }

    pub fn disabled(mut self, disabled: impl IntoProperty<bool>) -> Self {
        self.disabled = disabled.into_property();
        self
    }

    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    pub fn autofocus(mut self, autofocus: bool) -> Self {
        self.autofocus = autofocus;
        self
    }

    pub fn tab_index(mut self, index: i32) -> Self {
        self.tab_index = Some(index);
        self
    }
}

impl Widget for Button {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: Some(AlignItems::Center),
            justify_content: Some(JustifyContent::Center),
            flex_shrink: 0.0,
            padding: self.padding.to_taffy_lp(),
            size: Size {
                width: with_property(&self.width, |l| l.to_taffy()),
                height: with_property(&self.height, |l| l.to_taffy()),
            },
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);

        let hovered = ctx.scope.create_signal(false);
        let pressed = ctx.scope.create_signal(false);
        let focused = ctx.scope.create_signal(false);
        let is_disabled = ctx
            .scope
            .create_signal(with_property(&self.disabled, |d| *d));

        if !self.disabled.is_constant() {
            let dis_sig = is_disabled.clone();
            bind_property(&ctx.scope, &self.disabled, move |d| {
                dis_sig.set_if_changed(*d);
            });
        }

        let theme = ctx.theme.clone();
        let variant = self.variant;
        let custom_bg = self.background.clone();

        let box_style_prop = Property::derived({
            let theme = theme.clone();
            let hovered = hovered.clone();
            let pressed = pressed.clone();
            let focused = focused.clone();
            let is_disabled = is_disabled.clone();
            let custom_bg = custom_bg.clone();
            move || {
                let t = theme.get();
                let hov = hovered.get();
                let prs = pressed.get();
                let foc = focused.get();
                let dis = is_disabled.get();

                let (mut bg, mut border, mut border_w) = if let Some(ref custom) = custom_bg {
                    let base = with_property(custom, |c| *c);
                    let c = if dis {
                        base.with_alpha(0.45)
                    } else if prs {
                        base.darken(0.15)
                    } else if hov {
                        base.lighten(0.12)
                    } else {
                        base
                    };
                    (c, Color::TRANSPARENT, 0.0)
                } else {
                    match variant {
                        ButtonVariant::Primary => {
                            let c = if prs {
                                t.accent_active
                            } else if hov {
                                t.accent_hover
                            } else {
                                t.accent
                            };
                            (c, Color::TRANSPARENT, 0.0)
                        }
                        ButtonVariant::Secondary => {
                            let c = if prs {
                                t.bg_active
                            } else if hov {
                                t.bg_hover
                            } else {
                                t.bg_elevated
                            };
                            (c, t.border, 1.0)
                        }
                        ButtonVariant::Ghost => {
                            let c = if prs {
                                t.bg_active
                            } else if hov {
                                t.bg_hover
                            } else {
                                Color::TRANSPARENT
                            };
                            (c, Color::TRANSPARENT, 0.0)
                        }
                        ButtonVariant::Danger => {
                            let c = if prs {
                                t.danger.darken(0.15)
                            } else if hov {
                                t.danger_hover
                            } else {
                                t.danger
                            };
                            (c, Color::TRANSPARENT, 0.0)
                        }
                    }
                };

                if dis {
                    bg = bg.with_alpha(bg.a * 0.45);
                }
                if foc && !dis {
                    border = t.border_focus;
                    border_w = 1.5;
                }

                BoxStyle {
                    background: bg,
                    border_color: border,
                    border_width: border_w,
                    corner_radius: if t.pill_buttons { 999.0 } else { t.radius_sm },
                    ..Default::default()
                }
            }
        });

        let initial_box = with_property(&box_style_prop, |b| *b);
        let id = ctx.add_node(Some(layout_node), Some(Visual::Box(initial_box)));

        ctx.configure_node(id, |node| {
            node.focusable = true;
            node.autofocus = self.autofocus;
            node.tab_index = self.tab_index;
            node.focus_handle = self.focus_handle.clone();
            node.cursor = if is_disabled.get() {
                CursorIcon::NotAllowed
            } else {
                CursorIcon::Pointer
            };
        });

        if let Some(ref handle) = self.focus_handle {
            handle.bind(id, ctx.focus_commands.clone(), ctx.ui_updates.clone());
            let h = handle.clone();
            ctx.scope.on_cleanup(move || h.unbind());
        }
        if self.autofocus {
            ctx.focus_commands.push(FocusCommand::Focus(id));
        }

        // Keep cursor in sync with disabled state.
        {
            let dis = is_disabled.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let cursor = if dis.get() {
                    CursorIcon::NotAllowed
                } else {
                    CursorIcon::Pointer
                };
                ui.update_node(id, move |n| n.cursor = cursor);
            });
        }

        bind_visual_property(
            &ctx.scope,
            &box_style_prop,
            id,
            ctx.ui_updates.clone(),
            |b, visual| {
                *visual = Visual::Box(*b);
            },
        );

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

        let on_click = self.on_click.clone();
        let dis_for_click = is_disabled.clone();
        let dis_for_key = is_disabled.clone();
        let click_for_key = self.on_click.clone();
        let hov_sig = hovered.clone();
        let prs_down = pressed.clone();
        let prs_up = pressed.clone();
        let prs_leave = pressed.clone();
        let foc_sig = focused.clone();

        ctx.set_event_handlers(id, |h| {
            h.on_hover_change = Some(Rc::new(move |is_hov| {
                hov_sig.set_if_changed(is_hov);
                if !is_hov {
                    prs_leave.set_if_changed(false);
                }
            }));
            h.on_pointer_down = Some(Rc::new(move |_ev, _rect| {
                prs_down.set_if_changed(true);
                false
            }));
            h.on_pointer_up = Some(Rc::new(move |_ev, _rect| {
                prs_up.set_if_changed(false);
            }));
            h.on_focus_change = Some(Rc::new(move |is_foc| {
                foc_sig.set_if_changed(is_foc);
            }));
            if let Some(cb) = on_click {
                h.on_click = Some(Rc::new(move || {
                    if !dis_for_click.get() {
                        cb();
                    }
                }));
            }
            if let Some(cb) = click_for_key {
                h.on_key_event = Some(Rc::new(move |ev| {
                    if ev.kind == KeyEventKind::Down
                        && !dis_for_key.get()
                        && matches!(ev.key_code.0, WinitKeyCode::Enter | WinitKeyCode::Space)
                    {
                        cb();
                        return true;
                    }
                    false
                }));
            }
        });

        let fg_prop = Property::derived({
            let theme = theme.clone();
            let is_disabled = is_disabled.clone();
            let has_custom_bg = self.background.is_some();
            let custom_fg = self.text_color.clone();
            move || {
                let t = theme.get();
                let mut c = if let Some(ref fg) = custom_fg {
                    with_property(fg, |col| *col)
                } else if has_custom_bg {
                    t.text_on_accent
                } else {
                    match variant {
                        ButtonVariant::Primary | ButtonVariant::Danger => t.text_on_accent,
                        ButtonVariant::Secondary | ButtonVariant::Ghost => t.text_primary,
                    }
                };
                if is_disabled.get() {
                    c = c.with_alpha(0.5);
                }
                c
            }
        });

        let mut child_ctx = ctx.with_parent(id);
        Text::new(self.label.clone())
            .size(self.font_size)
            .weight(FontWeight::Medium)
            .color(fg_prop)
            .nowrap()
            .mount(&mut child_ctx);

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}
