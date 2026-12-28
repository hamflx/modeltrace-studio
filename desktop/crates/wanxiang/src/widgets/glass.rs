use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    component::View,
    property::{bind_layout_property, bind_property, with_property, IntoProperty, Property},
    scene::GlassMaterial,
    style::{Align, Color, CursorIcon, Edges, Justify, Length},
    widget::{Visual, Widget, WidgetContext, WidgetId},
};

#[derive(Clone)]
enum GlassPreset {
    Adaptive,
    LiquidGlass,
    Acrylic,
    Mica,
    Frosted,
    Custom(Property<GlassMaterial>),
}

/// GPU-accelerated translucent optical glass surface supporting Apple Liquid Glass
/// (continuous squircle curvature, edge lensing refraction, RGB chromatic dispersion,
/// pointer-reactive specular rim), Windows 11 Fluent Acrylic (Dual Kawase blur +
/// micro-grain noise), Windows 11 Mica, and clean Frosted glass.
pub struct GlassPanel {
    child: Option<Box<dyn Widget>>,
    preset: GlassPreset,
    width: Property<Length>,
    height: Property<Length>,
    min_width: Option<f32>,
    min_height: Option<f32>,
    flex_grow: f32,
    flex_shrink: f32,
    padding: Edges,
    margin: Edges,
    align_items: Option<Align>,
    justify_content: Option<Justify>,
    corner_radius: Option<f32>,
    border_width: Option<f32>,
    border_color: Option<Color>,
    shadow: Option<(f32, Color, [f32; 2])>,
    clip: bool,
    opacity: Property<f32>,
    offset: Property<(f32, f32)>,
    cursor: CursorIcon,
    on_click: Option<Rc<dyn Fn() + 'static>>,
}

impl GlassPanel {
    pub fn new<W: Widget + 'static>(child: W) -> Self {
        Self {
            child: Some(Box::new(child)),
            ..Self::empty()
        }
    }

    pub fn from_view<V: View + 'static>(view: V) -> Self {
        Self::new(view.body())
    }

    pub fn empty() -> Self {
        Self {
            child: None,
            preset: GlassPreset::Adaptive,
            width: Property::Constant(Length::Auto),
            height: Property::Constant(Length::Auto),
            min_width: None,
            min_height: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            padding: Edges::all(16.0),
            margin: Edges::ZERO,
            align_items: None,
            justify_content: None,
            corner_radius: None,
            border_width: None,
            border_color: None,
            shadow: None,
            clip: false,
            opacity: Property::Constant(1.0),
            offset: Property::Constant((0.0, 0.0)),
            cursor: CursorIcon::Default,
            on_click: None,
        }
    }

    /// Apple macOS Tahoe / iOS 26 physical Liquid Glass material (adapts to dark/light).
    pub fn liquid_glass(mut self) -> Self {
        self.preset = GlassPreset::LiquidGlass;
        self
    }

    /// Windows 11 Fluent Design 2 Acrylic material (frosted blur + micro-grain).
    pub fn acrylic(mut self) -> Self {
        self.preset = GlassPreset::Acrylic;
        self
    }

    /// Windows 11 Fluent Design 2 Mica ambient foundation material.
    pub fn mica(mut self) -> Self {
        self.preset = GlassPreset::Mica;
        self
    }

    /// Clean soft frosted glass blur.
    pub fn frosted(mut self) -> Self {
        self.preset = GlassPreset::Frosted;
        self
    }

    /// Bind a custom (optionally reactive) [`GlassMaterial`] for fine-grained optical control.
    pub fn material(mut self, mat: impl IntoProperty<GlassMaterial>) -> Self {
        self.preset = GlassPreset::Custom(mat.into_property());
        self
    }

    pub fn width(mut self, w: impl IntoProperty<Length>) -> Self {
        self.width = w.into_property();
        self
    }

    pub fn height(mut self, h: impl IntoProperty<Length>) -> Self {
        self.height = h.into_property();
        self
    }

    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = Some(w);
        self
    }

    pub fn min_height(mut self, h: f32) -> Self {
        self.min_height = Some(h);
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

    pub fn padding(mut self, padding: impl Into<Edges>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn margin(mut self, margin: impl Into<Edges>) -> Self {
        self.margin = margin.into();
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

    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = Some(radius);
        self
    }

    pub fn border(mut self, width: f32, color: Color) -> Self {
        self.border_width = Some(width);
        self.border_color = Some(color);
        self
    }

    pub fn shadow(mut self, blur: f32, color: Color, offset_x: f32, offset_y: f32) -> Self {
        self.shadow = Some((blur, color, [offset_x, offset_y]));
        self
    }

    pub fn clip(mut self, clip: bool) -> Self {
        self.clip = clip;
        self
    }

    pub fn opacity(mut self, opacity: impl IntoProperty<f32>) -> Self {
        self.opacity = opacity.into_property();
        self
    }

    pub fn offset(mut self, offset: impl IntoProperty<(f32, f32)>) -> Self {
        self.offset = offset.into_property();
        self
    }

    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        if self.cursor == CursorIcon::Default {
            self.cursor = CursorIcon::Pointer;
        }
        self
    }
}

impl Widget for GlassPanel {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_grow: self.flex_grow,
            flex_shrink: self.flex_shrink,
            size: Size {
                width: with_property(&self.width, |l| l.to_taffy()),
                height: with_property(&self.height, |l| l.to_taffy()),
            },
            min_size: Size {
                width: self.min_width.map(Dimension::Length).unwrap_or(Dimension::Auto),
                height: self.min_height.map(Dimension::Length).unwrap_or(Dimension::Auto),
            },
            padding: self.padding.to_taffy_lp(),
            margin: self.margin.to_taffy_lpa(),
            align_items: self.align_items.map(Align::to_taffy),
            justify_content: self.justify_content.map(Justify::to_taffy),
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);
        let theme = ctx.theme.clone();
        let preset = self.preset.clone();
        let custom_radius = self.corner_radius;
        let custom_border_w = self.border_width;
        let custom_border_c = self.border_color;
        let custom_shadow = self.shadow;

        let build_visual = move || -> Visual {
            let t = theme.get();
            let material = match &preset {
                GlassPreset::Adaptive => t
                    .glass_overlay
                    .or(t.glass_surface)
                    .unwrap_or_else(|| {
                        if t.is_dark {
                            GlassMaterial::liquid_glass_dark()
                        } else {
                            GlassMaterial::liquid_glass_light()
                        }
                    }),
                GlassPreset::LiquidGlass => {
                    if t.is_dark {
                        GlassMaterial::liquid_glass_dark()
                    } else {
                        GlassMaterial::liquid_glass_light()
                    }
                }
                GlassPreset::Acrylic => {
                    if t.is_dark {
                        GlassMaterial::acrylic_dark()
                    } else {
                        GlassMaterial::acrylic_light()
                    }
                }
                GlassPreset::Mica => {
                    if t.is_dark {
                        GlassMaterial::mica_dark()
                    } else {
                        GlassMaterial::mica_light()
                    }
                }
                GlassPreset::Frosted => GlassMaterial::Frosted {
                    tint: if t.is_dark {
                        Color::rgba(0.12, 0.14, 0.20, 0.45)
                    } else {
                        Color::rgba(0.98, 0.99, 1.0, 0.56)
                    },
                    blur_mix: 0.72,
                },
                GlassPreset::Custom(prop) => with_property(prop, |m| *m),
            };

            let default_radius = match material {
                GlassMaterial::LiquidGlass { .. } => 20.0,
                GlassMaterial::Acrylic { .. } => 8.0,
                GlassMaterial::Mica { .. } => 0.0,
                GlassMaterial::Frosted { .. } => t.radius_lg,
            };
            let corner_radius = custom_radius.unwrap_or(default_radius);
            let border_width = custom_border_w.unwrap_or(match material {
                GlassMaterial::LiquidGlass { .. } => 1.25,
                GlassMaterial::Mica { .. } => 0.0,
                _ => 1.0,
            });
            let border_color = custom_border_c.unwrap_or(t.glass_border);
            let (shadow_blur, shadow_color, shadow_offset) = custom_shadow.unwrap_or(match material
            {
                GlassMaterial::Mica { .. } => (0.0, Color::TRANSPARENT, [0.0, 0.0]),
                GlassMaterial::LiquidGlass { .. } => {
                    (22.0, Color::rgba(0.0, 0.0, 0.0, if t.is_dark { 0.42 } else { 0.16 }), [0.0, 10.0])
                }
                _ => (14.0, Color::rgba(0.0, 0.0, 0.0, if t.is_dark { 0.32 } else { 0.12 }), [0.0, 6.0]),
            });

            Visual::Glass {
                material,
                corner_radius,
                border_color,
                border_width,
                shadow_blur,
                shadow_color,
                shadow_offset,
            }
        };

        let initial_visual = ctx.runtime.untrack(&build_visual);
        let id = ctx.add_node(Some(layout_node), Some(initial_visual));

        let initial_opacity = ctx.runtime.untrack(|| with_property(&self.opacity, |v| *v));
        let initial_offset = ctx.runtime.untrack(|| with_property(&self.offset, |v| *v));
        ctx.configure_node(id, |node| {
            node.clip = self.clip;
            node.opacity = initial_opacity;
            node.offset = initial_offset;
            node.cursor = self.cursor;
        });

        // Re-evaluate optical glass material reactively on theme or custom material changes.
        {
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let visual = build_visual();
                ui.update_visual(id, move |slot| *slot = visual);
            });
        }

        if !self.opacity.is_constant() {
            let ui = ctx.ui_updates.clone();
            bind_property(&ctx.scope, &self.opacity, move |op| {
                let op = *op;
                ui.update_node(id, move |n| n.opacity = op);
            });
        }
        if !self.offset.is_constant() {
            let ui = ctx.ui_updates.clone();
            bind_property(&ctx.scope, &self.offset, move |off| {
                let off = *off;
                ui.update_node(id, move |n| n.offset = off);
            });
        }

        if !self.width.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.width,
                layout_node,
                ctx.ui_updates.clone(),
                |w, s| s.size.width = w.to_taffy(),
            );
        }
        if !self.height.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.height,
                layout_node,
                ctx.ui_updates.clone(),
                |h, s| s.size.height = h.to_taffy(),
            );
        }

        if let Some(cb) = &self.on_click {
            let cb = cb.clone();
            ctx.set_event_handlers(id, |h| {
                h.on_click = Some(cb);
            });
        }

        if let Some(child) = &self.child {
            let mut child_ctx = ctx.with_parent(id);
            child.mount(&mut child_ctx);
            ctx.tree.sync_layout_children(id, ctx.layout);
        }

        id
    }
}
