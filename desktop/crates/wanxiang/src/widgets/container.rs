use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    component::View,
    input::KeyEvent,
    property::{bind_layout_property, bind_visual_property, with_property, IntoProperty, Property},
    style::{Align, BoxStyle, Color, CursorIcon, Edges, Justify, Length},
    widget::{Visual, Widget, WidgetContext, WidgetId},
};

#[derive(Clone, Copy)]
enum SurfacePreset {
    None,
    Surface,
    Elevated,
    Card,
}

/// Universal styled container / card widget supporting layout sizing, padding,
/// margins, background, borders, rounded corners, soft shadow, clipping, and clicks.
pub struct Container {
    child: Option<Box<dyn Widget>>,
    width: Property<Length>,
    height: Property<Length>,
    min_width: Option<f32>,
    min_height: Option<f32>,
    max_width: Option<f32>,
    max_height: Option<f32>,
    flex_grow: f32,
    flex_shrink: f32,
    padding: Edges,
    margin: Edges,
    align_items: Option<Align>,
    justify_content: Option<Justify>,
    preset: SurfacePreset,
    background: Option<Property<Color>>,
    border_color: Option<Property<Color>>,
    border_width: Option<f32>,
    corner_radius: Option<f32>,
    shadow: Option<(f32, Color, [f32; 2])>,
    clip: bool,
    opacity: Property<f32>,
    offset: Property<(f32, f32)>,
    cursor: CursorIcon,
    on_click: Option<Rc<dyn Fn() + 'static>>,
    on_hover: Option<Rc<dyn Fn(bool) + 'static>>,
    on_key_event: Option<Rc<dyn Fn(&KeyEvent) -> bool + 'static>>,
}

impl Container {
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
            width: Property::Constant(Length::Auto),
            height: Property::Constant(Length::Auto),
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            padding: Edges::ZERO,
            margin: Edges::ZERO,
            align_items: None,
            justify_content: None,
            preset: SurfacePreset::None,
            background: None,
            border_color: None,
            border_width: None,
            corner_radius: None,
            shadow: None,
            clip: false,
            opacity: Property::Constant(1.0),
            offset: Property::Constant((0.0, 0.0)),
            cursor: CursorIcon::Default,
            on_click: None,
            on_hover: None,
            on_key_event: None,
        }
    }

    /// Style as a theme-aware primary surface panel.
    pub fn surface(mut self) -> Self {
        self.preset = SurfacePreset::Surface;
        self
    }

    /// Style as a theme-aware elevated surface.
    pub fn elevated(mut self) -> Self {
        self.preset = SurfacePreset::Elevated;
        self
    }

    /// Style as a theme-aware rounded card with subtle border and padding.
    pub fn card(mut self) -> Self {
        self.preset = SurfacePreset::Card;
        if self.padding == Edges::ZERO {
            self.padding = Edges::all(16.0);
        }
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

    pub fn max_width(mut self, w: f32) -> Self {
        self.max_width = Some(w);
        self
    }

    pub fn max_height(mut self, h: f32) -> Self {
        self.max_height = Some(h);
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

    pub fn background(mut self, color: impl IntoProperty<Color>) -> Self {
        self.background = Some(color.into_property());
        self
    }

    pub fn border(mut self, width: f32, color: impl IntoProperty<Color>) -> Self {
        self.border_width = Some(width);
        self.border_color = Some(color.into_property());
        self
    }

    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = Some(radius);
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

    pub fn cursor(mut self, cursor: CursorIcon) -> Self {
        self.cursor = cursor;
        self
    }

    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        if self.cursor == CursorIcon::Default {
            self.cursor = CursorIcon::Pointer;
        }
        self
    }

    /// Observe pointer hover enter (`true`) and leave (`false`) across this container
    /// and its descendants.
    pub fn on_hover(mut self, f: impl Fn(bool) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }

    /// Handle keyboard events bubbling through this container (or globally when
    /// mounted on the root container). Return `true` to consume the event.
    pub fn on_key_event(mut self, f: impl Fn(&KeyEvent) -> bool + 'static) -> Self {
        self.on_key_event = Some(Rc::new(f));
        self
    }
}

impl Widget for Container {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let initial_w = with_property(&self.width, |l| l.to_taffy());
        let initial_h = with_property(&self.height, |l| l.to_taffy());

        let style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_grow: self.flex_grow,
            flex_shrink: self.flex_shrink,
            overflow: if self.clip {
                taffy::Point {
                    x: taffy::Overflow::Hidden,
                    y: taffy::Overflow::Hidden,
                }
            } else {
                taffy::Point::default()
            },
            size: Size {
                width: initial_w,
                height: initial_h,
            },
            min_size: Size {
                width: self
                    .min_width
                    .map(Dimension::Length)
                    .unwrap_or(if self.flex_grow > 0.0 || self.clip {
                        Dimension::Length(0.0)
                    } else {
                        Dimension::Auto
                    }),
                height: self
                    .min_height
                    .map(Dimension::Length)
                    .unwrap_or(if self.flex_grow > 0.0 || self.clip {
                        Dimension::Length(0.0)
                    } else {
                        Dimension::Auto
                    }),
            },
            max_size: Size {
                width: self.max_width.map(Dimension::Length).unwrap_or(Dimension::Auto),
                height: self.max_height.map(Dimension::Length).unwrap_or(Dimension::Auto),
            },
            padding: self.padding.to_taffy_lp(),
            margin: self.margin.to_taffy_lpa(),
            align_items: self.align_items.map(Align::to_taffy),
            justify_content: self.justify_content.map(Justify::to_taffy),
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);

        let theme = ctx.theme.clone();
        let preset = self.preset;

        let bg_prop = match &self.background {
            Some(p) => Some(p.clone()),
            None => match preset {
                SurfacePreset::None => None,
                SurfacePreset::Surface => {
                    let t = theme.clone();
                    Some(Property::derived(move || t.get().bg_surface))
                }
                SurfacePreset::Elevated => {
                    let t = theme.clone();
                    Some(Property::derived(move || t.get().bg_elevated))
                }
                SurfacePreset::Card => {
                    let t = theme.clone();
                    Some(Property::derived(move || t.get().bg_surface))
                }
            },
        };

        let border_color_prop = match &self.border_color {
            Some(p) => Some(p.clone()),
            None => match preset {
                SurfacePreset::Card => {
                    let t = theme.clone();
                    Some(Property::derived(move || t.get().border))
                }
                _ => None,
            },
        };

        let border_width = self.border_width.unwrap_or(match preset {
            SurfacePreset::Card => 1.0,
            _ => 0.0,
        });

        let (shadow_blur, shadow_color, shadow_offset) = self.shadow.unwrap_or(match preset {
            SurfacePreset::Card => (8.0, Color::rgba(0.0, 0.0, 0.0, 0.14), [0.0, 3.0]),
            _ => (0.0, Color::TRANSPARENT, [0.0, 0.0]),
        });

        let has_visual = bg_prop.is_some() || border_color_prop.is_some() || shadow_blur > 0.0;
        let uses_adaptive_glass = matches!(preset, SurfacePreset::Card | SurfacePreset::Surface)
            && self.background.is_none();

        let make_visual = {
            let bg_prop = bg_prop.clone();
            let border_color_prop = border_color_prop.clone();
            let theme = theme.clone();
            let custom_radius = self.corner_radius;
            move || -> Option<Visual> {
                if !has_visual {
                    return None;
                }
                let t = theme.get();
                let radius = custom_radius.unwrap_or(match preset {
                    SurfacePreset::Card => t.radius_lg,
                    SurfacePreset::Elevated => t.radius_md,
                    _ => 0.0,
                });
                if uses_adaptive_glass {
                    if let Some(mat) = t.glass_surface {
                        return Some(Visual::Glass {
                            material: mat,
                            corner_radius: radius,
                            border_color: t.glass_border,
                            border_width: if matches!(preset, SurfacePreset::Card) { 1.15 } else { 0.8 },
                            shadow_blur,
                            shadow_color,
                            shadow_offset,
                        });
                    }
                }
                Some(Visual::Box(BoxStyle {
                    background: bg_prop
                        .as_ref()
                        .map(|p| with_property(p, |c| *c))
                        .unwrap_or(Color::TRANSPARENT),
                    border_color: border_color_prop
                        .as_ref()
                        .map(|p| with_property(p, |c| *c))
                        .unwrap_or(Color::TRANSPARENT),
                    border_width,
                    corner_radius: radius,
                    shadow_blur,
                    shadow_color,
                    shadow_offset,
                }))
            }
        };

        let initial_box = ctx.runtime.untrack(&make_visual);
        let id = ctx.add_node(Some(layout_node), initial_box);

        let initial_opacity = ctx.runtime.untrack(|| with_property(&self.opacity, |v| *v));
        let initial_offset = ctx.runtime.untrack(|| with_property(&self.offset, |v| *v));
        ctx.configure_node(id, |node| {
            node.clip = self.clip;
            node.opacity = initial_opacity;
            node.offset = initial_offset;
            node.cursor = self.cursor;
        });

        if !self.opacity.is_constant() {
            let ui = ctx.ui_updates.clone();
            crate::property::bind_property(&ctx.scope, &self.opacity, move |op| {
                let op = *op;
                ui.update_node(id, move |n| n.opacity = op);
            });
        }
        if !self.offset.is_constant() {
            let ui = ctx.ui_updates.clone();
            crate::property::bind_property(&ctx.scope, &self.offset, move |off| {
                let off = *off;
                ui.update_node(id, move |n| n.offset = off);
            });
        }

        if self.on_click.is_some() || self.on_hover.is_some() || self.on_key_event.is_some() {
            let click_cb = self.on_click.clone();
            let hover_cb = self.on_hover.clone();
            let key_cb = self.on_key_event.clone();
            ctx.set_event_handlers(id, |h| {
                if let Some(cb) = click_cb {
                    h.on_click = Some(cb);
                }
                if let Some(cb) = hover_cb {
                    h.on_hover_change = Some(cb);
                }
                if let Some(cb) = key_cb {
                    h.on_key_event = Some(cb);
                }
            });
        }

        if !self.width.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.width,
                layout_node,
                ctx.ui_updates.clone(),
                |w, style| {
                    style.size.width = w.to_taffy();
                },
            );
        }

        if !self.height.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.height,
                layout_node,
                ctx.ui_updates.clone(),
                |h, style| {
                    style.size.height = h.to_taffy();
                },
            );
        }

        if uses_adaptive_glass {
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                if let Some(v) = make_visual() {
                    ui.update_visual(id, move |slot| *slot = v);
                }
            });
        } else {
            if let Some(ref bg) = bg_prop {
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

            if let Some(ref bc) = border_color_prop {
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
        }

        if let Some(child) = &self.child {
            let mut child_ctx = ctx.with_parent(id);
            child.mount(&mut child_ctx);
            ctx.tree.sync_layout_children(id, ctx.layout);
        }

        id
    }
}
