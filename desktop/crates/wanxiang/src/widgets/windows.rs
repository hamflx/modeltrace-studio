//! Authentic Windows 11 Fluent Design 2 (WinUI 3) native UI components:
//! - [`WinCaptionButtons`] (right-aligned Minimize `─`, Maximize `□`, crimson-hover Close `×`)
//! - [`FluentTitleBar`] (38px Mica titlebar with left icon + title & right caption controls)
//! - [`FluentInfoBar`] (WinUI 3 semantic status notification banner with badge & close)
//! - [`FluentCard`] (8px layer fill card with 1px elevation stroke)
//! - [`AcrylicPanel`] & [`MicaSurface`] (GPU backdrop blur + micro-noise & ambient Mica)

use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    property::{IntoProperty, Property},
    reactive::Signal,
    style::{BoxStyle, Color, CursorIcon, Edges},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::{GlassPanel, Text},
};

#[derive(Clone, Copy)]
enum CaptionKind {
    Minimize,
    Maximize,
    Close,
}

/// Authentic Windows 11 right-aligned window caption buttons (`─`, `□`, `×`).
///
/// Close turns crimson (`#C42B1C`) with crisp white cross on hover, matching WinUI 3.
pub struct WinCaptionButtons {
    height: f32,
    on_minimize: Option<Rc<dyn Fn() + 'static>>,
    on_maximize: Option<Rc<dyn Fn() + 'static>>,
    on_close: Option<Rc<dyn Fn() + 'static>>,
}

impl Default for WinCaptionButtons {
    fn default() -> Self {
        Self::new()
    }
}

impl WinCaptionButtons {
    pub fn new() -> Self {
        Self {
            height: 38.0,
            on_minimize: None,
            on_maximize: None,
            on_close: None,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(24.0);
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

    pub fn on_close(mut self, f: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }
}

impl Widget for WinCaptionButtons {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let layout_node = ctx.layout.new_node(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                align_items: Some(AlignItems::Stretch),
                size: Size {
                    width: Dimension::Auto,
                    height: Dimension::Length(self.height),
                },
                flex_shrink: 0.0,
                ..Default::default()
            },
            &[],
        );
        let group_id = ctx.add_node(Some(layout_node), None);

        let win_min = ctx.window.clone();
        let win_max = ctx.window.clone();
        let win_close = ctx.window.clone();

        let min_cb: Rc<dyn Fn()> = self
            .on_minimize
            .clone()
            .unwrap_or_else(|| Rc::new(move || win_min.minimize()));
        let max_cb: Rc<dyn Fn()> = self
            .on_maximize
            .clone()
            .unwrap_or_else(|| Rc::new(move || win_max.toggle_maximize()));
        let close_cb: Rc<dyn Fn()> = self
            .on_close
            .clone()
            .unwrap_or_else(|| Rc::new(move || win_close.request_close()));

        for (kind, cb) in [
            (CaptionKind::Minimize, min_cb),
            (CaptionKind::Maximize, max_cb),
            (CaptionKind::Close, close_cb),
        ] {
            let btn_layout = ctx.layout.new_node(
                Style {
                    size: Size {
                        width: Dimension::Length(46.0),
                        height: Dimension::Length(self.height),
                    },
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                &[],
            );
            let mut gctx = ctx.with_parent(group_id);
            let btn_id = gctx.add_node(Some(btn_layout), None);
            let hovered = gctx.scope.create_signal(false);
            let pressed = gctx.scope.create_signal(false);
            let theme = gctx.theme.clone();

            {
                let h = hovered.clone();
                let p = pressed.clone();
                let t = theme.clone();
                let ui = gctx.ui_updates.clone();
                gctx.scope.create_effect(move || {
                    let _ = (h.get(), p.get(), t.get());
                    ui.request_redraw();
                });
            }

            let hov_p = hovered.clone();
            let prs_p = pressed.clone();
            gctx.configure_node(btn_id, |n| {
                n.cursor = CursorIcon::Pointer;
                n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let t = theme.get();
                    let hov = hov_p.get();
                    let prs = prs_p.get();

                    let bg = match kind {
                        CaptionKind::Close => {
                            if prs {
                                Color::hex(0xB32619)
                            } else if hov {
                                Color::hex(0xC42B1C)
                            } else {
                                Color::TRANSPARENT
                            }
                        }
                        _ => {
                            if prs {
                                t.bg_active
                            } else if hov {
                                t.bg_hover
                            } else {
                                Color::TRANSPARENT
                            }
                        }
                    };

                    if bg.a > 0.001 {
                        scene.push_rect(rect.x, rect.y, rect.width, rect.height, bg, clip_phys, scale);
                    }

                    let fg = if matches!(kind, CaptionKind::Close) && (hov || prs) {
                        Color::WHITE
                    } else {
                        t.text_primary
                    };

                    let cx = rect.x + rect.width * 0.5;
                    let cy = rect.y + rect.height * 0.5;

                    match kind {
                        CaptionKind::Minimize => {
                            scene.push_line(cx - 5.0, cy, cx + 5.0, cy, 1.1, fg, clip_phys, scale);
                        }
                        CaptionKind::Maximize => {
                            scene.push_box(
                                cx - 5.0,
                                cy - 5.0,
                                10.0,
                                10.0,
                                &BoxStyle {
                                    background: Color::TRANSPARENT,
                                    border_color: fg,
                                    border_width: 1.0,
                                    corner_radius: 1.0,
                                    ..Default::default()
                                },
                                clip_phys,
                                scale,
                            );
                        }
                        CaptionKind::Close => {
                            scene.push_line(
                                cx - 4.8,
                                cy - 4.8,
                                cx + 4.8,
                                cy + 4.8,
                                1.15,
                                fg,
                                clip_phys,
                                scale,
                            );
                            scene.push_line(
                                cx + 4.8,
                                cy - 4.8,
                                cx - 4.8,
                                cy + 4.8,
                                1.15,
                                fg,
                                clip_phys,
                                scale,
                            );
                        }
                    }
                }));
            });

            let hs = hovered.clone();
            let pd = pressed.clone();
            let pu = pressed.clone();
            let pl = pressed.clone();
            gctx.set_event_handlers(btn_id, |h| {
                h.on_hover_change = Some(Rc::new(move |v| {
                    hs.set_if_changed(v);
                    if !v {
                        pl.set_if_changed(false);
                    }
                }));
                h.on_pointer_down = Some(Rc::new(move |_, _| {
                    pd.set_if_changed(true);
                    true
                }));
                h.on_pointer_up = Some(Rc::new(move |_, _| {
                    pu.set_if_changed(false);
                }));
                h.on_click = Some(cb);
            });
        }

        ctx.tree.sync_layout_children(group_id, ctx.layout);
        group_id
    }
}

/// Authentic Windows 11 Fluent 2 38px Mica titlebar with left app badge + title,
/// optional toolbar controls, right [`WinCaptionButtons`], and drag-to-move window.
pub struct FluentTitleBar {
    title: Property<String>,
    subtitle: Option<Property<String>>,
    trailing: Option<Box<dyn Widget>>,
    on_minimize: Option<Rc<dyn Fn() + 'static>>,
    on_maximize: Option<Rc<dyn Fn() + 'static>>,
    on_close: Option<Rc<dyn Fn() + 'static>>,
}

impl FluentTitleBar {
    pub fn new(title: impl IntoProperty<String>) -> Self {
        Self {
            title: title.into_property(),
            subtitle: None,
            trailing: None,
            on_minimize: None,
            on_maximize: None,
            on_close: None,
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

    pub fn on_minimize(mut self, f: impl Fn() + 'static) -> Self {
        self.on_minimize = Some(Rc::new(f));
        self
    }

    pub fn on_maximize(mut self, f: impl Fn() + 'static) -> Self {
        self.on_maximize = Some(Rc::new(f));
        self
    }

    pub fn on_close(mut self, f: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }
}

impl Widget for FluentTitleBar {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let layout_node = ctx.layout.new_node(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                align_items: Some(AlignItems::Center),
                justify_content: Some(JustifyContent::SpaceBetween),
                size: Size {
                    width: Dimension::Percent(1.0),
                    height: Dimension::Length(38.0),
                },
                padding: Rect {
                    left: LengthPercentage::Length(14.0),
                    right: LengthPercentage::Length(0.0),
                    top: LengthPercentage::Length(0.0),
                    bottom: LengthPercentage::Length(0.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            },
            &[],
        );

        let theme = ctx.theme.clone();
        let make_vis = {
            let theme = theme.clone();
            move || {
                let t = theme.get();
                if let Some(mat) = t.glass_surface {
                    Visual::Glass {
                        material: mat,
                        corner_radius: 0.0,
                        border_color: Color::TRANSPARENT,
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

        let id = ctx.add_node(Some(layout_node), Some(ctx.runtime.untrack(&make_vis)));

        {
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let v = make_vis();
                ui.update_visual(id, move |slot| *slot = v);
            });
        }

        let theme_b = theme.clone();
        ctx.configure_node(id, |n| {
            n.overlay_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let t = theme_b.get();
                scene.push_rect(
                    rect.x,
                    rect.y + rect.height - 1.0,
                    rect.width,
                    1.0,
                    t.border.with_alpha(0.6),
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

        // Left: Fluent accent square icon + Title + optional subtitle
        {
            let left_layout = ctx.layout.new_node(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: Some(AlignItems::Center),
                    gap: Size {
                        width: LengthPercentage::Length(10.0),
                        height: LengthPercentage::Length(0.0),
                    },
                    flex_grow: 1.0,
                    ..Default::default()
                },
                &[],
            );
            let mut pctx = ctx.with_parent(id);
            let left_id = pctx.add_node(Some(left_layout), None);

            // Subtle 4-tile Windows-inspired geometric app emblem.
            let icon_layout = pctx.layout.new_node(
                Style {
                    size: Size {
                        width: Dimension::Length(16.0),
                        height: Dimension::Length(16.0),
                    },
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                &[],
            );
            let mut lctx = pctx.with_parent(left_id);
            let icon_id = lctx.add_node(Some(icon_layout), None);
            let t_icon = lctx.theme.clone();
            lctx.configure_node(icon_id, |n| {
                n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let c = t_icon.get().accent;
                    let s = 6.5;
                    let g = 2.0;
                    for (ix, iy) in [(0.0, 0.0), (s + g, 0.0), (0.0, s + g), (s + g, s + g)] {
                        scene.push_box(
                            rect.x + ix,
                            rect.y + iy,
                            s,
                            s,
                            &BoxStyle {
                                background: c,
                                corner_radius: 1.5,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                    }
                }));
            });

            Text::new(self.title.clone())
                .size(13.0)
                .weight(FontWeight::SemiBold)
                .nowrap()
                .mount(&mut lctx);
            if let Some(ref sub) = self.subtitle {
                Text::new(sub.clone())
                    .size(12.0)
                    .muted()
                    .nowrap()
                    .mount(&mut lctx);
            }
            ctx.tree.sync_layout_children(left_id, ctx.layout);
        }

        // Right: optional trailing controls + Caption buttons
        {
            let right_layout = ctx.layout.new_node(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: Some(AlignItems::Center),
                    gap: Size {
                        width: LengthPercentage::Length(8.0),
                        height: LengthPercentage::Length(0.0),
                    },
                    size: Size {
                        width: Dimension::Auto,
                        height: Dimension::Percent(1.0),
                    },
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                &[],
            );
            let mut pctx = ctx.with_parent(id);
            let right_id = pctx.add_node(Some(right_layout), None);
            let mut rctx = pctx.with_parent(right_id);

            if let Some(ref trailing) = self.trailing {
                trailing.mount(&mut rctx);
            }

            let mut cap = WinCaptionButtons::new();
            if let Some(ref f) = self.on_minimize {
                let f = f.clone();
                cap = cap.on_minimize(move || f());
            }
            if let Some(ref f) = self.on_maximize {
                let f = f.clone();
                cap = cap.on_maximize(move || f());
            }
            if let Some(ref f) = self.on_close {
                let f = f.clone();
                cap = cap.on_close(move || f());
            }
            cap.mount(&mut rctx);
            ctx.tree.sync_layout_children(right_id, ctx.layout);
        }

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}

/// Severity level for [`FluentInfoBar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InfoBarSeverity {
    #[default]
    Informational,
    Success,
    Warning,
    Error,
}

/// Authentic Windows 11 WinUI 3 `InfoBar` semantic status banner with severity
/// badge icon, title, message, and optional dismiss button.
pub struct FluentInfoBar {
    severity: InfoBarSeverity,
    title: Property<String>,
    message: Property<String>,
    open: Option<Signal<bool>>,
    on_close: Option<Rc<dyn Fn() + 'static>>,
}

impl FluentInfoBar {
    pub fn new(title: impl IntoProperty<String>, message: impl IntoProperty<String>) -> Self {
        Self {
            severity: InfoBarSeverity::Informational,
            title: title.into_property(),
            message: message.into_property(),
            open: None,
            on_close: None,
        }
    }

    pub fn severity(mut self, severity: InfoBarSeverity) -> Self {
        self.severity = severity;
        self
    }

    pub fn informational(self) -> Self {
        self.severity(InfoBarSeverity::Informational)
    }

    pub fn success(self) -> Self {
        self.severity(InfoBarSeverity::Success)
    }

    pub fn warning(self) -> Self {
        self.severity(InfoBarSeverity::Warning)
    }

    pub fn error(self) -> Self {
        self.severity(InfoBarSeverity::Error)
    }

    /// Bind visibility to a reactive `Signal<bool>` and show a close button.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    pub fn on_close(mut self, f: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }
}

impl Widget for FluentInfoBar {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let open_sig = self
            .open
            .clone()
            .unwrap_or_else(|| ctx.scope.create_signal(true));
        let closable = self.open.is_some() || self.on_close.is_some();

        let layout_node = ctx.layout.new_node(
            Style {
                display: if ctx.runtime.untrack(|| open_sig.get()) {
                    Display::Flex
                } else {
                    Display::None
                },
                flex_direction: FlexDirection::Row,
                align_items: Some(AlignItems::Center),
                justify_content: Some(JustifyContent::SpaceBetween),
                gap: Size {
                    width: LengthPercentage::Length(12.0),
                    height: LengthPercentage::Length(0.0),
                },
                padding: Edges::xy(14.0, 10.0).to_taffy_lp(),
                size: Size {
                    width: Dimension::Percent(1.0),
                    height: Dimension::Auto,
                },
                min_size: Size {
                    width: Dimension::Length(0.0),
                    height: Dimension::Auto,
                },
                flex_shrink: 1.0,
                ..Default::default()
            },
            &[],
        );

        let severity = self.severity;
        let theme = ctx.theme.clone();
        let make_box = {
            let theme = theme.clone();
            move || {
                let t = theme.get();
                let (bg, border) = match (severity, t.is_dark) {
                    (InfoBarSeverity::Informational, true) => {
                        (Color::hex(0x272C36), Color::hex(0x3B4559))
                    }
                    (InfoBarSeverity::Informational, false) => {
                        (Color::hex(0xF4F4F4), Color::hex(0xD8D8D8))
                    }
                    (InfoBarSeverity::Success, true) => {
                        (Color::hex(0x1F3524), Color::hex(0x34613E))
                    }
                    (InfoBarSeverity::Success, false) => {
                        (Color::hex(0xDFF6DD), Color::hex(0xA7DAA3))
                    }
                    (InfoBarSeverity::Warning, true) => {
                        (Color::hex(0x433519), Color::hex(0x6E5629))
                    }
                    (InfoBarSeverity::Warning, false) => {
                        (Color::hex(0xFFF4CE), Color::hex(0xE8D28D))
                    }
                    (InfoBarSeverity::Error, true) => {
                        (Color::hex(0x442726), Color::hex(0x753F3D))
                    }
                    (InfoBarSeverity::Error, false) => {
                        (Color::hex(0xFDE7E9), Color::hex(0xEAB5BA))
                    }
                };
                Visual::Box(BoxStyle {
                    background: bg,
                    border_color: border,
                    border_width: 1.0,
                    corner_radius: t.radius_sm.max(4.0),
                    ..Default::default()
                })
            }
        };

        let id = ctx.add_node(Some(layout_node), Some(ctx.runtime.untrack(&make_box)));

        // React to open/close visibility.
        {
            let os = open_sig.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let visible = os.get();
                ui.update_layout_style(layout_node, move |s| {
                    s.display = if visible { Display::Flex } else { Display::None };
                });
                ui.update_node(id, move |n| {
                    n.opacity = if visible { 1.0 } else { 0.0 };
                });
            });
        }

        // React to theme switches.
        {
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let v = make_box();
                ui.update_visual(id, move |slot| *slot = v);
            });
        }

        // Left: severity circular badge + title + message
        {
            let left_layout = ctx.layout.new_node(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: Some(AlignItems::Center),
                    gap: Size {
                        width: LengthPercentage::Length(10.0),
                        height: LengthPercentage::Length(0.0),
                    },
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    min_size: Size {
                        width: Dimension::Length(0.0),
                        height: Dimension::Auto,
                    },
                    ..Default::default()
                },
                &[],
            );
            let mut pctx = ctx.with_parent(id);
            let left_id = pctx.add_node(Some(left_layout), None);

            // Circular badge icon
            let badge_layout = pctx.layout.new_node(
                Style {
                    size: Size {
                        width: Dimension::Length(18.0),
                        height: Dimension::Length(18.0),
                    },
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                &[],
            );
            let mut lctx = pctx.with_parent(left_id);
            let badge_id = lctx.add_node(Some(badge_layout), None);
            let t_badge = lctx.theme.clone();
            lctx.configure_node(badge_id, |n| {
                n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let t = t_badge.get();
                    let bg = match severity {
                        InfoBarSeverity::Informational => t.accent,
                        InfoBarSeverity::Success => t.success,
                        InfoBarSeverity::Warning => t.warning,
                        InfoBarSeverity::Error => t.danger,
                    };
                    let fg = if t.is_dark && !matches!(severity, InfoBarSeverity::Error) {
                        Color::hex(0x111111)
                    } else {
                        Color::WHITE
                    };
                    scene.push_box(
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                        &BoxStyle {
                            background: bg,
                            corner_radius: rect.width * 0.5,
                            ..Default::default()
                        },
                        clip_phys,
                        scale,
                    );
                    let cx = rect.x + rect.width * 0.5;
                    let cy = rect.y + rect.height * 0.5;
                    match severity {
                        InfoBarSeverity::Informational => {
                            scene.push_rect(cx - 0.9, cy - 4.2, 1.8, 1.8, fg, clip_phys, scale);
                            scene.push_rect(cx - 0.9, cy - 1.0, 1.8, 5.2, fg, clip_phys, scale);
                        }
                        InfoBarSeverity::Success => {
                            scene.push_checkmark(
                                rect.x + 2.5,
                                rect.y + 2.5,
                                rect.width - 5.0,
                                rect.height - 5.0,
                                1.6,
                                fg,
                                clip_phys,
                                scale,
                            );
                        }
                        InfoBarSeverity::Warning => {
                            scene.push_rect(cx - 0.9, cy - 4.5, 1.8, 5.2, fg, clip_phys, scale);
                            scene.push_rect(cx - 0.9, cy + 2.2, 1.8, 1.8, fg, clip_phys, scale);
                        }
                        InfoBarSeverity::Error => {
                            scene.push_line(
                                cx - 3.2,
                                cy - 3.2,
                                cx + 3.2,
                                cy + 3.2,
                                1.5,
                                fg,
                                clip_phys,
                                scale,
                            );
                            scene.push_line(
                                cx + 3.2,
                                cy - 3.2,
                                cx - 3.2,
                                cy + 3.2,
                                1.5,
                                fg,
                                clip_phys,
                                scale,
                            );
                        }
                    }
                }));
            });

            Text::new(self.title.clone())
                .size(13.5)
                .weight(FontWeight::SemiBold)
                .nowrap()
                .mount(&mut lctx);
            Text::new(self.message.clone())
                .size(13.0)
                .muted()
                .truncate()
                .flex_grow(1.0)
                .mount(&mut lctx);
            ctx.tree.sync_layout_children(left_id, ctx.layout);
        }

        // Right: optional dismiss '×' button
        if closable {
            let x_layout = ctx.layout.new_node(
                Style {
                    size: Size {
                        width: Dimension::Length(24.0),
                        height: Dimension::Length(24.0),
                    },
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                &[],
            );
            let mut pctx = ctx.with_parent(id);
            let x_id = pctx.add_node(Some(x_layout), None);
            let hov = pctx.scope.create_signal(false);
            let t_x = pctx.theme.clone();
            {
                let h = hov.clone();
                let ui = pctx.ui_updates.clone();
                pctx.scope.create_effect(move || {
                    let _ = h.get();
                    ui.request_redraw();
                });
            }
            let hov_p = hov.clone();
            pctx.configure_node(x_id, |n| {
                n.cursor = CursorIcon::Pointer;
                n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let t = t_x.get();
                    if hov_p.get() {
                        scene.push_box(
                            rect.x,
                            rect.y,
                            rect.width,
                            rect.height,
                            &BoxStyle {
                                background: t.bg_hover,
                                corner_radius: 4.0,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                    }
                    let cx = rect.x + rect.width * 0.5;
                    let cy = rect.y + rect.height * 0.5;
                    scene.push_line(
                        cx - 4.0,
                        cy - 4.0,
                        cx + 4.0,
                        cy + 4.0,
                        1.2,
                        t.text_secondary,
                        clip_phys,
                        scale,
                    );
                    scene.push_line(
                        cx + 4.0,
                        cy - 4.0,
                        cx - 4.0,
                        cy + 4.0,
                        1.2,
                        t.text_secondary,
                        clip_phys,
                        scale,
                    );
                }));
            });

            let open_close = open_sig.clone();
            let on_close = self.on_close.clone();
            pctx.set_event_handlers(x_id, |h| {
                h.on_hover_change = Some(Rc::new(move |v| {
                    hov.set_if_changed(v);
                }));
                h.on_click = Some(Rc::new(move || {
                    open_close.set(false);
                    if let Some(ref cb) = on_close {
                        cb();
                    }
                }));
            });
        }

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}

/// Authentic Windows 11 Fluent 2 Layer Fill card (`8px` corner radius, 1px hairline stroke).
pub struct FluentCard {
    child: Box<dyn Widget>,
    padding: Edges,
    flex_grow: f32,
}

impl FluentCard {
    pub fn new<W: Widget + 'static>(child: W) -> Self {
        Self {
            child: Box::new(child),
            padding: Edges::all(16.0),
            flex_grow: 0.0,
        }
    }

    pub fn padding(mut self, padding: impl Into<Edges>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = grow;
        self
    }
}

impl Widget for FluentCard {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let layout_node = ctx.layout.new_node(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                flex_grow: self.flex_grow,
                flex_shrink: 1.0,
                min_size: Size {
                    width: if self.flex_grow > 0.0 {
                        Dimension::Length(0.0)
                    } else {
                        Dimension::Auto
                    },
                    height: Dimension::Auto,
                },
                padding: self.padding.to_taffy_lp(),
                ..Default::default()
            },
            &[],
        );
        let theme = ctx.theme.clone();
        let make_vis = move || {
            let t = theme.get();
            Visual::Box(BoxStyle {
                background: if t.is_dark {
                    Color::rgba(1.0, 1.0, 1.0, 0.055)
                } else {
                    Color::rgba(1.0, 1.0, 1.0, 0.72)
                },
                border_color: if t.is_dark {
                    Color::rgba(1.0, 1.0, 1.0, 0.09)
                } else {
                    Color::rgba(0.0, 0.0, 0.0, 0.08)
                },
                border_width: 1.0,
                corner_radius: 8.0,
                shadow_blur: 6.0,
                shadow_color: Color::rgba(0.0, 0.0, 0.0, if t.is_dark { 0.24 } else { 0.06 }),
                shadow_offset: [0.0, 2.0],
            })
        };
        let id = ctx.add_node(Some(layout_node), Some(ctx.runtime.untrack(&make_vis)));
        {
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let v = make_vis();
                ui.update_visual(id, move |slot| *slot = v);
            });
        }
        let mut cctx = ctx.with_parent(id);
        self.child.mount(&mut cctx);
        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}

/// Convenience wrapper creating a Windows 11 Fluent 2 Acrylic backdrop panel
/// (Dual Kawase blur + procedural micro-grain noise + `8px` radius).
pub struct AcrylicPanel;
impl AcrylicPanel {
    pub fn new<W: Widget + 'static>(child: W) -> GlassPanel {
        GlassPanel::new(child).acrylic().corner_radius(8.0)
    }
}

/// Convenience wrapper creating a Windows 11 Fluent 2 Mica foundation surface.
pub struct MicaSurface;
impl MicaSurface {
    pub fn new<W: Widget + 'static>(child: W) -> GlassPanel {
        GlassPanel::new(child).mica().corner_radius(0.0).padding(Edges::ZERO)
    }
}
