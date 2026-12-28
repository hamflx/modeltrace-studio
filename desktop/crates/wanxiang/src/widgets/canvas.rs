use std::cell::Cell;
use std::rc::Rc;

use taffy::prelude::*;

use crate::{
    input::MouseButton,
    layout::LayoutRect,
    property::{bind_layout_property, bind_property, with_property, IntoProperty, Property},
    reactive::{Memo, Scope, Signal},
    scene::{intersect_clip, GradientDirection, Scene},
    style::{BoxStyle, Color, CursorIcon, Length},
    text::{FontFamily, FontWeight, TextAlign, TextConfig, TextSystem},
    theme::Theme,
    widget::{Widget, WidgetContext, WidgetId},
};

/// Any reactive source (`Signal<T>`, `Memo<T>`, `Property<T>`) that can trigger
/// a [`Canvas`] repaint when its value changes.
pub trait ReactiveTrigger: 'static {
    fn subscribe(&self, scope: &Scope, on_change: Rc<dyn Fn()>);
}

impl<T: Clone + 'static> ReactiveTrigger for Signal<T> {
    fn subscribe(&self, scope: &Scope, on_change: Rc<dyn Fn()>) {
        let sig = self.clone();
        scope.create_effect(move || {
            sig.with(|_| {});
            on_change();
        });
    }
}

impl<T: Clone + 'static> ReactiveTrigger for Memo<T> {
    fn subscribe(&self, scope: &Scope, on_change: Rc<dyn Fn()>) {
        let memo = self.clone();
        scope.create_effect(move || {
            memo.with(|_| {});
            on_change();
        });
    }
}

impl<T: Clone + 'static> ReactiveTrigger for Property<T> {
    fn subscribe(&self, scope: &Scope, on_change: Rc<dyn Fn()>) {
        bind_property(scope, self, move |_| {
            on_change();
        });
    }
}

/// Local-coordinate 2D drawing surface passed to a [`Canvas`] paint closure.
///
/// Coordinates are logical pixels relative to the canvas's top-left `(0.0, 0.0)`.
/// Includes GPU SDF shapes, lines, area gradient fills, sub-clipping, cached
/// immediate typography, and edge-clamped floating tooltip cards.
pub struct CanvasContext<'a> {
    rect: LayoutRect,
    clip_phys: [f32; 4],
    scale: f32,
    theme: Theme,
    text_system: &'a mut TextSystem,
    scene: &'a mut Scene,
}

impl<'a> CanvasContext<'a> {
    pub fn width(&self) -> f32 {
        self.rect.width
    }

    pub fn height(&self) -> f32 {
        self.rect.height
    }

    pub fn theme(&self) -> Theme {
        self.theme
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.scene.push_rect(
            self.rect.x + x,
            self.rect.y + y,
            w,
            h,
            color,
            self.clip_phys,
            self.scale,
        );
    }

    pub fn rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, style: &BoxStyle) {
        self.scene.push_box(
            self.rect.x + x,
            self.rect.y + y,
            w,
            h,
            style,
            self.clip_phys,
            self.scale,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn gradient(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start: Color,
        end: Color,
        direction: GradientDirection,
        corner_radius: f32,
    ) {
        self.scene.push_gradient_box(
            self.rect.x + x,
            self.rect.y + y,
            w,
            h,
            start,
            end,
            direction,
            corner_radius,
            self.clip_phys,
            self.scale,
        );
    }

    pub fn circle(&mut self, cx: f32, cy: f32, radius: f32, color: Color) {
        self.scene.push_circle(
            self.rect.x + cx,
            self.rect.y + cy,
            radius,
            color,
            self.clip_phys,
            self.scale,
        );
    }

    /// Anti-aliased SDF circle with fill and stroke ring.
    pub fn ring(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        stroke_width: f32,
        fill: Color,
        stroke: Color,
    ) {
        if radius <= 0.0 {
            return;
        }
        let d = radius * 2.0;
        self.scene.push_box(
            self.rect.x + cx - radius,
            self.rect.y + cy - radius,
            d,
            d,
            &BoxStyle {
                background: fill,
                border_color: stroke,
                border_width: stroke_width,
                corner_radius: radius,
                ..Default::default()
            },
            self.clip_phys,
            self.scale,
        );
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, color: Color) {
        self.scene.push_line(
            self.rect.x + x0,
            self.rect.y + y0,
            self.rect.x + x1,
            self.rect.y + y1,
            thickness,
            color,
            self.clip_phys,
            self.scale,
        );
    }

    /// Draw a dashed vector line segment from `(x0, y0)` to `(x1, y1)`.
    #[allow(clippy::too_many_arguments)]
    pub fn dashed_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        dash: f32,
        gap: f32,
        color: Color,
    ) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 0.1 || dash <= 0.0 {
            return;
        }
        let ux = dx / len;
        let uy = dy / len;
        let step = (dash + gap.max(0.5)).max(1.0);
        let mut t = 0.0f32;
        while t < len {
            let t_end = (t + dash).min(len);
            self.line(
                x0 + ux * t,
                y0 + uy * t,
                x0 + ux * t_end,
                y0 + uy * t_end,
                thickness,
                color,
            );
            t += step;
        }
    }

    pub fn polyline(&mut self, points: &[(f32, f32)], thickness: f32, color: Color) {
        let shifted: Vec<(f32, f32)> = points
            .iter()
            .map(|&(px, py)| (self.rect.x + px, self.rect.y + py))
            .collect();
        self.scene
            .push_polyline(&shifted, thickness, color, self.clip_phys, self.scale);
    }

    /// Fill the area between a piecewise-linear series `points` and `baseline_y`
    /// using smooth vertical gradient strips.
    pub fn area_fill(
        &mut self,
        points: &[(f32, f32)],
        baseline_y: f32,
        top_color: Color,
        bottom_color: Color,
    ) {
        if points.len() < 2 {
            return;
        }
        let mut min_y = baseline_y;
        for &(_, py) in points {
            min_y = min_y.min(py);
        }
        let span_y = (baseline_y - min_y).max(1.0);

        for win in points.windows(2) {
            let (x0, y0) = win[0];
            let (x1, y1) = win[1];
            let dx = x1 - x0;
            if dx.abs() < 0.05 {
                continue;
            }
            let steps = (dx.abs() / 2.5).ceil().clamp(1.0, 24.0) as usize;
            let sw = dx / steps as f32;
            for i in 0..steps {
                let t0 = i as f32 / steps as f32;
                let t1 = (i + 1) as f32 / steps as f32;
                let tm = (t0 + t1) * 0.5;
                let sx = x0 + dx * t0;
                let sy = y0 + (y1 - y0) * tm;
                let top = sy.min(baseline_y);
                let h = (baseline_y - top).max(0.0);
                if h <= 0.25 {
                    continue;
                }
                let ratio = ((baseline_y - top) / span_y).clamp(0.0, 1.0);
                let strip_top = Color::lerp(bottom_color, top_color, ratio);
                self.gradient(
                    sx,
                    top,
                    sw.abs() + 0.65,
                    h,
                    strip_top,
                    bottom_color,
                    GradientDirection::Vertical,
                    0.0,
                );
            }
        }
    }

    /// Execute nested draw calls clipped to a local sub-rectangle `(x, y, w, h)`.
    pub fn with_clip(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        f: impl FnOnce(&mut CanvasContext<'_>),
    ) {
        let prev_clip = self.clip_phys;
        self.clip_phys = intersect_clip(
            prev_clip,
            [
                (self.rect.x + x) * self.scale,
                (self.rect.y + y) * self.scale,
                (self.rect.x + x + w) * self.scale,
                (self.rect.y + y + h) * self.scale,
            ],
        );
        f(self);
        self.clip_phys = prev_clip;
    }

    /// Measure immediate text in logical pixels without leaking text layouts.
    pub fn measure_text(
        &mut self,
        text: &str,
        config: &TextConfig,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.text_system.measure_immediate(text, config, max_width)
    }

    /// Draw simple single-line sans-serif text at local `(x, y)`.
    pub fn text(&mut self, text: &str, x: f32, y: f32, size: f32, color: Color) {
        let cfg = TextConfig {
            font_size: size,
            line_height_ratio: 1.25,
            weight: FontWeight::Normal,
            family: FontFamily::SansSerif,
            align: TextAlign::Left,
            wrap: false,
            ..Default::default()
        };
        self.text_styled(text, x, y, f32::INFINITY, &cfg, color);
    }

    /// Draw right-aligned or centered or monospace styled text within `max_width`.
    pub fn text_styled(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        max_width: f32,
        config: &TextConfig,
        color: Color,
    ) {
        self.text_system.draw_immediate(
            text,
            self.rect.x + x,
            self.rect.y + y,
            max_width,
            config,
            color,
            self.clip_phys,
            self.scale,
            self.scene,
        );
    }

    /// Draw a refined, auto-clamped floating tooltip card anchored near `(anchor_x, anchor_y)`.
    ///
    /// Automatically flips left/right and up/down so the card stays completely inside
    /// the canvas bounds.
    pub fn tooltip_card(
        &mut self,
        anchor_x: f32,
        anchor_y: f32,
        title: &str,
        rows: &[(&str, &str, Color)],
    ) {
        let title_cfg = TextConfig {
            font_size: 11.5,
            line_height_ratio: 1.3,
            weight: FontWeight::SemiBold,
            family: FontFamily::SansSerif,
            wrap: false,
            ..Default::default()
        };
        let label_cfg = TextConfig {
            font_size: 11.0,
            line_height_ratio: 1.35,
            weight: FontWeight::Normal,
            family: FontFamily::SansSerif,
            wrap: false,
            ..Default::default()
        };
        let val_cfg = TextConfig {
            font_size: 11.0,
            line_height_ratio: 1.35,
            weight: FontWeight::SemiBold,
            family: FontFamily::Monospace,
            align: TextAlign::Right,
            wrap: false,
            ..Default::default()
        };

        let (title_w, title_h) = self.measure_text(title, &title_cfg, None);
        let mut max_label_w = 0.0f32;
        let mut max_val_w = 0.0f32;
        let mut row_h = 15.0f32;
        for &(k, v, _) in rows {
            let (kw, kh) = self.measure_text(k, &label_cfg, None);
            let (vw, vh) = self.measure_text(v, &val_cfg, None);
            max_label_w = max_label_w.max(kw);
            max_val_w = max_val_w.max(vw);
            row_h = row_h.max(kh.max(vh));
        }

        let pad_x = 11.0;
        let pad_y = 8.0;
        let col_gap = if rows.is_empty() { 0.0 } else { 14.0 };
        let inner_w = title_w.max(max_label_w + col_gap + max_val_w);
        let box_w = (inner_w + pad_x * 2.0).max(120.0);
        let divider_space = if rows.is_empty() { 0.0 } else { 7.0 };
        let box_h = pad_y * 2.0 + title_h + divider_space + rows.len() as f32 * (row_h + 2.0);

        let margin = 8.0;
        let mut bx = anchor_x + 12.0;
        if bx + box_w + margin > self.rect.width {
            bx = anchor_x - box_w - 12.0;
        }
        bx = bx.clamp(margin, (self.rect.width - box_w - margin).max(margin));

        let mut by = anchor_y - box_h * 0.5;
        if by + box_h + margin > self.rect.height {
            by = self.rect.height - box_h - margin;
        }
        by = by.max(margin);

        let t = self.theme;
        let bg = if t.is_dark {
            Color::rgba(0.055, 0.070, 0.105, 0.96)
        } else {
            Color::rgba(0.99, 0.995, 1.0, 0.97)
        };
        let border = if t.is_dark {
            Color::rgba(1.0, 1.0, 1.0, 0.14)
        } else {
            Color::rgba(0.06, 0.09, 0.16, 0.14)
        };
        let title_col = t.text_primary;
        let label_col = t.text_secondary;

        self.rounded_rect(
            bx,
            by,
            box_w,
            box_h,
            &BoxStyle {
                background: bg,
                border_color: border,
                border_width: 1.0,
                corner_radius: 8.0,
                shadow_blur: 14.0,
                shadow_color: Color::rgba(0.0, 0.0, 0.0, if t.is_dark { 0.48 } else { 0.18 }),
                shadow_offset: [0.0, 4.0],
            },
        );

        let mut cy = by + pad_y;
        self.text_styled(title, bx + pad_x, cy, inner_w + 4.0, &title_cfg, title_col);
        cy += title_h;

        if !rows.is_empty() {
            self.rect(
                bx + pad_x,
                cy + 3.0,
                box_w - pad_x * 2.0,
                1.0,
                t.border_subtle,
            );
            cy += divider_space;
            for &(k, v, vc) in rows {
                self.text_styled(k, bx + pad_x, cy, max_label_w + 4.0, &label_cfg, label_col);
                self.text_styled(
                    v,
                    bx + pad_x,
                    cy,
                    box_w - pad_x * 2.0,
                    &val_cfg,
                    vc,
                );
                cy += row_h + 2.0;
            }
        }
    }
}

/// Custom interactive 2D vector / chart / heatmap / graphics drawing widget.
pub struct Canvas {
    draw: Rc<dyn Fn(&mut CanvasContext<'_>) + 'static>,
    width: Property<Length>,
    height: Property<Length>,
    flex_grow: f32,
    clip: bool,
    cursor: CursorIcon,
    watchers: Vec<Box<dyn Fn(&mut WidgetContext<'_>)>>,
    on_pointer_move: Option<Rc<dyn Fn(f32, f32, LayoutRect) + 'static>>,
    on_pointer_down: Option<Rc<dyn Fn(f32, f32, MouseButton, LayoutRect) -> bool + 'static>>,
    on_pointer_up: Option<Rc<dyn Fn(f32, f32, MouseButton, LayoutRect) + 'static>>,
    on_click_at: Option<Rc<dyn Fn(f32, f32, LayoutRect) + 'static>>,
    on_hover: Option<Rc<dyn Fn(bool) + 'static>>,
    on_wheel: Option<Rc<dyn Fn(f32, f32, f32, f32, LayoutRect) -> bool + 'static>>,
}

impl Canvas {
    pub fn new(draw: impl Fn(&mut CanvasContext<'_>) + 'static) -> Self {
        Self {
            draw: Rc::new(draw),
            width: Property::Constant(Length::Percent(100.0)),
            height: Property::Constant(Length::Px(140.0)),
            flex_grow: 0.0,
            clip: true,
            cursor: CursorIcon::Default,
            watchers: Vec::new(),
            on_pointer_move: None,
            on_pointer_down: None,
            on_pointer_up: None,
            on_click_at: None,
            on_hover: None,
            on_wheel: None,
        }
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

    pub fn clip(mut self, clip: bool) -> Self {
        self.clip = clip;
        self
    }

    pub fn cursor(mut self, cursor: CursorIcon) -> Self {
        self.cursor = cursor;
        self
    }

    /// Observe pointer moves in local canvas coordinates `(x, y)` alongside global `rect`.
    pub fn on_pointer_move(mut self, f: impl Fn(f32, f32, LayoutRect) + 'static) -> Self {
        self.on_pointer_move = Some(Rc::new(f));
        self
    }

    /// Handle pointer down in local coordinates `(x, y, button, rect)`. Return `true` to capture.
    pub fn on_pointer_down(
        mut self,
        f: impl Fn(f32, f32, MouseButton, LayoutRect) -> bool + 'static,
    ) -> Self {
        self.on_pointer_down = Some(Rc::new(f));
        self
    }

    /// Handle pointer up in local coordinates `(x, y, button, rect)`.
    pub fn on_pointer_up(
        mut self,
        f: impl Fn(f32, f32, MouseButton, LayoutRect) + 'static,
    ) -> Self {
        self.on_pointer_up = Some(Rc::new(f));
        self
    }

    /// Convenience handler invoked on left-click with local coordinates `(x, y, rect)`.
    pub fn on_click_at(mut self, f: impl Fn(f32, f32, LayoutRect) + 'static) -> Self {
        self.on_click_at = Some(Rc::new(f));
        if self.cursor == CursorIcon::Default {
            self.cursor = CursorIcon::Pointer;
        }
        self
    }

    /// Observe hover enter (`true`) / leave (`false`).
    pub fn on_hover(mut self, f: impl Fn(bool) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }

    /// Handle mouse wheel in local coordinates `(local_x, local_y, delta_x, delta_y, rect)`.
    pub fn on_wheel(
        mut self,
        f: impl Fn(f32, f32, f32, f32, LayoutRect) -> bool + 'static,
    ) -> Self {
        self.on_wheel = Some(Rc::new(f));
        self
    }

    /// Subscribe to any reactive source (`Signal<T>`, `Memo<T>`, or `Property<T>`)
    /// so this canvas repaints automatically whenever it changes.
    pub fn watch(mut self, trigger: impl ReactiveTrigger) -> Self {
        self.watchers.push(Box::new(move |ctx| {
            let ui = ctx.ui_updates.clone();
            trigger.subscribe(&ctx.scope, Rc::new(move || ui.request_redraw()));
        }));
        self
    }
}

impl Widget for Canvas {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            flex_grow: self.flex_grow,
            flex_shrink: 1.0,
            size: Size {
                width: with_property(&self.width, |l| l.to_taffy()),
                height: with_property(&self.height, |l| l.to_taffy()),
            },
            min_size: Size {
                width: Dimension::Length(0.0),
                height: Dimension::Length(0.0),
            },
            ..Default::default()
        };
        let layout_node = ctx.layout.new_node(style, &[]);
        let id = ctx.add_node(Some(layout_node), None);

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

        for watcher in &self.watchers {
            watcher(ctx);
        }

        // Repaint on theme changes.
        {
            let theme = ctx.theme.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = theme.get();
                ui.request_redraw();
            });
        }

        let draw = self.draw.clone();
        let theme = ctx.theme.clone();
        let clip_enabled = self.clip;
        let cursor = self.cursor;

        ctx.configure_node(id, |node| {
            node.clip = clip_enabled;
            node.cursor = cursor;
            node.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, ts, scene| {
                let effective_clip = if clip_enabled {
                    intersect_clip(
                        clip_phys,
                        [
                            rect.x * scale,
                            rect.y * scale,
                            (rect.x + rect.width) * scale,
                            (rect.y + rect.height) * scale,
                        ],
                    )
                } else {
                    clip_phys
                };

                let mut canvas_ctx = CanvasContext {
                    rect,
                    clip_phys: effective_clip,
                    scale,
                    theme: theme.get(),
                    text_system: ts,
                    scene,
                };
                draw(&mut canvas_ctx);
            }));
        });

        let has_events = self.on_pointer_move.is_some()
            || self.on_pointer_down.is_some()
            || self.on_pointer_up.is_some()
            || self.on_click_at.is_some()
            || self.on_hover.is_some()
            || self.on_wheel.is_some();

        if has_events {
            let move_cb = self.on_pointer_move.clone();
            let down_cb = self.on_pointer_down.clone();
            let up_cb = self.on_pointer_up.clone();
            let click_cb = self.on_click_at.clone();
            let hover_cb = self.on_hover.clone();
            let wheel_cb = self.on_wheel.clone();
            let pressed_inside = Rc::new(Cell::new(false));
            let pressed_down = pressed_inside.clone();
            let pressed_up = pressed_inside.clone();

            ctx.set_event_handlers(id, |h| {
                if let Some(cb) = move_cb {
                    h.on_pointer_move = Some(Rc::new(move |ev, rect| {
                        cb(ev.position.x - rect.x, ev.position.y - rect.y, rect);
                    }));
                }
                if down_cb.is_some() || click_cb.is_some() {
                    h.on_pointer_down = Some(Rc::new(move |ev, rect| {
                        let btn = ev.button.unwrap_or(MouseButton::Left);
                        let lx = ev.position.x - rect.x;
                        let ly = ev.position.y - rect.y;
                        if btn == MouseButton::Left {
                            pressed_down.set(true);
                        }
                        if let Some(ref cb) = down_cb {
                            cb(lx, ly, btn, rect)
                        } else {
                            false
                        }
                    }));
                }
                if up_cb.is_some() || click_cb.is_some() {
                    h.on_pointer_up = Some(Rc::new(move |ev, rect| {
                        let btn = ev.button.unwrap_or(MouseButton::Left);
                        let lx = ev.position.x - rect.x;
                        let ly = ev.position.y - rect.y;
                        if let Some(ref cb) = up_cb {
                            cb(lx, ly, btn, rect);
                        }
                        if btn == MouseButton::Left && pressed_up.replace(false) {
                            if lx >= 0.0 && lx <= rect.width && ly >= 0.0 && ly <= rect.height {
                                if let Some(ref cb) = click_cb {
                                    cb(lx, ly, rect);
                                }
                            }
                        }
                    }));
                }
                if let Some(cb) = hover_cb {
                    h.on_hover_change = Some(cb);
                }
                if let Some(cb) = wheel_cb {
                    h.on_wheel = Some(Rc::new(move |ev, rect| {
                        cb(
                            ev.position.x - rect.x,
                            ev.position.y - rect.y,
                            ev.delta_x,
                            ev.delta_y,
                            rect,
                        )
                    }));
                }
            });
        }

        id
    }
}
