//! Semantic color palette for ModelTrace Studio across Dark and Light themes.
//! Designed for high visual clarity, low eye strain, and instant severity scanning.

use wanxiang::prelude::*;

use crate::engine::SeverityLevel;

#[derive(Clone, Copy, Debug)]
pub struct StudioPalette {
    pub is_dark: bool,
    pub bg_app: Color,
    pub bg_panel: Color,
    pub bg_card: Color,
    pub bg_card_hover: Color,
    pub bg_card_selected: Color,
    pub bg_subtle: Color,
    pub border: Color,
    pub border_inner: Color,
    pub border_strong: Color,
    pub chart_grid: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub festive_red: Color,
    pub festive_red_soft: Color,
    pub festive_gold: Color,
    pub festive_gold_soft: Color,
    pub healthy: Color,
    pub healthy_soft: Color,
    pub mild: Color,
    pub mild_soft: Color,
    pub warning: Color,
    pub warning_soft: Color,
    pub degraded: Color,
    pub degraded_soft: Color,
    pub cusum: Color,
    pub r_out: Color,
    pub empty_tile: Color,
}

impl StudioPalette {
    pub fn from_theme(t: &Theme) -> Self {
        if t.is_dark {
            // Borderless obsidian-gold festive dark theme: warm charcoal-ebony surfaces with
            // restrained champagne-gold & subtle cinnabar year-end accents (zero noisy wireframes).
            Self {
                is_dark: true,
                bg_app: Color::hex(0x0F0C11),
                bg_panel: Color::hex(0x17131B),
                bg_card: Color::hex(0x201A25),
                bg_card_hover: Color::hex(0x28202E),
                bg_card_selected: Color::hex(0x312028),
                bg_subtle: Color::hex(0x1E1823),
                border: Color::TRANSPARENT,
                border_inner: Color::TRANSPARENT,
                border_strong: Color::rgba(0.95, 0.80, 0.55, 0.14),
                chart_grid: Color::rgba(1.0, 0.96, 0.90, 0.036),
                text_primary: Color::hex(0xF8F4EE),
                text_secondary: Color::hex(0xAEA39C),
                text_muted: Color::hex(0x7B706B),
                accent: Color::hex(0xE8B454),
                accent_soft: Color::rgba(0.91, 0.71, 0.33, 0.16),
                festive_red: Color::hex(0xE05246),
                festive_red_soft: Color::rgba(0.88, 0.32, 0.27, 0.18),
                festive_gold: Color::hex(0xEBB95E),
                festive_gold_soft: Color::rgba(0.92, 0.73, 0.37, 0.15),
                healthy: Color::hex(0x10B981),
                healthy_soft: Color::rgba(0.06, 0.73, 0.51, 0.14),
                mild: Color::hex(0x60A5FA),
                mild_soft: Color::rgba(0.38, 0.65, 0.98, 0.14),
                warning: Color::hex(0xF59E0B),
                warning_soft: Color::rgba(0.96, 0.62, 0.04, 0.16),
                degraded: Color::hex(0xF43F5E),
                degraded_soft: Color::rgba(0.96, 0.25, 0.37, 0.17),
                cusum: Color::hex(0xA78BFA),
                r_out: Color::hex(0x2DD4BF),
                empty_tile: Color::hex(0x231D28),
            }
        } else {
            // Tasteful Year-End Festive Light theme: warm rice-paper ivory + crisp white cards
            // + restrained cinnabar & champagne-gold accents (celebratory yet pro & calm).
            Self {
                is_dark: false,
                bg_app: Color::hex(0xFAF5EE),
                bg_panel: Color::hex(0xFFFFFF),
                bg_card: Color::hex(0xFFFFFF),
                bg_card_hover: Color::hex(0xFBF4EA),
                bg_card_selected: Color::hex(0xFDF2E6),
                bg_subtle: Color::hex(0xF7F0E6),
                border: Color::rgba(0.45, 0.26, 0.15, 0.095),
                border_inner: Color::rgba(0.45, 0.26, 0.15, 0.065),
                border_strong: Color::rgba(0.60, 0.34, 0.16, 0.20),
                chart_grid: Color::rgba(0.32, 0.20, 0.12, 0.07),
                text_primary: Color::hex(0x1F1612),
                text_secondary: Color::hex(0x5C4B42),
                text_muted: Color::hex(0x88756A),
                accent: Color::hex(0xB86A19),
                accent_soft: Color::rgba(0.72, 0.42, 0.10, 0.12),
                festive_red: Color::hex(0xC83E33),
                festive_red_soft: Color::rgba(0.78, 0.24, 0.20, 0.10),
                festive_gold: Color::hex(0xB87318),
                festive_gold_soft: Color::rgba(0.72, 0.45, 0.09, 0.11),
                healthy: Color::hex(0x059669),
                healthy_soft: Color::rgba(0.02, 0.59, 0.41, 0.12),
                mild: Color::hex(0x2563EB),
                mild_soft: Color::rgba(0.15, 0.39, 0.92, 0.12),
                warning: Color::hex(0xD97706),
                warning_soft: Color::rgba(0.85, 0.47, 0.02, 0.13),
                degraded: Color::hex(0xE11D48),
                degraded_soft: Color::rgba(0.88, 0.11, 0.28, 0.13),
                cusum: Color::hex(0x7C3AED),
                r_out: Color::hex(0x0D9488),
                empty_tile: Color::hex(0xEFE8DD),
            }
        }
    }

    pub fn severity_color(&self, s: SeverityLevel) -> Color {
        match s {
            SeverityLevel::NoData => self.text_muted,
            SeverityLevel::Healthy => self.healthy,
            SeverityLevel::Mild => self.mild,
            SeverityLevel::Warning => self.warning,
            SeverityLevel::Degraded => self.degraded,
        }
    }

    pub fn severity_soft(&self, s: SeverityLevel) -> Color {
        match s {
            SeverityLevel::NoData => self.bg_subtle,
            SeverityLevel::Healthy => self.healthy_soft,
            SeverityLevel::Mild => self.mild_soft,
            SeverityLevel::Warning => self.warning_soft,
            SeverityLevel::Degraded => self.degraded_soft,
        }
    }

    /// 5-step GitHub-style daily heatmap tile color, gently modulated by message volume.
    pub fn heatmap_tile_color(&self, s: SeverityLevel, msg_count: usize) -> Color {
        if msg_count == 0 {
            return self.empty_tile;
        }
        let vol_boost = ((msg_count as f32).ln_1p() / 4.2).clamp(0.0, 1.0);
        if self.is_dark {
            match s {
                SeverityLevel::NoData => Color::hex(0x243248),
                SeverityLevel::Healthy => Color::lerp(
                    Color::hex(0x0D4A3A),
                    Color::hex(0x10B981),
                    0.35 + 0.55 * vol_boost,
                ),
                SeverityLevel::Mild => Color::lerp(
                    Color::hex(0x1E40AF),
                    Color::hex(0x38BDF8),
                    0.40 + 0.45 * vol_boost,
                ),
                SeverityLevel::Warning => Color::lerp(
                    Color::hex(0x92400E),
                    Color::hex(0xF59E0B),
                    0.50 + 0.45 * vol_boost,
                ),
                SeverityLevel::Degraded => Color::lerp(
                    Color::hex(0x9F1239),
                    Color::hex(0xF43F5E),
                    0.55 + 0.45 * vol_boost,
                ),
            }
        } else {
            match s {
                SeverityLevel::NoData => Color::hex(0xCBD5E1),
                SeverityLevel::Healthy => Color::lerp(
                    Color::hex(0xA7F3D0),
                    Color::hex(0x059669),
                    0.30 + 0.60 * vol_boost,
                ),
                SeverityLevel::Mild => Color::lerp(
                    Color::hex(0xBFDBFE),
                    Color::hex(0x2563EB),
                    0.35 + 0.55 * vol_boost,
                ),
                SeverityLevel::Warning => Color::lerp(
                    Color::hex(0xFDE68A),
                    Color::hex(0xD97706),
                    0.45 + 0.50 * vol_boost,
                ),
                SeverityLevel::Degraded => Color::lerp(
                    Color::hex(0xFDA4AF),
                    Color::hex(0xE11D48),
                    0.50 + 0.48 * vol_boost,
                ),
            }
        }
    }
}

pub fn studio_dark_theme() -> Theme {
    let mut t = Theme::dark();
    t.bg_canvas = Color::hex(0x0F0C11);
    t.bg_surface = Color::hex(0x17131B);
    t.bg_elevated = Color::hex(0x201A25);
    t.bg_input = Color::hex(0x201A25);
    t.bg_hover = Color::hex(0x2A2130);
    t.bg_active = Color::hex(0x36252F);
    t.border = Color::TRANSPARENT;
    t.border_subtle = Color::TRANSPARENT;
    t.accent = Color::hex(0xE8B454);
    t.accent_hover = Color::hex(0xF3CA7A);
    t.accent_active = Color::hex(0xC98F2E);
    t.border_focus = Color::hex(0xE8B454);
    t.text_primary = Color::hex(0xF8F4EE);
    t.text_secondary = Color::hex(0xAEA39C);
    t.text_muted = Color::hex(0x7B706B);
    t.danger = Color::hex(0xF43F5E);
    t.warning = Color::hex(0xF59E0B);
    t.success = Color::hex(0x10B981);
    t
}

pub fn studio_light_theme() -> Theme {
    let mut t = Theme::light();
    t.bg_canvas = Color::hex(0xFAF5EE);
    t.bg_surface = Color::hex(0xFFFFFF);
    t.bg_elevated = Color::hex(0xFBF7F1);
    t.bg_input = Color::hex(0xFFFFFF);
    t.bg_hover = Color::hex(0xFBF2E6);
    t.bg_active = Color::hex(0xF7E5CE);
    t.border = Color::rgba(0.45, 0.26, 0.15, 0.11);
    t.border_subtle = Color::rgba(0.45, 0.26, 0.15, 0.07);
    t.accent = Color::hex(0xB86A19);
    t.accent_hover = Color::hex(0x9C5611);
    t.accent_active = Color::hex(0x82440A);
    t.border_focus = Color::hex(0xC83E33);
    t.text_primary = Color::hex(0x1F1612);
    t.text_secondary = Color::hex(0x5C4B42);
    t.text_muted = Color::hex(0x88756A);
    t.danger = Color::hex(0xE11D48);
    t.warning = Color::hex(0xD97706);
    t.success = Color::hex(0x059669);
    t
}
