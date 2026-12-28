//! Authentic macOS Tahoe / Aqua native UI components:
//! - [`TrafficLights`] (unified group-hover Close / Minimize / Zoom window buttons)
//! - [`MacTitleBar`] (42px Liquid Glass / frosted unified titlebar with centered title)
//! - [`MacPushButton`] (capsule push button with Apple blue prominent accent & subtle rim)
//! - [`MacSwitch`] (Apple green spring-animated system switch)
//! - [`MacSidebar`] (translucent Liquid Glass / Frosted macOS source-list sidebar)

use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    animation::SpringPreset,
    focus::FocusHandle,
    input::KeyEventKind,
    property::{IntoProperty, Property},
    reactive::Signal,
    scene::{GlassMaterial, GradientDirection},
    style::{BoxStyle, Color, CursorIcon, Edges},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::Text,
};

#[derive(Clone, Copy)]
enum TrafficKind {
    Close,
    Minimize,
    Maximize,
}

/// Authentic macOS Traffic Lights (`#FF5F56` Close, `#FFBD2E` Minimize, `#27C93F` Zoom).
///
/// Hovering over the control group reveals all three crisp vector glyphs simultaneously
/// (`×`, `−`, `+`), matching native macOS AppKit / SwiftUI window behavior.
pub struct TrafficLights {
    on_close: Option<Rc<dyn Fn() + 'static>>,
    on_minimize: Option<Rc<dyn Fn() + 'static>>,
    on_maximize: Option<Rc<dyn Fn() + 'static>>,
}

impl Default for TrafficLights {
    fn default() -> Self {
        Self::new()
    }
}

impl TrafficLights {
    pub fn new() -> Self {
        Self {
            on_close: None,
            on_minimize: None,
            on_maximize: None,
        }
    }

    pub fn on_close(mut self, f: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    pub fn on_minimize(mut self, f: impl Fn() + 'static) -> Self {
        self.on_minimize = Some(Rc::new(f));
        self
    }

    pub fn on_maximize(mut self, f: impl Fn() + 'static) -> Self {
        self.on_maximize = Some(Rc::new(f));
        self
    }
}

impl Widget for TrafficLights {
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
        let group_id = ctx.add_node(Some(layout_node), None);

        let group_hovered = ctx.scope.create_signal(false);
        {
            let gh = group_hovered.clone();
            ctx.set_event_handlers(group_id, |h| {
                h.on_hover_change = Some(Rc::new(move |v| {
                    gh.set_if_changed(v);
                }));
            });
        }

        {
            let gh = group_hovered.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = gh.get();
                ui.request_redraw();
            });
        }

        let win_close = ctx.window.clone();
        let win_min = ctx.window.clone();
        let win_max = ctx.window.clone();

        let close_cb: Rc<dyn Fn()> = self
            .on_close
            .clone()
            .unwrap_or_else(|| Rc::new(move || win_close.request_close()));
        let min_cb: Rc<dyn Fn()> = self
            .on_minimize
            .clone()
            .unwrap_or_else(|| Rc::new(move || win_min.minimize()));
        let max_cb: Rc<dyn Fn()> = self
            .on_maximize
            .clone()
            .unwrap_or_else(|| Rc::new(move || win_max.toggle_maximize()));

        let buttons = [
            (
                TrafficKind::Close,
                Color::hex(0xFF5F56),
                Color::hex(0xE0443E),
                Color::hex(0x4D0000),
                close_cb,
            ),
            (
                TrafficKind::Minimize,
                Color::hex(0xFFBD2E),
                Color::hex(0xDEA123),
                Color::hex(0x995700),
                min_cb,
            ),
            (
                TrafficKind::Maximize,
                Color::hex(0x27C93F),
                Color::hex(0x1AAB29),
                Color::hex(0x006500),
                max_cb,
            ),
        ];

        for (kind, fill, border, glyph_color, cb) in buttons {
            let dot_layout = ctx.layout.new_node(
                Style {
                    size: Size {
                        width: Dimension::Length(12.0),
                        height: Dimension::Length(12.0),
                    },
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                &[],
            );
            let mut gctx = ctx.with_parent(group_id);
            let dot_id = gctx.add_node(Some(dot_layout), None);
            let pressed = gctx.scope.create_signal(false);
            let gh_paint = group_hovered.clone();
            let prs_paint = pressed.clone();

            {
                let prs = pressed.clone();
                let ui = gctx.ui_updates.clone();
                gctx.scope.create_effect(move || {
                    let _ = prs.get();
                    ui.request_redraw();
                });
            }

            gctx.configure_node(dot_id, |n| {
                n.cursor = CursorIcon::Pointer;
                n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let base = if prs_paint.get() {
                        fill.darken(0.18)
                    } else {
                        fill
                    };
                    scene.push_box(
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                        &BoxStyle {
                            background: base,
                            border_color: border,
                            border_width: 0.65,
                            corner_radius: rect.width * 0.5,
                            ..Default::default()
                        },
                        clip_phys,
                        scale,
                    );

                    if gh_paint.get() {
                        let cx = rect.x + rect.width * 0.5;
                        let cy = rect.y + rect.height * 0.5;
                        let r = 2.6;
                        match kind {
                            TrafficKind::Close => {
                                scene.push_line(
                                    cx - r,
                                    cy - r,
                                    cx + r,
                                    cy + r,
                                    1.3,
                                    glyph_color,
                                    clip_phys,
                                    scale,
                                );
                                scene.push_line(
                                    cx + r,
                                    cy - r,
                                    cx - r,
                                    cy + r,
                                    1.3,
                                    glyph_color,
                                    clip_phys,
                                    scale,
                                );
                            }
                            TrafficKind::Minimize => {
                                scene.push_line(
                                    cx - r - 0.3,
                                    cy,
                                    cx + r + 0.3,
                                    cy,
                                    1.4,
                                    glyph_color,
                                    clip_phys,
                                    scale,
                                );
                            }
                            TrafficKind::Maximize => {
                                scene.push_line(
                                    cx - r,
                                    cy,
                                    cx + r,
                                    cy,
                                    1.3,
                                    glyph_color,
                                    clip_phys,
                                    scale,
                                );
                                scene.push_line(
                                    cx,
                                    cy - r,
                                    cx,
                                    cy + r,
                                    1.3,
                                    glyph_color,
                                    clip_phys,
                                    scale,
                                );
                            }
                        }
                    }
                }));
            });

            let prs_down = pressed.clone();
            let prs_up = pressed.clone();
            let prs_leave = pressed.clone();
            gctx.set_event_handlers(dot_id, |h| {
                h.on_pointer_down = Some(Rc::new(move |_, _| {
                    prs_down.set_if_changed(true);
                    true
                }));
                h.on_pointer_up = Some(Rc::new(move |_, _| {
                    prs_up.set_if_changed(false);
                }));
                h.on_hover_change = Some(Rc::new(move |hov| {
                    if !hov {
                        prs_leave.set_if_changed(false);
                    }
                }));
                h.on_click = Some(cb);
            });
        }

        ctx.tree.sync_layout_children(group_id, ctx.layout);
        group_id
    }
}

/// Authentic macOS Tahoe 42px unified titlebar with left [`TrafficLights`],
/// centered title, optional trailing toolbar widget, translucent glass backdrop,
/// and drag-to-move window support.
pub struct MacTitleBar {
    title: Property<String>,
    subtitle: Option<Property<String>>,
    trailing: Option<Box<dyn Widget>>,
    on_close: Option<Rc<dyn Fn() + 'static>>,
    on_minimize: Option<Rc<dyn Fn() + 'static>>,
    on_maximize: Option<Rc<dyn Fn() + 'static>>,
}

impl MacTitleBar {
    pub fn new(title: impl IntoProperty<String>) -> Self {
        Self {
            title: title.into_property(),
            subtitle: None,
            trailing: None,
            on_close: None,
            on_minimize: None,
            on_maximize: None,
        }
    }

    pub fn subtitle(mut self, subtitle: impl IntoProperty<String>) -> Self {
        self.subtitle = Some(subtitle.into_property());
        self
    }

    pub fn trailing<W: Widget + 'static>(mut self, widget: W) -> Self {
        self.trailing = Some(Box::new(widget));
        self
    }

    pub fn on_close(mut self, f: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    pub fn on_minimize(mut self, f: impl Fn() + 'static) -> Self {
        self.on_minimize = Some(Rc::new(f));
        self
    }

    pub fn on_maximize(mut self, f: impl Fn() + 'static) -> Self {
        self.on_maximize = Some(Rc::new(f));
        self
    }
}

impl Widget for MacTitleBar {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: Some(AlignItems::Center),
            justify_content: Some(JustifyContent::SpaceBetween),
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Length(42.0),
            },
            padding: Edges::xy(14.0, 0.0).to_taffy_lp(),
            flex_shrink: 0.0,
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);
        let theme = ctx.theme.clone();

        let build_visual = {
            let theme = theme.clone();
            move || {
                let t = theme.get();
                if let Some(mat) = t.glass_surface {
                    Visual::Glass {
                        material: mat,
                        corner_radius: 0.0,
                        border_color: t.glass_border,
                        border_width: 0.0,
                        shadow_blur: 0.0,
                        shadow_color: Color::TRANSPARENT,
                        shadow_offset: [0.0, 0.0],
                    }
                } else {
                    Visual::Box(BoxStyle::fill(t.bg_surface))
                }
            }
        };

        let id = ctx.add_node(Some(layout_node), Some(ctx.runtime.untrack(&build_visual)));

        {
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let v = build_visual();
                ui.update_visual(id, move |slot| *slot = v);
            });
        }

        // Bottom hairline divider + drag-to-move window.
        let theme_paint = theme.clone();
        ctx.configure_node(id, |n| {
            n.overlay_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let t = theme_paint.get();
                scene.push_rect(
                    rect.x,
                    rect.y + rect.height - 1.0,
                    rect.width,
                    1.0,
                    t.border.with_alpha(0.65),
                    clip_phys,
                    scale,
                );
            }));
        });

        let win_drag = ctx.window.clone();
        ctx.set_event_handlers(id, |h| {
            h.on_pointer_down = Some(Rc::new(move |_, _| {
                win_drag.drag_window();
                false
            }));
        });

        // Left: Traffic Lights
        let mut lights = TrafficLights::new();
        if let Some(ref f) = self.on_close {
            let f = f.clone();
            lights = lights.on_close(move || f());
        }
        if let Some(ref f) = self.on_minimize {
            let f = f.clone();
            lights = lights.on_minimize(move || f());
        }
        if let Some(ref f) = self.on_maximize {
            let f = f.clone();
            lights = lights.on_maximize(move || f());
        }
        {
            let mut cctx = ctx.with_parent(id);
            lights.mount(&mut cctx);
        }

        // Center: Title (+ optional subtle subtitle)
        {
            let center_style = Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                align_items: Some(AlignItems::Center),
                justify_content: Some(JustifyContent::Center),
                gap: Size {
                    width: LengthPercentage::Length(8.0),
                    height: LengthPercentage::Length(0.0),
                },
                flex_grow: 1.0,
                ..Default::default()
            };
            let center_layout = ctx.layout.new_node(center_style, &[]);
            let mut pctx = ctx.with_parent(id);
            let center_id = pctx.add_node(Some(center_layout), None);
            let mut cctx = pctx.with_parent(center_id);
            Text::new(self.title.clone())
                .size(13.5)
                .weight(FontWeight::SemiBold)
                .nowrap()
                .mount(&mut cctx);
            if let Some(ref sub) = self.subtitle {
                Text::new(sub.clone())
                    .size(12.0)
                    .muted()
                    .nowrap()
                    .mount(&mut cctx);
            }
            ctx.tree.sync_layout_children(center_id, ctx.layout);
        }

        // Right: Trailing controls or balancing spacer
        if let Some(ref trailing) = self.trailing {
            let mut cctx = ctx.with_parent(id);
            trailing.mount(&mut cctx);
        } else {
            let spacer_layout = ctx.layout.new_node(
                Style {
                    size: Size {
                        width: Dimension::Length(52.0),
                        height: Dimension::Length(12.0),
                    },
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                &[],
            );
            let mut cctx = ctx.with_parent(id);
            cctx.add_node(Some(spacer_layout), None);
        }

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MacButtonStyle {
    Default,
    Prominent,
    Destructive,
}

/// Authentic macOS Tahoe capsule push button with top specular sheen.
pub struct MacPushButton {
    label: Property<String>,
    style: MacButtonStyle,
    on_click: Option<Rc<dyn Fn() + 'static>>,
    focus_handle: Option<FocusHandle>,
}

impl MacPushButton {
    pub fn new(label: impl IntoProperty<String>) -> Self {
        Self {
            label: label.into_property(),
            style: MacButtonStyle::Default,
            on_click: None,
            focus_handle: None,
        }
    }

    /// Apple blue prominent capsule button (`NSButton.BezelStyle.push` / `.borderedProminent`).
    pub fn prominent(mut self) -> Self {
        self.style = MacButtonStyle::Prominent;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.style = MacButtonStyle::Destructive;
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
}

impl Widget for MacPushButton {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let layout_node = ctx.layout.new_node(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                align_items: Some(AlignItems::Center),
                justify_content: Some(JustifyContent::Center),
                padding: Edges::xy(16.0, 7.0).to_taffy_lp(),
                flex_shrink: 0.0,
                ..Default::default()
            },
            &[],
        );

        let hovered = ctx.scope.create_signal(false);
        let pressed = ctx.scope.create_signal(false);
        let id = ctx.add_node(Some(layout_node), None);

        let btn_style = self.style;
        let theme = ctx.theme.clone();
        let hov_paint = hovered.clone();
        let prs_paint = pressed.clone();

        {
            let hov = hovered.clone();
            let prs = pressed.clone();
            let t = theme.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = (hov.get(), prs.get(), t.get());
                ui.request_redraw();
            });
        }

        ctx.configure_node(id, |n| {
            n.focusable = true;
            n.focus_handle = self.focus_handle.clone();
            n.cursor = CursorIcon::Pointer;
            n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let t = theme.get();
                let hov = hov_paint.get();
                let prs = prs_paint.get();
                let radius = rect.height * 0.5;

                let (top_c, bot_c, border_c) = match btn_style {
                    MacButtonStyle::Prominent => {
                        let base = if t.is_dark {
                            Color::hex(0x0A84FF)
                        } else {
                            Color::hex(0x007AFF)
                        };
                        let c = if prs {
                            base.darken(0.14)
                        } else if hov {
                            base.lighten(0.08)
                        } else {
                            base
                        };
                        (c.lighten(0.10), c.darken(0.06), Color::rgba(1.0, 1.0, 1.0, 0.28))
                    }
                    MacButtonStyle::Destructive => {
                        let base = Color::hex(0xFF453A);
                        let c = if prs {
                            base.darken(0.15)
                        } else if hov {
                            base.lighten(0.08)
                        } else {
                            base
                        };
                        (c.lighten(0.08), c.darken(0.06), Color::rgba(1.0, 1.0, 1.0, 0.24))
                    }
                    MacButtonStyle::Default => {
                        let base = if t.is_dark {
                            Color::rgba(1.0, 1.0, 1.0, if prs { 0.18 } else if hov { 0.14 } else { 0.10 })
                        } else {
                            Color::rgba(1.0, 1.0, 1.0, if prs { 0.72 } else if hov { 0.94 } else { 0.86 })
                        };
                        let border = if t.is_dark {
                            Color::rgba(1.0, 1.0, 1.0, 0.18)
                        } else {
                            Color::rgba(0.0, 0.0, 0.0, 0.12)
                        };
                        (base, base, border)
                    }
                };

                scene.push_gradient_box(
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    top_c,
                    bot_c,
                    GradientDirection::Vertical,
                    radius,
                    clip_phys,
                    scale,
                );
                scene.push_box(
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    &BoxStyle {
                        background: Color::TRANSPARENT,
                        border_color: border_c,
                        border_width: 0.9,
                        corner_radius: radius,
                        ..Default::default()
                    },
                    clip_phys,
                    scale,
                );
            }));
        });

        if let Some(ref handle) = self.focus_handle {
            handle.bind(id, ctx.focus_commands.clone(), ctx.ui_updates.clone());
            let h = handle.clone();
            ctx.scope.on_cleanup(move || h.unbind());
        }

        let hov_s = hovered.clone();
        let prs_d = pressed.clone();
        let prs_u = pressed.clone();
        let prs_l = pressed.clone();
        let on_click = self.on_click.clone();
        let on_key_click = self.on_click.clone();
        ctx.set_event_handlers(id, |h| {
            h.on_hover_change = Some(Rc::new(move |v| {
                hov_s.set_if_changed(v);
                if !v {
                    prs_l.set_if_changed(false);
                }
            }));
            h.on_pointer_down = Some(Rc::new(move |_, _| {
                prs_d.set_if_changed(true);
                false
            }));
            h.on_pointer_up = Some(Rc::new(move |_, _| {
                prs_u.set_if_changed(false);
            }));
            if let Some(cb) = on_click {
                h.on_click = Some(cb);
            }
            if let Some(cb) = on_key_click {
                h.on_key_event = Some(Rc::new(move |ev| {
                    if ev.kind == KeyEventKind::Down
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
            let t = ctx.theme.clone();
            move || match btn_style {
                MacButtonStyle::Prominent | MacButtonStyle::Destructive => Color::WHITE,
                MacButtonStyle::Default => t.get().text_primary,
            }
        });

        let mut cctx = ctx.with_parent(id);
        Text::new(self.label.clone())
            .size(13.0)
            .weight(FontWeight::Medium)
            .color(fg_prop)
            .nowrap()
            .mount(&mut cctx);

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}

/// Authentic macOS / iOS Apple-green (`#34C759` / `#30D158`) spring-animated switch.
pub struct MacSwitch {
    checked: Signal<bool>,
    label: Option<Property<String>>,
}

impl MacSwitch {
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

impl Widget for MacSwitch {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let layout_node = ctx.layout.new_node(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                align_items: Some(AlignItems::Center),
                gap: Size {
                    width: LengthPercentage::Length(10.0),
                    height: LengthPercentage::Length(0.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            },
            &[],
        );
        let id = ctx.add_node(Some(layout_node), None);

        let initial_t = if ctx.runtime.untrack(|| self.checked.get()) {
            1.0
        } else {
            0.0
        };
        let anim = ctx
            .animations
            .create_spring_preset(&ctx.scope, initial_t, SpringPreset::Snappy);

        ctx.configure_node(id, |n| {
            n.focusable = true;
            n.cursor = CursorIcon::Pointer;
        });

        let checked_click = self.checked.clone();
        let checked_key = self.checked.clone();
        ctx.set_event_handlers(id, |h| {
            h.on_click = Some(Rc::new(move || checked_click.update(|v| *v = !*v)));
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

        {
            let checked = self.checked.clone();
            let a = anim.clone();
            ctx.scope.create_effect(move || {
                a.set_target(if checked.get() { 1.0 } else { 0.0 });
            });
        }
        {
            let a = anim.clone();
            let t = ctx.theme.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = (a.get(), t.get());
                ui.request_redraw();
            });
        }

        let track_layout = ctx.layout.new_node(
            Style {
                size: Size {
                    width: Dimension::Length(44.0),
                    height: Dimension::Length(24.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            },
            &[],
        );
        let mut cctx = ctx.with_parent(id);
        let track_id = cctx.add_node(Some(track_layout), None);
        let theme = cctx.theme.clone();
        let a_paint = anim.clone();
        cctx.configure_node(track_id, |n| {
            n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let t = theme.get();
                let p = a_paint.get().clamp(0.0, 1.0);
                let off_c = if t.is_dark {
                    Color::rgba(1.0, 1.0, 1.0, 0.16)
                } else {
                    Color::rgba(0.47, 0.47, 0.50, 0.24)
                };
                let on_c = if t.is_dark {
                    Color::hex(0x30D158)
                } else {
                    Color::hex(0x34C759)
                };
                scene.push_box(
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    &BoxStyle {
                        background: off_c.lerp(on_c, p),
                        corner_radius: rect.height * 0.5,
                        ..Default::default()
                    },
                    clip_phys,
                    scale,
                );
                let pad = 2.0;
                let knob = rect.height - pad * 2.0;
                let kx = rect.x + pad + (rect.width - pad * 2.0 - knob) * p;
                scene.push_box(
                    kx,
                    rect.y + pad,
                    knob,
                    knob,
                    &BoxStyle {
                        background: Color::WHITE,
                        corner_radius: knob * 0.5,
                        shadow_blur: 4.0,
                        shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.28),
                        shadow_offset: [0.0, 1.5],
                        ..Default::default()
                    },
                    clip_phys,
                    scale,
                );
            }));
        });

        if let Some(ref lbl) = self.label {
            let mut lctx = ctx.with_parent(id);
            Text::new(lbl.clone())
                .size(13.5)
                .nowrap()
                .mount(&mut lctx);
        }

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}

/// Authentic translucent macOS Tahoe source-list sidebar built on [`GlassPanel`].
pub struct MacSidebar {
    child: Box<dyn Widget>,
    width: f32,
}

impl MacSidebar {
    pub fn new<W: Widget + 'static>(child: W) -> Self {
        Self {
            child: Box::new(child),
            width: 224.0,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(140.0);
        self
    }
}

impl Widget for MacSidebar {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            size: Size {
                width: Dimension::Length(self.width),
                height: Dimension::Percent(1.0),
            },
            padding: Edges::all(12.0).to_taffy_lp(),
            flex_shrink: 0.0,
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);
        let theme = ctx.theme.clone();
        let make_vis = {
            let theme = theme.clone();
            move || {
                let t = theme.get();
                let mat = if t.is_dark {
                    GlassMaterial::Frosted {
                        tint: Color::rgba(0.11, 0.12, 0.16, 0.55),
                        blur_mix: 0.78,
                    }
                } else {
                    GlassMaterial::Frosted {
                        tint: Color::rgba(0.95, 0.96, 0.98, 0.68),
                        blur_mix: 0.74,
                    }
                };
                Visual::Glass {
                    material: mat,
                    corner_radius: 0.0,
                    border_color: t.glass_border,
                    border_width: 0.0,
                    shadow_blur: 0.0,
                    shadow_color: Color::TRANSPARENT,
                    shadow_offset: [0.0, 0.0],
                }
            }
        };

        let id = ctx.add_node(Some(layout_node), Some(ctx.runtime.untrack(&make_vis)));
        {
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let v = make_vis();
                ui.update_visual(id, move |slot| *slot = v);
            });
        }

        let theme_r = theme.clone();
        ctx.configure_node(id, |n| {
            n.overlay_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let t = theme_r.get();
                scene.push_rect(
                    rect.x + rect.width - 1.0,
                    rect.y,
                    1.0,
                    rect.height,
                    t.border.with_alpha(0.6),
                    clip_phys,
                    scale,
                );
            }));
        });

        let mut cctx = ctx.with_parent(id);
        self.child.mount(&mut cctx);
        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}
