//! Interactive Per-Session Segment Degradation Timeline Chart.
//!
//! Renders multi-segment / per-day / per-turn degradation curves with:
//! - Semantic threshold bands (Healthy < 2.0σ | Warning 2.0–3.0σ | Degraded >= 3.0σ)
//! - Smooth vertical gradient area fill under the Risk curve
//! - Optional stateful CUSUM drift overlay curve (dashed purple)
//! - Interactive hover crosshair + auto-clamped floating tooltip card
//! - Click any segment node to isolate & jump directly to its messages below

use wanxiang::prelude::*;

use super::palette::StudioPalette;
use super::state::{AppState, MessageFilter};
use crate::engine::{SegmentAnalysis, SegmentMode};

const PAD_L: f32 = 42.0;
const PAD_R: f32 = 36.0;
const PAD_T: f32 = 16.0;
const PAD_B: f32 = 28.0;

fn segment_x(idx: usize, count: usize, plot_x: f32, plot_w: f32) -> f32 {
    if count <= 1 {
        plot_x + plot_w * 0.5
    } else {
        let inset = 14.0f32.min(plot_w * 0.08);
        let usable = (plot_w - inset * 2.0).max(1.0);
        plot_x + inset + (idx as f32 / (count - 1) as f32) * usable
    }
}

fn risk_to_y(risk: f64, y_max: f64, plot_y: f32, plot_h: f32) -> f32 {
    let frac = (risk / y_max.max(1.0)).clamp(0.0, 1.0) as f32;
    plot_y + plot_h * (1.0 - frac)
}

fn hit_test_segment(
    local_x: f32,
    local_y: f32,
    width: f32,
    height: f32,
    segs: &[SegmentAnalysis],
) -> Option<usize> {
    if segs.is_empty() {
        return None;
    }
    let plot_x = PAD_L;
    let plot_y = PAD_T;
    let plot_w = (width - PAD_L - PAD_R).max(40.0);
    let plot_h = (height - PAD_T - PAD_B).max(40.0);
    if local_x < plot_x - 10.0
        || local_x > plot_x + plot_w + 10.0
        || local_y < plot_y - 6.0
        || local_y > plot_y + plot_h + 10.0
    {
        return None;
    }

    let mut best_idx = 0usize;
    let mut best_dist = f32::INFINITY;
    for i in 0..segs.len() {
        let sx = segment_x(i, segs.len(), plot_x, plot_w);
        let d = (local_x - sx).abs();
        if d < best_dist {
            best_dist = d;
            best_idx = i;
        }
    }
    Some(best_idx)
}

pub fn session_segment_chart_card(state: AppState) -> impl Widget {
    let mode_sig = state.segment_mode.clone();
    let mode_tab = state.segment_mode.clone();

    let mode_pill = |target: SegmentMode, state_ref: &AppState| {
        let cur = state_ref.segment_mode.clone();
        let cur_click = state_ref.segment_mode.clone();
        let clear_sel = state_ref.selected_segment_idx.clone();
        let clear_hov = state_ref.hovered_segment_idx.clone();
        let mf = state_ref.message_filter.clone();
        let is_dark = state_ref.is_dark.clone();

        let bg = Property::derived(move || {
            let t = if is_dark.get() {
                super::palette::studio_dark_theme()
            } else {
                super::palette::studio_light_theme()
            };
            let pal = StudioPalette::from_theme(&t);
            if cur.get() == target {
                pal.accent_soft
            } else {
                Color::TRANSPARENT
            }
        });
        let fg = Property::derived({
            let cur = state_ref.segment_mode.clone();
            let is_dark = state_ref.is_dark.clone();
            move || {
                let t = if is_dark.get() {
                    super::palette::studio_dark_theme()
                } else {
                    super::palette::studio_light_theme()
                };
                let pal = StudioPalette::from_theme(&t);
                if cur.get() == target {
                    pal.accent
                } else {
                    pal.text_secondary
                }
            }
        });

        Container::new(
            Text::new(target.label())
                .size(11.5)
                .weight(FontWeight::Medium)
                .color(fg)
                .nowrap(),
        )
        .padding(Edges::xy(9.0, 4.0))
        .corner_radius(6.0)
        .background(bg)
        .on_click(move || {
            cur_click.set_if_changed(target);
            clear_sel.set(None);
            clear_hov.set(None);
            if mf.get() == MessageFilter::SelectedSegment {
                mf.set(MessageFilter::All);
            }
        })
    };

    let cusum_toggle_bg = Property::derived({
        let show = state.show_cusum_overlay.clone();
        let dark = state.is_dark.clone();
        move || {
            let t = if dark.get() {
                super::palette::studio_dark_theme()
            } else {
                super::palette::studio_light_theme()
            };
            let pal = StudioPalette::from_theme(&t);
            if show.get() {
                pal.cusum.with_alpha(0.18)
            } else {
                Color::TRANSPARENT
            }
        }
    });
    let cusum_toggle_fg = Property::derived({
        let show = state.show_cusum_overlay.clone();
        let dark = state.is_dark.clone();
        move || {
            let t = if dark.get() {
                super::palette::studio_dark_theme()
            } else {
                super::palette::studio_light_theme()
            };
            let pal = StudioPalette::from_theme(&t);
            if show.get() {
                pal.cusum
            } else {
                pal.text_muted
            }
        }
    });
    let show_cusum_click = state.show_cusum_overlay.clone();
    let cusum_btn = Container::new(
        Text::new("持续漂移线")
            .size(11.5)
            .weight(FontWeight::Medium)
            .color(cusum_toggle_fg)
            .nowrap(),
    )
    .padding(Edges::xy(8.0, 4.0))
    .corner_radius(6.0)
    .background(cusum_toggle_bg)
    .on_click(move || show_cusum_click.update(|v| *v = !*v));

    // Selection indicator chip or one-click Jump-to-Changepoint button in chart header
    let sel_banner = Dynamic::new(
        Property::derived({
            let det = state.selected_session_detail.clone();
            let seg_sel = state.selected_segment_idx.clone();
            let mode = mode_sig.clone();
            move || -> (Option<String>, Option<(usize, String)>) {
                let Some(sess) = det.get_cloned() else {
                    return (None, None);
                };
                let segs = sess.segments(mode.get());
                let locked = seg_sel
                    .get()
                    .and_then(|sidx| segs.get(sidx))
                    .map(|seg| {
                        format!(
                            "已锁定 {} (消息 #{}–#{})",
                            seg.label,
                            seg.msg_start_idx + 1,
                            seg.msg_end_idx + 1
                        )
                    });
                let cp = segs
                    .iter()
                    .enumerate()
                    .find(|(_, s)| s.cusum >= 5.5 || s.status == crate::engine::SeverityLevel::Degraded)
                    .map(|(i, s)| (i, s.label.clone()));
                (locked, cp)
            }
        }),
        {
            let clear_seg = state.selected_segment_idx.clone();
            let mf = state.message_filter.clone();
            let st_jump = state.clone();
            let dark = state.is_dark.clone();
            move |(opt_lbl, opt_cp)| {
                if let Some(lbl) = opt_lbl {
                    let clear_seg = clear_seg.clone();
                    let mf = mf.clone();
                    let bg = Property::derived({
                        let dark = dark.clone();
                        move || {
                            let t = if dark.get() {
                                super::palette::studio_dark_theme()
                            } else {
                                super::palette::studio_light_theme()
                            };
                            StudioPalette::from_theme(&t).accent_soft
                        }
                    });
                    AnyWidget::new(
                        Row::new()
                            .spacing(6.0)
                            .align_items(Align::Center)
                            .push(
                                Container::new(Text::new(lbl.clone()).size(11.0).accent().nowrap())
                                    .padding(Edges::xy(8.0, 3.0))
                                    .corner_radius(999.0)
                                    .background(bg),
                            )
                            .push(
                                Button::new("查看全部消息")
                                    .ghost()
                                    .font_size(11.0)
                                    .padding(Edges::xy(6.0, 3.0))
                                    .on_click(move || {
                                        clear_seg.set(None);
                                        mf.set(MessageFilter::All);
                                    }),
                            ),
                    )
                } else if let Some((cp_idx, cp_lbl)) = opt_cp {
                    let st_click = st_jump.clone();
                    let cp_idx = *cp_idx;
                    let bg = Property::derived({
                        let dark = dark.clone();
                        move || {
                            let t = if dark.get() {
                                super::palette::studio_dark_theme()
                            } else {
                                super::palette::studio_light_theme()
                            };
                            StudioPalette::from_theme(&t).degraded_soft
                        }
                    });
                    let fg = Property::derived({
                        let dark = dark.clone();
                        move || {
                            let t = if dark.get() {
                                super::palette::studio_dark_theme()
                            } else {
                                super::palette::studio_light_theme()
                            };
                            StudioPalette::from_theme(&t).degraded
                        }
                    });
                    AnyWidget::new(
                        Container::new(
                            Text::new(format!("定位降智起点 {cp_lbl} →"))
                                .size(11.0)
                                .semibold()
                                .color(fg)
                                .nowrap(),
                        )
                        .padding(Edges::xy(8.0, 3.0))
                        .corner_radius(999.0)
                        .background(bg)
                        .on_click(move || st_click.toggle_segment_selection(cp_idx)),
                    )
                } else {
                    AnyWidget::new(
                        Text::new("点击任意段节点可定位对应消息")
                            .size(11.0)
                            .muted()
                            .nowrap(),
                    )
                }
            }
        },
    );

    let det_draw = state.selected_session_detail.clone();
    let mode_draw = mode_tab.clone();
    let cusum_draw = state.show_cusum_overlay.clone();
    let hov_draw = state.hovered_segment_idx.clone();
    let sel_draw = state.selected_segment_idx.clone();

    let det_move = state.selected_session_detail.clone();
    let mode_move = state.segment_mode.clone();
    let hov_move = state.hovered_segment_idx.clone();
    let hov_leave = state.hovered_segment_idx.clone();

    let det_click = state.selected_session_detail.clone();
    let mode_click = state.segment_mode.clone();
    let state_click = state.clone();

    let canvas = Canvas::new(move |c| {
        let pal = StudioPalette::from_theme(&c.theme());
        let Some(sess) = det_draw.get_cloned() else {
            return;
        };
        let segs = sess.segments(mode_draw.get());
        let w = c.width();
        let h = c.height();
        let plot_x = PAD_L;
        let plot_y = PAD_T;
        let plot_w = (w - PAD_L - PAD_R).max(40.0);
        let plot_h = (h - PAD_T - PAD_B).max(40.0);
        let baseline_y = plot_y + plot_h;

        if segs.is_empty() {
            c.text(
                "当前会话暂无可分段文本",
                plot_x + 12.0,
                plot_y + plot_h * 0.45,
                12.5,
                pal.text_muted,
            );
            return;
        }

        // Align CUSUM's 5.5 alarm threshold identically with the 3.5σ red degradation line!
        // Thus whenever EITHER the solid single-segment curve OR the dashed cumulative drift
        // curve rises above the red threshold line, the user visually sees WHY it is Degraded.
        let cusum_to_y_sigma = |c_val: f64| (c_val / 5.5) * 3.5;
        let max_risk = segs.iter().map(|s| s.risk).fold(0.0f64, f64::max);
        let max_cusum_y = if cusum_draw.get() {
            segs.iter()
                .map(|s| cusum_to_y_sigma(s.cusum))
                .fold(0.0f64, f64::max)
                .min(7.2)
        } else {
            0.0
        };
        let y_max = (max_risk.max(max_cusum_y) * 1.15).max(4.5).ceil().min(8.0);

        // 1. Subtle semantic threshold background bands
        let y_warn = risk_to_y(2.6, y_max, plot_y, plot_h);
        let y_deg = risk_to_y(3.5, y_max, plot_y, plot_h);

        // Degraded danger zone (>= 3.5σ)
        c.rect(
            plot_x,
            plot_y,
            plot_w,
            (y_deg - plot_y).max(0.0),
            pal.degraded.with_alpha(if pal.is_dark { 0.055 } else { 0.055 }),
        );
        // Warning band (2.6..3.5σ)
        c.rect(
            plot_x,
            y_deg,
            plot_w,
            (y_warn - y_deg).max(0.0),
            pal.warning.with_alpha(if pal.is_dark { 0.04 } else { 0.045 }),
        );
        // Healthy band (0..2.6σ)
        c.rect(
            plot_x,
            y_warn,
            plot_w,
            (baseline_y - y_warn).max(0.0),
            pal.healthy.with_alpha(if pal.is_dark { 0.02 } else { 0.025 }),
        );

        // 2. Horizontal grid lines & left Y-axis ticks
        let y_tick_cfg = TextConfig {
            font_size: 10.0,
            line_height_ratio: 1.2,
            weight: FontWeight::Medium,
            family: FontFamily::Monospace,
            align: TextAlign::Right,
            wrap: false,
            ..Default::default()
        };
        let ticks = [0.0, 1.0, 2.6, 3.5, y_max];
        for &tv in &ticks {
            if tv > y_max + 0.01 {
                continue;
            }
            let ty = risk_to_y(tv, y_max, plot_y, plot_h);
            let (col, dashed) = if (tv - 3.5).abs() < 0.05 {
                (pal.degraded.with_alpha(if pal.is_dark { 0.28 } else { 0.48 }), true)
            } else if (tv - 2.6).abs() < 0.05 {
                (pal.warning.with_alpha(if pal.is_dark { 0.24 } else { 0.44 }), true)
            } else {
                (pal.chart_grid, false)
            };
            if dashed {
                c.dashed_line(plot_x, ty, plot_x + plot_w, ty, 1.0, 5.0, 4.0, col);
            } else {
                c.line(plot_x, ty, plot_x + plot_w, ty, 1.0, col);
            }
            let lbl = if (tv - tv.round()).abs() < 0.05 {
                format!("{tv:.0}σ")
            } else {
                format!("{tv:.1}σ")
            };
            c.text_styled(&lbl, 2.0, ty - 6.0, PAD_L - 8.0, &y_tick_cfg, pal.text_muted);
        }

        // Right threshold micro-labels
        let thresh_cfg = TextConfig {
            font_size: 9.5,
            line_height_ratio: 1.15,
            weight: FontWeight::Medium,
            family: FontFamily::SansSerif,
            wrap: false,
            ..Default::default()
        };
        c.text_styled(
            "降智",
            plot_x + plot_w + 5.0,
            y_deg - 6.0,
            PAD_R - 4.0,
            &thresh_cfg,
            pal.degraded.with_alpha(0.85),
        );
        c.text_styled(
            "偏移",
            plot_x + plot_w + 5.0,
            y_warn - 6.0,
            PAD_R - 4.0,
            &thresh_cfg,
            pal.warning.with_alpha(0.85),
        );

        // 3. Contiguous degraded-period vertical tint + selected highlight column
        if segs.len() >= 2 {
            let slot_step = (segment_x(1, segs.len(), plot_x, plot_w)
                - segment_x(0, segs.len(), plot_x, plot_w))
            .abs();
            for (i, seg) in segs.iter().enumerate() {
                if seg.status == crate::engine::SeverityLevel::Degraded {
                    let sx = segment_x(i, segs.len(), plot_x, plot_w);
                    let x0 = (sx - slot_step * 0.5).max(plot_x);
                    let x1 = (sx + slot_step * 0.5).min(plot_x + plot_w);
                    if x1 > x0 {
                        c.rect(
                            x0,
                            plot_y,
                            x1 - x0,
                            plot_h,
                            pal.degraded.with_alpha(if pal.is_dark { 0.075 } else { 0.065 }),
                        );
                    }
                }
            }
        }
        let selected_idx = sel_draw.get();
        let hovered_idx = hov_draw.get();
        if let Some(si) = selected_idx.filter(|&i| i < segs.len()) {
            let sx = segment_x(si, segs.len(), plot_x, plot_w);
            let col_w = if segs.len() > 1 {
                (plot_w / segs.len() as f32).clamp(16.0, 38.0)
            } else {
                34.0
            };
            c.rounded_rect(
                sx - col_w * 0.5,
                plot_y,
                col_w,
                plot_h,
                &BoxStyle {
                    background: pal.accent.with_alpha(0.12),
                    border_color: pal.accent.with_alpha(0.35),
                    border_width: 1.0,
                    corner_radius: 4.0,
                    ..Default::default()
                },
            );
        }

        // 4. Build point arrays
        let risk_pts: Vec<(f32, f32)> = segs
            .iter()
            .enumerate()
            .map(|(i, s)| {
                (
                    segment_x(i, segs.len(), plot_x, plot_w),
                    risk_to_y(s.risk, y_max, plot_y, plot_h),
                )
            })
            .collect();

        // Gradient area fill & primary Risk curve (clipped cleanly to plot rect)
        let primary_color = if max_risk >= 3.5 {
            pal.degraded
        } else if max_risk >= 2.6 {
            pal.warning
        } else {
            pal.healthy
        };

        c.with_clip(plot_x, plot_y, plot_w, plot_h, |sub| {
            if risk_pts.len() >= 2 {
                sub.area_fill(
                    &risk_pts,
                    baseline_y,
                    primary_color.with_alpha(if pal.is_dark { 0.30 } else { 0.22 }),
                    primary_color.with_alpha(0.01),
                );
            } else if let Some(&(px, py)) = risk_pts.first() {
                sub.rounded_rect(
                    px - 14.0,
                    py,
                    28.0,
                    (baseline_y - py).max(4.0),
                    &BoxStyle {
                        background: primary_color.with_alpha(0.35),
                        corner_radius: 4.0,
                        ..Default::default()
                    },
                );
            }

            // Optional continuous-drift curve (normalized so 5.5 alarm == 3.5σ red line!)
            if cusum_draw.get() && segs.len() >= 2 {
                let cusum_pts: Vec<(f32, f32)> = segs
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        (
                            segment_x(i, segs.len(), plot_x, plot_w),
                            risk_to_y(cusum_to_y_sigma(s.cusum), y_max, plot_y, plot_h),
                        )
                    })
                    .collect();
                for win in cusum_pts.windows(2) {
                    sub.dashed_line(
                        win[0].0,
                        win[0].1,
                        win[1].0,
                        win[1].1,
                        1.8,
                        5.0,
                        3.5,
                        pal.cusum.with_alpha(0.90),
                    );
                }
            }

            // Segment-colored line segments for smooth green -> amber -> red transitions!
            for i in 0..risk_pts.len().saturating_sub(1) {
                let worst = segs[i].status.max(segs[i + 1].status);
                let seg_col = pal.severity_color(worst);
                sub.line(
                    risk_pts[i].0,
                    risk_pts[i].1,
                    risk_pts[i + 1].0,
                    risk_pts[i + 1].1,
                    2.3,
                    seg_col,
                );
            }
        });

        // 5. Data point rings
        for (i, &(px, py)) in risk_pts.iter().enumerate() {
            let col = pal.severity_color(segs[i].status);
            let is_sel = selected_idx == Some(i);
            let is_hov = hovered_idx == Some(i);
            if is_sel || is_hov {
                c.circle(px, py, if is_sel { 9.0 } else { 7.5 }, col.with_alpha(0.24));
            }
            let r = if is_sel {
                5.2
            } else if is_hov {
                4.8
            } else if segs.len() > 26 {
                2.8
            } else {
                3.8
            };
            c.ring(px, py, r, 1.8, pal.bg_card, col);
        }

        // 6. X-axis labels (intelligently decimated so they never overlap)
        let x_cfg = TextConfig {
            font_size: 10.0,
            line_height_ratio: 1.2,
            weight: FontWeight::Normal,
            family: FontFamily::Monospace,
            align: TextAlign::Center,
            wrap: false,
            ..Default::default()
        };
        let max_labels = ((plot_w / 62.0).floor() as usize).max(2);
        let step_lbl = (segs.len() + max_labels - 1) / max_labels;
        for (i, seg) in segs.iter().enumerate() {
            if i % step_lbl == 0 || i + 1 == segs.len() {
                let px = segment_x(i, segs.len(), plot_x, plot_w);
                let col = if selected_idx == Some(i) {
                    pal.accent
                } else {
                    pal.text_muted
                };
                c.text_styled(&seg.label, px - 32.0, baseline_y + 7.0, 64.0, &x_cfg, col);
            }
        }

        // Subtle inline legend inside top-left of plot area so users instantly read both curves
        let leg_cfg = TextConfig {
            font_size: 10.0,
            line_height_ratio: 1.2,
            weight: FontWeight::Medium,
            family: FontFamily::SansSerif,
            wrap: false,
            ..Default::default()
        };
        let leg_y = plot_y + 4.0;
        c.line(plot_x + 8.0, leg_y + 5.5, plot_x + 20.0, leg_y + 5.5, 2.2, primary_color);
        c.text_styled("单段偏离", plot_x + 24.0, leg_y, 56.0, &leg_cfg, pal.text_muted);
        if cusum_draw.get() && segs.len() >= 2 {
            c.dashed_line(
                plot_x + 80.0,
                leg_y + 5.5,
                plot_x + 94.0,
                leg_y + 5.5,
                1.8,
                3.5,
                2.5,
                pal.cusum.with_alpha(0.9),
            );
            c.text_styled(
                "持续漂移（跨红线即判定降智）",
                plot_x + 98.0,
                leg_y,
                180.0,
                &leg_cfg,
                pal.text_muted,
            );
        }

        // 7. Hover vertical crosshair + plain-language, contradiction-free tooltip card
        if let Some(hi) = hovered_idx.filter(|&i| i < segs.len()) {
            let seg = &segs[hi];
            let (px, py) = risk_pts[hi];
            c.dashed_line(
                px,
                plot_y,
                px,
                baseline_y,
                1.0,
                3.0,
                3.0,
                pal.text_secondary.with_alpha(0.55),
            );

            let sev_col = pal.severity_color(seg.status);
            let verdict_str = if seg.status == crate::engine::SeverityLevel::Degraded {
                if seg.risk >= 3.5 {
                    "高危降智（单段强异常）".to_string()
                } else if seg.cusum >= 5.5 {
                    "高危降智（持续漂移中）".to_string()
                } else {
                    "高危降智（紧接降智段延续）".to_string()
                }
            } else {
                seg.status.label_zh().to_string()
            };
            let single_risk_str = if seg.status == crate::engine::SeverityLevel::NoData {
                "文本过短，暂不评估".to_string()
            } else {
                format!("{:.2}σ（偏移线 2.6σ / 降智线 3.5σ）", seg.risk)
            };
            let cusum_str = if seg.cusum >= 5.5 {
                format!("{:.2} / 5.5（已超告警线）", seg.cusum)
            } else if seg.cusum >= 4.0 {
                format!("{:.2} / 5.5（接近告警线）", seg.cusum)
            } else if seg.cusum >= 2.0 {
                format!("{:.2} / 5.5（累积上升中）", seg.cusum)
            } else {
                format!("{:.2} / 5.5（平稳）", seg.cusum)
            };
            let model_str = if seg.top_model != "unknown"
                && seg.top_model != seg.expected_model
                && seg.status >= crate::engine::SeverityLevel::Warning
                && crate::engine::is_degradation_target(&seg.expected_model, &seg.top_model)
            {
                format!("更像 {}（声明 {}）", seg.top_model, seg.expected_model)
            } else {
                format!("符合 {}", seg.expected_model)
            };
            let msg_range = format!(
                "#{}–#{}（{}条 · {}字）",
                seg.msg_start_idx + 1,
                seg.msg_end_idx + 1,
                seg.message_count,
                seg.text_chars
            );
            let tier0_str = match (seg.r_out, seg.z0_rate) {
                (Some(ro), Some(z0)) => {
                    format!("思考占比 {:.0}% · 零思考 {:.0}%", ro * 100.0, z0 * 100.0)
                }
                (Some(ro), None) => format!("思考占比 {:.0}%", ro * 100.0),
                (None, Some(z0)) => format!("零思考 {:.0}%", z0 * 100.0),
                (None, None) => format!("工具 {} 次（{} 异常）", seg.tool_calls, seg.tool_bugs),
            };
            let markers_str = if seg.top_markers.is_empty() {
                "—".to_string()
            } else {
                let pos: Vec<String> = seg
                    .top_markers
                    .iter()
                    .filter(|m| m.weight >= 0.0)
                    .take(4)
                    .map(|m| format!("「{}」", m.token))
                    .collect();
                if pos.is_empty() {
                    "—".to_string()
                } else {
                    pos.join(" ")
                }
            };

            c.tooltip_card(
                px,
                py,
                &format!("{}  ·  {}", seg.label, seg.day),
                &[
                    ("判定结论", &verdict_str, sev_col),
                    ("单段偏离", &single_risk_str, pal.text_primary),
                    ("持续漂移", &cusum_str, pal.cusum),
                    ("风格判断", &model_str, pal.accent),
                    ("思考 / 工具", &tier0_str, pal.r_out),
                    ("消息范围", &msg_range, pal.text_secondary),
                    ("偏多用词", &markers_str, pal.text_secondary),
                ],
            );
        }
    })
    .width(Length::Percent(100.0))
    .height(Length::Px(168.0))
    .cursor(CursorIcon::Pointer)
    .watch(state.selected_session_detail.clone())
    .watch(state.segment_mode.clone())
    .watch(state.show_cusum_overlay.clone())
    .watch(state.hovered_segment_idx.clone())
    .watch(state.selected_segment_idx.clone())
    .on_pointer_move(move |lx, ly, rect| {
        let hit = det_move.get_cloned().and_then(|sess| {
            hit_test_segment(lx, ly, rect.width, rect.height, sess.segments(mode_move.get()))
        });
        hov_move.set_if_changed(hit);
    })
    .on_hover(move |inside| {
        if !inside {
            hov_leave.set_if_changed(None);
        }
    })
    .on_click_at(move |lx, ly, rect| {
        if let Some(sess) = det_click.get_cloned() {
            if let Some(idx) = hit_test_segment(
                lx,
                ly,
                rect.width,
                rect.height,
                sess.segments(mode_click.get()),
            ) {
                state_click.toggle_segment_selection(idx);
            }
        }
    });

    Container::new(
        Column::new()
            .spacing(8.0)
            .width(Length::Percent(100.0))
            .push(
                Row::new()
                    .width(Length::Percent(100.0))
                    .height(Length::Px(26.0))
                    .flex_shrink(0.0)
                    .justify_content(Justify::SpaceBetween)
                    .align_items(Align::Center)
                    .spacing(8.0)
                    .push(
                        Row::new()
                            .height(Length::Px(26.0))
                            .spacing(10.0)
                            .align_items(Align::Center)
                            .push(Text::new("分段降智曲线").size(13.5).semibold().nowrap())
                            .push(sel_banner),
                    )
                    .push(
                        Row::new()
                            .spacing(4.0)
                            .align_items(Align::Center)
                            .push(mode_pill(SegmentMode::Windowed, &state))
                            .push(mode_pill(SegmentMode::Daily, &state))
                            .push(mode_pill(SegmentMode::PerTurn, &state))
                            .push(cusum_btn),
                    ),
            )
            .push(canvas),
    )
    .surface()
    .padding(Edges::xy(14.0, 10.0))
    .corner_radius(10.0)
    .border(1.0, Property::derived({
        let dark = state.is_dark.clone();
        move || {
            let t = if dark.get() {
                super::palette::studio_dark_theme()
            } else {
                super::palette::studio_light_theme()
            };
            StudioPalette::from_theme(&t).border
        }
    }))
    .flex_shrink(0.0)
    .width(Length::Percent(100.0))
}
