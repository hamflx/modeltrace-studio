use taffy::prelude::*;

use crate::{
    style::Length,
    widget::{Widget, WidgetContext, WidgetId},
};

/// Single-child container that centers its child horizontally and vertically.
pub struct Center<W: Widget + 'static> {
    child: W,
    width: Length,
    height: Length,
    flex_grow: f32,
}

impl<W: Widget + 'static> Center<W> {
    pub fn new(child: W) -> Self {
        Self {
            child,
            width: Length::Percent(100.0),
            height: Length::Auto,
            flex_grow: 0.0,
        }
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = grow;
        self
    }
}

impl<W: Widget + 'static> Widget for Center<W> {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            justify_content: Some(JustifyContent::Center),
            align_items: Some(AlignItems::Center),
            flex_grow: self.flex_grow,
            size: Size {
                width: self.width.to_taffy(),
                height: self.height.to_taffy(),
            },
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);
        let id = ctx.add_node(Some(layout_node), None);

        let mut child_ctx = ctx.with_parent(id);
        self.child.mount(&mut child_ctx);
        ctx.tree.sync_layout_children(id, ctx.layout);

        id
    }
}
