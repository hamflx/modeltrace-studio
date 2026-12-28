//! Year-End 2026 Annual Keyword Card & Celebratory Loading / Reveal Experience.
//!
//! Tastefully restrained festive aesthetic (warm cinnabar + champagne gold):
//! - During startup computation: displays a collectible "2026 年度模型运势签 · 正在抽签" card
//! - Upon completion: reveals the user's exclusive 2026 Keyword Card tiered by their real
//!   degradation severity (6 distinct auspicious archetypes)
//! - In the workspace Overview strip: displays a compact 2026 Keyword Card that can be
//!   clicked anytime to re-open the full shareable fortune card.

use std::collections::HashMap;

use wanxiang::prelude::*;

use super::card_config::{AnnualCardConfig, parse_tone};
use super::palette::{StudioPalette, studio_dark_theme, studio_light_theme};
use super::state::{AppState, TimeScope};
use crate::engine::AnalysisDataset;

fn palette_for(is_dark: bool) -> StudioPalette {
    let t = if is_dark {
        studio_dark_theme()
    } else {
        studio_light_theme()
    };
    StudioPalette::from_theme(&t)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnualCardTone {
    JadeGold,
    WarmGold,
    CinnabarGold,
    AmberGold,
    PlumGold,
    MutedGold,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnualKeywordCard {
    pub year: i32,
    pub tier_id: u8,
    pub total_sessions: usize,
    pub seal: String,
    pub tag: String,
    pub keyword: String,
    pub summary: String,
    pub blessing: String,
    pub short_blessing: String,
    pub health_rate_str: String,
    pub degraded_str: String,
    pub active_days_str: String,
    pub top_model_str: String,
    pub tone: AnnualCardTone,
}

fn render_summary_template(
    tpl: &str,
    year: i32,
    health_rate: f64,
    degraded: usize,
    warning: usize,
    sessions: usize,
    messages: usize,
    active_days: usize,
) -> String {
    tpl.replace("{year}", &year.to_string())
        .replace("{health_rate}", &format!("{health_rate:.1}"))
        .replace("{degraded}", &degraded.to_string())
        .replace("{warning}", &warning.to_string())
        .replace("{sessions}", &sessions.to_string())
        .replace("{messages}", &messages.to_string())
        .replace("{active_days}", &active_days.to_string())
}

impl AnnualKeywordCard {
    /// Compute the user's exclusive annual keyword card deterministically from their
    /// real degradation statistics using the embedded built-in default configuration.
    pub fn from_dataset(ds: &AnalysisDataset, year: i32) -> Self {
        Self::from_dataset_with_config(ds, year, &AnnualCardConfig::builtin())
    }

    /// Compute the user's exclusive annual keyword card using an OTA-updatable
    /// [`AnnualCardConfig`] (falling back to built-in tone defaults if needed).
    pub fn from_dataset_with_config(
        ds: &AnalysisDataset,
        year: i32,
        cfg: &AnnualCardConfig,
    ) -> Self {
        let s = &ds.stats;
        let scored = s.degraded_sessions + s.warning_sessions + s.healthy_sessions;
        let health_rate = if scored > 0 {
            100.0 * s.healthy_sessions as f64 / scored as f64
        } else {
            100.0
        };
        let deg_rate = if scored > 0 {
            s.degraded_sessions as f64 / scored as f64
        } else {
            0.0
        };

        // Most frequently used model in this scope
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for sess in &ds.sessions {
            if !sess.expected_model.is_empty() && sess.expected_model != "unknown" {
                *counts.entry(sess.expected_model.as_str()).or_insert(0) += 1;
            }
        }
        let top_model_str = counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(b.0)))
            .map(|(m, _)| m.to_string())
            .unwrap_or_else(|| "—".to_string());

        let health_rate_str = if scored > 0 {
            format!("{health_rate:.1}%")
        } else {
            "—".to_string()
        };
        let degraded_str = format!("{} 次", s.degraded_sessions);
        let active_days_str = format!("{} 天", s.active_days);

        if s.total_sessions == 0 || scored == 0 {
            let e = &cfg.empty_tier;
            return Self {
                year,
                tier_id: e.id,
                total_sessions: s.total_sessions,
                seal: e.seal.clone(),
                tag: e.tag.clone(),
                keyword: e.keyword.clone(),
                summary: render_summary_template(
                    &e.summary_template,
                    year,
                    health_rate,
                    s.degraded_sessions,
                    s.warning_sessions,
                    s.total_sessions,
                    s.total_messages,
                    s.active_days,
                ),
                blessing: e.blessing.clone(),
                short_blessing: e.short_blessing.clone(),
                health_rate_str,
                degraded_str,
                active_days_str,
                top_model_str,
                tone: parse_tone(&e.tone).unwrap_or(AnnualCardTone::MutedGold),
            };
        }

        let matched = cfg
            .tiers
            .iter()
            .find(|t| t.matches(s.degraded_sessions, s.warning_sessions, deg_rate, health_rate))
            .or_else(|| cfg.tiers.last())
            .expect("AnnualCardConfig must contain at least one tier");

        Self {
            year,
            tier_id: matched.id,
            total_sessions: s.total_sessions,
            seal: matched.seal.clone(),
            tag: matched.tag.clone(),
            keyword: matched.keyword.clone(),
            summary: render_summary_template(
                &matched.summary_template,
                year,
                health_rate,
                s.degraded_sessions,
                s.warning_sessions,
                s.total_sessions,
                s.total_messages,
                s.active_days,
            ),
            blessing: matched.blessing.clone(),
            short_blessing: matched.short_blessing.clone(),
            health_rate_str,
            degraded_str,
            active_days_str,
            top_model_str,
            tone: parse_tone(&matched.tone).unwrap_or(AnnualCardTone::CinnabarGold),
        }
    }

    pub fn accent_color(&self, pal: &StudioPalette) -> Color {
        match self.tone {
            AnnualCardTone::JadeGold => pal.healthy,
            AnnualCardTone::WarmGold => pal.festive_gold,
            AnnualCardTone::CinnabarGold => pal.festive_red,
            AnnualCardTone::AmberGold => pal.warning,
            AnnualCardTone::PlumGold => pal.cusum,
            AnnualCardTone::MutedGold => pal.festive_gold,
        }
    }

    pub fn accent_soft(&self, pal: &StudioPalette) -> Color {
        match self.tone {
            AnnualCardTone::JadeGold => pal.healthy_soft,
            AnnualCardTone::WarmGold => pal.festive_gold_soft,
            AnnualCardTone::CinnabarGold => pal.festive_red_soft,
            AnnualCardTone::AmberGold => pal.warning_soft,
            AnnualCardTone::PlumGold => pal.cusum.with_alpha(if pal.is_dark { 0.18 } else { 0.11 }),
            AnnualCardTone::MutedGold => pal.festive_gold_soft,
        }
    }

    /// Rich lacquer-foil diagonal gradient `(top_left, bottom_right)` for collectible card hero.
    pub fn lacquer_gradient(&self) -> (Color, Color) {
        match self.tone {
            AnnualCardTone::JadeGold => (Color::hex(0x16785B), Color::hex(0x0A3D30)),
            AnnualCardTone::WarmGold => (Color::hex(0xB96B1B), Color::hex(0x6B380B)),
            AnnualCardTone::CinnabarGold => (Color::hex(0xD53C2E), Color::hex(0x7E151B)),
            AnnualCardTone::AmberGold => (Color::hex(0xC24820), Color::hex(0x701E10)),
            AnnualCardTone::PlumGold => (Color::hex(0x882B64), Color::hex(0x411232)),
            AnnualCardTone::MutedGold => (Color::hex(0x9E5630), Color::hex(0x552714)),
        }
    }

    /// Luminous foil highlight tint matching each collectible card tier.
    pub fn foil_highlight(&self) -> Color {
        match self.tone {
            AnnualCardTone::JadeGold => Color::hex(0xF6DFA2),
            AnnualCardTone::WarmGold => Color::hex(0xFFE6A8),
            AnnualCardTone::CinnabarGold => Color::hex(0xFAD98E),
            AnnualCardTone::AmberGold => Color::hex(0xFCE09C),
            AnnualCardTone::PlumGold => Color::hex(0xF7D79C),
            AnnualCardTone::MutedGold => Color::hex(0xF6D99C),
        }
    }
}

/// Bespoke vector brand mark matching the native Windows `.ico` & taskbar emblem:
/// Cinnabar-to-garnet squircle, subtle champagne-gold rim, ivory diagnostic pulse wave,
/// and glowing champagne-gold changepoint beacon nodes.
pub fn brand_icon_canvas(size: f32, is_dark: Signal<bool>) -> impl Widget {
    Canvas::new(move |c| {
        let w = c.width();
        let h = c.height();
        let s = w.min(h);
        let r = s * 0.24;

        c.gradient(
            0.0,
            0.0,
            w,
            h,
            Color::hex(0xE14B3A),
            Color::hex(0x881A1E),
            GradientDirection::Diagonal,
            r,
        );

        c.rounded_rect(
            0.5,
            0.5,
            (w - 1.0).max(1.0),
            (h - 1.0).max(1.0),
            &BoxStyle {
                background: Color::TRANSPARENT,
                border_color: Color::hex(0xF8D58B).with_alpha(0.55),
                border_width: (s * 0.032).clamp(0.9, 1.6),
                corner_radius: (r - 0.5).max(1.0),
                ..Default::default()
            },
        );

        // Subtle concentric champagne-gold signal arcs (matching the native .ico emblem)
        if s >= 40.0 {
            let draw_arc = |c: &mut CanvasContext<'_>, r_norm: f32, a0: f32, a1: f32, alpha: f32| {
                let steps = 16usize;
                let mut arc_pts = Vec::with_capacity(steps + 1);
                let cx = w * 0.5;
                let cy = h * 0.51;
                let rad = s * 0.48 * r_norm;
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let ang = a0 + (a1 - a0) * t;
                    arc_pts.push((cx + rad * ang.cos(), cy + rad * ang.sin()));
                }
                c.polyline(
                    &arc_pts,
                    (s * 0.020).clamp(0.9, 1.5),
                    Color::hex(0xF9D58B).with_alpha(alpha),
                );
            };
            draw_arc(c, 0.56, -2.42, -0.72, 0.30);
            draw_arc(c, 0.41, -2.26, -0.88, 0.20);
            draw_arc(c, 0.56, 0.72, 2.42, 0.22);
        }

        let pt = |nx: f32, ny: f32| (w * (0.5 + nx * 0.48), h * (0.5 + ny * 0.48));
        let pts = [
            pt(-0.62, 0.14),
            pt(-0.27, 0.14),
            pt(-0.08, -0.34),
            pt(0.14, 0.28),
            pt(0.32, -0.10),
            pt(0.62, -0.10),
        ];
        let stroke = (s * 0.068).clamp(1.7, 4.0);
        c.polyline(&pts, stroke, Color::hex(0xFFF9F0));

        let (bx1, by1) = pts[2];
        let (bx2, by2) = pts[4];
        let br1 = (s * 0.064).clamp(2.0, 4.2);
        let br2 = (s * 0.044).clamp(1.5, 2.9);
        let sep = (s * 0.020).clamp(0.7, 1.4);
        c.circle(bx1, by1, br1 + sep, Color::hex(0xB82A23).with_alpha(0.92));
        c.circle(bx1, by1, br1, Color::hex(0xF9D371));
        c.circle(bx2, by2, br2 + sep, Color::hex(0xB82A23).with_alpha(0.92));
        c.circle(bx2, by2, br2, Color::hex(0xF9D371));
    })
    .width(Length::Px(size))
    .height(Length::Px(size))
    .watch(is_dark)
}

fn draw_arc_polyline(
    c: &mut CanvasContext<'_>,
    cx: f32,
    cy: f32,
    radius: f32,
    a0: f32,
    a1: f32,
    steps: usize,
    thickness: f32,
    color: Color,
) {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let ang = a0 + (a1 - a0) * t;
        pts.push((cx + radius * ang.cos(), cy + radius * ang.sin()));
    }
    c.polyline(&pts, thickness, color);
}

fn draw_corner_filigree(
    c: &mut CanvasContext<'_>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    arm: f32,
    thickness: f32,
    color: Color,
) {
    // Top-left
    c.line(x0, y0, x0 + arm, y0, thickness, color);
    c.line(x0, y0, x0, y0 + arm, thickness, color);
    // Top-right
    c.line(x1 - arm, y0, x1, y0, thickness, color);
    c.line(x1, y0, x1, y0 + arm, thickness, color);
    // Bottom-left
    c.line(x0, y1, x0 + arm, y1, thickness, color);
    c.line(x0, y1 - arm, x0, y1, thickness, color);
    // Bottom-right
    c.line(x1 - arm, y1, x1, y1, thickness, color);
    c.line(x1, y1 - arm, x1, y1, thickness, color);
}

fn draw_diamond(c: &mut CanvasContext<'_>, cx: f32, cy: f32, r: f32, color: Color) {
    let pts = [
        (cx, cy - r),
        (cx + r, cy),
        (cx, cy + r),
        (cx - r, cy),
        (cx, cy - r),
    ];
    c.polyline(&pts, (r * 0.65).clamp(1.0, 2.0), color);
    c.circle(cx, cy, (r * 0.55).clamp(0.8, 2.0), color);
}

fn draw_mini_wave_emblem(
    c: &mut CanvasContext<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    stroke: f32,
    wave_col: Color,
    dot_col: Color,
) {
    let pt = |nx: f32, ny: f32| (x + w * nx, y + h * ny);
    let pts = [
        pt(0.0, 0.58),
        pt(0.24, 0.58),
        pt(0.42, 0.14),
        pt(0.60, 0.84),
        pt(0.76, 0.42),
        pt(1.0, 0.42),
    ];
    c.polyline(&pts, stroke, wave_col);
    c.circle(pts[2].0, pts[2].1, (stroke * 1.15).clamp(1.6, 2.8), dot_col);
    c.circle(pts[4].0, pts[4].1, (stroke * 0.85).clamp(1.2, 2.1), dot_col);
}

fn draw_foil_seal(
    c: &mut CanvasContext<'_>,
    rx: f32,
    y: f32,
    seal_text: &str,
    foil: Color,
) {
    let seal_w = 56.0;
    let seal_h = 22.0;
    let sx = rx - seal_w;
    c.rounded_rect(
        sx,
        y,
        seal_w,
        seal_h,
        &BoxStyle {
            background: foil.with_alpha(0.14),
            border_color: foil.with_alpha(0.78),
            border_width: 1.0,
            corner_radius: 5.0,
            ..Default::default()
        },
    );
    let seal_cfg = TextConfig {
        font_size: 10.5,
        line_height_ratio: 1.2,
        weight: FontWeight::SemiBold,
        family: FontFamily::SansSerif,
        align: TextAlign::Center,
        wrap: false,
        ..Default::default()
    };
    c.text_styled(seal_text, sx, y + 4.5, seal_w, &seal_cfg, foil);
}

/// Luxury lacquer-cinnabar collectible card back shown while scanning & drawing 2026 data.
fn collectible_loading_canvas(
    is_dark: Signal<bool>,
    loading_phase: Signal<f32>,
    year: i32,
) -> impl Widget {
    let phase_watch = loading_phase.clone();
    Canvas::new(move |c| {
        let w = c.width();
        let h = c.height();
        let foil = Color::hex(0xFAD98E);
        let phase = loading_phase.get().rem_euclid(1.0);

        // Full lacquer cinnabar-to-garnet silk gradient with smooth 20px rounded silhouette
        c.gradient(
            0.0,
            0.0,
            w,
            h,
            Color::hex(0xD53C2E),
            Color::hex(0x781319),
            GradientDirection::Diagonal,
            20.0,
        );

        // Smooth studio radial spotlight behind brand emblem (12 ultra-soft layers, zero banding)
        let cx = w * 0.5;
        let cy = h * 0.41;
        for step in 0..12 {
            let r = 166.0 - step as f32 * 10.5;
            c.circle(cx, cy, r, foil.with_alpha(0.0085));
        }

        // Gently breathing concentric fingerprint / signal foil rings
        let pulse = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
        let base_radii = [56.0, 86.0, 120.0, 152.0];
        for (i, &r) in base_radii.iter().enumerate() {
            let rr = r + pulse * (2.5 + i as f32 * 1.2);
            let alpha = (0.20 - i as f32 * 0.038).max(0.05);
            draw_arc_polyline(c, cx, cy, rr, -2.55, -0.59, 28, 1.0, foil.with_alpha(alpha));
            draw_arc_polyline(c, cx, cy, rr, 0.59, 2.55, 28, 1.0, foil.with_alpha(alpha * 0.78));
        }

        // Outer crisp gold rim
        c.rounded_rect(
            0.6,
            0.6,
            (w - 1.2).max(1.0),
            (h - 1.2).max(1.0),
            &BoxStyle {
                background: Color::TRANSPARENT,
                border_color: foil.with_alpha(0.55),
                border_width: 1.2,
                corner_radius: 19.5,
                ..Default::default()
            },
        );

        // Delicate golden double frame + 4 corner L-filigree
        let inset = 11.0;
        c.rounded_rect(
            inset,
            inset,
            (w - inset * 2.0).max(1.0),
            (h - inset * 2.0).max(1.0),
            &BoxStyle {
                background: Color::TRANSPARENT,
                border_color: foil.with_alpha(0.34),
                border_width: 1.0,
                corner_radius: 12.0,
                ..Default::default()
            },
        );
        let m = inset + 6.0;
        draw_corner_filigree(c, m, m, w - m, h - m, 15.0, 1.6, foil.with_alpha(0.76));
        draw_diamond(c, m + 3.0, m + 3.0, 2.4, foil.with_alpha(0.65));
        draw_diamond(c, w - m - 3.0, m + 3.0, 2.4, foil.with_alpha(0.65));
        draw_diamond(c, m + 3.0, h - m - 3.0, 2.4, foil.with_alpha(0.65));
        draw_diamond(c, w - m - 3.0, h - m - 3.0, 2.4, foil.with_alpha(0.65));

        // Top left brand signature + top right gold-foil seal
        draw_mini_wave_emblem(
            c,
            26.0,
            27.0,
            22.0,
            13.0,
            1.6,
            Color::hex(0xFFF6E3).with_alpha(0.92),
            foil,
        );
        let brand_cfg = TextConfig {
            font_size: 10.0,
            line_height_ratio: 1.2,
            weight: FontWeight::SemiBold,
            family: FontFamily::Monospace,
            align: TextAlign::Left,
            wrap: false,
            ..Default::default()
        };
        c.text_styled(
            &format!("MODELTRACE · {year}"),
            54.0,
            28.0,
            180.0,
            &brand_cfg,
            foil.with_alpha(0.88),
        );
        draw_foil_seal(c, w - 24.0, 23.0, "抽签中", foil);

        // Smooth luminous champagne-gold sweeping progress bar
        let bar_w = (w * 0.62).min(264.0);
        let bar_x = (w - bar_w) * 0.5;
        let bar_y = h - 42.0;
        c.rounded_rect(
            bar_x,
            bar_y,
            bar_w,
            5.0,
            &BoxStyle {
                background: Color::hex(0x3D080D).with_alpha(0.55),
                border_color: foil.with_alpha(0.28),
                border_width: 0.7,
                corner_radius: 3.0,
                ..Default::default()
            },
        );
        let seg_w = bar_w * 0.36;
        let seg_x = bar_x + pulse * (bar_w - seg_w);
        c.gradient(
            seg_x,
            bar_y,
            seg_w,
            5.0,
            Color::hex(0xF6C35A),
            Color::hex(0xFFF3CC),
            GradientDirection::Horizontal,
            3.0,
        );
    })
    .width(Length::Percent(100.0))
    .height(Length::Percent(100.0))
    .watch(is_dark)
    .watch(phase_watch)
}

/// Waiting-phase festive collectible draw card shown while scanning & computing 2026 data.
pub fn annual_loading_view(state: AppState) -> impl Widget {
    let year = state.target_year;
    let msg = state.loading_message.clone();
    let dark = state.is_dark.clone();
    let phase = state.loading_phase.clone();

    Column::new()
        .width(Length::Percent(100.0))
        .flex_grow(1.0)
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .push(
            Container::new(
                Container::new(
                    Stack::new()
                        .width(Length::Percent(100.0))
                        .height(Length::Percent(100.0))
                        .push(collectible_loading_canvas(dark.clone(), phase, year))
                        .push(
                            Container::new(
                                Column::new()
                                    .spacing(12.0)
                                    .width(Length::Percent(100.0))
                                    .height(Length::Percent(100.0))
                                    .align_items(Align::Center)
                                    .justify_content(Justify::Center)
                                    .padding(Edges::trbl(54.0, 34.0, 56.0, 34.0))
                                    .push(
                                        Text::new(format!("{year} 岁末限定 · 年度模型运势签"))
                                            .size(11.5)
                                            .semibold()
                                            .color(Color::hex(0xFAD98E))
                                            .nowrap(),
                                    )
                                    .push(Spacer::fixed(0.0, 2.0))
                                    .push(
                                        Container::new(brand_icon_canvas(68.0, dark.clone()))
                                            .padding(Edges::all(4.0))
                                            .corner_radius(20.0)
                                            .background(Color::hex(0xFAD98E).with_alpha(0.14))
                                            .border(1.0, Color::hex(0xFAD98E).with_alpha(0.45)),
                                    )
                                    .push(Spacer::fixed(0.0, 4.0))
                                    .push(
                                        Text::new(format!("正在抽取你的 {year} 年度关键词…"))
                                            .size(19.0)
                                            .bold()
                                            .color(Color::hex(0xFFF9EC))
                                            .nowrap(),
                                    )
                                    .push(
                                        Text::new(msg)
                                            .size(12.5)
                                            .color(Color::hex(0xFFF1DA).with_alpha(0.88))
                                            .nowrap(),
                                    )
                                    .push(
                                        Text::new(
                                            "纯本地离线解析 · 依据全年真实降智轨迹生成专属签卡",
                                        )
                                        .size(11.0)
                                        .color(Color::hex(0xFCE2A8).with_alpha(0.68))
                                        .nowrap(),
                                    ),
                            )
                            .width(Length::Percent(100.0))
                            .height(Length::Percent(100.0)),
                        ),
                )
                .width(Length::Px(416.0))
                .height(Length::Px(452.0))
                .corner_radius(20.0)
                .clip(true),
            )
            .corner_radius(20.0)
            .shadow(34.0, Color::rgba(0.36, 0.08, 0.07, 0.24), 0.0, 16.0),
        )
}

/// Dual-stage Lacquer & Cotton-Parchment Collectible Card artwork backdrop:
/// - Upper lacquer silk hero (`0..hero_h`) with tier gradient, radial spotlight,
///   concentric ModelTrace fingerprint arcs, subtle waveform horizon, gold foil seal
/// - Ticket-stub perforated dashed divider + left/right semicircular notches
/// - Lower warm parchment/obsidian certificate stub with matching gold filigree frame.
fn collectible_reveal_canvas(
    card: AnnualKeywordCard,
    is_dark: Signal<bool>,
    hero_h: f32,
) -> impl Widget {
    Canvas::new(move |c| {
        let pal = StudioPalette::from_theme(&c.theme());
        let w = c.width();
        let h = c.height();
        let (lac_tl, lac_br) = card.lacquer_gradient();
        let foil = card.foil_highlight();
        let stub_bg = if pal.is_dark {
            Color::hex(0x1D171D)
        } else {
            Color::hex(0xFFFDF8)
        };

        // 1. Full rounded card base fill (cotton parchment / obsidian velvet, 20px rounded corners)
        c.rounded_rect(
            0.0,
            0.0,
            w,
            h,
            &BoxStyle {
                background: stub_bg,
                corner_radius: 20.0,
                ..Default::default()
            },
        );

        // 2. Upper lacquer-foil hero clipped strictly to [0..hero_h] with crisp 20px rounded top corners
        c.with_clip(0.0, 0.0, w, hero_h, |c| {
            // Draw slightly taller (+26px) with 20px radius so top corners are rounded while y=hero_h is flat!
            c.gradient(
                0.0,
                0.0,
                w,
                hero_h + 26.0,
                lac_tl,
                lac_br,
                GradientDirection::Diagonal,
                20.0,
            );

            // Smooth golden studio radial spotlight behind centerpiece keyword (12 ultra-soft layers, zero banding)
            let cx = w * 0.5;
            let cy = hero_h * 0.49;
            for step in 0..12 {
                let r = 152.0 - step as f32 * 9.5;
                c.circle(cx, cy, r, foil.with_alpha(0.0085));
            }

            // Concentric ModelTrace fingerprint / signal foil arcs
            for &(r, alpha) in &[
                (64.0, 0.17),
                (96.0, 0.13),
                (130.0, 0.095),
                (162.0, 0.06),
            ] {
                draw_arc_polyline(c, cx, cy, r, -2.50, -0.64, 32, 0.95, foil.with_alpha(alpha));
                draw_arc_polyline(
                    c,
                    cx,
                    cy,
                    r,
                    0.64,
                    2.50,
                    32,
                    0.95,
                    foil.with_alpha(alpha * 0.72),
                );
            }

            // Subtle ModelTrace diagnostic waveform horizon along bottom of lacquer hero
            let hy = hero_h - 19.0;
            let wave_pts = [
                (26.0, hy),
                (w * 0.34, hy),
                (w * 0.41, hy - 11.0),
                (w * 0.48, hy + 7.0),
                (w * 0.55, hy - 6.0),
                (w * 0.62, hy),
                (w - 26.0, hy),
            ];
            c.polyline(&wave_pts, 1.15, foil.with_alpha(0.24));
            c.circle(wave_pts[2].0, wave_pts[2].1, 2.4, foil.with_alpha(0.58));
            c.circle(wave_pts[4].0, wave_pts[4].1, 1.8, foil.with_alpha(0.46));

            // Subtle depth ground along the bottom edge of lacquer hero
            c.gradient(
                0.0,
                hero_h - 24.0,
                w,
                24.0,
                Color::TRANSPARENT,
                Color::rgba(0.0, 0.0, 0.0, 0.16),
                GradientDirection::Vertical,
                0.0,
            );
        });

        // 2b. Crisp outer 20px rounded silhouette border
        c.rounded_rect(
            0.6,
            0.6,
            (w - 1.2).max(1.0),
            (h - 1.2).max(1.0),
            &BoxStyle {
                background: Color::TRANSPARENT,
                border_color: if pal.is_dark {
                    foil.with_alpha(0.32)
                } else {
                    Color::hex(0xCFA152).with_alpha(0.45)
                },
                border_width: 1.2,
                corner_radius: 19.5,
                ..Default::default()
            },
        );

        // 3. Fine champagne-gold inner frame spanning top & bottom halves seamlessly
        let inset = 10.0;
        let top_frame_col = foil.with_alpha(0.36);
        let bot_frame_col = if pal.is_dark {
            foil.with_alpha(0.26)
        } else {
            Color::hex(0xC9953B).with_alpha(0.34)
        };
        // Top half frame (clipped above seam)
        c.with_clip(0.0, 0.0, w, hero_h - 1.0, |c| {
            c.rounded_rect(
                inset,
                inset,
                (w - inset * 2.0).max(1.0),
                (h - inset * 2.0).max(1.0),
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: top_frame_col,
                    border_width: 1.0,
                    corner_radius: 12.0,
                    ..Default::default()
                },
            );
        });
        // Bottom half frame (clipped below seam)
        c.with_clip(0.0, hero_h + 1.0, w, (h - hero_h).max(1.0), |c| {
            c.rounded_rect(
                inset,
                inset,
                (w - inset * 2.0).max(1.0),
                (h - inset * 2.0).max(1.0),
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: bot_frame_col,
                    border_width: 1.0,
                    corner_radius: 12.0,
                    ..Default::default()
                },
            );
        });

        // Ornate 4-corner L-filigree + tiny corner diamonds
        let m = inset + 6.0;
        let top_fil = foil.with_alpha(0.76);
        let bot_fil = if pal.is_dark {
            foil.with_alpha(0.54)
        } else {
            Color::hex(0xB98026).with_alpha(0.62)
        };
        // Top corners
        c.line(m, m, m + 14.0, m, 1.5, top_fil);
        c.line(m, m, m, m + 14.0, 1.5, top_fil);
        c.line(w - m - 14.0, m, w - m, m, 1.5, top_fil);
        c.line(w - m, m, w - m, m + 14.0, 1.5, top_fil);
        draw_diamond(c, m + 3.0, m + 3.0, 2.2, top_fil);
        draw_diamond(c, w - m - 3.0, m + 3.0, 2.2, top_fil);
        // Bottom corners
        c.line(m, h - m, m + 14.0, h - m, 1.5, bot_fil);
        c.line(m, h - m - 14.0, m, h - m, 1.5, bot_fil);
        c.line(w - m - 14.0, h - m, w - m, h - m, 1.5, bot_fil);
        c.line(w - m, h - m - 14.0, w - m, h - m, 1.5, bot_fil);
        draw_diamond(c, m + 3.0, h - m - 3.0, 2.1, bot_fil);
        draw_diamond(c, w - m - 3.0, h - m - 3.0, 2.1, bot_fil);

        // 4. Ticket-stub perforated dashed seam + semicircular edge notches
        let notch_r = 11.0;
        c.dashed_line(
            notch_r + 8.0,
            hero_h,
            w - notch_r - 8.0,
            hero_h,
            1.1,
            5.0,
            4.5,
            if pal.is_dark {
                foil.with_alpha(0.32)
            } else {
                Color::hex(0xC6933C).with_alpha(0.42)
            },
        );
        // Left & right semicircular cutout notches matching outer canvas backdrop
        let notch_rim = if pal.is_dark {
            foil.with_alpha(0.30)
        } else {
            Color::hex(0xCFA35A).with_alpha(0.42)
        };
        c.ring(0.0, hero_h, notch_r, 1.1, pal.bg_app, notch_rim);
        c.ring(w, hero_h, notch_r, 1.1, pal.bg_app, notch_rim);

        // 5. Top bar emblem & authentic gold-foil stamp seal inside lacquer hero
        draw_mini_wave_emblem(
            c,
            26.0,
            27.0,
            22.0,
            13.0,
            1.65,
            Color::hex(0xFFF6E3).with_alpha(0.94),
            foil,
        );
        let brand_cfg = TextConfig {
            font_size: 10.0,
            line_height_ratio: 1.2,
            weight: FontWeight::SemiBold,
            family: FontFamily::Monospace,
            align: TextAlign::Left,
            wrap: false,
            ..Default::default()
        };
        c.text_styled(
            &format!("MODELTRACE · {}", card.year),
            54.0,
            28.0,
            180.0,
            &brand_cfg,
            foil.with_alpha(0.90),
        );
        draw_foil_seal(c, w - 24.0, 23.0, &card.seal, foil);
    })
    .width(Length::Percent(100.0))
    .height(Length::Percent(100.0))
    .watch(is_dark)
}

/// Pure, self-contained collectible 2026 Keyword Card widget (zero modal buttons inside),
/// suitable both for the reveal stage and for standalone promotional exports.
pub fn annual_collectible_card(
    card: AnnualKeywordCard,
    scope_note: String,
    is_dark: Signal<bool>,
) -> impl Widget {
    let card_w = 436.0;
    let hero_h = 286.0;
    let stub_h = 240.0;
    let card_h = hero_h + stub_h;
    let foil = card.foil_highlight();

    let div_col = Property::derived({
        let dark = is_dark.clone();
        move || {
            if dark.get() {
                Color::hex(0xF6D386).with_alpha(0.18)
            } else {
                Color::hex(0xC99842).with_alpha(0.24)
            }
        }
    });
    let bless_bg = Property::derived({
        let dark = is_dark.clone();
        move || palette_for(dark.get()).festive_gold_soft
    });
    let bless_border = Property::derived({
        let dark = is_dark.clone();
        move || {
            if dark.get() {
                Color::hex(0xF6D386).with_alpha(0.26)
            } else {
                Color::hex(0xC9933B).with_alpha(0.34)
            }
        }
    });
    let bless_fg = Property::derived({
        let dark = is_dark.clone();
        move || palette_for(dark.get()).festive_gold
    });
    let health_fg = Property::derived({
        let dark = is_dark.clone();
        move || palette_for(dark.get()).healthy
    });
    let deg_fg = Property::derived({
        let dark = is_dark.clone();
        let has_deg = !card.degraded_str.starts_with('0');
        move || {
            let pal = palette_for(dark.get());
            if has_deg {
                pal.festive_red
            } else {
                pal.healthy
            }
        }
    });
    let serial_fg = Property::derived({
        let dark = is_dark.clone();
        move || {
            if dark.get() {
                Color::hex(0xE8C478).with_alpha(0.75)
            } else {
                Color::hex(0x9E6F20).with_alpha(0.82)
            }
        }
    });

    // Space out Chinese characters inside the ornamental tag for editorial stamp poise
    let spaced_tag: String = card
        .tag
        .chars()
        .map(|ch| ch.to_string())
        .collect::<Vec<_>>()
        .join(" ");

    let metric_col = |label: &'static str, value: String, color: Option<Property<Color>>| {
        let mut val_txt = Text::new(value).size(15.0).mono().bold().truncate();
        if let Some(c) = color {
            val_txt = val_txt.color(c);
        }
        Column::new()
            .spacing(4.0)
            .flex_grow(1.0)
            .align_items(Align::Center)
            .push(Text::new(label).size(10.5).muted().nowrap())
            .push(val_txt)
    };

    let v_divider = |col: Property<Color>| {
        Container::new(Spacer::fixed(1.0, 30.0))
            .width(Length::Px(1.0))
            .height(Length::Px(30.0))
            .background(col)
    };

    let serial_text = format!(
        "EDITION {} · NO.{:04}",
        card.year,
        card.total_sessions.min(9999)
    );

    Container::new(
        Container::new(
            Stack::new()
                .width(Length::Percent(100.0))
                .height(Length::Percent(100.0))
                .push(collectible_reveal_canvas(
                    card.clone(),
                    is_dark.clone(),
                    hero_h,
                ))
                .push(
                    Column::new()
                        .width(Length::Percent(100.0))
                        .height(Length::Percent(100.0))
                        // Upper Lacquer-Foil Hero Content
                        .push(
                            Container::new(
                                Column::new()
                                    .spacing(10.0)
                                    .width(Length::Percent(100.0))
                                    .height(Length::Percent(100.0))
                                    .align_items(Align::Center)
                                    .justify_content(Justify::Center)
                                    .padding(Edges::trbl(52.0, 34.0, 26.0, 34.0))
                                    .push(
                                        Text::new(scope_note)
                                            .size(11.0)
                                            .semibold()
                                            .color(foil.with_alpha(0.90))
                                            .nowrap(),
                                    )
                                    // Embossed Gold-Leaf Hero Keyword
                                    .push(
                                        Stack::new()
                                            .push(
                                                Container::new(
                                                    Text::new(card.keyword.clone())
                                                        .size(46.0)
                                                        .bold()
                                                        .color(Color::rgba(0.16, 0.02, 0.03, 0.42))
                                                        .nowrap(),
                                                )
                                                .offset((0.0, 2.5)),
                                            )
                                            .push(
                                                Text::new(card.keyword.clone())
                                                    .size(46.0)
                                                    .bold()
                                                    .color(Color::hex(0xFFF9EC))
                                                    .nowrap(),
                                            ),
                                    )
                                    // Ornamental flanking hairlines + gold diamonds + spaced tag
                                    .push(
                                        Row::new()
                                            .spacing(10.0)
                                            .align_items(Align::Center)
                                            .push(
                                                Container::new(Spacer::fixed(36.0, 1.0))
                                                    .width(Length::Px(36.0))
                                                    .height(Length::Px(1.0))
                                                    .background(foil.with_alpha(0.55)),
                                            )
                                            .push(
                                                Text::new(format!("◆  {spaced_tag}  ◆"))
                                                    .size(12.0)
                                                    .semibold()
                                                    .color(foil)
                                                    .nowrap(),
                                            )
                                            .push(
                                                Container::new(Spacer::fixed(36.0, 1.0))
                                                    .width(Length::Px(36.0))
                                                    .height(Length::Px(1.0))
                                                    .background(foil.with_alpha(0.55)),
                                            ),
                                    )
                                    .push(Spacer::fixed(0.0, 2.0))
                                    .push(
                                        Text::new(card.summary)
                                            .size(12.5)
                                            .color(Color::hex(0xFFF4E0).with_alpha(0.92))
                                            .align_center(),
                                    ),
                            )
                            .width(Length::Percent(100.0))
                            .height(Length::Px(hero_h)),
                        )
                        // Lower Cotton-Parchment Certificate Stub
                        .push(
                            Container::new(
                                Column::new()
                                    .width(Length::Percent(100.0))
                                    .height(Length::Percent(100.0))
                                    .justify_content(Justify::SpaceBetween)
                                    .padding(Edges::trbl(24.0, 32.0, 25.0, 32.0))
                                    // 3-column metrics ledger with hairline gold dividers
                                    .push(
                                        Row::new()
                                            .width(Length::Percent(100.0))
                                            .align_items(Align::Center)
                                            .push(metric_col(
                                                "年度健康率",
                                                card.health_rate_str,
                                                Some(health_fg),
                                            ))
                                            .push(v_divider(div_col.clone()))
                                            .push(metric_col(
                                                "高危降智",
                                                card.degraded_str,
                                                Some(deg_fg),
                                            ))
                                            .push(v_divider(div_col))
                                            .push(metric_col("主力模型", card.top_model_str, None)),
                                    )
                                    // Gold-foil blessing plaque
                                    .push(
                                        Container::new(
                                            Text::new(format!("✦  {}  ✦", card.blessing))
                                                .size(11.5)
                                                .semibold()
                                                .color(bless_fg)
                                                .align_center(),
                                        )
                                        .width(Length::Percent(100.0))
                                        .padding(Edges::xy(14.0, 10.0))
                                        .corner_radius(10.0)
                                        .background(bless_bg)
                                        .border(1.0, bless_border),
                                    )
                                    // Collector edition serial footer
                                    .push(
                                        Row::new()
                                            .width(Length::Percent(100.0))
                                            .justify_content(Justify::SpaceBetween)
                                            .align_items(Align::Center)
                                            .push(
                                                Text::new("ModelTrace Studio · 离线指纹核验")
                                                    .size(10.0)
                                                    .muted()
                                                    .nowrap(),
                                            )
                                            .push(
                                                Text::new(serial_text)
                                                    .size(10.0)
                                                    .mono()
                                                    .semibold()
                                                    .color(serial_fg)
                                                    .nowrap(),
                                            ),
                                    ),
                            )
                            .width(Length::Percent(100.0))
                            .height(Length::Px(stub_h)),
                        ),
                ),
        )
        .width(Length::Px(card_w))
        .height(Length::Px(card_h))
        .corner_radius(20.0)
        .clip(true),
    )
    .corner_radius(20.0)
    .shadow(38.0, Color::rgba(0.32, 0.09, 0.07, 0.22), 0.0, 18.0)
}

/// Exclusive personalized 2026 Keyword Card unveiled right after loading finishes
/// (and re-openable anytime from the overview strip for screenshots & sharing!).
/// Reacts seamlessly to both dataset scope switches and async OTA config updates.
pub fn annual_reveal_view(state: AppState) -> impl Widget {
    let year = state.target_year;
    let dark = state.is_dark.clone();
    let enter_sig = state.show_annual_reveal.clone();

    let card_prop = Property::derived({
        let ds = state.dataset.clone();
        let cfg = state.card_config.clone();
        let scope = state.scope.clone();
        move || {
            let cur_ds = ds.get_cloned();
            let cur_cfg = cfg.get_cloned();
            let card = AnnualKeywordCard::from_dataset_with_config(&cur_ds, year, &cur_cfg);
            let scope_note = if scope.get() == TimeScope::CurrentYear {
                format!("{} 年度模型运势签 · 岁末限定", card.year)
            } else {
                format!("全周期模型运势签 · {} 岁末限定", card.year)
            };
            (card, scope_note)
        }
    });

    let cta_bg = Property::derived({
        let dark = dark.clone();
        move || palette_for(dark.get()).festive_red
    });

    Column::new()
        .width(Length::Percent(100.0))
        .flex_grow(1.0)
        .spacing(18.0)
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .push(Dynamic::new(card_prop, {
            let dark = dark.clone();
            move |(card, scope_note): &(AnnualKeywordCard, String)| {
                AnyWidget::new(annual_collectible_card(
                    card.clone(),
                    scope_note.clone(),
                    dark.clone(),
                ))
            }
        }))
        .push(
            Column::new()
                .spacing(8.0)
                .align_items(Align::Center)
                .push(
                    Container::new(
                        Text::new("收下签卡，进入诊断面板 →")
                            .size(13.0)
                            .semibold()
                            .color(Color::WHITE)
                            .nowrap(),
                    )
                    .padding(Edges::xy(26.0, 10.0))
                    .corner_radius(999.0)
                    .background(cta_bg)
                    .shadow(16.0, Color::rgba(0.68, 0.14, 0.12, 0.28), 0.0, 6.0)
                    .on_click(move || enter_sig.set(false)),
                )
                .push(
                    Text::new("按 Enter / Esc 直接进入 · 随时可在顶部概览重温典藏签卡")
                        .size(10.5)
                        .muted()
                        .nowrap(),
                ),
        )
}

/// Compact jewel-toned miniature lacquer-foil card embedded inside the Top Overview strip
/// (stands out unmistakably as a collectible fortune card; click anytime to expand!).
pub fn overview_keyword_card(state: AppState) -> impl Widget {
    let year = state.target_year;
    let card_prop = Property::derived({
        let ds = state.dataset.clone();
        let cfg = state.card_config.clone();
        move || {
            AnnualKeywordCard::from_dataset_with_config(
                &ds.get_cloned(),
                year,
                &cfg.get_cloned(),
            )
        }
    });

    let dark = state.is_dark.clone();
    let reopen = state.show_annual_reveal.clone();

    Dynamic::new(card_prop, move |card: &AnnualKeywordCard| {
        let card = card.clone();
        let dark = dark.clone();
        let reopen_click = reopen.clone();
        let foil = card.foil_highlight();
        let (lac_tl, lac_br) = card.lacquer_gradient();

        let backdrop = Canvas::new(move |c| {
            let w = c.width();
            let h = c.height();

            c.gradient(0.0, 0.0, w, h, lac_tl, lac_br, GradientDirection::Diagonal, 12.0);

            // Smooth warm glow strictly inside the rounded card bounds (zero corner bleed)
            let gx = w * 0.76;
            let gy = h * 0.34;
            for step in 0..8 {
                let r = 64.0 - step as f32 * 6.5;
                c.circle(gx, gy, r, foil.with_alpha(0.011));
            }

            // Concentric champagne-gold fingerprint arcs radiating cleanly from bottom-right
            draw_arc_polyline(c, w - 22.0, h - 18.0, 48.0, 3.0, 4.7, 20, 0.9, foil.with_alpha(0.16));
            draw_arc_polyline(c, w - 22.0, h - 18.0, 74.0, 3.05, 4.65, 22, 0.9, foil.with_alpha(0.10));

            // Crisp outer 12px border + fine champagne-gold inner border & subtle 4-corner filigree
            c.rounded_rect(
                0.5,
                0.5,
                (w - 1.0).max(1.0),
                (h - 1.0).max(1.0),
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: foil.with_alpha(0.45),
                    border_width: 1.0,
                    corner_radius: 11.5,
                    ..Default::default()
                },
            );
            let inset = 5.5;
            c.rounded_rect(
                inset,
                inset,
                (w - inset * 2.0).max(1.0),
                (h - inset * 2.0).max(1.0),
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: foil.with_alpha(0.32),
                    border_width: 0.9,
                    corner_radius: 7.5,
                    ..Default::default()
                },
            );
            let m = inset + 3.5;
            draw_corner_filigree(c, m, m, w - m, h - m, 7.0, 1.1, foil.with_alpha(0.68));
        })
        .width(Length::Percent(100.0))
        .height(Length::Percent(100.0))
        .watch(dark.clone());

        AnyWidget::new(
            Container::new(
                Container::new(
                    Stack::new()
                        .width(Length::Percent(100.0))
                        .height(Length::Percent(100.0))
                        .push(backdrop)
                        .push(
                            Container::new(
                                Column::new()
                                    .spacing(5.0)
                                    .width(Length::Percent(100.0))
                                    .height(Length::Percent(100.0))
                                    .justify_content(Justify::SpaceBetween)
                                    .push(
                                        Row::new()
                                            .width(Length::Percent(100.0))
                                            .justify_content(Justify::SpaceBetween)
                                            .align_items(Align::Center)
                                            .push(
                                                Text::new(format!("✦ {} 年度签", card.year))
                                                    .size(10.5)
                                                    .semibold()
                                                    .color(foil)
                                                    .nowrap(),
                                            )
                                            .push(
                                                Container::new(
                                                    Text::new(card.seal)
                                                        .size(9.5)
                                                        .semibold()
                                                        .color(foil)
                                                        .nowrap(),
                                                )
                                                .padding(Edges::xy(6.0, 2.0))
                                                .corner_radius(4.0)
                                                .background(foil.with_alpha(0.15))
                                                .border(0.8, foil.with_alpha(0.62)),
                                            ),
                                    )
                                    .push(
                                        Column::new()
                                            .spacing(3.0)
                                            .push(
                                                Row::new()
                                                    .spacing(7.0)
                                                    .align_items(Align::Center)
                                                    .push(
                                                        Text::new(card.keyword)
                                                            .size(22.0)
                                                            .bold()
                                                            .color(Color::hex(0xFFF9EC))
                                                            .nowrap(),
                                                    )
                                                    .push(
                                                        Text::new(card.tag)
                                                            .size(10.5)
                                                            .medium()
                                                            .color(foil.with_alpha(0.92))
                                                            .nowrap(),
                                                    ),
                                            )
                                            .push(
                                                Text::new(card.summary)
                                                    .size(10.8)
                                                    .color(Color::hex(0xFFF3DE).with_alpha(0.88))
                                                    .max_lines(2)
                                                    .ellipsis(true),
                                            ),
                                    )
                                    .push(
                                        Container::new(
                                            Text::new(format!("✦ {}", card.short_blessing))
                                                .size(10.2)
                                                .medium()
                                                .color(foil)
                                                .truncate(),
                                        )
                                        .width(Length::Percent(100.0))
                                        .padding(Edges::xy(8.0, 4.0))
                                        .corner_radius(6.0)
                                        .background(Color::rgba(0.0, 0.0, 0.0, 0.20))
                                        .border(0.7, foil.with_alpha(0.28)),
                                    )
                                    .push(
                                        Row::new()
                                            .width(Length::Percent(100.0))
                                            .justify_content(Justify::SpaceBetween)
                                            .align_items(Align::Center)
                                            .push(
                                                Text::new(format!(
                                                    "{}活跃 · {}降智",
                                                    card.active_days_str, card.degraded_str
                                                ))
                                                .size(10.0)
                                                .color(Color::hex(0xFFF1DA).with_alpha(0.72))
                                                .nowrap(),
                                            )
                                            .push(
                                                Text::new("展开签卡 ↗")
                                                    .size(10.5)
                                                    .semibold()
                                                    .color(foil)
                                                    .nowrap(),
                                            ),
                                    ),
                            )
                            .width(Length::Percent(100.0))
                            .height(Length::Percent(100.0))
                            .padding(Edges::xy(15.0, 12.0)),
                        ),
                )
                .width(Length::Px(242.0))
                .height(Length::Percent(100.0))
                .corner_radius(12.0)
                .clip(true)
                .on_click(move || reopen_click.set(true)),
            )
            .height(Length::Percent(100.0))
            .corner_radius(12.0)
            .shadow(14.0, Color::rgba(0.36, 0.08, 0.07, 0.16), 0.0, 5.0),
        )
    })
}
