use taffy::prelude::*;

use crate::{
    component::View,
    property::{bind_layout_property, bind_visual_property, with_property, IntoProperty, Property},
    style::{Align, BoxStyle, Color, Edges, Justify, Length},
    widget::{Visual, Widget, WidgetContext, WidgetId},
};

/// Horizontal flex layout container, symmetric to [`Column`](crate::widgets::Column).
pub struct Row {
    spacing: Property<f32>,
    row_spacing: Option<f32>,
    wrap: bool,
    padding: Edges,
    width: Property<Length>,
    height: Property<Length>,
    flex_grow: f32,
    flex_shrink: f32,
    align_items: Option<Align>,
    justify_content: Option<Justify>,
    background: Option<Property<Color>>,
    border: Option<(f32, Property<Color>)>,
    corner_radius: f32,
    children: Vec<Box<dyn Widget>>,
}

impl Default for Row {
    fn default() -> Self {
        Self::new()
    }
}

impl Row {
    pub fn new() -> Self {
        Self {
            spacing: Property::Constant(0.0),
            row_spacing: None,
            wrap: false,
            padding: Edges::ZERO,
            width: Property::Constant(Length::Auto),
            height: Property::Constant(Length::Auto),
            flex_grow: 0.0,
            flex_shrink: 1.0,
            align_items: Some(Align::Center),
            justify_content: None,
            background: None,
            border: None,
            corner_radius: 0.0,
            children: Vec::new(),
        }
    }

    pub fn spacing(mut self, spacing: impl IntoProperty<f32>) -> Self {
        self.spacing = spacing.into_property();
        self
    }

    /// Enable multi-line wrapping of children (CSS `flex-wrap: wrap`).
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// Vertical gap between wrapped lines when `.wrap()` is enabled.
    pub fn row_spacing(mut self, spacing: f32) -> Self {
        self.row_spacing = Some(spacing);
        self
    }

    pub fn padding(mut self, padding: impl Into<Edges>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn width(mut self, width: impl IntoProperty<Length>) -> Self {
        self.width = width.into_property();
        self
    }

    pub fn height(mut self, height: impl IntoProperty<Length>) -> Self {
        self.height = height.into_property();
        self
    }

    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = grow;
        self
    }

    pub fn flex_shrink(mut self, shrink: f32) -> Self {
        self.flex_shrink = shrink;
        self
    }

    pub fn align_items(mut self, align: Align) -> Self {
        self.align_items = Some(align);
        self
    }

    pub fn justify_content(mut self, justify: Justify) -> Self {
        self.justify_content = Some(justify);
        self
    }

    pub fn background(mut self, color: impl IntoProperty<Color>) -> Self {
        self.background = Some(color.into_property());
        self
    }

    pub fn border(mut self, width: f32, color: impl IntoProperty<Color>) -> Self {
        self.border = Some((width, color.into_property()));
        self
    }

    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    pub fn push<W: Widget + 'static>(mut self, child: W) -> Self {
        self.children.push(Box::new(child));
        self
    }

    pub fn push_view<V: View + 'static>(self, view: V) -> Self {
        self.push(view.body())
    }
}

impl Widget for Row {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let initial_spacing = with_property(&self.spacing, |s| *s);
        let lp = LengthPercentage::Length(initial_spacing);
        let row_gap = self
            .row_spacing
            .unwrap_or(if self.wrap { initial_spacing } else { 0.0 });

        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            flex_wrap: if self.wrap {
                FlexWrap::Wrap
            } else {
                FlexWrap::NoWrap
            },
            flex_grow: self.flex_grow,
            flex_shrink: self.flex_shrink,
            gap: Size {
                width: lp,
                height: LengthPercentage::Length(row_gap),
            },
            padding: self.padding.to_taffy_lp(),
            size: Size {
                width: with_property(&self.width, |l| l.to_taffy()),
                height: with_property(&self.height, |l| l.to_taffy()),
            },
            min_size: Size {
                width: if self.flex_grow > 0.0 {
                    Dimension::Length(0.0)
                } else {
                    Dimension::Auto
                },
                height: Dimension::Auto,
            },
            align_items: self.align_items.map(Align::to_taffy),
            justify_content: self.justify_content.map(Justify::to_taffy),
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);

        let visual = if self.background.is_some() || self.border.is_some() {
            Some(Visual::Box(BoxStyle {
                background: self
                    .background
                    .as_ref()
                    .map(|p| with_property(p, |c| *c))
                    .unwrap_or(Color::TRANSPARENT),
                border_color: self
                    .border
                    .as_ref()
                    .map(|(_, p)| with_property(p, |c| *c))
                    .unwrap_or(Color::TRANSPARENT),
                border_width: self.border.as_ref().map(|(w, _)| *w).unwrap_or(0.0),
                corner_radius: self.corner_radius,
                ..Default::default()
            }))
        } else {
            None
        };

        let id = ctx.add_node(Some(layout_node), visual);

        if !self.spacing.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.spacing,
                layout_node,
                ctx.ui_updates.clone(),
                |spacing, style| {
                    style.gap.width = LengthPercentage::Length(*spacing);
                },
            );
        }

        if !self.width.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.width,
                layout_node,
                ctx.ui_updates.clone(),
                |w, style| style.size.width = w.to_taffy(),
            );
        }

        if !self.height.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.height,
                layout_node,
                ctx.ui_updates.clone(),
                |h, style| style.size.height = h.to_taffy(),
            );
        }

        if let Some(ref bg) = self.background {
            if !bg.is_constant() {
                bind_visual_property(
                    &ctx.scope,
                    bg,
                    id,
                    ctx.ui_updates.clone(),
                    |c, visual| {
                        if let Visual::Box(b) = visual {
                            b.background = *c;
                        }
                    },
                );
            }
        }

        if let Some((_, ref bc)) = self.border {
            if !bc.is_constant() {
                bind_visual_property(
                    &ctx.scope,
                    bc,
                    id,
                    ctx.ui_updates.clone(),
                    |c, visual| {
                        if let Visual::Box(b) = visual {
                            b.border_color = *c;
                        }
                    },
                );
            }
        }

        for child in &self.children {
            let mut child_ctx = ctx.with_parent(id);
            child.mount(&mut child_ctx);
        }
        ctx.tree.sync_layout_children(id, ctx.layout);

        id
    }
}
