use taffy::prelude::*;

use crate::{
    style::Length,
    widget::{Widget, WidgetContext, WidgetId},
};

/// Stack container that overlays its children in the same layout region.
pub struct Stack {
    width: Length,
    height: Length,
    flex_grow: f32,
    children: Vec<Box<dyn Widget>>,
}

impl Default for Stack {
    fn default() -> Self {
        Self::new()
    }
}

impl Stack {
    pub fn new() -> Self {
        Self {
            width: Length::Auto,
            height: Length::Auto,
            flex_grow: 0.0,
            children: Vec::new(),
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

    pub fn push<W: Widget + 'static>(mut self, child: W) -> Self {
        self.children.push(Box::new(child));
        self
    }
}

impl Widget for Stack {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            position: Position::Relative,
            flex_grow: self.flex_grow,
            size: Size {
                width: self.width.to_taffy(),
                height: self.height.to_taffy(),
            },
            ..Default::default()
        };

        let stack_layout = ctx.layout.new_node(style, &[]);
        let stack_id = ctx.add_node(Some(stack_layout), None);

        for (index, child) in self.children.iter().enumerate() {
            // First child establishes intrinsic size if Stack is auto-sized; subsequent
            // children overlay via absolute positioning.
            let wrapper_style = if index == 0 {
                Style {
                    display: Display::Flex,
                    size: Size {
                        width: Dimension::Percent(1.0),
                        height: Dimension::Percent(1.0),
                    },
                    ..Default::default()
                }
            } else {
                Style {
                    display: Display::Flex,
                    position: Position::Absolute,
                    inset: Rect {
                        left: LengthPercentageAuto::Length(0.0),
                        right: LengthPercentageAuto::Length(0.0),
                        top: LengthPercentageAuto::Length(0.0),
                        bottom: LengthPercentageAuto::Length(0.0),
                    },
                    ..Default::default()
                }
            };

            let wrapper_layout = ctx.layout.new_node(wrapper_style, &[]);
            let mut wrapper_ctx = ctx.with_parent(stack_id);
            let wrapper_id = wrapper_ctx.add_node(Some(wrapper_layout), None);

            let mut child_ctx = ctx.with_parent(wrapper_id);
            child.mount(&mut child_ctx);
            ctx.tree.sync_layout_children(wrapper_id, ctx.layout);
        }
        ctx.tree.sync_layout_children(stack_id, ctx.layout);

        stack_id
    }
}
