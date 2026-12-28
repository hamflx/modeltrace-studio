use taffy::prelude::*;

use crate::widget::{Widget, WidgetContext, WidgetId};

/// Flexible or fixed-size empty spacer for separating items in `Row` / `Column`.
pub struct Spacer {
    flex_grow: f32,
    width: Dimension,
    height: Dimension,
}

impl Default for Spacer {
    fn default() -> Self {
        Self::new()
    }
}

impl Spacer {
    /// Flexible spacer that expands to consume remaining space along the parent's main axis.
    pub fn new() -> Self {
        Self {
            flex_grow: 1.0,
            width: Dimension::Auto,
            height: Dimension::Auto,
        }
    }

    /// Fixed-size spacer in logical pixels.
    pub fn fixed(width: f32, height: f32) -> Self {
        Self {
            flex_grow: 0.0,
            width: Dimension::Length(width),
            height: Dimension::Length(height),
        }
    }
}

impl Widget for Spacer {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            flex_grow: self.flex_grow,
            flex_shrink: 1.0,
            size: Size {
                width: self.width,
                height: self.height,
            },
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);
        ctx.add_node(Some(layout_node), None)
    }
}
