use std::cell::Cell;
use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    property::{bind_property, with_property, IntoProperty, Property},
    style::{BoxStyle, Color, Length},
    widget::{Widget, WidgetContext, WidgetId},
};

/// Reactive horizontal progress indicator (`value` clamped to `0.0..=1.0`)
/// with smooth spring-animated fill transitions.
pub struct ProgressBar {
    value: Property<f32>,
    width: Length,
    height: f32,
    color: Option<Property<Color>>,
    animated: bool,
}

impl ProgressBar {
    pub fn new(value: impl IntoProperty<f32>) -> Self {
        Self {
            value: value.into_property(),
            width: Length::Percent(100.0),
            height: 8.0,
            color: None,
            animated: true,
        }
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(2.0);
        self
    }

    pub fn color(mut self, color: impl IntoProperty<Color>) -> Self {
        self.color = Some(color.into_property());
        self
    }

    pub fn animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }
}

impl Widget for ProgressBar {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            size: Size {
                width: self.width.to_taffy(),
                height: Dimension::Length(self.height),
            },
            flex_shrink: 0.0,
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);
        let id = ctx.add_node(Some(layout_node), None);

        let initial = ctx
            .runtime
            .untrack(|| with_property(&self.value, |v| v.clamp(0.0, 1.0)));
        let anim = ctx
            .animations
            .create_spring(&ctx.scope, initial, 280.0, 26.0);
        let animated = self.animated;

        {
            let anim_bind = anim.clone();
            bind_property(&ctx.scope, &self.value, move |v| {
                let target = v.clamp(0.0, 1.0);
                if animated {
                    anim_bind.set_target(target);
                } else {
                    anim_bind.snap_to(target);
                }
            });
        }

        {
            let anim_watch = anim.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = anim_watch.get();
                ui.request_redraw();
            });
        }

        let theme = ctx.theme.clone();
        let custom_color = self.color.clone();
        let fill_color_cell = Rc::new(Cell::new(match &custom_color {
            Some(p) => with_property(p, |c| *c),
            None => ctx.runtime.untrack(|| theme.get().accent),
        }));

        if let Some(ref cp) = custom_color {
            let cell = fill_color_cell.clone();
            let ui = ctx.ui_updates.clone();
            bind_property(&ctx.scope, cp, move |c| {
                cell.set(*c);
                ui.request_redraw();
            });
        } else {
            let cell = fill_color_cell.clone();
            let ui = ctx.ui_updates.clone();
            let t = theme.clone();
            ctx.scope.create_effect(move || {
                cell.set(t.get().accent);
                ui.request_redraw();
            });
        }

        ctx.configure_node(id, |node| {
            node.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                let t = theme.get();
                let radius = rect.height * 0.5;
                scene.push_box(
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    &BoxStyle {
                        background: t.bg_elevated,
                        border_color: t.border_subtle,
                        border_width: 1.0,
                        corner_radius: radius,
                        ..Default::default()
                    },
                    clip_phys,
                    scale,
                );
                let frac = anim.get().clamp(0.0, 1.0);
                let fill_w = (rect.width * frac).max(0.0);
                if fill_w > 0.5 {
                    scene.push_box(
                        rect.x,
                        rect.y,
                        fill_w,
                        rect.height,
                        &BoxStyle {
                            background: fill_color_cell.get(),
                            corner_radius: radius,
                            ..Default::default()
                        },
                        clip_phys,
                        scale,
                    );
                }
            }));
        });

        id
    }
}
