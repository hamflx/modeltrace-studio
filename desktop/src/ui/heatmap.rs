//! Interactive GitHub Contribution-Style Daily Degradation Heatmap Widget.
//!
//! Features:
//! - Responsive week-column x 7-weekday grid with month labels & Mon/Wed/Fri axis
//! - 5-level severity color ramp modulated by daily message volume
//! - Hover focus ring + auto-clamped rich floating `tooltip_card`
//! - Click any day tile to filter sessions across the workspace (click again to clear)

use wanxiang::prelude::*;

use super::palette::StudioPalette;
use super::state::AppState;
use crate::engine::{DailyRollup, SeverityLevel, is_degradation_target};

const LEFT_LABEL_W: f32 = 24.0;
const TOP_LABEL_H: f32 = 20.0;
const RIGHT_PAD: f32 = 8.0;
const BOTTOM_PAD: f32 = 6.0;

struct GridMetrics {
    cell: f32,
    gap: f32,
    origin_x: f32,
    origin_y: f32,
}

fn compute_grid_metrics(width: f32, height: f32, total_weeks: usize) -> GridMetrics {
    let weeks = total_weeks.max(1) as f32;
    let avail_w = (width - LEFT_LABEL_W - RIGHT_PAD).max(80.0);
    let avail_h = (height - TOP_LABEL_H - BOTTOM_PAD).max(56.0);
    let gap = 3.5f32;
    let max_cell_w = ((avail_w - gap * (weeks - 1.0)) / weeks).floor();
    let max_cell_h = ((avail_h - gap * 6.0) / 7.0).floor();
    let cell = max_cell_w.min(max_cell_h).clamp(9.0, 15.0);
    let grid_w = weeks * cell + (weeks - 1.0) * gap;
    // Center grid gracefully while anchoring weekday labels directly beside `origin_x`!
    let origin_x = LEFT_LABEL_W + ((avail_w - grid_w) * 0.5).max(0.0);
    let grid_h = 7.0 * cell + 6.0 * gap;
    let origin_y = TOP_LABEL_H + ((avail_h - grid_h) * 0.5).max(0.0);
    GridMetrics {
        cell,
        gap,
        origin_x,
        origin_y,
    }
}

fn hit_test_day(
    local_x: f32,
    local_y: f32,
    width: f32,
    height: f32,
    grid: &[DailyRollup],
    total_weeks: usize,
) -> Option<usize> {
    if grid.is_empty() || total_weeks == 0 {
        return None;
    }
    let m = compute_grid_metrics(width, height, total_weeks);
    let step = m.cell + m.gap;
    let rx = local_x - m.origin_x;
    let ry = local_y - m.origin_y;
    if rx < 0.0 || ry < 0.0 {
        return None;
    }
    let col = (rx / step).floor() as usize;
    let row = (ry / step).floor() as u32;
    if col >= total_weeks || row >= 7 {
        return None;
    }
    let rem_x = rx - col as f32 * step;
    let rem_y = ry - row as f32 * step;
    if rem_x > m.cell + 1.5 || rem_y > m.cell + 1.5 {
        return None;
    }
    grid.iter()
        .position(|d| d.week_col == col && d.weekday == row)
}

fn month_short(month: u32) -> &'static str {
    match month {
        1 => "1月",
        2 => "2月",
        3 => "3月",
        4 => "4月",
        5 => "5月",
        6 => "6月",
        7 => "7月",
        8 => "8月",
        9 => "9月",
        10 => "10月",
        11 => "11月",
        12 => "12月",
        _ => "",
    }
}

pub fn daily_heatmap_card(state: AppState) -> impl Widget {
    let ds_hdr = state.dataset.clone();
    let sel_day_hdr = state.selected_day.clone();
    let sel_day_clear = state.selected_day.clone();
    let sel_day_vis = state.selected_day.clone();

    let header_subtitle = Property::derived(move || {
        let ds = ds_hdr.get_cloned();
        if let Some(day) = sel_day_hdr.get_cloned() {
            format!("已筛选日期: {day}  ·  点击方块可取消")
        } else {
            format!(
                "近 {} 周活跃 {} 天 · 点击任意日期下钻当日会话",
                ds.total_weeks, ds.stats.active_days
            )
        }
    });

    let ds_draw = state.dataset.clone();
    let hov_draw = state.hovered_day_idx.clone();
    let sel_draw = state.selected_day.clone();

    let ds_move = state.dataset.clone();
    let hov_move = state.hovered_day_idx.clone();
    let hov_leave = state.hovered_day_idx.clone();

    let ds_click = state.dataset.clone();
    let sel_click = state.selected_day.clone();
    let state_click = state.clone();

    let canvas = Canvas::new(move |c| {
        let ds = ds_draw.get_cloned();
        let pal = StudioPalette::from_theme(&c.theme());
        let grid = &ds.daily_grid;
        let total_weeks = ds.total_weeks.max(1);
        let m = compute_grid_metrics(c.width(), c.height(), total_weeks);
        let step = m.cell + m.gap;
        let radius = (m.cell * 0.24).clamp(2.0, 3.5);

        // 1. Weekday labels directly hugging the left edge of the heatmap grid!
        let axis_cfg = TextConfig {
            font_size: 10.0,
            line_height_ratio: 1.2,
            weight: FontWeight::Medium,
            family: FontFamily::SansSerif,
            align: TextAlign::Right,
            wrap: false,
            ..Default::default()
        };
        let label_x = (m.origin_x - LEFT_LABEL_W).max(0.0);
        for &(row, lbl) in &[(0u32, "一"), (2, "三"), (4, "五"), (6, "日")] {
            let y = m.origin_y + row as f32 * step + (m.cell - 11.0) * 0.5;
            c.text_styled(lbl, label_x, y, LEFT_LABEL_W - 6.0, &axis_cfg, pal.text_muted);
        }

        // 2. Month headers along top (avoiding collisions)
        let month_cfg = TextConfig {
            font_size: 10.5,
            line_height_ratio: 1.2,
            weight: FontWeight::Medium,
            family: FontFamily::SansSerif,
            wrap: false,
            ..Default::default()
        };
        let mut last_month = 0u32;
        let mut last_label_x = -100.0f32;
        for d in grid {
            if d.weekday == 0 {
                if let Some(m_num) = d.date.get(5..7).and_then(|s| s.parse::<u32>().ok()) {
                    let x = m.origin_x + d.week_col as f32 * step;
                    if m_num != last_month && x - last_label_x >= 28.0 {
                        c.text_styled(month_short(m_num), x, 2.0, 40.0, &month_cfg, pal.text_muted);
                        last_month = m_num;
                        last_label_x = x;
                    }
                }
            }
        }

        // 3. Heatmap tiles
        let hovered_idx = hov_draw.get();
        let selected_day = sel_draw.get_cloned();

        for (idx, d) in grid.iter().enumerate() {
            let x = m.origin_x + d.week_col as f32 * step;
            let y = m.origin_y + d.weekday as f32 * step;
            let fill = pal.heatmap_tile_color(d.severity, d.message_count);
            let is_selected = selected_day.as_deref() == Some(d.date.as_str());
            let is_hovered = hovered_idx == Some(idx);

            let (border_color, border_width) = if is_selected {
                (pal.accent, 1.8)
            } else if is_hovered {
                (pal.text_primary.with_alpha(0.85), 1.4)
            } else if d.message_count == 0 {
                if pal.is_dark {
                    (Color::TRANSPARENT, 0.0)
                } else {
                    (pal.border_inner, 0.6)
                }
            } else {
                (Color::TRANSPARENT, 0.0)
            };

            c.rounded_rect(
                x,
                y,
                m.cell,
                m.cell,
                &BoxStyle {
                    background: fill,
                    border_color,
                    border_width,
                    corner_radius: radius,
                    ..Default::default()
                },
            );
        }

        // 4. Floating tooltip card for hovered day
        if let Some(idx) = hovered_idx {
            if let Some(d) = grid.get(idx) {
                let cx = m.origin_x + d.week_col as f32 * step + m.cell * 0.5;
                let cy = m.origin_y + d.weekday as f32 * step + m.cell * 0.5;
                let sev_col = pal.severity_color(d.severity);
                if d.message_count == 0 {
                    c.tooltip_card(
                        cx,
                        cy,
                        &d.date,
                        &[("状态", "当日无会话记录", pal.text_muted)],
                    );
                } else {
                    let s_counts = format!("{} 个会话 · {} 条消息", d.session_count, d.message_count);
                    let risk_str = format!("最高 {:.2}σ（日均 {:.2}σ）", d.peak_risk, d.avg_risk);
                    let model_str = if !d.predicted_model.is_empty()
                        && d.predicted_model != "unknown"
                        && d.predicted_model != d.dominant_model
                        && d.severity >= SeverityLevel::Warning
                        && is_degradation_target(&d.dominant_model, &d.predicted_model)
                    {
                        format!("声明 {} → 更像 {}", d.dominant_model, d.predicted_model)
                    } else if !d.dominant_model.is_empty() {
                        format!("符合 {}", d.dominant_model)
                    } else {
                        "—".to_string()
                    };
                    let deg_str = format!(
                        "降智 {} · 偏移 {} · 正常 {}",
                        d.degraded_sessions, d.warning_sessions, d.healthy_sessions
                    );
                    c.tooltip_card(
                        cx,
                        cy,
                        &format!("{}  ·  {}", d.date, d.severity.label_zh()),
                        &[
                            ("当日记录", &s_counts, pal.text_primary),
                            ("风格偏离", &risk_str, sev_col),
                            ("会话分布", &deg_str, pal.text_secondary),
                            ("模型判断", &model_str, pal.accent),
                        ],
                    );
                }
            }
        }
    })
    .width(Length::Percent(100.0))
    .height(Length::Px(130.0))
    .cursor(CursorIcon::Pointer)
    .watch(state.dataset.clone())
    .watch(state.hovered_day_idx.clone())
    .watch(state.selected_day.clone())
    .on_pointer_move(move |lx, ly, rect| {
        let ds = ds_move.get_cloned();
        let hit = hit_test_day(lx, ly, rect.width, rect.height, &ds.daily_grid, ds.total_weeks);
        hov_move.set_if_changed(hit);
    })
    .on_hover(move |inside| {
        if !inside {
            hov_leave.set_if_changed(None);
        }
    })
    .on_click_at(move |lx, ly, rect| {
        let ds = ds_click.get_cloned();
        if let Some(idx) =
            hit_test_day(lx, ly, rect.width, rect.height, &ds.daily_grid, ds.total_weeks)
        {
            if let Some(d) = ds.daily_grid.get(idx) {
                if d.message_count > 0 {
                    let cur = sel_click.get_cloned();
                    if cur.as_deref() == Some(d.date.as_str()) {
                        sel_click.set(None);
                    } else {
                        sel_click.set(Some(d.date.clone()));
                        // Auto-select the highest-risk session from that day!
                        let filtered = state_click.filtered_session_indices();
                        if let Some(&first_idx) = filtered.first() {
                            if let Some(s) = ds.sessions.get(first_idx) {
                                state_click.select_session(s.id.clone());
                            }
                        }
                    }
                }
            }
        }
    });

    // Explicit readable legend swatches
    let legend_item = |level: SeverityLevel, lbl: &'static str| {
        Row::new()
            .spacing(4.0)
            .align_items(Align::Center)
            .push(legend_swatch(level, 12, state.is_dark.clone()))
            .push(Text::new(lbl).size(10.5).muted().nowrap())
    };
    let legend = Row::new()
        .spacing(10.0)
        .align_items(Align::Center)
        .push(legend_item(SeverityLevel::Healthy, "正常"))
        .push(legend_item(SeverityLevel::Mild, "波动"))
        .push(legend_item(SeverityLevel::Warning, "偏移"))
        .push(legend_item(SeverityLevel::Degraded, "降智"));

    let clear_day_btn = Dynamic::new(
        Property::derived(move || sel_day_vis.get_cloned().is_some()),
        move |has_day| {
            if *has_day {
                let clear_sig = sel_day_clear.clone();
                AnyWidget::new(
                    Button::new("清除日期")
                        .ghost()
                        .font_size(11.5)
                        .padding(Edges::xy(8.0, 2.0))
                        .on_click(move || clear_sig.set(None)),
                )
            } else {
                AnyWidget::new(Empty)
            }
        },
    );

    Container::new(
        Column::new()
            .spacing(6.0)
            .width(Length::Percent(100.0))
            .push(
                Row::new()
                    .width(Length::Percent(100.0))
                    .height(Length::Px(24.0))
                    .flex_shrink(0.0)
                    .justify_content(Justify::SpaceBetween)
                    .align_items(Align::Center)
                    .spacing(10.0)
                    .push(
                        Row::new()
                            .height(Length::Px(24.0))
                            .spacing(10.0)
                            .align_items(Align::Center)
                            .push(Text::new("每日降智概览").size(13.5).semibold().nowrap())
                            .push(Text::new(header_subtitle).size(11.5).secondary().truncate())
                            .push(clear_day_btn),
                    )
                    .push(legend),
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
    .flex_grow(1.0)
}

fn legend_swatch(level: SeverityLevel, msg_count: usize, is_dark: Signal<bool>) -> impl Widget {
    let bg = Property::derived(move || {
        let t = if is_dark.get() {
            super::palette::studio_dark_theme()
        } else {
            super::palette::studio_light_theme()
        };
        StudioPalette::from_theme(&t).heatmap_tile_color(level, msg_count)
    });
    Tooltip::new(
        Container::empty()
            .width(Length::Px(11.0))
            .height(Length::Px(11.0))
            .corner_radius(3.0)
            .background(bg),
        if msg_count == 0 {
            "无活动记录"
        } else {
            level.label_zh()
        },
    )
}
