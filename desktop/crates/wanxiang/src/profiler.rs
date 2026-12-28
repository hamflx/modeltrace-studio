use crate::layout::LayoutRect;
use crate::scene::{Scene, NO_CLIP};
use crate::style::{BoxStyle, Color};
use crate::text::{FontWeight, TextConfig, TextLayoutId, TextSystem};
use crate::widget::WidgetId;

/// Per-frame performance & resource telemetry collected by the runtime.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameMetrics {
    pub frame_count: u64,
    pub layout_passes: u64,
    pub skipped_layout: bool,
    pub update_ms: f32,
    pub layout_ms: f32,
    pub scene_ms: f32,
    pub gpu_ms: f32,
    pub total_ms: f32,
    pub quad_count: usize,
    pub widget_count: usize,
    pub text_layout_count: usize,
    pub signal_count: usize,
    pub effect_count: usize,
    pub scope_count: usize,
    pub active_animations: usize,
    pub atlas_size: (u32, u32),
}

/// Built-in developer Debug HUD & hovered-widget layout inspector (toggle with `F12`).
pub struct DebugOverlay {
    pub enabled: bool,
    text_layout: Option<TextLayoutId>,
}

impl Default for DebugOverlay {
    fn default() -> Self {
        Self::new(false)
    }
}

impl DebugOverlay {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            text_layout: None,
        }
    }

    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn emit(
        &mut self,
        metrics: &FrameMetrics,
        hovered: Option<(WidgetId, LayoutRect)>,
        viewport_logical: (f32, f32),
        scale: f32,
        text_system: &mut TextSystem,
        scene: &mut Scene,
    ) {
        if !self.enabled {
            return;
        }

        // 1. Highlight the currently hovered widget's bounding box.
        if let Some((_wid, rect)) = hovered {
            scene.push_box(
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                &BoxStyle {
                    background: Color::hex(0x38BDF8).with_alpha(0.10),
                    border_color: Color::hex(0x38BDF8).with_alpha(0.85),
                    border_width: 1.25,
                    corner_radius: 2.0,
                    ..Default::default()
                },
                NO_CLIP,
                scale,
            );
        }

        // 2. Render floating telemetry card in top-right corner.
        let layout_tag = if metrics.skipped_layout {
            "SKIPPED"
        } else {
            "COMPUTED"
        };
        let hover_line = match hovered {
            Some((id, r)) => format!(
                "Hover: #{}.{} [{:.0},{:.0} {:.0}x{:.0}]",
                id.index, id.generation, r.x, r.y, r.width, r.height
            ),
            None => "Hover: none".to_string(),
        };

        let hud_text = format!(
            "Wanxiang Debug HUD (F12)\n\
             Frame #{}: {:.2}ms (upd {:.2} | lay {:.2} {} | scn {:.2} | gpu {:.2})\n\
             Quads: {}  |  Atlas: {}x{}  |  Scale: {:.2}x  |  Anim: {}\n\
             Widgets: {}  |  Texts: {}  |  Signals: {}  |  Effects: {}  |  Scopes: {}\n\
             {}",
            metrics.frame_count,
            metrics.total_ms,
            metrics.update_ms,
            metrics.layout_ms,
            layout_tag,
            metrics.scene_ms,
            metrics.gpu_ms,
            metrics.quad_count,
            metrics.atlas_size.0,
            metrics.atlas_size.1,
            scale,
            metrics.active_animations,
            metrics.widget_count,
            metrics.text_layout_count,
            metrics.signal_count,
            metrics.effect_count,
            metrics.scope_count,
            hover_line
        );

        let tid = match self.text_layout {
            Some(id) => {
                text_system.update_text(id, &hud_text);
                id
            }
            None => {
                let id = text_system.create_layout_with_config(
                    &hud_text,
                    TextConfig {
                        font_size: 11.5,
                        line_height_ratio: 1.4,
                        weight: FontWeight::Medium,
                        wrap: false,
                        ..Default::default()
                    },
                );
                self.text_layout = Some(id);
                id
            }
        };

        let panel_w = 430.0f32.min((viewport_logical.0 - 20.0).max(200.0));
        let panel_h = 98.0f32;
        let panel_x = (viewport_logical.0 - panel_w - 12.0).max(8.0);
        let panel_y = 12.0f32;

        scene.push_box(
            panel_x,
            panel_y,
            panel_w,
            panel_h,
            &BoxStyle {
                background: Color::hex(0x0B0E14).with_alpha(0.90),
                border_color: Color::hex(0x6366F1).with_alpha(0.75),
                border_width: 1.0,
                corner_radius: 8.0,
                shadow_blur: 12.0,
                shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.45),
                shadow_offset: [0.0, 4.0],
            },
            NO_CLIP,
            scale,
        );

        text_system.emit_glyph_quads(
            tid,
            panel_x + 10.0,
            panel_y + 8.0,
            panel_w - 20.0,
            panel_h - 16.0,
            Color::hex(0xE2E8F0),
            NO_CLIP,
            scale,
            scene,
        );
    }
}
