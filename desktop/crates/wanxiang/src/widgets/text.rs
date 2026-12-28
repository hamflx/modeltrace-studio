use taffy::prelude::*;

use crate::{
    property::{bind_text_property, bind_visual_property, with_property, IntoProperty, Property},
    style::Color,
    text::{FontFamily, FontWeight, TextAlign, TextConfig},
    widget::{Visual, Widget, WidgetContext, WidgetId},
};

#[derive(Clone, Copy)]
enum TextTone {
    Primary,
    Secondary,
    Muted,
    Accent,
    Danger,
    Warning,
    Success,
}

/// Theme-aware text widget with intrinsic Taffy measurement, wrapping, line clamping,
/// ellipsis truncation, font weight, font family, alignment, dynamic size, and reactive colors.
pub struct Text {
    content: Property<String>,
    color: Option<Property<Color>>,
    tone: TextTone,
    font_size: Property<f32>,
    line_height_ratio: f32,
    weight: FontWeight,
    family: FontFamily,
    align: TextAlign,
    wrap: bool,
    max_lines: Option<usize>,
    ellipsis: bool,
    flex_grow: f32,
    min_width_zero: bool,
}

impl Text {
    pub fn new(content: impl IntoProperty<String>) -> Self {
        Self {
            content: content.into_property(),
            color: None,
            tone: TextTone::Primary,
            font_size: Property::Constant(14.0),
            line_height_ratio: 1.35,
            weight: FontWeight::Normal,
            family: FontFamily::SansSerif,
            align: TextAlign::Left,
            wrap: true,
            max_lines: None,
            ellipsis: false,
            flex_grow: 0.0,
            min_width_zero: false,
        }
    }

    pub fn color(mut self, color: impl IntoProperty<Color>) -> Self {
        self.color = Some(color.into_property());
        self
    }

    pub fn secondary(mut self) -> Self {
        self.tone = TextTone::Secondary;
        self
    }

    pub fn muted(mut self) -> Self {
        self.tone = TextTone::Muted;
        self
    }

    pub fn accent(mut self) -> Self {
        self.tone = TextTone::Accent;
        self
    }

    pub fn danger(mut self) -> Self {
        self.tone = TextTone::Danger;
        self
    }

    pub fn warning(mut self) -> Self {
        self.tone = TextTone::Warning;
        self
    }

    pub fn success(mut self) -> Self {
        self.tone = TextTone::Success;
        self
    }

    pub fn family(mut self, family: FontFamily) -> Self {
        self.family = family;
        self
    }

    pub fn mono(mut self) -> Self {
        self.family = FontFamily::Monospace;
        self
    }

    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    pub fn align_center(mut self) -> Self {
        self.align = TextAlign::Center;
        self
    }

    pub fn align_right(mut self) -> Self {
        self.align = TextAlign::Right;
        self
    }

    pub fn size(mut self, size: impl IntoProperty<f32>) -> Self {
        self.font_size = size.into_property();
        self
    }

    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn medium(mut self) -> Self {
        self.weight = FontWeight::Medium;
        self
    }

    pub fn semibold(mut self) -> Self {
        self.weight = FontWeight::SemiBold;
        self
    }

    pub fn bold(mut self) -> Self {
        self.weight = FontWeight::Bold;
        self
    }

    pub fn nowrap(mut self) -> Self {
        self.wrap = false;
        self
    }

    /// Set line-height multiplier relative to font size (default `1.35`).
    pub fn line_height(mut self, ratio: f32) -> Self {
        self.line_height_ratio = ratio.max(1.0);
        self
    }

    /// Clamp measured and rendered lines to at most `lines`.
    pub fn max_lines(mut self, lines: usize) -> Self {
        self.max_lines = Some(lines.max(1));
        self
    }

    /// Enable `"…"` ellipsis truncation when text overflows width or `max_lines`.
    pub fn ellipsis(mut self, enabled: bool) -> Self {
        self.ellipsis = enabled;
        if enabled {
            self.min_width_zero = true;
        }
        self
    }

    /// Shorthand for single-line horizontal truncation with `"…"` ellipsis
    /// (CSS `truncate` + `min-w-0`).
    pub fn truncate(mut self) -> Self {
        self.wrap = false;
        self.max_lines = Some(1);
        self.ellipsis = true;
        self.min_width_zero = true;
        self
    }

    /// Allow text to grow inside a flex row/column (sets `min-width: 0` automatically).
    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = grow;
        if grow > 0.0 {
            self.min_width_zero = true;
        }
        self
    }
}

impl Widget for Text {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let color_prop = match &self.color {
            Some(p) => p.clone(),
            None => {
                let theme = ctx.theme.clone();
                let tone = self.tone;
                Property::derived(move || {
                    let t = theme.get();
                    match tone {
                        TextTone::Primary => t.text_primary,
                        TextTone::Secondary => t.text_secondary,
                        TextTone::Muted => t.text_muted,
                        TextTone::Accent => t.accent,
                        TextTone::Danger => t.danger,
                        TextTone::Warning => t.warning,
                        TextTone::Success => t.success,
                    }
                })
            }
        };

        let initial_color = with_property(&color_prop, |c| *c);
        let text_value = with_property(&self.content, |c| c.clone());
        let font_size = with_property(&self.font_size, |s| *s);

        let layout_id = ctx.text_system.create_layout_with_config(
            &text_value,
            TextConfig {
                font_size,
                line_height_ratio: self.line_height_ratio,
                weight: self.weight,
                family: self.family,
                align: self.align,
                wrap: self.wrap,
                max_lines: self.max_lines,
                ellipsis: self.ellipsis,
            },
        );

        let style = Style {
            flex_grow: self.flex_grow,
            flex_shrink: if self.wrap || self.ellipsis || self.flex_grow > 0.0 {
                1.0
            } else {
                0.0
            },
            min_size: Size {
                width: if self.min_width_zero {
                    Dimension::Length(0.0)
                } else {
                    Dimension::Auto
                },
                height: Dimension::Auto,
            },
            ..Default::default()
        };
        let layout_node = ctx.layout.new_text_node(style, layout_id);

        let visual = Visual::Text {
            layout_id,
            color: initial_color.to_array(),
        };
        let id = ctx.add_node(Some(layout_node), Some(visual));

        if !self.content.is_constant() {
            let ui_dirty = ctx.ui_updates.clone();
            bind_text_property(
                &ctx.scope,
                &self.content,
                layout_id,
                ctx.ui_updates.clone(),
                move |text, ts, tid| {
                    ts.update_text(tid, text);
                    ui_dirty.mark_layout_dirty(layout_node);
                },
            );
        }

        if !self.font_size.is_constant() {
            let ui_dirty = ctx.ui_updates.clone();
            bind_text_property(
                &ctx.scope,
                &self.font_size,
                layout_id,
                ctx.ui_updates.clone(),
                move |size, ts, tid| {
                    ts.update_font_size(tid, *size);
                    ui_dirty.mark_layout_dirty(layout_node);
                },
            );
        }

        if !color_prop.is_constant() {
            bind_visual_property(
                &ctx.scope,
                &color_prop,
                id,
                ctx.ui_updates.clone(),
                |color, visual| {
                    if let Visual::Text { color: c, .. } = visual {
                        *c = color.to_array();
                    }
                },
            );
        }

        id
    }
}
