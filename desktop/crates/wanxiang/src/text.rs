use std::collections::HashMap;

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight,
    Wrap,
};
use taffy::prelude::{AvailableSpace, Size};

use crate::scene::Scene;
use crate::style::Color;

/// Generational identifier for a managed text buffer inside [`TextSystem`].
///
/// Uses a generation counter so queued text updates targeting an unmounted widget
/// can never corrupt a newly allocated widget reusing the same slot index (ABA safety).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextLayoutId {
    pub(crate) index: usize,
    pub(crate) generation: u32,
}

/// Font weight options for text widgets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontWeight {
    #[default]
    Normal,
    Medium,
    SemiBold,
    Bold,
}

impl FontWeight {
    fn to_cosmic(self) -> Weight {
        match self {
            FontWeight::Normal => Weight::NORMAL,
            FontWeight::Medium => Weight::MEDIUM,
            FontWeight::SemiBold => Weight::SEMIBOLD,
            FontWeight::Bold => Weight::BOLD,
        }
    }
}

/// Font family categories for typography and code/metric readouts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontFamily {
    #[default]
    SansSerif,
    Monospace,
    Serif,
}

impl FontFamily {
    fn to_cosmic(self) -> Family<'static> {
        match self {
            FontFamily::SansSerif => Family::SansSerif,
            FontFamily::Monospace => Family::Monospace,
            FontFamily::Serif => Family::Serif,
        }
    }
}

/// Horizontal text alignment within a text box or canvas region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Configuration for creating a text layout or drawing immediate canvas text.
#[derive(Clone, Debug)]
pub struct TextConfig {
    pub font_size: f32,
    pub line_height_ratio: f32,
    pub weight: FontWeight,
    pub family: FontFamily,
    pub align: TextAlign,
    pub wrap: bool,
    /// Optional maximum number of rendered/measured lines (e.g. `Some(1)` for
    /// single-line truncation or `Some(2)` for two-line clamping).
    pub max_lines: Option<usize>,
    /// When `true`, overflowing text at `max_lines` or width bounds is truncated
    /// with a trailing `"…"` ellipsis glyph.
    pub ellipsis: bool,
}

impl TextConfig {
    fn attrs(&self) -> Attrs<'static> {
        Attrs::new()
            .weight(self.weight.to_cosmic())
            .family(self.family.to_cosmic())
    }
}

impl Default for TextConfig {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            line_height_ratio: 1.35,
            weight: FontWeight::Normal,
            family: FontFamily::SansSerif,
            align: TextAlign::Left,
            wrap: true,
            max_lines: None,
            ellipsis: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct CachedGlyph {
    uv_rect: [f32; 4],
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    is_color: bool,
}

/// CPU-side shelf-packed RGBA8 glyph atlas mirrored to a GPU `wgpu::Texture`.
pub struct GlyphAtlas {
    width: u32,
    height: u32,
    max_size: u32,
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    shelf_height: u32,
    entries: HashMap<CacheKey, Option<CachedGlyph>>,
    version: u64,
    reset_count: u64,
    dirty: bool,
}

impl GlyphAtlas {
    const INITIAL_SIZE: u32 = 2048;
    const MAX_SIZE: u32 = 4096;
    const PADDING: u32 = 1;

    fn new() -> Self {
        Self::with_bounds(Self::INITIAL_SIZE, Self::MAX_SIZE)
    }

    fn with_bounds(initial_size: u32, max_size: u32) -> Self {
        let max_size = max_size.clamp(32, Self::MAX_SIZE);
        let width = initial_size.clamp(32, max_size);
        let height = width;
        Self {
            width,
            height,
            max_size,
            pixels: vec![0u8; (width * height * 4) as usize],
            cursor_x: Self::PADDING,
            cursor_y: Self::PADDING,
            shelf_height: 0,
            entries: HashMap::new(),
            version: 1,
            reset_count: 0,
            dirty: true,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Number of times the atlas hit maximum capacity and cleared all cached entries.
    pub fn reset_count(&self) -> u64 {
        self.reset_count
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w == 0 || h == 0 {
            return None;
        }
        let pw = w + Self::PADDING;
        let ph = h + Self::PADDING;

        if self.cursor_x + pw > self.width {
            self.cursor_x = Self::PADDING;
            self.cursor_y += self.shelf_height + Self::PADDING;
            self.shelf_height = 0;
        }

        if self.cursor_y + ph > self.height {
            if self.width < self.max_size && self.height < self.max_size {
                self.grow();
                return self.allocate(w, h);
            } else {
                // Atlas full at max size: reset cache and repack lazily.
                self.reset();
                if self.cursor_x + pw > self.width || self.cursor_y + ph > self.height {
                    return None;
                }
            }
        }

        let x = self.cursor_x;
        let y = self.cursor_y;
        self.cursor_x += pw;
        self.shelf_height = self.shelf_height.max(h);
        Some((x, y))
    }

    fn grow(&mut self) {
        let new_w = (self.width * 2).min(self.max_size);
        let new_h = (self.height * 2).min(self.max_size);
        let mut new_pixels = vec![0u8; (new_w * new_h * 4) as usize];

        for row in 0..self.height as usize {
            let old_start = row * (self.width as usize) * 4;
            let old_end = old_start + (self.width as usize) * 4;
            let new_start = row * (new_w as usize) * 4;
            new_pixels[new_start..new_start + (self.width as usize) * 4]
                .copy_from_slice(&self.pixels[old_start..old_end]);
        }

        let sx = self.width as f32 / new_w as f32;
        let sy = self.height as f32 / new_h as f32;
        for entry in self.entries.values_mut().flatten() {
            entry.uv_rect[0] *= sx;
            entry.uv_rect[1] *= sy;
            entry.uv_rect[2] *= sx;
            entry.uv_rect[3] *= sy;
        }

        self.width = new_w;
        self.height = new_h;
        self.pixels = new_pixels;
        self.version += 1;
        self.dirty = true;
    }

    fn reset(&mut self) {
        self.pixels.fill(0);
        self.cursor_x = Self::PADDING;
        self.cursor_y = Self::PADDING;
        self.shelf_height = 0;
        self.entries.clear();
        self.version += 1;
        self.reset_count += 1;
        self.dirty = true;
    }

    fn write_mask(&mut self, dst_x: u32, dst_y: u32, w: u32, h: u32, mask: &[u8]) {
        for row in 0..h {
            for col in 0..w {
                let alpha = mask[(row * w + col) as usize];
                let idx = (((dst_y + row) * self.width + (dst_x + col)) * 4) as usize;
                self.pixels[idx] = 255;
                self.pixels[idx + 1] = 255;
                self.pixels[idx + 2] = 255;
                self.pixels[idx + 3] = alpha;
            }
        }
        self.dirty = true;
    }

    fn write_rgba(&mut self, dst_x: u32, dst_y: u32, w: u32, h: u32, rgba: &[u8]) {
        for row in 0..h {
            let src_start = (row * w * 4) as usize;
            let src_end = src_start + (w * 4) as usize;
            let dst_start = (((dst_y + row) * self.width + dst_x) * 4) as usize;
            self.pixels[dst_start..dst_start + (w * 4) as usize]
                .copy_from_slice(&rgba[src_start..src_end]);
        }
        self.dirty = true;
    }
}

struct TextLayout {
    buffer: Buffer,
    text: String,
    config: TextConfig,
    last_max_width: f32,
    cached_max_line_w: f32,
    cached_line_count: usize,
    dirty: bool,
}

impl TextLayout {
    const SHAPE_HEIGHT: f32 = 1.0e6;

    fn needs_reshape(&self, effective_w: f32) -> bool {
        if self.dirty || self.last_max_width < 0.0 {
            return true;
        }
        if !self.config.wrap {
            return false;
        }
        if (self.last_max_width - effective_w).abs() <= 0.25 {
            return false;
        }
        // Narrowing wrap width when no shaped line even reached `effective_w` cannot change wrapping.
        if self.last_max_width > effective_w && self.cached_max_line_w <= effective_w + 0.25 {
            return false;
        }
        // Widening wrap width when text already fits on a single unwrapped line cannot change wrapping.
        if self.last_max_width < effective_w && self.cached_line_count <= 1 {
            return false;
        }
        true
    }

    fn reshape(&mut self, font_system: &mut FontSystem, effective_w: f32) {
        self.buffer
            .set_size(font_system, effective_w, Self::SHAPE_HEIGHT);
        self.buffer.shape_until_scroll(font_system, false);
        let mut max_w = 0.0f32;
        let mut lines = 0usize;
        for run in self.buffer.layout_runs() {
            max_w = max_w.max(run.line_w);
            lines += 1;
        }
        self.last_max_width = effective_w;
        self.cached_max_line_w = max_w;
        self.cached_line_count = lines;
        self.dirty = false;
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct EllipsisKey {
    font_size_q: u32,
    line_height_q: u32,
    weight: FontWeight,
    family: FontFamily,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ImmediateTextKey {
    text: String,
    font_size_q: u32,
    line_height_q: u32,
    weight: FontWeight,
    family: FontFamily,
    wrap: bool,
    max_width_q: u32,
    max_lines: Option<usize>,
}

struct ImmediateTextEntry {
    buffer: Buffer,
    measured_w: f32,
    measured_h: f32,
    last_used: u64,
}

struct TextLayoutSlot {
    generation: u32,
    layout: Option<TextLayout>,
}

pub struct TextSystem {
    font_system: FontSystem,
    cache: SwashCache,
    atlas: GlyphAtlas,
    layouts: Vec<TextLayoutSlot>,
    free_layouts: Vec<usize>,
    immediate_cache: HashMap<ImmediateTextKey, ImmediateTextEntry>,
    immediate_clock: u64,
    ellipsis_cache: HashMap<EllipsisKey, Buffer>,
}

impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl TextSystem {
    const IMMEDIATE_CACHE_LIMIT: usize = 512;

    pub fn new() -> Self {
        Self::with_atlas(GlyphAtlas::new())
    }

    fn with_atlas(atlas: GlyphAtlas) -> Self {
        Self {
            font_system: FontSystem::new(),
            cache: SwashCache::new(),
            atlas,
            layouts: Vec::new(),
            free_layouts: Vec::new(),
            immediate_cache: HashMap::new(),
            immediate_clock: 0,
            ellipsis_cache: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_atlas_bounds(initial_size: u32, max_size: u32) -> Self {
        Self::with_atlas(GlyphAtlas::with_bounds(initial_size, max_size))
    }

    pub fn immediate_cache_len(&self) -> usize {
        self.immediate_cache.len()
    }

    pub fn atlas(&self) -> &GlyphAtlas {
        &self.atlas
    }

    pub fn atlas_mut(&mut self) -> &mut GlyphAtlas {
        &mut self.atlas
    }

    pub fn live_layout_count(&self) -> usize {
        self.layouts.iter().filter(|s| s.layout.is_some()).count()
    }

    fn layout_ref(&self, id: TextLayoutId) -> Option<&TextLayout> {
        let slot = self.layouts.get(id.index)?;
        if slot.generation == id.generation {
            slot.layout.as_ref()
        } else {
            None
        }
    }

    pub fn text_content(&self, id: TextLayoutId) -> Option<&str> {
        self.layout_ref(id).map(|l| l.text.as_str())
    }

    pub fn create_layout(&mut self, text: &str, font_size: f32) -> TextLayoutId {
        self.create_layout_with_config(
            text,
            TextConfig {
                font_size,
                ..Default::default()
            },
        )
    }

    pub fn create_layout_with_config(&mut self, text: &str, config: TextConfig) -> TextLayoutId {
        let metrics = Metrics::new(
            config.font_size.max(1.0),
            (config.font_size.max(1.0) * config.line_height_ratio).ceil(),
        );
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_wrap(
            &mut self.font_system,
            if config.wrap {
                Wrap::WordOrGlyph
            } else {
                Wrap::None
            },
        );
        let attrs = config.attrs();
        buffer.set_text(&mut self.font_system, text, attrs, Shaping::Advanced);

        let layout = TextLayout {
            buffer,
            text: text.to_string(),
            config,
            last_max_width: -1.0,
            cached_max_line_w: 0.0,
            cached_line_count: 0,
            dirty: true,
        };

        if let Some(idx) = self.free_layouts.pop() {
            let slot = &mut self.layouts[idx];
            slot.layout = Some(layout);
            TextLayoutId {
                index: idx,
                generation: slot.generation,
            }
        } else {
            let idx = self.layouts.len();
            self.layouts.push(TextLayoutSlot {
                generation: 0,
                layout: Some(layout),
            });
            TextLayoutId {
                index: idx,
                generation: 0,
            }
        }
    }

    /// Release a text layout slot when its owning widget is unmounted.
    pub fn remove_layout(&mut self, id: TextLayoutId) {
        if let Some(slot) = self.layouts.get_mut(id.index) {
            if slot.generation == id.generation && slot.layout.take().is_some() {
                slot.generation = slot.generation.wrapping_add(1);
                self.free_layouts.push(id.index);
            }
        }
    }

    pub fn update_text(&mut self, id: TextLayoutId, text: &str) {
        if let Some(slot) = self.layouts.get_mut(id.index) {
            if slot.generation != id.generation {
                return;
            }
            if let Some(layout) = slot.layout.as_mut() {
                if layout.text == text {
                    return;
                }
                layout.text.clear();
                layout.text.push_str(text);
                let attrs = layout.config.attrs();
                layout
                    .buffer
                    .set_text(&mut self.font_system, text, attrs, Shaping::Advanced);
                layout.dirty = true;
            }
        }
    }

    pub fn update_font_size(&mut self, id: TextLayoutId, font_size: f32) {
        if let Some(slot) = self.layouts.get_mut(id.index) {
            if slot.generation != id.generation {
                return;
            }
            if let Some(layout) = slot.layout.as_mut() {
                let fs = font_size.max(1.0);
                if (layout.config.font_size - fs).abs() < 0.01 {
                    return;
                }
                layout.config.font_size = fs;
                let metrics = Metrics::new(fs, (fs * layout.config.line_height_ratio).ceil());
                layout.buffer.set_metrics(&mut self.font_system, metrics);
                layout.dirty = true;
            }
        }
    }

    pub fn update_weight(&mut self, id: TextLayoutId, weight: FontWeight) {
        if let Some(slot) = self.layouts.get_mut(id.index) {
            if slot.generation != id.generation {
                return;
            }
            if let Some(layout) = slot.layout.as_mut() {
                if layout.config.weight == weight {
                    return;
                }
                layout.config.weight = weight;
                let attrs = layout.config.attrs();
                layout.buffer.set_text(
                    &mut self.font_system,
                    &layout.text,
                    attrs,
                    Shaping::Advanced,
                );
                layout.dirty = true;
            }
        }
    }

    pub fn update_wrap(&mut self, id: TextLayoutId, wrap: bool) {
        if let Some(slot) = self.layouts.get_mut(id.index) {
            if slot.generation != id.generation {
                return;
            }
            if let Some(layout) = slot.layout.as_mut() {
                if layout.config.wrap == wrap {
                    return;
                }
                layout.config.wrap = wrap;
                layout.buffer.set_wrap(
                    &mut self.font_system,
                    if wrap { Wrap::WordOrGlyph } else { Wrap::None },
                );
                layout.dirty = true;
            }
        }
    }

    /// Measure the intrinsic size of a text node for `TaffyTree::compute_layout_with_measure`.
    pub fn measure(
        &mut self,
        id: TextLayoutId,
        known_dimensions: Size<Option<f32>>,
        available_space: Size<AvailableSpace>,
    ) -> Size<f32> {
        let Some(slot) = self.layouts.get_mut(id.index) else {
            return Size::ZERO;
        };
        if slot.generation != id.generation {
            return Size::ZERO;
        }
        let Some(layout) = slot.layout.as_mut() else {
            return Size::ZERO;
        };

        let max_width = known_dimensions.width.unwrap_or(match available_space.width {
            AvailableSpace::Definite(w) => w.max(0.0),
            AvailableSpace::MinContent => 0.0,
            AvailableSpace::MaxContent => 1.0e6,
        });

        let effective_w = if layout.config.wrap {
            max_width.max(1.0)
        } else {
            1.0e6
        };

        if layout.needs_reshape(effective_w) {
            layout.reshape(&mut self.font_system, effective_w);
        }

        let max_lines = layout.config.max_lines.map(|m| m.max(1));
        let (mut measured_w, line_count) = match max_lines {
            Some(limit) if layout.cached_line_count > limit => {
                let mut w = 0.0f32;
                let mut c = 0usize;
                for run in layout.buffer.layout_runs() {
                    if c >= limit {
                        break;
                    }
                    w = w.max(run.line_w);
                    c += 1;
                }
                (w, c)
            }
            _ => (layout.cached_max_line_w, layout.cached_line_count),
        };

        if layout.config.ellipsis {
            match available_space.width {
                AvailableSpace::Definite(avail_w) => {
                    measured_w = measured_w.min(avail_w.max(0.0));
                }
                AvailableSpace::MinContent => {
                    measured_w = 0.0;
                }
                AvailableSpace::MaxContent => {}
            }
        }

        let line_height = layout.buffer.metrics().line_height;
        let measured_h = (line_count.max(1) as f32) * line_height;

        Size {
            width: known_dimensions.width.unwrap_or(measured_w.ceil()),
            height: known_dimensions.height.unwrap_or(measured_h.ceil()),
        }
    }

    /// Ensure the buffer is shaped at the final allocated logical bounds.
    pub fn prepare_for_draw(&mut self, id: TextLayoutId, width: f32, _height: f32) {
        let Some(slot) = self.layouts.get_mut(id.index) else {
            return;
        };
        if slot.generation != id.generation {
            return;
        }
        if let Some(layout) = slot.layout.as_mut() {
            let effective_w = if layout.config.wrap {
                width.max(1.0)
            } else {
                1.0e6
            };
            if layout.needs_reshape(effective_w) {
                layout.reshape(&mut self.font_system, effective_w);
            }
        }
    }

    /// Compute the logical X offset of a caret positioned at `byte_index` on line 0.
    pub fn caret_x_for_byte_index(&mut self, id: TextLayoutId, byte_index: usize) -> f32 {
        let Some(slot) = self.layouts.get_mut(id.index) else {
            return 0.0;
        };
        if slot.generation != id.generation {
            return 0.0;
        }
        let Some(layout) = slot.layout.as_mut() else {
            return 0.0;
        };
        if layout.dirty || layout.last_max_width < 0.0 {
            layout.reshape(&mut self.font_system, 1.0e6);
        }
        if byte_index == 0 {
            return 0.0;
        }
        let Some(run) = layout.buffer.layout_runs().next() else {
            return 0.0;
        };
        for glyph in run.glyphs.iter() {
            if byte_index <= glyph.start {
                return glyph.x;
            }
            if byte_index < glyph.end {
                let span = (glyph.end - glyph.start).max(1) as f32;
                let frac = (byte_index - glyph.start) as f32 / span;
                return glyph.x + glyph.w * frac;
            }
        }
        run.line_w
    }

    /// Find the nearest UTF-8 byte index on line 0 for a logical X coordinate.
    pub fn byte_index_for_x(&mut self, id: TextLayoutId, x_logical: f32) -> usize {
        let Some(slot) = self.layouts.get_mut(id.index) else {
            return 0;
        };
        if slot.generation != id.generation {
            return 0;
        }
        let Some(layout) = slot.layout.as_mut() else {
            return 0;
        };
        if layout.dirty || layout.last_max_width < 0.0 {
            layout.reshape(&mut self.font_system, 1.0e6);
        }
        if x_logical <= 0.0 {
            return 0;
        }
        let Some(run) = layout.buffer.layout_runs().next() else {
            return 0;
        };
        let mut idx = run.text.len();
        for glyph in run.glyphs.iter() {
            if x_logical < glyph.x + glyph.w * 0.5 {
                idx = glyph.start;
                break;
            }
        }
        // Snap to a valid UTF-8 character boundary.
        let mut clamped = idx.min(layout.text.len());
        while clamped > 0 && !layout.text.is_char_boundary(clamped) {
            clamped -= 1;
        }
        clamped
    }

    /// Emit textured glyph quads into `scene` using the cached GPU glyph atlas.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_glyph_quads(
        &mut self,
        id: TextLayoutId,
        origin_x_logical: f32,
        origin_y_logical: f32,
        width_logical: f32,
        height_logical: f32,
        color: Color,
        clip_phys: [f32; 4],
        scale: f32,
        scene: &mut Scene,
    ) {
        self.prepare_for_draw(id, width_logical, height_logical);

        // Collect physical glyph draw descriptors first to avoid overlapping borrows.
        struct GlyphJob {
            x_phys: i32,
            y_phys: i32,
            cache_key: CacheKey,
            color: Color,
        }

        let mut jobs = Vec::new();
        let ox = origin_x_logical * scale;
        let oy = origin_y_logical * scale;
        let mut ellipsis_request: Option<(f32, f32, f32, f32, FontWeight, FontFamily)> = None;
        let mut effective_clip = clip_phys;

        if let Some(layout) = self.layout_ref(id) {
            let max_lines = layout.config.max_lines.map(|m| m.max(1));
            let ellipsis = layout.config.ellipsis;
            let align = layout.config.align;
            let total_runs = layout.buffer.layout_runs().count();
            let limit = max_lines.unwrap_or(usize::MAX);
            let has_overflow_lines = total_runs > limit;

            if ellipsis || max_lines.is_some() {
                effective_clip = crate::scene::intersect_clip(
                    clip_phys,
                    [
                        origin_x_logical * scale,
                        origin_y_logical * scale,
                        (origin_x_logical + width_logical + 2.0) * scale,
                        (origin_y_logical + height_logical + 2.0) * scale,
                    ],
                );
            }

            for (run_idx, run) in layout.buffer.layout_runs().enumerate() {
                if run_idx >= limit {
                    break;
                }
                let is_last_allowed = run_idx + 1 == limit;
                let line_overflows_width = run.line_w > width_logical + 0.5;
                let truncate_this_line =
                    ellipsis && ((has_overflow_lines && is_last_allowed) || line_overflows_width);

                let align_offset_logical = if width_logical.is_finite() && width_logical < 1.0e5 {
                    match align {
                        TextAlign::Left => 0.0,
                        TextAlign::Center => ((width_logical - run.line_w) * 0.5).max(0.0),
                        TextAlign::Right => (width_logical - run.line_w).max(0.0),
                    }
                } else {
                    0.0
                };
                let run_ox = ox + align_offset_logical * scale;
                let line_y_phys = (run.line_y * scale).round() as i32;
                if truncate_this_line {
                    let ellipsis_reserve = layout.config.font_size * 0.85;
                    let max_glyph_x = (width_logical - ellipsis_reserve).max(0.0);
                    let mut end_x = 0.0f32;
                    for glyph in run.glyphs.iter() {
                        if glyph.x + glyph.w > max_glyph_x + 0.5 && end_x > 0.0 {
                            break;
                        }
                        if glyph.x + glyph.w > max_glyph_x + 0.5 && max_glyph_x <= 0.0 {
                            break;
                        }
                        let phys = glyph.physical((ox, oy), scale);
                        let glyph_color = match glyph.color_opt {
                            Some(c) => Color::from_rgba8(c.r(), c.g(), c.b(), c.a()),
                            None => color,
                        };
                        jobs.push(GlyphJob {
                            x_phys: phys.x,
                            y_phys: phys.y + line_y_phys,
                            cache_key: phys.cache_key,
                            color: glyph_color,
                        });
                        end_x = (glyph.x + glyph.w).max(end_x);
                    }
                    ellipsis_request = Some((
                        origin_x_logical + end_x,
                        origin_y_logical + run.line_y,
                        layout.config.font_size,
                        layout.config.line_height_ratio,
                        layout.config.weight,
                        layout.config.family,
                    ));
                } else {
                    for glyph in run.glyphs.iter() {
                        let phys = glyph.physical((run_ox, oy), scale);
                        let glyph_color = match glyph.color_opt {
                            Some(c) => Color::from_rgba8(c.r(), c.g(), c.b(), c.a()),
                            None => color,
                        };
                        jobs.push(GlyphJob {
                            x_phys: phys.x,
                            y_phys: phys.y + line_y_phys,
                            cache_key: phys.cache_key,
                            color: glyph_color,
                        });
                    }
                }
            }
        }

        if let Some((ex_logical, baseline_y_logical, font_size, lh_ratio, weight, family)) =
            ellipsis_request
        {
            let fs = font_size.max(1.0);
            let ekey = EllipsisKey {
                font_size_q: (fs * 16.0).round() as u32,
                line_height_q: (lh_ratio * 100.0).round() as u32,
                weight,
                family,
            };
            let font_system = &mut self.font_system;
            let ebuf = self.ellipsis_cache.entry(ekey).or_insert_with(|| {
                let metrics = Metrics::new(fs, (fs * lh_ratio).ceil());
                let mut buf = Buffer::new(font_system, metrics);
                buf.set_wrap(font_system, Wrap::None);
                buf.set_text(
                    font_system,
                    "…",
                    Attrs::new()
                        .weight(weight.to_cosmic())
                        .family(family.to_cosmic()),
                    Shaping::Advanced,
                );
                buf.set_size(font_system, 100.0, 100.0);
                buf.shape_until_scroll(font_system, false);
                buf
            });
            if let Some(run) = ebuf.layout_runs().next() {
                let target_baseline_phys = (baseline_y_logical * scale).round() as i32;
                let ex_phys = ex_logical * scale;
                for glyph in run.glyphs.iter() {
                    let phys = glyph.physical((ex_phys, 0.0), scale);
                    jobs.push(GlyphJob {
                        x_phys: phys.x,
                        y_phys: target_baseline_phys,
                        cache_key: phys.cache_key,
                        color,
                    });
                }
            }
        }

        for job in jobs {
            if let Some(entry) = self.ensure_glyph_cached_for_scene(job.cache_key, scene) {
                let gx = (job.x_phys + entry.left) as f32;
                let gy = (job.y_phys - entry.top) as f32;
                scene.push_glyph(
                    gx,
                    gy,
                    entry.width as f32,
                    entry.height as f32,
                    entry.uv_rect,
                    job.color,
                    entry.is_color,
                    effective_clip,
                );
            }
        }
    }

    fn immediate_key(text: &str, config: &TextConfig, max_width: Option<f32>) -> ImmediateTextKey {
        let effective_w = if config.wrap {
            max_width.unwrap_or(1.0e5).clamp(1.0, 1.0e5)
        } else {
            1.0e5
        };
        ImmediateTextKey {
            text: text.to_string(),
            font_size_q: (config.font_size.max(1.0) * 10.0).round() as u32,
            line_height_q: (config.line_height_ratio.max(1.0) * 100.0).round() as u32,
            weight: config.weight,
            family: config.family,
            wrap: config.wrap,
            max_width_q: effective_w.round() as u32,
            max_lines: config.max_lines.map(|m| m.max(1)),
        }
    }

    fn ensure_immediate_entry(
        &mut self,
        text: &str,
        config: &TextConfig,
        max_width: Option<f32>,
    ) -> ImmediateTextKey {
        let key = Self::immediate_key(text, config, max_width);
        self.immediate_clock = self.immediate_clock.wrapping_add(1);
        let clock = self.immediate_clock;

        if let Some(entry) = self.immediate_cache.get_mut(&key) {
            entry.last_used = clock;
            return key;
        }

        if self.immediate_cache.len() >= Self::IMMEDIATE_CACHE_LIMIT {
            let mut ages: Vec<u64> = self
                .immediate_cache
                .values()
                .map(|e| e.last_used)
                .collect();
            ages.sort_unstable();
            let cutoff = ages[ages.len() / 2];
            self.immediate_cache.retain(|_, e| e.last_used > cutoff);
        }

        let fs = config.font_size.max(1.0);
        let metrics = Metrics::new(fs, (fs * config.line_height_ratio).ceil());
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_wrap(
            &mut self.font_system,
            if config.wrap {
                Wrap::WordOrGlyph
            } else {
                Wrap::None
            },
        );
        buffer.set_text(&mut self.font_system, text, config.attrs(), Shaping::Advanced);
        let effective_w = key.max_width_q as f32;
        buffer.set_size(&mut self.font_system, effective_w, 1.0e5);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let limit = key.max_lines.unwrap_or(usize::MAX);
        let mut measured_w: f32 = 0.0;
        let mut line_count: usize = 0;
        for run in buffer.layout_runs() {
            if line_count >= limit {
                break;
            }
            measured_w = measured_w.max(run.line_w);
            line_count += 1;
        }
        let measured_h = (line_count.max(1) as f32) * buffer.metrics().line_height;

        self.immediate_cache.insert(
            key.clone(),
            ImmediateTextEntry {
                buffer,
                measured_w: measured_w.ceil(),
                measured_h: measured_h.ceil(),
                last_used: clock,
            },
        );
        key
    }

    /// Measure arbitrary immediate text (e.g. chart axis ticks, heatmap labels,
    /// or canvas tooltips) using the bounded LRU shaping cache without allocating
    /// permanent `TextLayoutId` handles.
    pub fn measure_immediate(
        &mut self,
        text: &str,
        config: &TextConfig,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        if text.is_empty() {
            let lh = (config.font_size.max(1.0) * config.line_height_ratio).ceil();
            return (0.0, lh);
        }
        let key = self.ensure_immediate_entry(text, config, max_width);
        let entry = &self.immediate_cache[&key];
        (entry.measured_w, entry.measured_h)
    }

    /// Draw immediate text into `scene` using the bounded LRU shaping cache.
    ///
    /// Supports `FontFamily`, `FontWeight`, `TextAlign`, wrapping, `max_lines`,
    /// and `"…"` ellipsis truncation with zero per-frame layout leaks.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_immediate(
        &mut self,
        text: &str,
        origin_x_logical: f32,
        origin_y_logical: f32,
        max_width_logical: f32,
        config: &TextConfig,
        color: Color,
        clip_phys: [f32; 4],
        scale: f32,
        scene: &mut Scene,
    ) {
        if text.is_empty() || color.a <= 0.0 {
            return;
        }
        let opt_w = if max_width_logical.is_finite() && max_width_logical > 0.0 {
            Some(max_width_logical)
        } else {
            None
        };
        let key = self.ensure_immediate_entry(text, config, opt_w);

        struct GlyphJob {
            x_phys: i32,
            y_phys: i32,
            cache_key: CacheKey,
            color: Color,
        }

        let mut jobs = Vec::new();
        let ox = origin_x_logical * scale;
        let oy = origin_y_logical * scale;
        let mut ellipsis_request: Option<(f32, f32)> = None;
        let width_logical = opt_w.unwrap_or(f32::INFINITY);
        let mut effective_clip = clip_phys;

        if let Some(entry) = self.immediate_cache.get(&key) {
            let limit = config.max_lines.map(|m| m.max(1)).unwrap_or(usize::MAX);
            let total_runs = entry.buffer.layout_runs().count();
            let has_overflow_lines = total_runs > limit;

            if (config.ellipsis || config.max_lines.is_some()) && width_logical.is_finite() {
                effective_clip = crate::scene::intersect_clip(
                    clip_phys,
                    [
                        origin_x_logical * scale,
                        origin_y_logical * scale,
                        (origin_x_logical + width_logical + 2.0) * scale,
                        (origin_y_logical + entry.measured_h + 2.0) * scale,
                    ],
                );
            }

            for (run_idx, run) in entry.buffer.layout_runs().enumerate() {
                if run_idx >= limit {
                    break;
                }
                let is_last_allowed = run_idx + 1 == limit;
                let line_overflows_width =
                    width_logical.is_finite() && run.line_w > width_logical + 0.5;
                let truncate_this_line = config.ellipsis
                    && ((has_overflow_lines && is_last_allowed) || line_overflows_width);

                let align_offset_logical = if width_logical.is_finite() && width_logical < 1.0e5 {
                    match config.align {
                        TextAlign::Left => 0.0,
                        TextAlign::Center => ((width_logical - run.line_w) * 0.5).max(0.0),
                        TextAlign::Right => (width_logical - run.line_w).max(0.0),
                    }
                } else {
                    0.0
                };
                let run_ox = ox + align_offset_logical * scale;
                let line_y_phys = (run.line_y * scale).round() as i32;

                if truncate_this_line {
                    let ellipsis_reserve = config.font_size * 0.85;
                    let max_glyph_x = (width_logical - ellipsis_reserve).max(0.0);
                    let mut end_x = 0.0f32;
                    for glyph in run.glyphs.iter() {
                        if glyph.x + glyph.w > max_glyph_x + 0.5 && end_x > 0.0 {
                            break;
                        }
                        if glyph.x + glyph.w > max_glyph_x + 0.5 && max_glyph_x <= 0.0 {
                            break;
                        }
                        let phys = glyph.physical((ox, oy), scale);
                        jobs.push(GlyphJob {
                            x_phys: phys.x,
                            y_phys: phys.y + line_y_phys,
                            cache_key: phys.cache_key,
                            color,
                        });
                        end_x = (glyph.x + glyph.w).max(end_x);
                    }
                    ellipsis_request = Some((origin_x_logical + end_x, origin_y_logical + run.line_y));
                } else {
                    for glyph in run.glyphs.iter() {
                        let phys = glyph.physical((run_ox, oy), scale);
                        jobs.push(GlyphJob {
                            x_phys: phys.x,
                            y_phys: phys.y + line_y_phys,
                            cache_key: phys.cache_key,
                            color,
                        });
                    }
                }
            }
        }

        if let Some((ex_logical, baseline_y_logical)) = ellipsis_request {
            let fs = config.font_size.max(1.0);
            let metrics = Metrics::new(fs, (fs * config.line_height_ratio).ceil());
            let mut ebuf = Buffer::new(&mut self.font_system, metrics);
            ebuf.set_wrap(&mut self.font_system, Wrap::None);
            ebuf.set_text(&mut self.font_system, "…", config.attrs(), Shaping::Advanced);
            ebuf.set_size(&mut self.font_system, 100.0, 100.0);
            ebuf.shape_until_scroll(&mut self.font_system, false);
            if let Some(run) = ebuf.layout_runs().next() {
                let target_baseline_phys = (baseline_y_logical * scale).round() as i32;
                let ex_phys = ex_logical * scale;
                for glyph in run.glyphs.iter() {
                    let phys = glyph.physical((ex_phys, 0.0), scale);
                    jobs.push(GlyphJob {
                        x_phys: phys.x,
                        y_phys: target_baseline_phys,
                        cache_key: phys.cache_key,
                        color,
                    });
                }
            }
        }

        for job in jobs {
            if let Some(entry) = self.ensure_glyph_cached_for_scene(job.cache_key, scene) {
                let gx = (job.x_phys + entry.left) as f32;
                let gy = (job.y_phys - entry.top) as f32;
                scene.push_glyph(
                    gx,
                    gy,
                    entry.width as f32,
                    entry.height as f32,
                    entry.uv_rect,
                    job.color,
                    entry.is_color,
                    effective_clip,
                );
            }
        }
    }

    fn ensure_glyph_cached_for_scene(
        &mut self,
        key: CacheKey,
        scene: &mut Scene,
    ) -> Option<CachedGlyph> {
        let old_w = self.atlas.width;
        let old_h = self.atlas.height;
        let old_resets = self.atlas.reset_count;
        let result = self.ensure_glyph_cached(key);
        if self.atlas.reset_count == old_resets
            && (self.atlas.width != old_w || self.atlas.height != old_h)
        {
            scene.rescale_glyph_uvs(
                old_w as f32 / self.atlas.width as f32,
                old_h as f32 / self.atlas.height as f32,
            );
        }
        result
    }

    fn ensure_glyph_cached(&mut self, key: CacheKey) -> Option<CachedGlyph> {
        if let Some(&cached) = self.atlas.entries.get(&key) {
            return cached;
        }

        let image = self.cache.get_image_uncached(&mut self.font_system, key);
        let Some(image) = image else {
            self.atlas.entries.insert(key, None);
            return None;
        };

        let w = image.placement.width;
        let h = image.placement.height;
        if w == 0 || h == 0 {
            self.atlas.entries.insert(key, None);
            return None;
        }

        let Some((dst_x, dst_y)) = self.atlas.allocate(w, h) else {
            return None;
        };

        let is_color = match image.content {
            SwashContent::Mask => {
                self.atlas.write_mask(dst_x, dst_y, w, h, &image.data);
                false
            }
            SwashContent::Color => {
                self.atlas.write_rgba(dst_x, dst_y, w, h, &image.data);
                true
            }
            SwashContent::SubpixelMask => {
                // Convert RGB subpixel coverage to grayscale alpha mask.
                let mut mask = Vec::with_capacity((w * h) as usize);
                for px in image.data.chunks_exact(4) {
                    let avg = ((px[0] as u16 + px[1] as u16 + px[2] as u16) / 3) as u8;
                    mask.push(avg);
                }
                self.atlas.write_mask(dst_x, dst_y, w, h, &mask);
                false
            }
        };

        let aw = self.atlas.width as f32;
        let ah = self.atlas.height as f32;
        let entry = CachedGlyph {
            uv_rect: [
                dst_x as f32 / aw,
                dst_y as f32 / ah,
                (dst_x + w) as f32 / aw,
                (dst_y + h) as f32 / ah,
            ],
            left: image.placement.left,
            top: image.placement.top,
            width: w,
            height: h,
            is_color,
        };

        self.atlas.entries.insert(key, Some(entry));
        Some(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_measurement_scales_with_content_and_wraps() {
        let mut ts = TextSystem::new();
        let short = ts.create_layout("Hi", 16.0);
        let long = ts.create_layout("Hello wonderful world of wanxiang GUI framework", 16.0);

        let short_size = ts.measure(
            short,
            Size::NONE,
            Size {
                width: AvailableSpace::MaxContent,
                height: AvailableSpace::MaxContent,
            },
        );
        let long_unbounded = ts.measure(
            long,
            Size::NONE,
            Size {
                width: AvailableSpace::MaxContent,
                height: AvailableSpace::MaxContent,
            },
        );
        let long_wrapped = ts.measure(
            long,
            Size::NONE,
            Size {
                width: AvailableSpace::Definite(120.0),
                height: AvailableSpace::MaxContent,
            },
        );

        assert!(short_size.width > 0.0);
        assert!(short_size.height > 0.0);
        assert!(long_unbounded.width > short_size.width);
        assert!(long_wrapped.height > long_unbounded.height);
    }

    #[test]
    fn text_layout_removal_recycles_slots_with_generation_safety() {
        let mut ts = TextSystem::new();
        let a = ts.create_layout("Alpha", 14.0);
        let b = ts.create_layout("Beta", 14.0);
        assert_eq!(ts.live_layout_count(), 2);
        ts.remove_layout(a);
        assert_eq!(ts.live_layout_count(), 1);
        let c = ts.create_layout("Gamma", 14.0);
        assert_eq!(c.index, a.index);
        assert_ne!(c.generation, a.generation);
        // Stale update using disposed handle `a` must NEVER corrupt recycled slot `c`!
        ts.update_text(a, "STALE_CORRUPTION");
        assert_eq!(ts.text_content(c), Some("Gamma"));
        assert_eq!(ts.live_layout_count(), 2);
        ts.remove_layout(b);
        ts.remove_layout(c);
        assert_eq!(ts.live_layout_count(), 0);
    }

    #[test]
    fn glyph_atlas_caches_and_emits_quads() {
        let mut ts = TextSystem::new();
        let id = ts.create_layout("Hello", 16.0);
        let mut scene = Scene::default();
        ts.emit_glyph_quads(
            id,
            10.0,
            10.0,
            200.0,
            40.0,
            Color::WHITE,
            crate::scene::NO_CLIP,
            2.0,
            &mut scene,
        );
        // Should emit ~1 quad per visible glyph (5 quads), NOT thousands of 1x1 pixel rects!
        assert!(scene.quads.len() >= 1 && scene.quads.len() <= 10);
        assert!(ts.atlas().is_dirty());
    }

    #[test]
    fn mid_frame_atlas_grow_rescales_existing_glyph_quads_and_preserves_lines() {
        let mut ts = TextSystem::with_atlas_bounds(64, 512);
        let first_id = ts.create_layout("ABC", 18.0);
        let many_id = ts.create_layout(
            "DEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
            18.0,
        );

        let mut scene = Scene::default();
        // Vector lines repurpose `uv_rect` for endpoints `[ax, ay, bx, by]` — must stay untouched.
        scene.push_line(10.0, 20.0, 110.0, 80.0, 2.0, Color::WHITE, crate::scene::NO_CLIP, 1.0);
        let expected_line_uv = scene.quads[0].uv_rect;

        // Emitted while atlas is still 64x64.
        ts.emit_glyph_quads(
            first_id,
            0.0,
            0.0,
            200.0,
            40.0,
            Color::WHITE,
            crate::scene::NO_CLIP,
            1.5,
            &mut scene,
        );
        assert_eq!(ts.atlas().width(), 64);

        // Forces one or more mid-frame `GlyphAtlas::grow()` calls (64 -> 128 -> 256).
        ts.emit_glyph_quads(
            many_id,
            0.0,
            40.0,
            800.0,
            200.0,
            Color::WHITE,
            crate::scene::NO_CLIP,
            1.5,
            &mut scene,
        );
        ts.draw_immediate(
            "!@#$%^&*()_+-=[]{}|;:',.<>/?",
            0.0,
            260.0,
            800.0,
            &TextConfig {
                font_size: 18.0,
                ..Default::default()
            },
            Color::WHITE,
            crate::scene::NO_CLIP,
            1.5,
            &mut scene,
        );

        assert!(
            ts.atlas().width() >= 128,
            "expected mid-frame atlas growth, stayed at {}",
            ts.atlas().width()
        );
        assert_eq!(ts.atlas().reset_count(), 0);
        assert_eq!(
            scene.quads[0].uv_rect, expected_line_uv,
            "vector line endpoints in uv_rect must not be rescaled"
        );

        // Re-emit identical text against the now-settled atlas: every quad UV must match exactly.
        let mut reference = Scene::default();
        reference.push_line(
            10.0,
            20.0,
            110.0,
            80.0,
            2.0,
            Color::WHITE,
            crate::scene::NO_CLIP,
            1.0,
        );
        ts.emit_glyph_quads(
            first_id,
            0.0,
            0.0,
            200.0,
            40.0,
            Color::WHITE,
            crate::scene::NO_CLIP,
            1.5,
            &mut reference,
        );
        ts.emit_glyph_quads(
            many_id,
            0.0,
            40.0,
            800.0,
            200.0,
            Color::WHITE,
            crate::scene::NO_CLIP,
            1.5,
            &mut reference,
        );
        ts.draw_immediate(
            "!@#$%^&*()_+-=[]{}|;:',.<>/?",
            0.0,
            260.0,
            800.0,
            &TextConfig {
                font_size: 18.0,
                ..Default::default()
            },
            Color::WHITE,
            crate::scene::NO_CLIP,
            1.5,
            &mut reference,
        );

        assert_eq!(scene.quads.len(), reference.quads.len());
        for (idx, (actual, expected)) in scene
            .quads
            .iter()
            .zip(reference.quads.iter())
            .enumerate()
        {
            for c in 0..4 {
                assert!(
                    (actual.uv_rect[c] - expected.uv_rect[c]).abs() < 1e-6,
                    "quad {idx} uv_rect[{c}] mismatch after mid-frame grow: actual={:?} expected={:?}",
                    actual.uv_rect,
                    expected.uv_rect
                );
            }
        }
    }
}
