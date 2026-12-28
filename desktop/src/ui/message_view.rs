//! Right Pane: Session Diagnostic Header + Segment Degradation Chart + Per-Message Breakdown.

use wanxiang::prelude::*;

use super::palette::{StudioPalette, studio_dark_theme, studio_light_theme};
use super::segment_chart::session_segment_chart_card;
use super::state::{AppState, MessageFilter};
use crate::engine::{
    FeatureAttribution, MessageAnalysis, SegmentMode, SessionAnalysis, SeverityLevel,
    is_degradation_target,
};

fn palette_for(is_dark: bool) -> StudioPalette {
    let t = if is_dark {
        studio_dark_theme()
    } else {
        studio_light_theme()
    };
    StudioPalette::from_theme(&t)
}

pub fn session_detail_panel(state: AppState) -> impl Widget {
    // Watch ONLY `selected_session_detail` (completely decoupled from `dataset`!)
    let selected_key = Property::derived({
        let det = state.selected_session_detail.clone();
        move || {
            det.get_cloned()
                .map(|s| (s.id.clone(), s.detail_loaded))
        }
    });

    Dynamic::new(selected_key, move |opt_key: &Option<(String, bool)>| {
        if opt_key.is_none() {
            return AnyWidget::new(empty_detail_state(state.is_dark.clone()));
        }
        let Some(sess_rc) = state.selected_session_detail.get_cloned() else {
            return AnyWidget::new(empty_detail_state(state.is_dark.clone()));
        };

        AnyWidget::new(
            Column::new()
                .spacing(10.0)
                .width(Length::Percent(100.0))
                .height(Length::Percent(100.0))
                .push(session_header_card(&sess_rc, state.is_dark.clone()))
                .push(session_segment_chart_card(state.clone()))
                .push(message_breakdown_card(sess_rc, state.clone())),
        )
    })
}

fn empty_detail_state(is_dark: Signal<bool>) -> impl Widget {
    let border = Property::derived(move || palette_for(is_dark.get()).border);
    Container::new(
        Center::new(
            Column::new()
                .spacing(6.0)
                .align_items(Align::Center)
                .push(Text::new("请选择左侧任意会话").size(15.0).semibold())
                .push(
                    Text::new("可查看分段降智曲线、CUSUM 漂移变点与逐消息语言指纹拆解")
                        .size(12.5)
                        .secondary(),
                ),
        ),
    )
    .surface()
    .corner_radius(10.0)
    .border(1.0, border)
    .width(Length::Percent(100.0))
    .height(Length::Percent(100.0))
}

fn session_header_card(sess: &SessionAnalysis, is_dark: Signal<bool>) -> impl Widget {
    let status = sess.status;
    let status_fg = Property::derived({
        let dark = is_dark.clone();
        move || palette_for(dark.get()).severity_color(status)
    });
    let status_bg = Property::derived({
        let dark = is_dark.clone();
        move || palette_for(dark.get()).severity_soft(status)
    });
    let border_col = Property::derived({
        let dark = is_dark.clone();
        move || palette_for(dark.get()).border
    });

    let meta_sub = format!(
        "{} · {} · {} ~ {} ({}天 · {}轮 · {}条消息 · {:.1}k字)",
        sess.short_id,
        if sess.cwd.is_empty() { "workspace" } else { &sess.cwd },
        sess.first_day,
        sess.last_day,
        sess.span_days,
        sess.turn_count,
        sess.message_count,
        sess.total_chars as f64 / 1000.0
    );

    let peak_flip_seg = sess
        .daily_segments
        .iter()
        .chain(sess.window_segments.iter())
        .filter(|seg| seg.status >= SeverityLevel::Warning)
        .max_by(|a, b| {
            a.status
                .cmp(&b.status)
                .then_with(|| a.risk.partial_cmp(&b.risk).unwrap_or(std::cmp::Ordering::Equal))
        });

    let pooled_dz = sess.expected_deficit_z;
    let is_mid_flip = sess.status >= SeverityLevel::Warning
        && peak_flip_seg
            .map(|p| p.risk > pooled_dz.unwrap_or(0.0).max(0.0) + 1.0)
            .unwrap_or(false);

    let (style_val, style_sub, tier1_tone, display_markers, suspect_target) = if is_mid_flip {
        let p = peak_flip_seg.unwrap();
        let is_down = !p.top_model.is_empty()
            && p.top_model != "unknown"
            && is_degradation_target(&p.expected_model, &p.top_model);
        let val = if is_down {
            format!("更像 {}", p.top_model)
        } else {
            format!("异常偏离 {:.2}σ", p.risk)
        };
        let clean_lbl = p
            .label
            .split_once('·')
            .map(|(_, d)| d.trim())
            .unwrap_or(&p.label);
        let sub = format!(
            "{clean_lbl} 起偏离 · 峰值 {:.2}σ · 声明 {}",
            p.risk, p.expected_model
        );
        let markers = if !p.top_markers.is_empty() {
            p.top_markers.as_slice()
        } else {
            sess.top_markers.as_slice()
        };
        let target = if is_down { Some(p.top_model.as_str()) } else { None };
        (val, sub, p.status, markers, target)
    } else {
        let is_down = sess.top_model != "unknown"
            && sess.top_model != sess.expected_model
            && sess.status >= SeverityLevel::Warning
            && is_degradation_target(&sess.expected_model, &sess.top_model);
        let val = if is_down {
            format!("更像 {}", sess.top_model)
        } else if sess.status >= SeverityLevel::Warning {
            format!("偏离 {:.2}σ", sess.overall_risk)
        } else {
            "与声明一致".to_string()
        };
        let sub = match pooled_dz {
            Some(z) if z > 0.0 => format!("声明 {} · 偏离 {:.2}σ", sess.expected_model, z),
            _ => format!("声明 {} · 风格稳定", sess.expected_model),
        };
        let tone = if sess.status >= SeverityLevel::Warning {
            sess.status
        } else if pooled_dz.unwrap_or(0.0) >= 1.5 {
            SeverityLevel::Mild
        } else {
            SeverityLevel::Healthy
        };
        let target = if is_down { Some(sess.top_model.as_str()) } else { None };
        (val, sub, tone, sess.top_markers.as_slice(), target)
    };

    // Inspect primary timeline (daily if multi-day >= 3d, else windowed) for plain-language
    // ongoing vs recovered status and before/after thinking ratio shift!
    let primary_segs = if sess.daily_segments.len() >= 3 {
        &sess.daily_segments
    } else {
        &sess.window_segments
    };
    let first_deg_idx = primary_segs
        .iter()
        .position(|s| s.status == SeverityLevel::Degraded || s.cusum >= 5.5);
    let last_scored_seg = primary_segs
        .iter()
        .rev()
        .find(|s| s.status != SeverityLevel::NoData);
    let deg_seg_count = primary_segs
        .iter()
        .filter(|s| s.status == SeverityLevel::Degraded)
        .count();
    let is_ongoing_deg = first_deg_idx.is_some()
        && last_scored_seg
            .map(|s| s.status >= SeverityLevel::Warning)
            .unwrap_or(false);
    let is_recovered_after_deg = first_deg_idx.is_some() && !is_ongoing_deg;

    // Compare before-flip vs after-flip median r/out when available
    let r_out_shift: Option<(f64, f64)> = first_deg_idx.and_then(|cp_i| {
        if cp_i == 0 {
            return None;
        }
        let mut before: Vec<f64> = primary_segs[..cp_i]
            .iter()
            .filter_map(|s| s.r_out)
            .collect();
        let mut after: Vec<f64> = primary_segs[cp_i..]
            .iter()
            .filter_map(|s| s.r_out)
            .collect();
        if before.is_empty() || after.is_empty() {
            return None;
        }
        before.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        after.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mb = before[before.len() / 2];
        let ma = after[after.len() / 2];
        if (ma - mb).abs() >= 0.08 && mb > 0.005 {
            Some((mb, ma))
        } else {
            None
        }
    });

    let (drift_val, drift_sub, drift_tone) = if is_ongoing_deg && sess.cusum_peak >= 5.5 {
        let unit = if sess.daily_segments.len() >= 3 { "天" } else { "段" };
        let cp = sess.changepoint_label.as_deref().unwrap_or("中段");
        (
            "持续降智中".to_string(),
            format!("{cp} 触发 · {deg_seg_count} {unit}异常 · 累计 {:.1}/5.5", sess.cusum_peak),
            SeverityLevel::Degraded,
        )
    } else if is_recovered_after_deg {
        let cp = sess.changepoint_label.as_deref().unwrap_or("中段");
        (
            "曾降智后回稳".to_string(),
            format!("{cp} 曾异常 · 累计峰值 {:.1}/5.5", sess.cusum_peak),
            SeverityLevel::Warning,
        )
    } else if sess.status == SeverityLevel::Degraded {
        let cp = sess.changepoint_label.as_deref().unwrap_or("当前段");
        (
            "单段高危降智".to_string(),
            format!("{cp} 强异常 · 累计 {:.1}/5.5", sess.cusum_peak),
            SeverityLevel::Degraded,
        )
    } else if sess.cusum_peak >= 3.0 {
        let cusum_fmt = if sess.cusum_peak >= 5.4 {
            format!("{:.2}", sess.cusum_peak)
        } else {
            format!("{:.1}", sess.cusum_peak)
        };
        (
            "轻度累计偏移".to_string(),
            format!("累计 {cusum_fmt} / 5.5（未越降智线）"),
            SeverityLevel::Warning,
        )
    } else {
        (
            "平稳无偏移".to_string(),
            format!("累计 {:.1} / 5.5", sess.cusum_peak),
            SeverityLevel::Healthy,
        )
    };

    let (tier0_val, tier0_tone) = if let Some((mb, ma)) = r_out_shift {
        let tone = if ma >= mb * 2.0 {
            SeverityLevel::Warning
        } else {
            SeverityLevel::Mild
        };
        (
            format!("思考占比 {:.0}% → {:.0}%", mb * 100.0, ma * 100.0),
            tone,
        )
    } else {
        match (sess.r_out_median, sess.z0_rate) {
            (Some(ro), _) => (format!("思考占比 {:.0}%", ro * 100.0), SeverityLevel::Mild),
            (None, Some(z0)) => (format!("零思考 {:.0}%", z0 * 100.0), SeverityLevel::Mild),
            (None, None) => ("纯文本模式".to_string(), SeverityLevel::NoData),
        }
    };
    let tier0_sub = match (sess.median_rtok, sess.z0_rate) {
        (Some(rt), Some(z0)) => {
            format!("中位 {rt} 词元 · 零思考 {:.0}% · {}", z0 * 100.0, sess.effort)
        }
        (Some(rt), None) => format!("中位 {rt} 词元 · 档位 {}", sess.effort),
        (None, _) => format!("档位 {} · {}", sess.effort, sess.client_family),
    };

    let tier2_val = if sess.tool_calls > 0 {
        let ok_pct = (1.0 - sess.tool_bug_rate).clamp(0.0, 1.0) * 100.0;
        format!("正常率 {:.1}%", ok_pct)
    } else {
        "无工具调用".to_string()
    };
    let tier2_sub = if sess.tool_calls > 0 {
        format!("异常 {} / 共 {} 次调用", sess.tool_bugs, sess.tool_calls)
    } else {
        "纯对话会话".to_string()
    };

    // Plain-Chinese 1-line diagnostic conclusion banner (answers "Did it degrade? When? Recovered?")
    let verdict_line = {
        let mut parts: Vec<String> = Vec::new();
        match sess.status {
            SeverityLevel::Degraded => {
                if let Some(cp_i) = first_deg_idx {
                    let cp_lbl = &primary_segs[cp_i].label;
                    let last_lbl = last_scored_seg.map(|s| s.label.as_str()).unwrap_or(cp_lbl);
                    if cp_i > 0 && is_ongoing_deg {
                        if cp_lbl == last_lbl {
                            parts.push(format!("{cp_lbl} 起出现降智（未见恢复）"));
                        } else {
                            parts.push(format!("{cp_lbl} 起持续降智（至 {last_lbl} 未见恢复）"));
                        }
                    } else if cp_i > 0 && is_recovered_after_deg {
                        parts.push(format!("{cp_lbl} 曾出现降智，末段已回稳"));
                    } else {
                        parts.push("本会话检出高危降智".to_string());
                    }
                } else {
                    parts.push("本会话检出高危降智".to_string());
                }
                if let Some(target) = suspect_target {
                    parts.push(format!(
                        "声明 {}，异常段风格更像 {}",
                        sess.expected_model, target
                    ));
                }
                if let Some((mb, ma)) = r_out_shift {
                    if ma >= mb * 1.8 {
                        parts.push(format!(
                            "思考占比由 {:.0}% 升至 {:.0}%（约 {:.1} 倍）",
                            mb * 100.0,
                            ma * 100.0,
                            ma / mb.max(0.01)
                        ));
                    }
                }
            }
            SeverityLevel::Warning => {
                if let Some(target) = suspect_target {
                    parts.push(format!(
                        "存在风格偏移（偏近 {}），累计未越降智红线",
                        target
                    ));
                } else {
                    parts.push("局部段落存在轻度风格偏移，未达到持续降智标准".to_string());
                }
            }
            SeverityLevel::Mild => {
                parts.push(format!(
                    "整体正常，仅个别片段有轻微波动（声明 {}）",
                    sess.expected_model
                ));
            }
            SeverityLevel::Healthy => {
                parts.push(format!(
                    "全程表现正常 · 表达风格与声明模型 {} 一致",
                    sess.expected_model
                ));
            }
            SeverityLevel::NoData => {
                parts.push("有效文本较短，暂不足以判定是否降智".to_string());
            }
        }
        format!("诊断结论：{}", parts.join(" · "))
    };
    let verdict_bg = Property::derived({
        let dark = is_dark.clone();
        move || {
            let pal = palette_for(dark.get());
            if status >= SeverityLevel::Warning {
                pal.severity_soft(status)
            } else {
                pal.bg_subtle
            }
        }
    });
    let verdict_fg = Property::derived({
        let dark = is_dark.clone();
        move || {
            let pal = palette_for(dark.get());
            if status >= SeverityLevel::Warning {
                pal.severity_color(status)
            } else {
                pal.text_secondary
            }
        }
    });

    let mut card_col = Column::new()
        .spacing(6.0)
        .width(Length::Percent(100.0))
        .push(
            Row::new()
                .width(Length::Percent(100.0))
                .justify_content(Justify::SpaceBetween)
                .align_items(Align::Center)
                .spacing(12.0)
                .push(
                    Column::new()
                        .spacing(3.0)
                        .flex_grow(1.0)
                        .push(
                            Text::new(sess.title.clone())
                                .size(15.0)
                                .bold()
                                .truncate(),
                        )
                        .push(Text::new(meta_sub).size(11.5).secondary().truncate()),
                )
                .push(
                    Row::new()
                        .spacing(8.0)
                        .align_items(Align::Center)
                        .push(
                            Container::new(
                                Row::new()
                                    .spacing(6.0)
                                    .align_items(Align::Center)
                                    .push(
                                        Text::new(format!("{:.2}σ", sess.overall_risk))
                                            .size(14.5)
                                            .mono()
                                            .bold()
                                            .color(status_fg.clone())
                                            .nowrap(),
                                    )
                                    .push(
                                        Text::new(status.label_zh())
                                            .size(12.0)
                                            .semibold()
                                            .color(status_fg)
                                            .nowrap(),
                                    ),
                            )
                            .padding(Edges::xy(11.0, 5.0))
                            .corner_radius(8.0)
                            .background(status_bg),
                        ),
                ),
        )
        .push(
            Container::new(
                Text::new(verdict_line)
                    .size(12.0)
                    .medium()
                    .color(verdict_fg)
                    .truncate(),
            )
            .width(Length::Percent(100.0))
            .padding(Edges::xy(10.0, 6.0))
            .corner_radius(7.0)
            .background(verdict_bg),
        )
        .push(
            Row::new()
                .width(Length::Percent(100.0))
                .spacing(8.0)
                .push(metric_tile(
                    "表达风格匹配",
                    &style_val,
                    &style_sub,
                    tier1_tone,
                    is_dark.clone(),
                ))
                .push(metric_tile(
                    "持续漂移状态",
                    &drift_val,
                    &drift_sub,
                    drift_tone,
                    is_dark.clone(),
                ))
                .push(metric_tile(
                    "思考过程表现",
                    &tier0_val,
                    &tier0_sub,
                    tier0_tone,
                    is_dark.clone(),
                ))
                .push(metric_tile(
                    "工具调用稳定",
                    &tier2_val,
                    &tier2_sub,
                    if sess.tool_bug_rate >= 0.08 && sess.tool_calls >= 10 {
                        SeverityLevel::Warning
                    } else {
                        SeverityLevel::Healthy
                    },
                    is_dark.clone(),
                )),
        );

    if !display_markers.is_empty() {
        let mut chip_row = Row::new()
            .spacing(6.0)
            .row_spacing(5.0)
            .wrap()
            .align_items(Align::Center)
            .push(
                Text::new(if is_mid_flip {
                    "异常段用词差异（红=偏弱模型 · 绿=符合原模型）:"
                } else {
                    "高频用词特征（红=偏弱模型 · 绿=符合原模型）:"
                })
                .size(11.0)
                .muted()
                .nowrap(),
            );
        for m in display_markers.iter().take(7) {
            chip_row = chip_row.push(marker_chip(m, is_dark.clone()));
        }
        card_col = card_col.push(chip_row);
    }

    Container::new(card_col)
        .surface()
        .padding(Edges::xy(14.0, 9.0))
        .corner_radius(10.0)
        .border(1.0, border_col)
        .flex_shrink(0.0)
        .width(Length::Percent(100.0))
}

fn metric_tile(
    label: &str,
    value: &str,
    sub: &str,
    tone: SeverityLevel,
    is_dark: Signal<bool>,
) -> impl Widget {
    let bg = Property::derived({
        let dark = is_dark.clone();
        move || palette_for(dark.get()).bg_subtle
    });
    let border = Property::derived({
        let dark = is_dark.clone();
        move || palette_for(dark.get()).border_inner
    });
    let val_col = Property::derived(move || palette_for(is_dark.get()).severity_color(tone));
    Container::new(
        Column::new()
            .spacing(2.0)
            .push(Text::new(label.to_string()).size(10.5).muted().nowrap())
            .push(
                Text::new(value.to_string())
                    .size(13.0)
                    .mono()
                    .bold()
                    .color(val_col)
                    .truncate(),
            )
            .push(Text::new(sub.to_string()).size(10.5).secondary().truncate()),
    )
    .padding(Edges::xy(10.0, 7.0))
    .corner_radius(7.0)
    .background(bg)
    .border(1.0, border)
    .flex_grow(1.0)
}

fn marker_chip(m: &FeatureAttribution, is_dark: Signal<bool>) -> impl Widget {
    let is_drift = m.weight >= 0.0;
    let bg = Property::derived({
        let dark = is_dark.clone();
        move || {
            let pal = palette_for(dark.get());
            if is_drift {
                pal.degraded_soft
            } else {
                pal.healthy_soft
            }
        }
    });
    let fg = Property::derived(move || {
        let pal = palette_for(is_dark.get());
        if is_drift {
            pal.degraded
        } else {
            pal.healthy
        }
    });
    let label = if is_drift {
        format!("+「{}」", m.token)
    } else {
        format!("-「{}」", m.token)
    };
    Container::new(
        Text::new(label)
            .size(10.5)
            .mono()
            .medium()
            .color(fg)
            .nowrap(),
    )
    .padding(Edges::xy(6.0, 2.0))
    .corner_radius(5.0)
    .background(bg)
}

fn message_breakdown_card(sess_rc: std::rc::Rc<SessionAnalysis>, state: AppState) -> impl Widget {
    if !sess_rc.detail_loaded {
        let border_col = Property::derived({
            let dark = state.is_dark.clone();
            move || palette_for(dark.get()).border
        });
        return AnyWidget::new(
            Container::new(
                Column::new()
                    .spacing(8.0)
                    .width(Length::Percent(100.0))
                    .height(Length::Percent(100.0))
                    .push(
                        Row::new()
                            .width(Length::Percent(100.0))
                            .height(Length::Px(24.0))
                            .flex_shrink(0.0)
                            .align_items(Align::Center)
                            .spacing(10.0)
                            .push(Text::new("逐消息降智拆解").size(13.5).semibold().nowrap())
                            .push(
                                Text::new(format!("共 {} 条消息", sess_rc.message_count))
                                    .size(11.5)
                                    .muted()
                                    .nowrap(),
                            ),
                    )
                    .push(
                        Container::new(
                            Center::new(
                                Text::new("正在后台解析逐消息指纹与思考遥测...")
                                    .size(12.5)
                                    .secondary()
                                    .nowrap(),
                            ),
                        )
                        .width(Length::Percent(100.0))
                        .flex_grow(1.0),
                    ),
            )
            .surface()
            .padding(Edges::xy(14.0, 10.0))
            .corner_radius(10.0)
            .border(1.0, border_col)
            .clip(true)
            .width(Length::Percent(100.0))
            .flex_grow(1.0),
        );
    }

    let filter_pill = |target: MessageFilter, label: &'static str| {
        let cur = state.message_filter.clone();
        let cur_click = state.message_filter.clone();
        let clear_seg = state.selected_segment_idx.clone();
        let dark = state.is_dark.clone();

        let bg = Property::derived({
            let cur = cur.clone();
            let dark = dark.clone();
            move || {
                let pal = palette_for(dark.get());
                if cur.get() == target {
                    pal.accent_soft
                } else {
                    Color::TRANSPARENT
                }
            }
        });
        let fg = Property::derived(move || {
            let pal = palette_for(dark.get());
            if cur.get() == target {
                pal.accent
            } else {
                pal.text_secondary
            }
        });
        Container::new(
            Text::new(label)
                .size(11.5)
                .medium()
                .color(fg)
                .nowrap(),
        )
        .padding(Edges::xy(8.0, 4.0))
        .corner_radius(6.0)
        .background(bg)
        .on_click(move || {
            cur_click.set_if_changed(target);
            if target != MessageFilter::SelectedSegment {
                clear_seg.set(None);
            }
        })
    };

    let filtered_all_count = Property::derived({
        let s = sess_rc.clone();
        let mf = state.message_filter.clone();
        let seg_sel = state.selected_segment_idx.clone();
        let seg_mode = state.segment_mode.clone();
        move || -> usize {
            let mode = seg_mode.get();
            let sel_seg = seg_sel.get();
            let filter = mf.get();
            s.messages
                .iter()
                .filter(|m| {
                    if let Some(target_seg) = sel_seg {
                        if filter == MessageFilter::SelectedSegment {
                            let m_seg = match mode {
                                SegmentMode::Windowed => m.window_segment_idx,
                                SegmentMode::Daily => m.daily_segment_idx,
                                SegmentMode::PerTurn => m.turn_segment_idx,
                            };
                            if m_seg != target_seg {
                                return false;
                            }
                        }
                    }
                    if filter == MessageFilter::AnomalousOnly && m.status < SeverityLevel::Warning {
                        return false;
                    }
                    true
                })
                .count()
        }
    });

    let filtered_indices = Property::derived({
        let s = sess_rc.clone();
        let mf = state.message_filter.clone();
        let seg_sel = state.selected_segment_idx.clone();
        let seg_mode = state.segment_mode.clone();
        let limit_sig = state.message_limit.clone();
        move || -> Vec<usize> {
            let mode = seg_mode.get();
            let sel_seg = seg_sel.get();
            let filter = mf.get();
            let cap = limit_sig.get().max(20);
            let mut out = Vec::new();
            for (idx, m) in s.messages.iter().enumerate() {
                if let Some(target_seg) = sel_seg {
                    if filter == MessageFilter::SelectedSegment {
                        let m_seg = match mode {
                            SegmentMode::Windowed => m.window_segment_idx,
                            SegmentMode::Daily => m.daily_segment_idx,
                            SegmentMode::PerTurn => m.turn_segment_idx,
                        };
                        if m_seg != target_seg {
                            continue;
                        }
                    }
                }
                if filter == MessageFilter::AnomalousOnly && m.status < SeverityLevel::Warning {
                    continue;
                }
                out.push(idx);
            }
            // Show the latest `cap` messages (default 40 for <8ms switching, expandable on click!)
            if out.len() > cap {
                let skip = out.len() - cap;
                out.drain(0..skip);
            }
            out
        }
    });

    let count_lbl = Property::derived({
        let fi = filtered_indices.clone();
        let all_n = filtered_all_count.clone();
        let total = sess_rc.messages.len();
        move || {
            let shown = fi.with(|v| v.len());
            let avail = all_n.get();
            if shown < avail {
                format!("最近 {shown} / 共 {total} 条消息")
            } else if shown < total {
                format!("显示 {shown} / 共 {total} 条消息")
            } else {
                format!("共 {total} 条消息")
            }
        }
    });

    let load_more_bar = Dynamic::new(
        Property::derived({
            let fi = filtered_indices.clone();
            let all_n = filtered_all_count.clone();
            let lim = state.message_limit.clone();
            move || -> (usize, usize) {
                let shown = fi.with(|v| v.len());
                let avail = all_n.get();
                (avail.saturating_sub(shown), lim.get())
            }
        }),
        {
            let lim = state.message_limit.clone();
            move |&(rem, cur_cap): &(usize, usize)| {
                const MAX_MSG_CAP: usize = 600;
                if rem > 0 && cur_cap < MAX_MSG_CAP {
                    let lim_click = lim.clone();
                    AnyWidget::new(
                        Row::new()
                            .width(Length::Percent(100.0))
                            .justify_content(Justify::Center)
                            .padding(Edges::xy(0.0, 2.0))
                            .push(
                                Button::new(format!("加载更早消息（还有 {rem} 条）"))
                                    .ghost()
                                    .font_size(11.5)
                                    .padding(Edges::xy(12.0, 4.0))
                                    .on_click(move || {
                                        lim_click.update(|n| *n = (*n + 80).min(MAX_MSG_CAP));
                                    }),
                            ),
                    )
                } else if rem > 0 {
                    AnyWidget::new(
                        Row::new()
                            .width(Length::Percent(100.0))
                            .justify_content(Justify::Center)
                            .padding(Edges::xy(0.0, 3.0))
                            .push(
                                Text::new(format!(
                                    "已加载最近 {MAX_MSG_CAP} 条 · 点击上方曲线任意节点可直达更早 {rem} 条消息"
                                ))
                                .size(11.0)
                                .muted()
                                .nowrap(),
                            ),
                    )
                } else {
                    AnyWidget::new(Empty)
                }
            }
        },
    );

    let msg_list = ForEachKeyed::new(
        filtered_indices,
        |idx: &usize| *idx,
        {
            let s = sess_rc.clone();
            let st = state.clone();
            move |idx: &usize| {
                let m = &s.messages[*idx];
                AnyView::new(message_item_card(&s.id, &s.expected_model, m, st.clone()))
            }
        },
    );

    let border_col = Property::derived({
        let dark = state.is_dark.clone();
        move || palette_for(dark.get()).border
    });

    AnyWidget::new(
        Container::new(
            Column::new()
                .spacing(8.0)
                .width(Length::Percent(100.0))
                .height(Length::Percent(100.0))
                .push(
                    Row::new()
                        .width(Length::Percent(100.0))
                        .height(Length::Px(24.0))
                        .justify_content(Justify::SpaceBetween)
                        .align_items(Align::Center)
                        .spacing(8.0)
                        .flex_shrink(0.0)
                        .push(
                            Row::new()
                                .spacing(10.0)
                                .align_items(Align::Center)
                                .push(Text::new("逐消息降智拆解").size(13.5).semibold().nowrap())
                                .push(Text::new(count_lbl).size(11.5).muted().nowrap()),
                        )
                        .push(
                            Row::new()
                                .spacing(4.0)
                                .align_items(Align::Center)
                                .push(filter_pill(MessageFilter::All, "全部消息"))
                                .push(filter_pill(MessageFilter::AnomalousOnly, "仅异常"))
                                .push(filter_pill(MessageFilter::SelectedSegment, "当前选中段")),
                        ),
                )
                .push(
                    ScrollView::new(
                        Column::new()
                            .spacing(7.0)
                            .width(Length::Percent(100.0))
                            .padding(Edges::trbl(0.0, 10.0, 10.0, 0.0))
                            .push(load_more_bar)
                            .push(msg_list),
                    )
                    .flex_grow(1.0)
                    .controller(state.message_scroll.clone()),
                ),
        )
        .surface()
        .padding(Edges::xy(14.0, 10.0))
        .corner_radius(10.0)
        .border(1.0, border_col)
        .clip(true)
        .width(Length::Percent(100.0))
        .flex_grow(1.0),
    )
}

fn message_item_card(
    sid: &str,
    expected_model: &str,
    m: &MessageAnalysis,
    state: AppState,
) -> impl Widget {
    let status = m.status;
    let dark = state.is_dark.clone();
    let msg_idx = m.index;
    let sid_str = sid.to_string();

    let bar_col = Property::derived({
        let dark = dark.clone();
        move || palette_for(dark.get()).severity_color(status)
    });
    let card_bg = Property::derived({
        let dark = dark.clone();
        move || {
            let pal = palette_for(dark.get());
            if pal.is_dark {
                if status >= SeverityLevel::Degraded {
                    Color::hex(0x231724)
                } else if status == SeverityLevel::Warning {
                    Color::hex(0x231D1A)
                } else {
                    pal.bg_card
                }
            } else {
                pal.bg_card
            }
        }
    });
    let card_border = Property::derived({
        let dark = dark.clone();
        move || {
            let pal = palette_for(dark.get());
            if pal.is_dark {
                Color::TRANSPARENT
            } else if status >= SeverityLevel::Degraded {
                pal.degraded.with_alpha(0.32)
            } else if status == SeverityLevel::Warning {
                pal.warning.with_alpha(0.28)
            } else {
                pal.border_inner
            }
        }
    });
    let badge_bg = Property::derived({
        let dark = dark.clone();
        move || palette_for(dark.get()).severity_soft(status)
    });
    let badge_fg = Property::derived({
        let dark = dark.clone();
        move || palette_for(dark.get()).severity_color(status)
    });

    let risk_badge = if status == SeverityLevel::NoData {
        "样本不足".to_string()
    } else {
        format!("{:.2}σ · {}", m.risk, status.label_zh())
    };
    let day_short = m.day.get(5..).unwrap_or(&m.day);

    let mut top_row = Row::new()
        .width(Length::Percent(100.0))
        .justify_content(Justify::SpaceBetween)
        .align_items(Align::Center)
        .spacing(8.0);

    // Combine timestamp + char count + estimation tag into ONE shaped text layout
    // to dramatically reduce per-card `cosmic_text` overhead during fast session switching!
    let mut meta_str = format!("{} {} · {}字", day_short, m.time_hms, m.char_count);
    if m.is_context_estimated {
        meta_str.push_str(" · 上下文估算");
    }
    if let Some(rt) = m.reasoning_tokens {
        let ot = m.output_tokens.unwrap_or(0);
        if ot > 0 {
            let pct = (rt as f64 / ot as f64) * 100.0;
            meta_str.push_str(&format!(" · 思考 {pct:.0}% ({rt}/{ot})"));
        } else {
            meta_str.push_str(&format!(" · 思考 {rt} 词元"));
        }
    } else if m.reasoning_steps > 0 {
        meta_str.push_str(&format!(" · 思考 {}步", m.reasoning_steps));
    }
    if m.tool_calls > 0 && m.tool_bugs == 0 {
        meta_str.push_str(&format!(" · 工具 {}次", m.tool_calls));
    }

    let mut left_meta = Row::new()
        .spacing(8.0)
        .align_items(Align::Center)
        .push(
            Text::new(format!("#{}", m.index + 1))
                .size(11.5)
                .mono()
                .bold()
                .accent()
                .nowrap(),
        )
        .push(Text::new(meta_str).size(11.0).mono().muted().nowrap());

    if m.tool_calls > 0 && m.tool_bugs > 0 {
        let tool_lbl = format!("工具 {} ({}异常)", m.tool_calls, m.tool_bugs);
        left_meta = left_meta.push(Text::new(tool_lbl).size(10.5).mono().warning().nowrap());
    }

    let mut right_meta = Row::new()
        .spacing(6.0)
        .align_items(Align::Center);

    let msg_expected = if m.expected_model.is_empty() {
        expected_model
    } else {
        m.expected_model.as_str()
    };
    if msg_expected != expected_model {
        right_meta = right_meta.push(
            Text::new(format!("[{msg_expected}]"))
                .size(10.5)
                .mono()
                .muted()
                .nowrap(),
        );
    }

    if m.top_model != "unknown"
        && m.top_model != msg_expected
        && status >= SeverityLevel::Warning
        && is_degradation_target(msg_expected, &m.top_model)
    {
        right_meta = right_meta.push(
            Text::new(format!("→ {}", m.top_model))
                .size(11.0)
                .mono()
                .color(badge_fg.clone())
                .nowrap(),
        );
    }

    right_meta = right_meta.push(
        Container::new(
            Text::new(risk_badge)
                .size(11.0)
                .mono()
                .semibold()
                .color(badge_fg)
                .nowrap(),
        )
        .padding(Edges::xy(7.0, 2.0))
        .corner_radius(5.0)
        .background(badge_bg),
    );

    top_row = top_row.push(left_meta).push(right_meta);

    // Expandable text body
    let is_expanded = Property::derived({
        let exp = state.expanded_messages.clone();
        let key = (sid_str.clone(), msg_idx);
        move || exp.with(|set| set.contains(&key))
    });
    let full_text = m.text.clone();
    let preview_text = m.preview.clone();
    let can_expand = m.char_count > 140 || m.text.contains('\n');

    let body_widget = Dynamic::new(is_expanded.clone(), move |expanded| {
        if *expanded {
            AnyWidget::new(
                Text::new(full_text.clone())
                    .size(12.5)
                    .line_height(1.48)
                    .secondary(),
            )
        } else {
            AnyWidget::new(
                Text::new(preview_text.clone())
                    .size(12.5)
                    .line_height(1.42)
                    .max_lines(2)
                    .ellipsis(true)
                    .secondary(),
            )
        }
    });

    let mut inner_col = Column::new()
        .spacing(6.0)
        .flex_grow(1.0)
        .push(top_row)
        .push(body_widget);

    // Marker chips + expand toggle footer
    if !m.top_markers.is_empty() || can_expand {
        let mut foot = Row::new()
            .width(Length::Percent(100.0))
            .justify_content(Justify::SpaceBetween)
            .align_items(Align::Center)
            .spacing(6.0);

        let mut chips = Row::new().spacing(5.0).row_spacing(4.0).wrap();
        for mk in m.top_markers.iter().take(5) {
            chips = chips.push(marker_chip(mk, dark.clone()));
        }
        foot = foot.push(chips);

        if can_expand {
            let toggle_lbl = Property::derived({
                let is_exp = is_expanded.clone();
                move || {
                    if is_exp.get() {
                        "收起 ▲".to_string()
                    } else {
                        "展开全文 ▼".to_string()
                    }
                }
            });
            foot = foot.push(Text::new(toggle_lbl).size(11.0).accent().nowrap());
        }
        inner_col = inner_col.push(foot);
    }

    let st_toggle = state.clone();
    let sid_toggle = sid_str;
    Container::new(
        Row::new()
            .width(Length::Percent(100.0))
            .spacing(10.0)
            .align_items(Align::Stretch)
            .push(
                Container::empty()
                    .width(Length::Px(3.0))
                    .corner_radius(2.0)
                    .background(bar_col),
            )
            .push(inner_col),
    )
    .width(Length::Percent(100.0))
    .padding(Edges::xy(11.0, 9.0))
    .corner_radius(8.0)
    .background(card_bg)
    .border(1.0, card_border)
    .on_click(move || {
        if can_expand {
            st_toggle.toggle_message_expanded(&sid_toggle, msg_idx);
        }
    })
}
