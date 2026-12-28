use std::cell::Cell;
use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    animation::{Easing, SpringPreset},
    component::View,
    reactive::{ReactiveRuntime, Signal},
    style::{BoxStyle, Color, CursorIcon},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::{ForEachKeyed, Text},
};

/// Semantic severity of a toast notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastLevel {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
struct ToastEntry {
    id: u64,
    level: ToastLevel,
    title: String,
    message: String,
    duration_secs: f32,
}

/// Cloneable notification controller driving a [`ToastHost`] overlay.
#[derive(Clone)]
pub struct Toaster {
    items: Signal<Vec<ToastEntry>>,
    next_id: Rc<Cell<u64>>,
}

impl Toaster {
    pub fn new(rt: &ReactiveRuntime) -> Self {
        Self {
            items: rt.create_signal(Vec::new()),
            next_id: Rc::new(Cell::new(1)),
        }
    }

    pub fn push(
        &self,
        level: ToastLevel,
        title: impl Into<String>,
        message: impl Into<String>,
        duration_secs: f32,
    ) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let entry = ToastEntry {
            id,
            level,
            title: title.into(),
            message: message.into(),
            duration_secs: duration_secs.max(0.0),
        };
        self.items.update(|list| {
            list.push(entry);
            if list.len() > 6 {
                list.remove(0);
            }
        });
        id
    }

    pub fn info(&self, title: impl Into<String>, message: impl Into<String>) -> u64 {
        self.push(ToastLevel::Info, title, message, 3.5)
    }

    pub fn success(&self, title: impl Into<String>, message: impl Into<String>) -> u64 {
        self.push(ToastLevel::Success, title, message, 3.5)
    }

    pub fn warning(&self, title: impl Into<String>, message: impl Into<String>) -> u64 {
        self.push(ToastLevel::Warning, title, message, 4.5)
    }

    pub fn error(&self, title: impl Into<String>, message: impl Into<String>) -> u64 {
        self.push(ToastLevel::Error, title, message, 5.5)
    }

    pub fn dismiss(&self, id: u64) {
        self.items.update(|list| list.retain(|e| e.id != id));
    }

    pub fn clear(&self) {
        self.items.set(Vec::new());
    }

    pub fn count(&self) -> usize {
        self.items.with(|v| v.len())
    }
}

/// Bottom-right floating toast stack overlay (`z_index = 120`) featuring
/// spring-animated entrance, Liquid Glass / Fluent Acrylic material, semantic
/// accent strip, click-to-dismiss, and automatic timeout via `AnimationClock`.
///
/// Attach via [`Scaffold::overlay`](crate::widgets::Scaffold::overlay).
pub struct ToastHost {
    toaster: Toaster,
    width: f32,
}

impl ToastHost {
    pub fn new(toaster: Toaster) -> Self {
        Self {
            toaster,
            width: 340.0,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(220.0);
        self
    }
}

impl Widget for ToastHost {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let host_layout = ctx.layout.new_node(
            Style {
                display: Display::Flex,
                position: Position::Absolute,
                flex_direction: FlexDirection::Column,
                align_items: Some(AlignItems::Stretch),
                inset: Rect {
                    left: LengthPercentageAuto::Auto,
                    top: LengthPercentageAuto::Auto,
                    right: LengthPercentageAuto::Length(20.0),
                    bottom: LengthPercentageAuto::Length(20.0),
                },
                size: Size {
                    width: Dimension::Length(self.width),
                    height: Dimension::Auto,
                },
                gap: Size {
                    width: LengthPercentage::Length(0.0),
                    height: LengthPercentage::Length(10.0),
                },
                ..Default::default()
            },
            &[],
        );

        let host_id = ctx.add_node(Some(host_layout), None);
        ctx.configure_node(host_id, |n| {
            n.z_index = 120;
            n.escape_clip = true;
        });

        struct ToastCard {
            entry: ToastEntry,
            toaster: Toaster,
        }

        impl Widget for ToastCard {
            fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
                let card_layout = ctx.layout.new_node(
                    Style {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Row,
                        align_items: Some(AlignItems::Center),
                        justify_content: Some(JustifyContent::SpaceBetween),
                        gap: Size {
                            width: LengthPercentage::Length(10.0),
                            height: LengthPercentage::Length(0.0),
                        },
                        padding: Rect {
                            left: LengthPercentage::Length(16.0),
                            right: LengthPercentage::Length(12.0),
                            top: LengthPercentage::Length(11.0),
                            bottom: LengthPercentage::Length(11.0),
                        },
                        size: Size {
                            width: Dimension::Percent(1.0),
                            height: Dimension::Auto,
                        },
                        ..Default::default()
                    },
                    &[],
                );

                let theme = ctx.theme.clone();
                let make_vis = {
                    let theme = theme.clone();
                    move || {
                        let t = theme.get();
                        if let Some(mat) = t.glass_overlay {
                            Visual::Glass {
                                material: mat,
                                corner_radius: t.radius_md,
                                border_color: t.glass_border,
                                border_width: 1.1,
                                shadow_blur: 18.0,
                                shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.36),
                                shadow_offset: [0.0, 8.0],
                            }
                        } else {
                            Visual::Box(BoxStyle {
                                background: t.bg_elevated,
                                border_color: t.border,
                                border_width: 1.0,
                                corner_radius: t.radius_md,
                                shadow_blur: 16.0,
                                shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.35),
                                shadow_offset: [0.0, 6.0],
                            })
                        }
                    }
                };

                let card_id = ctx.add_node(Some(card_layout), Some(ctx.runtime.untrack(&make_vis)));

                // Spring entrance animation: opacity 0->1, slide-up offset 14->0.
                let enter = ctx
                    .animations
                    .create_spring_preset(&ctx.scope, 0.0, SpringPreset::Snappy);
                enter.set_target(1.0);
                {
                    let enter = enter.clone();
                    let ui = ctx.ui_updates.clone();
                    ctx.scope.create_effect(move || {
                        let p = enter.get().clamp(0.0, 1.0);
                        ui.update_node(card_id, move |n| {
                            n.opacity = p;
                            n.offset = (0.0, (1.0 - p) * 14.0);
                        });
                    });
                }

                // Auto-dismiss countdown driven by AnimationClock (0% idle CPU once done).
                if self.entry.duration_secs > 0.0 {
                    let timer = ctx.animations.create_tween(
                        &ctx.scope,
                        0.0,
                        self.entry.duration_secs,
                        Easing::Linear,
                    );
                    timer.set_target(1.0);
                    let toaster = self.toaster.clone();
                    let entry_id = self.entry.id;
                    let dismissed = Rc::new(Cell::new(false));
                    ctx.scope.create_effect(move || {
                        if timer.get() >= 0.999 && !dismissed.get() {
                            dismissed.set(true);
                            toaster.dismiss(entry_id);
                        }
                    });
                }

                // React to live theme changes.
                {
                    let ui = ctx.ui_updates.clone();
                    ctx.scope.create_effect(move || {
                        let v = make_vis();
                        ui.update_visual(card_id, move |slot| *slot = v);
                    });
                }

                // Semantic left color bar accent strip.
                let level = self.entry.level;
                let theme_bar = theme.clone();
                ctx.configure_node(card_id, |n| {
                    n.cursor = CursorIcon::Pointer;
                    n.overlay_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                        let t = theme_bar.get();
                        let accent = match level {
                            ToastLevel::Info => t.accent,
                            ToastLevel::Success => t.success,
                            ToastLevel::Warning => t.warning,
                            ToastLevel::Error => t.danger,
                        };
                        scene.push_box(
                            rect.x + 5.0,
                            rect.y + 7.0,
                            3.5,
                            (rect.height - 14.0).max(8.0),
                            &BoxStyle {
                                background: accent,
                                corner_radius: 2.0,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                    }));
                });

                // Clicking anywhere on the toast dismisses it cleanly.
                let toaster_click = self.toaster.clone();
                let entry_id = self.entry.id;
                ctx.set_event_handlers(card_id, |h| {
                    h.on_click = Some(Rc::new(move || toaster_click.dismiss(entry_id)));
                });

                // Text column (title + message)
                let col_layout = ctx.layout.new_node(
                    Style {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Column,
                        gap: Size {
                            width: LengthPercentage::Length(0.0),
                            height: LengthPercentage::Length(3.0),
                        },
                        flex_grow: 1.0,
                        flex_shrink: 1.0,
                        ..Default::default()
                    },
                    &[],
                );
                let mut cctx = ctx.with_parent(card_id);
                let col_id = cctx.add_node(Some(col_layout), None);
                {
                    let mut tctx = cctx.with_parent(col_id);
                    Text::new(self.entry.title.clone())
                        .size(13.5)
                        .weight(FontWeight::SemiBold)
                        .mount(&mut tctx);
                    if !self.entry.message.is_empty() {
                        Text::new(self.entry.message.clone())
                            .size(12.5)
                            .muted()
                            .mount(&mut tctx);
                    }
                }
                cctx.tree.sync_layout_children(col_id, cctx.layout);

                // Subtle close '×' indicator
                let x_layout = cctx.layout.new_node(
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
                let x_id = cctx.add_node(Some(x_layout), None);
                let theme_x = theme.clone();
                cctx.configure_node(x_id, |n| {
                    n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                        let t = theme_x.get();
                        let cx = rect.x + rect.width * 0.5;
                        let cy = rect.y + rect.height * 0.5;
                        scene.push_line(
                            cx - 3.5,
                            cy - 3.5,
                            cx + 3.5,
                            cy + 3.5,
                            1.2,
                            t.text_muted,
                            clip_phys,
                            scale,
                        );
                        scene.push_line(
                            cx + 3.5,
                            cy - 3.5,
                            cx - 3.5,
                            cy + 3.5,
                            1.2,
                            t.text_muted,
                            clip_phys,
                            scale,
                        );
                    }));
                });

                ctx.tree.sync_layout_children(card_id, ctx.layout);
                card_id
            }
        }

        struct ToastCardView {
            entry: ToastEntry,
            toaster: Toaster,
        }
        impl View for ToastCardView {
            type Body = ToastCard;
            fn body(&self) -> Self::Body {
                ToastCard {
                    entry: self.entry.clone(),
                    toaster: self.toaster.clone(),
                }
            }
        }

        let toaster = self.toaster.clone();
        let mut hctx = ctx.with_parent(host_id);
        ForEachKeyed::new(
            toaster.items.clone(),
            |e| e.id,
            move |e| ToastCardView {
                entry: e.clone(),
                toaster: toaster.clone(),
            },
        )
        .mount(&mut hctx);

        ctx.tree.sync_layout_children(host_id, ctx.layout);
        host_id
    }
}
