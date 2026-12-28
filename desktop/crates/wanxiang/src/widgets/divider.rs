use taffy::prelude::*;

use crate::{
    property::{bind_visual_property, with_property, IntoProperty, Property},
    style::{BoxStyle, Color},
    widget::{Visual, Widget, WidgetContext, WidgetId},
};

/// A 1px theme-aware visual separator line (horizontal or vertical).
pub struct Divider {
    horizontal: bool,
    thickness: f32,
    color: Option<Property<Color>>,
}

impl Divider {
    pub fn horizontal() -> Self {
        Self {
            horizontal: true,
            thickness: 1.0,
            color: None,
        }
    }

    pub fn vertical() -> Self {
        Self {
            horizontal: false,
            thickness: 1.0,
            color: None,
        }
    }

    pub fn thickness(mut self, px: f32) -> Self {
        self.thickness = px.max(0.5);
        self
    }

    pub fn color(mut self, color: impl IntoProperty<Color>) -> Self {
        self.color = Some(color.into_property());
        self
    }
}

impl Widget for Divider {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let size = if self.horizontal {
            Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Length(self.thickness),
            }
        } else {
            Size {
                width: Dimension::Length(self.thickness),
                height: Dimension::Percent(1.0),
            }
        };

        let style = Style {
            size,
            flex_shrink: 0.0,
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);

        let color_prop = match &self.color {
            Some(p) => p.clone(),
            None => {
                let theme = ctx.theme.clone();
                Property::derived(move || theme.get().border_subtle)
            }
        };
        let initial = with_property(&color_prop, |c| *c);
        let id = ctx.add_node(Some(layout_node), Some(Visual::Box(BoxStyle::fill(initial))));

        bind_visual_property(
            &ctx.scope,
            &color_prop,
            id,
            ctx.ui_updates.clone(),
            |c, visual| {
                if let Visual::Box(b) = visual {
                    b.background = *c;
                }
            },
        );

        id
    }
}
