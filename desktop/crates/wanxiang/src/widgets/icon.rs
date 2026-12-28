use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    property::{with_property, IntoProperty, Property},
    style::{BoxStyle, Color},
    widget::{Widget, WidgetContext, WidgetId},
};

/// Built-in crisp single-draw-call SDF vector icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconKind {
    Bell,
    AlertCircle,
    Close,
    Check,
    Info,
    Warning,
    Error,
    ChevronRight,
    ChevronDown,
    Search,
    Settings,
}

/// Resolution-independent SDF vector icon widget.
pub struct Icon {
    kind: IconKind,
    size: f32,
    color: Option<Property<Color>>,
    stroke_width: f32,
}

impl Icon {
    pub fn new(kind: IconKind) -> Self {
        Self {
            kind,
            size: 16.0,
            color: None,
            stroke_width: 1.5,
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size.max(8.0);
        self
    }

    pub fn color(mut self, color: impl IntoProperty<Color>) -> Self {
        self.color = Some(color.into_property());
        self
    }

    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width.max(0.75);
        self
    }
}

impl Widget for Icon {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let layout_node = ctx.layout.new_node(
            Style {
                size: Size {
                    width: Dimension::Length(self.size),
                    height: Dimension::Length(self.size),
                },
                flex_shrink: 0.0,
                ..Default::default()
            },
            &[],
        );

        let id = ctx.add_node(Some(layout_node), None);
        let theme = ctx.theme.clone();
        let color_prop = self.color.clone();
        let kind = self.kind;
        let stroke = self.stroke_width;

        // Trigger redraw whenever color or theme updates.
        {
            let theme = theme.clone();
            let color_prop = color_prop.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = theme.get();
                if let Some(ref c) = color_prop {
                    with_property(c, |_| {});
                }
                ui.request_redraw();
            });
        }

        ctx.configure_node(id, |n| {
            n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let fg = match &color_prop {
                    Some(p) => with_property(p, |c| *c),
                    None => theme.get().text_secondary,
                };
                let s = rect.width.min(rect.height);
                let cx = rect.x + rect.width * 0.5;
                let cy = rect.y + rect.height * 0.5;
                let sw = stroke * (s / 16.0).clamp(0.75, 1.8);

                match kind {
                    IconKind::Close => {
                        let r = s * 0.28;
                        scene.push_line(cx - r, cy - r, cx + r, cy + r, sw, fg, clip_phys, scale);
                        scene.push_line(cx + r, cy - r, cx - r, cy + r, sw, fg, clip_phys, scale);
                    }
                    IconKind::Check => {
                        scene.push_checkmark(
                            rect.x + s * 0.1,
                            rect.y + s * 0.1,
                            s * 0.8,
                            s * 0.8,
                            sw,
                            fg,
                            clip_phys,
                            scale,
                        );
                    }
                    IconKind::ChevronRight => {
                        scene.push_chevron(cx, cy, s * 0.5, false, sw, fg, clip_phys, scale);
                    }
                    IconKind::ChevronDown => {
                        scene.push_chevron(cx, cy, s * 0.5, true, sw, fg, clip_phys, scale);
                    }
                    IconKind::AlertCircle | IconKind::Warning => {
                        let r = s * 0.42;
                        scene.push_box(
                            cx - r,
                            cy - r,
                            r * 2.0,
                            r * 2.0,
                            &BoxStyle {
                                background: Color::TRANSPARENT,
                                border_color: fg,
                                border_width: sw,
                                corner_radius: r,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                        scene.push_line(
                            cx,
                            cy - r * 0.46,
                            cx,
                            cy + r * 0.08,
                            sw,
                            fg,
                            clip_phys,
                            scale,
                        );
                        scene.push_circle(cx, cy + r * 0.44, sw * 0.62, fg, clip_phys, scale);
                    }
                    IconKind::Info => {
                        let r = s * 0.42;
                        scene.push_box(
                            cx - r,
                            cy - r,
                            r * 2.0,
                            r * 2.0,
                            &BoxStyle {
                                background: Color::TRANSPARENT,
                                border_color: fg,
                                border_width: sw,
                                corner_radius: r,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                        scene.push_circle(cx, cy - r * 0.40, sw * 0.62, fg, clip_phys, scale);
                        scene.push_line(
                            cx,
                            cy - r * 0.05,
                            cx,
                            cy + r * 0.46,
                            sw,
                            fg,
                            clip_phys,
                            scale,
                        );
                    }
                    IconKind::Error => {
                        let r = s * 0.42;
                        scene.push_box(
                            cx - r,
                            cy - r,
                            r * 2.0,
                            r * 2.0,
                            &BoxStyle {
                                background: Color::TRANSPARENT,
                                border_color: fg,
                                border_width: sw,
                                corner_radius: r,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                        let x = r * 0.38;
                        scene.push_line(cx - x, cy - x, cx + x, cy + x, sw, fg, clip_phys, scale);
                        scene.push_line(cx + x, cy - x, cx - x, cy + x, sw, fg, clip_phys, scale);
                    }
                    IconKind::Bell => {
                        // Crisp Lucide-style notification bell: top lug, curved dome, flared base rim, clapper.
                        let top_y = rect.y + s * 0.13;
                        scene.push_circle(cx, top_y, sw * 0.55, fg, clip_phys, scale);

                        let dome_w = s * 0.54;
                        let dome_h = s * 0.48;
                        let dome_x = cx - dome_w * 0.5;
                        let dome_y = rect.y + s * 0.20;
                        scene.push_box(
                            dome_x,
                            dome_y,
                            dome_w,
                            dome_h,
                            &BoxStyle {
                                background: Color::TRANSPARENT,
                                border_color: fg,
                                border_width: sw,
                                corner_radius: dome_w * 0.42,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                        // Flared lower skirt lines + wide base rim
                        let rim_y = dome_y + dome_h - sw * 0.1;
                        scene.push_line(
                            cx - s * 0.37,
                            rim_y,
                            cx + s * 0.37,
                            rim_y,
                            sw,
                            fg,
                            clip_phys,
                            scale,
                        );
                        // Clapper arc/dot beneath rim
                        scene.push_line(
                            cx - s * 0.08,
                            rim_y + s * 0.16,
                            cx + s * 0.08,
                            rim_y + s * 0.16,
                            sw * 1.15,
                            fg,
                            clip_phys,
                            scale,
                        );
                    }
                    IconKind::Search => {
                        let r = s * 0.29;
                        let ocx = cx - s * 0.08;
                        let ocy = cy - s * 0.08;
                        scene.push_box(
                            ocx - r,
                            ocy - r,
                            r * 2.0,
                            r * 2.0,
                            &BoxStyle {
                                background: Color::TRANSPARENT,
                                border_color: fg,
                                border_width: sw,
                                corner_radius: r,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                        scene.push_line(
                            ocx + r * 0.72,
                            ocy + r * 0.72,
                            cx + s * 0.36,
                            cy + s * 0.36,
                            sw,
                            fg,
                            clip_phys,
                            scale,
                        );
                    }
                    IconKind::Settings => {
                        let r = s * 0.22;
                        scene.push_box(
                            cx - r,
                            cy - r,
                            r * 2.0,
                            r * 2.0,
                            &BoxStyle {
                                background: Color::TRANSPARENT,
                                border_color: fg,
                                border_width: sw,
                                corner_radius: r,
                                ..Default::default()
                            },
                            clip_phys,
                            scale,
                        );
                        for i in 0..6 {
                            let ang = (i as f32) * std::f32::consts::TAU / 6.0;
                            let r0 = s * 0.27;
                            let r1 = s * 0.40;
                            scene.push_line(
                                cx + ang.cos() * r0,
                                cy + ang.sin() * r0,
                                cx + ang.cos() * r1,
                                cy + ang.sin() * r1,
                                sw,
                                fg,
                                clip_phys,
                                scale,
                            );
                        }
                    }
                }
            }));
        });

        id
    }
}
