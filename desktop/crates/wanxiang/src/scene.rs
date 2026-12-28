use crate::style::{BoxStyle, Color};

pub const QUAD_KIND_RECT: f32 = 0.0;
pub const QUAD_KIND_ALPHA_GLYPH: f32 = 1.0;
pub const QUAD_KIND_COLOR_GLYPH: f32 = 2.0;
pub const QUAD_KIND_SHADOW: f32 = 3.0;
pub const QUAD_KIND_GRADIENT: f32 = 4.0;
pub const QUAD_KIND_LINE: f32 = 5.0;

/// Gradient orientation for [`Scene::push_gradient_box`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientDirection {
    Vertical,
    Horizontal,
    Diagonal,
}

impl GradientDirection {
    fn to_param(self) -> f32 {
        match self {
            GradientDirection::Vertical => 0.0,
            GradientDirection::Horizontal => 1.0,
            GradientDirection::Diagonal => 2.0,
        }
    }
}

/// Physical backdrop material style for GPU glass/blur panels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GlassMaterial {
    /// Apple macOS Tahoe / iOS 26 inspired Liquid Glass: continuous squircle curvature,
    /// optical edge lensing refraction, subtle chromatic dispersion, and dynamic specular rim.
    LiquidGlass {
        tint: Color,
        refraction: f32,
        chromatic: f32,
        specular: f32,
        blur_mix: f32,
    },
    /// Windows 11 Fluent Design 2 Acrylic: frosted backdrop blur + subtle micro-grain noise + luminosity tint.
    Acrylic {
        tint: Color,
        noise: f32,
        specular: f32,
    },
    /// Windows 11 Fluent Design 2 Mica: deep ambient tinted foundation surface.
    Mica {
        tint: Color,
    },
    /// General clean frosted glass blur.
    Frosted {
        tint: Color,
        blur_mix: f32,
    },
}

impl GlassMaterial {
    pub fn liquid_glass_dark() -> Self {
        Self::LiquidGlass {
            tint: Color::rgba(0.14, 0.16, 0.22, 0.34),
            refraction: 0.42,
            chromatic: 1.6,
            specular: 0.55,
            blur_mix: 0.62,
        }
    }

    pub fn liquid_glass_light() -> Self {
        Self::LiquidGlass {
            tint: Color::rgba(0.97, 0.98, 1.0, 0.42),
            refraction: 0.42,
            chromatic: 1.4,
            specular: 0.65,
            blur_mix: 0.58,
        }
    }

    pub fn acrylic_dark() -> Self {
        Self::Acrylic {
            tint: Color::hex(0x202020).with_alpha(0.72),
            noise: 0.018,
            specular: 0.18,
        }
    }

    pub fn acrylic_light() -> Self {
        Self::Acrylic {
            tint: Color::hex(0xFCFCFC).with_alpha(0.74),
            noise: 0.014,
            specular: 0.22,
        }
    }

    pub fn mica_dark() -> Self {
        Self::Mica {
            tint: Color::hex(0x202020).with_alpha(0.86),
        }
    }

    pub fn mica_light() -> Self {
        Self::Mica {
            tint: Color::hex(0xF3F3F3).with_alpha(0.86),
        }
    }
}

/// Unbounded clip rect in physical pixels.
pub const NO_CLIP: [f32; 4] = [-1.0e9, -1.0e9, 1.0e9, 1.0e9];

/// GPU instance data for a single 2D UI primitive (rounded rect, border, shadow,
/// linear gradient, vector line segment, or textured glyph).
///
/// Layout matches `InstanceInput` in `src/shaders/ui.wgsl` (96 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DrawQuad {
    pub pos_size: [f32; 4],
    pub uv_rect: [f32; 4],
    pub color: [f32; 4],
    pub border_color: [f32; 4],
    pub clip_rect: [f32; 4],
    pub params: [f32; 4],
}

/// GPU instance data for a backdrop-blurred Liquid Glass / Acrylic / Mica surface.
///
/// Layout matches `GlassInstance` in `src/shaders/glass.wgsl` (112 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GlassQuad {
    pub pos_size: [f32; 4],
    pub tint_color: [f32; 4],
    pub border_color: [f32; 4],
    pub clip_rect: [f32; 4],
    pub params0: [f32; 4],
    pub params1: [f32; 4],
    pub light_params: [f32; 4],
}

/// Ordered render batch command interleaving standard UI quads and multi-pass glass surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenePass {
    Quads { start: usize, end: usize },
    Glass { start: usize, end: usize },
}

/// Ordered 2D scene submitted to the GPU renderer each frame.
pub struct Scene {
    pub clear_color: Color,
    pub quads: Vec<DrawQuad>,
    pub glass_quads: Vec<GlassQuad>,
    pub passes: Vec<ScenePass>,
    /// Optional pointer position in physical pixels for interactive specular highlights.
    pub pointer_phys: Option<[f32; 2]>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            clear_color: Color::hex(0x0F1117),
            quads: Vec::new(),
            glass_quads: Vec::new(),
            passes: Vec::new(),
            pointer_phys: None,
        }
    }
}

impl Scene {
    pub fn clear(&mut self) {
        self.quads.clear();
        self.glass_quads.clear();
        self.passes.clear();
    }

    /// Truncate the scene back to a previously captured `(quads, glass_quads, passes)` mark.
    pub(crate) fn truncate_to(&mut self, quad_len: usize, glass_len: usize, pass_len: usize) {
        self.quads.truncate(quad_len);
        self.glass_quads.truncate(glass_len);
        self.passes.truncate(pass_len);
        if let Some(last) = self.passes.last_mut() {
            match last {
                ScenePass::Quads { end, .. } => *end = (*end).min(quad_len),
                ScenePass::Glass { end, .. } => *end = (*end).min(glass_len),
            }
        }
    }

    /// Rescale UV coordinates of all glyph quads already recorded in this frame.
    ///
    /// Called whenever [`crate::text::GlyphAtlas`] grows mid-frame so glyphs
    /// emitted before the resize remain aligned with the expanded atlas texture.
    pub fn rescale_glyph_uvs(&mut self, sx: f32, sy: f32) {
        for quad in &mut self.quads {
            let kind = quad.params[2];
            if kind == QUAD_KIND_ALPHA_GLYPH || kind == QUAD_KIND_COLOR_GLYPH {
                quad.uv_rect[0] *= sx;
                quad.uv_rect[1] *= sy;
                quad.uv_rect[2] *= sx;
                quad.uv_rect[3] *= sy;
            }
        }
    }

    fn record_quad(&mut self, quad: DrawQuad) {
        let idx = self.quads.len();
        self.quads.push(quad);
        match self.passes.last_mut() {
            Some(ScenePass::Quads { end, .. }) if *end == idx => {
                *end = idx + 1;
            }
            _ => {
                self.passes.push(ScenePass::Quads {
                    start: idx,
                    end: idx + 1,
                });
            }
        }
    }

    fn record_glass(&mut self, glass: GlassQuad) {
        let idx = self.glass_quads.len();
        self.glass_quads.push(glass);
        match self.passes.last_mut() {
            Some(ScenePass::Glass { end, .. }) if *end == idx => {
                *end = idx + 1;
            }
            _ => {
                self.passes.push(ScenePass::Glass {
                    start: idx,
                    end: idx + 1,
                });
            }
        }
    }

    /// Push a real backdrop-blurred Liquid Glass / Fluent Acrylic / Mica panel.
    #[allow(clippy::too_many_arguments)]
    pub fn push_glass(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        material: GlassMaterial,
        corner_radius: f32,
        border_color: Color,
        border_width: f32,
        shadow_blur: f32,
        shadow_color: Color,
        shadow_offset: [f32; 2],
        opacity: f32,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        if width <= 0.0 || height <= 0.0 || opacity <= 0.001 {
            return;
        }

        // Emit optional soft elevation shadow underneath the glass panel first.
        if shadow_blur > 0.0 && shadow_color.a > 0.0 {
            let px = x * scale;
            let py = y * scale;
            let pw = width * scale;
            let ph = height * scale;
            let blur = shadow_blur * scale;
            let ox = shadow_offset[0] * scale;
            let oy = shadow_offset[1] * scale;
            self.record_quad(DrawQuad {
                pos_size: [
                    px + ox - blur,
                    py + oy - blur,
                    pw + blur * 2.0,
                    ph + blur * 2.0,
                ],
                uv_rect: [0.0, 0.0, 0.0, 0.0],
                color: shadow_color.with_alpha(shadow_color.a * opacity).to_array(),
                border_color: [0.0, 0.0, 0.0, 0.0],
                clip_rect: clip_phys,
                params: [corner_radius * scale, 0.0, QUAD_KIND_SHADOW, blur],
            });
        }

        let (tint, refraction, chromatic, specular, blur_mix, noise, kind) = match material {
            GlassMaterial::LiquidGlass {
                tint,
                refraction,
                chromatic,
                specular,
                blur_mix,
            } => (tint, refraction, chromatic, specular, blur_mix, 0.0, 0.0),
            GlassMaterial::Acrylic {
                tint,
                noise,
                specular,
            } => (tint, 0.0, 0.0, specular, 0.96, noise, 1.0),
            GlassMaterial::Mica { tint } => (tint, 0.0, 0.0, 0.08, 1.0, 0.006, 2.0),
            GlassMaterial::Frosted { tint, blur_mix } => (tint, 0.05, 0.0, 0.25, blur_mix, 0.0, 3.0),
        };

        let ptr = self.pointer_phys.unwrap_or([-1.0, -1.0]);

        self.record_glass(GlassQuad {
            pos_size: [x * scale, y * scale, width * scale, height * scale],
            tint_color: tint.to_array(),
            border_color: border_color.to_array(),
            clip_rect: clip_phys,
            params0: [
                corner_radius * scale,
                refraction,
                chromatic * scale,
                specular,
            ],
            params1: [blur_mix, noise, border_width * scale, kind],
            light_params: [ptr[0], ptr[1], 2.4, opacity],
        });
    }

    /// Push a styled box (optional soft shadow + rounded rectangle + optional border)
    /// from logical coordinates scaled by `scale`.
    pub fn push_box(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        style: &BoxStyle,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }

        let px = x * scale;
        let py = y * scale;
        let pw = width * scale;
        let ph = height * scale;
        let radius = style.corner_radius * scale;

        if style.shadow_blur > 0.0 && style.shadow_color.a > 0.0 {
            let blur = style.shadow_blur * scale;
            let ox = style.shadow_offset[0] * scale;
            let oy = style.shadow_offset[1] * scale;
            self.record_quad(DrawQuad {
                pos_size: [
                    px + ox - blur,
                    py + oy - blur,
                    pw + blur * 2.0,
                    ph + blur * 2.0,
                ],
                uv_rect: [0.0, 0.0, 0.0, 0.0],
                color: style.shadow_color.to_array(),
                border_color: [0.0, 0.0, 0.0, 0.0],
                clip_rect: clip_phys,
                params: [radius, 0.0, QUAD_KIND_SHADOW, blur],
            });
        }

        if style.background.a <= 0.0 && (style.border_width <= 0.0 || style.border_color.a <= 0.0) {
            return;
        }

        self.record_quad(DrawQuad {
            pos_size: [px, py, pw, ph],
            uv_rect: [0.0, 0.0, 0.0, 0.0],
            color: style.background.to_array(),
            border_color: style.border_color.to_array(),
            clip_rect: clip_phys,
            params: [radius, style.border_width * scale, QUAD_KIND_RECT, 0.0],
        });
    }

    /// Push a flat solid rectangle from logical coordinates.
    pub fn push_rect(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: Color,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        self.push_box(x, y, width, height, &BoxStyle::fill(color), clip_phys, scale);
    }

    /// Push a rounded linear-gradient box from logical coordinates.
    #[allow(clippy::too_many_arguments)]
    pub fn push_gradient_box(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        start_color: Color,
        end_color: Color,
        direction: GradientDirection,
        corner_radius: f32,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        self.record_quad(DrawQuad {
            pos_size: [x * scale, y * scale, width * scale, height * scale],
            uv_rect: [0.0, 0.0, 0.0, 0.0],
            color: start_color.to_array(),
            border_color: end_color.to_array(),
            clip_rect: clip_phys,
            params: [
                corner_radius * scale,
                direction.to_param(),
                QUAD_KIND_GRADIENT,
                0.0,
            ],
        });
    }

    /// Push an anti-aliased SDF circle from logical center and radius.
    #[allow(clippy::too_many_arguments)]
    pub fn push_circle(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        color: Color,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        if radius <= 0.0 {
            return;
        }
        let d = radius * 2.0;
        self.push_box(
            cx - radius,
            cy - radius,
            d,
            d,
            &BoxStyle {
                background: color,
                corner_radius: radius,
                ..Default::default()
            },
            clip_phys,
            scale,
        );
    }

    /// Push an anti-aliased vector line segment with rounded endcaps (logical coords).
    #[allow(clippy::too_many_arguments)]
    pub fn push_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        color: Color,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        if thickness <= 0.0 || color.a <= 0.0 {
            return;
        }
        let ax = x0 * scale;
        let ay = y0 * scale;
        let bx = x1 * scale;
        let by = y1 * scale;
        let half_w = (thickness * scale * 0.5).max(0.5);
        let pad = half_w + 1.5;

        let min_x = ax.min(bx) - pad;
        let min_y = ay.min(by) - pad;
        let max_x = ax.max(bx) + pad;
        let max_y = ay.max(by) + pad;

        self.record_quad(DrawQuad {
            pos_size: [
                min_x,
                min_y,
                (max_x - min_x).max(1.0),
                (max_y - min_y).max(1.0),
            ],
            uv_rect: [ax, ay, bx, by],
            color: color.to_array(),
            border_color: [0.0, 0.0, 0.0, 0.0],
            clip_rect: clip_phys,
            params: [half_w, 0.0, QUAD_KIND_LINE, 0.0],
        });
    }

    /// Push a connected polyline of anti-aliased vector segments (logical coords).
    pub fn push_polyline(
        &mut self,
        points: &[(f32, f32)],
        thickness: f32,
        color: Color,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        for pair in points.windows(2) {
            self.push_line(
                pair[0].0,
                pair[0].1,
                pair[1].0,
                pair[1].1,
                thickness,
                color,
                clip_phys,
                scale,
            );
        }
    }

    /// Push a crisp vector checkmark (`✓`) fitted inside `(x, y, width, height)`.
    #[allow(clippy::too_many_arguments)]
    pub fn push_checkmark(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        thickness: f32,
        color: Color,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        let p0 = (x + width * 0.22, y + height * 0.52);
        let p1 = (x + width * 0.43, y + height * 0.72);
        let p2 = (x + width * 0.78, y + height * 0.30);
        self.push_line(p0.0, p0.1, p1.0, p1.1, thickness, color, clip_phys, scale);
        self.push_line(p1.0, p1.1, p2.0, p2.1, thickness, color, clip_phys, scale);
    }

    /// Push a crisp vector chevron pointing right (`expanded == false`) or down (`expanded == true`).
    #[allow(clippy::too_many_arguments)]
    pub fn push_chevron(
        &mut self,
        cx: f32,
        cy: f32,
        size: f32,
        expanded: bool,
        thickness: f32,
        color: Color,
        clip_phys: [f32; 4],
        scale: f32,
    ) {
        let r = size * 0.5;
        if expanded {
            let p0 = (cx - r, cy - r * 0.4);
            let p1 = (cx, cy + r * 0.55);
            let p2 = (cx + r, cy - r * 0.4);
            self.push_line(p0.0, p0.1, p1.0, p1.1, thickness, color, clip_phys, scale);
            self.push_line(p1.0, p1.1, p2.0, p2.1, thickness, color, clip_phys, scale);
        } else {
            let p0 = (cx - r * 0.4, cy - r);
            let p1 = (cx + r * 0.55, cy);
            let p2 = (cx - r * 0.4, cy + r);
            self.push_line(p0.0, p0.1, p1.0, p1.1, thickness, color, clip_phys, scale);
            self.push_line(p1.0, p1.1, p2.0, p2.1, thickness, color, clip_phys, scale);
        }
    }

    /// Push a rasterized glyph quad in physical pixel coordinates.
    #[allow(clippy::too_many_arguments)]
    pub fn push_glyph(
        &mut self,
        x_phys: f32,
        y_phys: f32,
        w_phys: f32,
        h_phys: f32,
        uv_rect: [f32; 4],
        color: Color,
        is_color: bool,
        clip_phys: [f32; 4],
    ) {
        if w_phys <= 0.0 || h_phys <= 0.0 {
            return;
        }
        self.record_quad(DrawQuad {
            pos_size: [x_phys, y_phys, w_phys, h_phys],
            uv_rect,
            color: color.to_array(),
            border_color: [0.0, 0.0, 0.0, 0.0],
            clip_rect: clip_phys,
            params: [
                0.0,
                0.0,
                if is_color {
                    QUAD_KIND_COLOR_GLYPH
                } else {
                    QUAD_KIND_ALPHA_GLYPH
                },
                0.0,
            ],
        });
    }
}

/// Intersect two clip rects `[min_x, min_y, max_x, max_y]`.
pub fn intersect_clip(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}
