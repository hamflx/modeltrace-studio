use taffy::prelude::*;

use crate::widget::{Widget, WidgetContext, WidgetId};

/// Zero-size invisible placeholder widget (`Display::None`), handy for empty
/// branches of [`When`](crate::widgets::When) or [`Dynamic`](crate::widgets::Dynamic).
pub struct Empty;

impl Widget for Empty {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::None,
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);
        ctx.add_node(Some(layout_node), None)
    }
}
