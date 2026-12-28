use crate::{
    property::{bind_visual_property, with_property, IntoProperty, Property},
    style::{BoxStyle, Color},
    widget::{Visual, Widget, WidgetContext, WidgetId},
};
use taffy::prelude::*;

/// Root-level layout container that fills the entire window and tracks the
/// active theme's canvas background color.
pub struct Scaffold {
    body: Box<dyn Widget>,
    overlays: Vec<Box<dyn Widget>>,
    background: Option<Property<Color>>,
}

impl Scaffold {
    pub fn new<W: Widget + 'static>(body: W) -> Self {
        Self {
            body: Box::new(body),
            overlays: Vec::new(),
            background: None,
        }
    }

    /// Attach a viewport-level overlay widget (such as a [`Modal`](crate::widgets::Modal)).
    pub fn overlay<W: Widget + 'static>(mut self, overlay: W) -> Self {
        self.overlays.push(Box::new(overlay));
        self
    }

    pub fn background(mut self, color: impl IntoProperty<Color>) -> Self {
        self.background = Some(color.into_property());
        self
    }
}

impl Widget for Scaffold {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: Some(AlignItems::Stretch),
            justify_content: Some(JustifyContent::FlexStart),
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Percent(1.0),
            },
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);

        let bg_prop = match &self.background {
            Some(p) => p.clone(),
            None => {
                let theme = ctx.theme.clone();
                Property::derived(move || theme.get().bg_canvas)
            }
        };

        let initial_color = with_property(&bg_prop, |c| *c);
        let id = ctx.add_node(Some(layout_node), Some(Visual::Box(BoxStyle::fill(initial_color))));

        bind_visual_property(
            &ctx.scope,
            &bg_prop,
            id,
            ctx.ui_updates.clone(),
            |color, visual| {
                if let Visual::Box(style) = visual {
                    style.background = *color;
                }
            },
        );

        let mut child_ctx = ctx.with_parent(id);
        self.body.mount(&mut child_ctx);
        for overlay in &self.overlays {
            let mut ov_ctx = ctx.with_parent(id);
            overlay.mount(&mut ov_ctx);
        }
        ctx.tree.sync_layout_children(id, ctx.layout);

        id
    }
}
