use taffy::prelude::*;

use crate::{
    property::{bind_visual_property, with_property, IntoProperty, Property},
    style::{BoxStyle, Color, Edges},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::Text,
};

/// Visual tone for [`Badge`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeVariant {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

/// Compact rounded pill label for counts, tags, and status indicators.
pub struct Badge {
    label: Property<String>,
    variant: BadgeVariant,
}

impl Badge {
    pub fn new(label: impl IntoProperty<String>) -> Self {
        Self {
            label: label.into_property(),
            variant: BadgeVariant::Neutral,
        }
    }

    pub fn variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn accent(self) -> Self {
        self.variant(BadgeVariant::Accent)
    }

    pub fn success(self) -> Self {
        self.variant(BadgeVariant::Success)
    }

    pub fn warning(self) -> Self {
        self.variant(BadgeVariant::Warning)
    }

    pub fn danger(self) -> Self {
        self.variant(BadgeVariant::Danger)
    }
}

impl Widget for Badge {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: Some(AlignItems::Center),
            justify_content: Some(JustifyContent::Center),
            flex_shrink: 0.0,
            padding: Edges::xy(9.0, 3.0).to_taffy_lp(),
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);

        let theme = ctx.theme.clone();
        let variant = self.variant;

        let colors_prop = Property::derived(move || {
            let t = theme.get();
            let fg_lift = |c: Color| if t.is_dark { c.lighten(0.32) } else { c.darken(0.08) };
            match variant {
                BadgeVariant::Neutral => (t.bg_elevated, t.text_secondary, t.border),
                BadgeVariant::Accent => (
                    t.accent.with_alpha(if t.is_dark { 0.28 } else { 0.14 }),
                    fg_lift(t.accent),
                    t.accent.with_alpha(0.45),
                ),
                BadgeVariant::Success => (
                    t.success.with_alpha(if t.is_dark { 0.26 } else { 0.16 }),
                    fg_lift(t.success),
                    t.success.with_alpha(0.42),
                ),
                BadgeVariant::Warning => (
                    t.warning.with_alpha(if t.is_dark { 0.26 } else { 0.16 }),
                    fg_lift(t.warning),
                    t.warning.with_alpha(0.42),
                ),
                BadgeVariant::Danger => (
                    t.danger.with_alpha(if t.is_dark { 0.26 } else { 0.16 }),
                    fg_lift(t.danger),
                    t.danger.with_alpha(0.42),
                ),
            }
        });

        let (bg, _fg, border) = with_property(&colors_prop, |v| *v);
        let id = ctx.add_node(
            Some(layout_node),
            Some(Visual::Box(BoxStyle {
                background: bg,
                border_color: border,
                border_width: 1.0,
                corner_radius: 999.0,
                ..Default::default()
            })),
        );

        bind_visual_property(
            &ctx.scope,
            &colors_prop,
            id,
            ctx.ui_updates.clone(),
            |(bg, _fg, border), visual| {
                if let Visual::Box(b) = visual {
                    b.background = *bg;
                    b.border_color = *border;
                }
            },
        );

        let fg_prop = Property::derived(move || with_property(&colors_prop, |(_, fg, _)| *fg));
        let mut child_ctx = ctx.with_parent(id);
        Text::new(self.label.clone())
            .size(12.0)
            .weight(FontWeight::SemiBold)
            .color(fg_prop)
            .nowrap()
            .mount(&mut child_ctx);

        ctx.tree.sync_layout_children(id, ctx.layout);
        id
    }
}
