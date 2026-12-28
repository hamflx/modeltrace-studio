use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    property::{bind_text_property, with_property, IntoProperty, Property},
    style::{BoxStyle, Color},
    text::{FontWeight, TextConfig},
    widget::{Widget, WidgetContext, WidgetId},
};

/// Wrapper widget that displays a floating tooltip pill (`z_index = 80`) above
/// (or below when near the top edge) its child when hovered.
///
/// Supports reactive `Property<String>` text updates, optional multi-line wrapping
/// via `max_width`, and automatic viewport-edge horizontal/vertical clamping.
pub struct Tooltip {
    child: Box<dyn Widget>,
    text: Property<String>,
    max_width: Option<f32>,
}

impl Tooltip {
    pub fn new<W: Widget + 'static>(child: W, text: impl IntoProperty<String>) -> Self {
        Self {
            child: Box::new(child),
            text: text.into_property(),
            max_width: None,
        }
    }

    /// Enable multi-line wrapping up to `px` logical pixels wide.
    pub fn max_width(mut self, px: f32) -> Self {
        self.max_width = Some(px.max(80.0));
        self
    }
}

impl Widget for Tooltip {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            position: Position::Relative,
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);
        let id = ctx.add_node(Some(layout_node), None);

        let hovered = ctx.scope.create_signal(false);
        let hov_cb = hovered.clone();
        ctx.set_event_handlers(id, |h| {
            h.on_hover_change = Some(Rc::new(move |v| {
                hov_cb.set_if_changed(v);
            }));
        });

        let text_str = with_property(&self.text, |s| s.clone());
        let max_w = self.max_width;
        let tip_layout_id = ctx.text_system.create_layout_with_config(
            &text_str,
            TextConfig {
                font_size: 12.0,
                line_height_ratio: 1.35,
                weight: FontWeight::Medium,
                wrap: max_w.is_some(),
                ..Default::default()
            },
        );
        {
            let ui_cleanup = ctx.ui_updates.clone();
            ctx.scope.on_cleanup(move || {
                ui_cleanup.update_text_layout(tip_layout_id, move |ts| {
                    ts.remove_layout(tip_layout_id);
                });
            });
        }

        if !self.text.is_constant() {
            let ui_text = ctx.ui_updates.clone();
            bind_text_property(
                &ctx.scope,
                &self.text,
                tip_layout_id,
                ui_text,
                move |next_text, ts, tid| {
                    ts.update_text(tid, next_text);
                },
            );
        }

        {
            let hov_w = hovered.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = hov_w.get();
                ui.request_redraw();
            });
        }

        // Mount child normally.
        {
            let mut cctx = ctx.with_parent(id);
            self.child.mount(&mut cctx);
        }

        // Floating tooltip overlay node at z_index = 80 (0-size absolute anchor).
        let tip_node_layout = ctx.layout.new_node(
            Style {
                position: Position::Absolute,
                inset: Rect {
                    left: LengthPercentageAuto::Length(0.0),
                    top: LengthPercentageAuto::Length(0.0),
                    right: LengthPercentageAuto::Length(0.0),
                    bottom: LengthPercentageAuto::Length(0.0),
                },
                ..Default::default()
            },
            &[],
        );
        let mut tctx = ctx.with_parent(id);
        let tip_id = tctx.add_node(Some(tip_node_layout), None);

        let hov_paint = hovered.clone();
        let theme_paint = tctx.theme.clone();
        let text_prop_paint = self.text.clone();
        tctx.configure_node(tip_id, |n| {
            n.z_index = 80;
            n.escape_clip = true;
            n.hit_transparent = true;
            n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, ts, scene| {
                if !hov_paint.get() {
                    return;
                }
                let is_empty = with_property(&text_prop_paint, |s| s.trim().is_empty());
                if is_empty {
                    return;
                }
                let avail_w = match max_w {
                    Some(w) => AvailableSpace::Definite(w),
                    None => AvailableSpace::MaxContent,
                };
                let measured = ts.measure(
                    tip_layout_id,
                    Size::NONE,
                    Size {
                        width: avail_w,
                        height: AvailableSpace::MaxContent,
                    },
                );
                let pad_x = 10.0;
                let pad_y = 6.0;
                let box_w = measured.width + pad_x * 2.0;
                let box_h = measured.height + pad_y * 2.0;

                let viewport_right = if clip_phys[2] < 1.0e7 && scale > 0.0 {
                    clip_phys[2] / scale
                } else {
                    f32::INFINITY
                };
                let viewport_bottom = if clip_phys[3] < 1.0e7 && scale > 0.0 {
                    clip_phys[3] / scale
                } else {
                    f32::INFINITY
                };

                let mut box_x = rect.x + (rect.width - box_w) * 0.5;
                if viewport_right.is_finite() {
                    box_x = box_x.min(viewport_right - box_w - 6.0);
                }
                box_x = box_x.max(6.0);

                let mut box_y = if rect.y - box_h - 6.0 >= 4.0 {
                    rect.y - box_h - 6.0
                } else {
                    rect.y + rect.height + 6.0
                };
                if viewport_bottom.is_finite() && box_y + box_h + 6.0 > viewport_bottom {
                    box_y = (viewport_bottom - box_h - 6.0).max(4.0);
                }

                let t = theme_paint.get();
                let bg = if t.is_dark {
                    Color::hex(0x0B0E14)
                } else {
                    Color::hex(0x1E293B)
                };
                scene.push_box(
                    box_x,
                    box_y,
                    box_w,
                    box_h,
                    &BoxStyle {
                        background: bg,
                        border_color: t.border,
                        border_width: 1.0,
                        corner_radius: 6.0,
                        shadow_blur: 10.0,
                        shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.38),
                        shadow_offset: [0.0, 3.0],
                    },
                    clip_phys,
                    scale,
                );
                ts.emit_glyph_quads(
                    tip_layout_id,
                    box_x + pad_x,
                    box_y + pad_y,
                    measured.width + 4.0,
                    measured.height + 2.0,
                    Color::hex(0xF8FAFC),
                    clip_phys,
                    scale,
                    scene,
                );
            }));
        });

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}
