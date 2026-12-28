//! Searchable, filterable, sortable Session Browser (Left Pane).

use wanxiang::prelude::*;

use super::palette::{StudioPalette, studio_dark_theme, studio_light_theme};
use super::state::{AppState, StatusFilter};
use crate::engine::{SessionAnalysis, SeverityLevel, is_degradation_target};

fn palette_for(is_dark: bool) -> StudioPalette {
    let t = if is_dark {
        studio_dark_theme()
    } else {
        studio_light_theme()
    };
    StudioPalette::from_theme(&t)
}

#[derive(Clone, PartialEq)]
struct SessionRowItem {
    id: String,
    render_key: String,
    title: String,
    cwd: String,
    expected_model: String,
    top_model: String,
    gen_mismatch: bool,
    status: SeverityLevel,
    overall_risk: f64,
    message_count: usize,
    span_days: usize,
    total_chars: usize,
    date_range: String,
    changepoint: Option<String>,
}

impl SessionRowItem {
    fn from_session(s: &SessionAnalysis, selected_day: Option<&str>) -> Self {
        let f_short = s.first_day.get(5..).unwrap_or(&s.first_day);
        let l_short = s.last_day.get(5..).unwrap_or(&s.last_day);
        let date_range = if f_short == l_short || f_short.is_empty() {
            l_short.to_string()
        } else {
            format!("{f_short}~{l_short}")
        };
        let day_seg = selected_day.and_then(|d| s.daily_segments.iter().find(|seg| seg.day == d));
        let (eff_status, eff_risk, eff_expected, eff_top) = if let Some(dseg) = day_seg {
            (
                dseg.status,
                dseg.risk,
                dseg.expected_model.clone(),
                dseg.top_model.clone(),
            )
        } else {
            (
                s.status,
                s.overall_risk,
                s.expected_model.clone(),
                s.top_model.clone(),
            )
        };
        let gen_mismatch = !eff_expected.is_empty()
            && !eff_top.is_empty()
            && eff_top != "unknown"
            && eff_status >= SeverityLevel::Warning
            && is_degradation_target(&eff_expected, &eff_top);
        let day_tag = selected_day.unwrap_or("*");
        let render_key = format!(
            "{}|{}|{:?}|{:.2}|{}|{}",
            s.id, day_tag, eff_status, eff_risk, eff_expected, eff_top
        );
        Self {
            id: s.id.clone(),
            render_key,
            title: s.title.clone(),
            cwd: s.cwd.clone(),
            expected_model: eff_expected,
            top_model: eff_top,
            gen_mismatch,
            status: eff_status,
            overall_risk: eff_risk,
            message_count: s.message_count,
            span_days: s.span_days,
            total_chars: s.total_chars,
            date_range,
            changepoint: s.changepoint_label.clone(),
        }
    }
}

pub fn session_browser_panel(state: AppState) -> impl Widget {
    let filter_pill = |target: StatusFilter| {
        let cur = state.status_filter.clone();
        let cur_click = state.status_filter.clone();
        let dark = state.is_dark.clone();

        let bg = Property::derived({
            let cur = cur.clone();
            let dark = dark.clone();
            move || {
                let pal = palette_for(dark.get());
                if cur.get() == target {
                    match target {
                        StatusFilter::Degraded => pal.degraded_soft,
                        StatusFilter::Warning => pal.warning_soft,
                        StatusFilter::Healthy => pal.healthy_soft,
                        StatusFilter::All => pal.accent_soft,
                    }
                } else {
                    Color::TRANSPARENT
                }
            }
        });
        let fg = Property::derived(move || {
            let pal = palette_for(dark.get());
            if cur.get() == target {
                match target {
                    StatusFilter::Degraded => pal.degraded,
                    StatusFilter::Warning => pal.warning,
                    StatusFilter::Healthy => pal.healthy,
                    StatusFilter::All => pal.accent,
                }
            } else {
                pal.text_secondary
            }
        });
        Container::new(
            Text::new(target.label())
                .size(11.5)
                .weight(FontWeight::Medium)
                .color(fg)
                .nowrap(),
        )
        .padding(Edges::xy(8.0, 4.0))
        .corner_radius(6.0)
        .background(bg)
        .on_click(move || {
            cur_click.set_if_changed(target);
        })
    };

    let sort_mode_sig = state.sort_mode.clone();
    let sort_select = Select::new(
        state.sort_idx.clone(),
        vec![
            SelectOption::new("按风险"),
            SelectOption::new("按时间"),
            SelectOption::new("按消息"),
        ],
    )
    .height(26.0)
    .font_size(11.0)
    .padding(Edges::xy(8.0, 2.0))
    .width(Length::Px(78.0))
    .popup_min_width(114.0)
    .align_right(true)
    .on_change(move |idx| {
        sort_mode_sig.set_if_changed(super::state::SessionSort::from_index(idx));
    });

    let count_text = Property::derived({
        let st = state.clone();
        move || {
            let ds = st.dataset.get_cloned();
            let filtered = st.filtered_session_indices();
            let mut base = format!("会话 {}/{}", filtered.len(), ds.sessions.len());
            if let Some(day) = st.selected_day.get_cloned() {
                base.push_str(&format!(" · {day}"));
            }
            if !st.model_filter.get_cloned().is_empty() {
                base.push_str(&format!(" · {}", st.model_filter.get_cloned()));
            }
            base
        }
    });

    let list_items = Property::derived({
        let st = state.clone();
        move || {
            let ds = st.dataset.get_cloned();
            let sel_day = st.selected_day.get_cloned();
            let indices = st.filtered_session_indices();
            indices
                .into_iter()
                .take(120)
                .map(|idx| SessionRowItem::from_session(&ds.sessions[idx], sel_day.as_deref()))
                .collect::<Vec<_>>()
        }
    });

    let list_view = ForEachKeyed::new(
        list_items,
        |item: &SessionRowItem| item.render_key.clone(),
        {
            let st = state.clone();
            move |item: &SessionRowItem| {
                let item = item.clone();
                let st_click = st.clone();
                let sel_sig = st.selected_session_id.clone();
                let dark = st.is_dark.clone();
                let id_for_bg = item.id.clone();
                let id_for_border = item.id.clone();
                let id_for_click = item.id.clone();
                let status = item.status;

                let bg = Property::derived({
                    let sel = sel_sig.clone();
                    let dark = dark.clone();
                    move || {
                        let pal = palette_for(dark.get());
                        if sel.get_cloned().as_deref() == Some(id_for_bg.as_str()) {
                            pal.bg_card_selected
                        } else {
                            pal.bg_card
                        }
                    }
                });
                let border_col = Property::derived({
                    let sel = sel_sig.clone();
                    let dark = dark.clone();
                    move || {
                        let pal = palette_for(dark.get());
                        if sel.get_cloned().as_deref() == Some(id_for_border.as_str()) {
                            if pal.is_dark {
                                Color::TRANSPARENT
                            } else {
                                pal.accent.with_alpha(0.60)
                            }
                        } else {
                            pal.border_inner
                        }
                    }
                });
                let bar_col = Property::derived({
                    let dark = dark.clone();
                    move || palette_for(dark.get()).severity_color(status)
                });
                let risk_bg = Property::derived({
                    let dark = dark.clone();
                    move || palette_for(dark.get()).severity_soft(status)
                });
                let risk_fg = Property::derived({
                    let dark = dark.clone();
                    move || palette_for(dark.get()).severity_color(status)
                });

                let risk_txt = if item.status == SeverityLevel::NoData {
                    "待定".to_string()
                } else {
                    format!("{:.2}σ", item.overall_risk)
                };

                let model_line = if item.gen_mismatch {
                    format!("{} → {}", item.expected_model, item.top_model)
                } else {
                    item.expected_model.clone()
                };
                let model_col = Property::derived({
                    let dark = dark.clone();
                    let mismatch = item.gen_mismatch;
                    move || {
                        let pal = palette_for(dark.get());
                        if mismatch {
                            pal.severity_color(status)
                        } else {
                            pal.text_secondary
                        }
                    }
                });

                let chars_k = if item.total_chars >= 1000 {
                    format!("{:.1}k字", item.total_chars as f64 / 1000.0)
                } else {
                    format!("{}字", item.total_chars)
                };
                let meta_left = if item.cwd.is_empty() {
                    format!("{}条 · {}天 · {}", item.message_count, item.span_days, chars_k)
                } else {
                    format!(
                        "{} · {}条 · {}",
                        item.cwd, item.message_count, chars_k
                    )
                };

                let mut row3 = Row::new()
                    .width(Length::Percent(100.0))
                    .justify_content(Justify::SpaceBetween)
                    .align_items(Align::Center)
                    .spacing(6.0)
                    .push(Text::new(meta_left).size(11.0).muted().truncate().flex_grow(1.0));

                if let Some(ref cp) = item.changepoint {
                    let cp_bg = Property::derived({
                        let dark = dark.clone();
                        move || palette_for(dark.get()).degraded_soft
                    });
                    let cp_fg = Property::derived({
                        let dark = dark.clone();
                        move || palette_for(dark.get()).degraded
                    });
                    let cp_display = if let Some((_, date_part)) = cp.split_once('·') {
                        format!("{} 降智", date_part.trim())
                    } else {
                        format!("{cp} 起降智")
                    };
                    row3 = row3.push(
                        Container::new(
                            Text::new(cp_display)
                                .size(10.0)
                                .mono()
                                .semibold()
                                .color(cp_fg)
                                .nowrap(),
                        )
                        .padding(Edges::xy(5.0, 1.5))
                        .corner_radius(4.0)
                        .background(cp_bg),
                    );
                } else {
                    row3 = row3.push(
                        Text::new(format!("{}天", item.span_days))
                            .size(10.5)
                            .mono()
                            .muted()
                            .nowrap(),
                    );
                }

                AnyView::new(
                    Container::new(
                        Row::new()
                            .width(Length::Percent(100.0))
                            .spacing(10.0)
                            .align_items(Align::Stretch)
                            .push(
                                Container::empty()
                                    .width(Length::Px(3.5))
                                    .corner_radius(2.0)
                                    .background(bar_col),
                            )
                            .push(
                                Column::new()
                                    .spacing(4.0)
                                    .flex_grow(1.0)
                                    .push(
                                        Row::new()
                                            .width(Length::Percent(100.0))
                                            .justify_content(Justify::SpaceBetween)
                                            .align_items(Align::Center)
                                            .spacing(6.0)
                                            .push(
                                                Text::new(item.title.clone())
                                                    .size(12.5)
                                                    .semibold()
                                                    .truncate()
                                                    .flex_grow(1.0),
                                            )
                                            .push(
                                                Container::new(
                                                    Text::new(risk_txt)
                                                        .size(11.0)
                                                        .mono()
                                                        .semibold()
                                                        .color(risk_fg)
                                                        .nowrap(),
                                                )
                                                .padding(Edges::xy(6.0, 2.0))
                                                .corner_radius(5.0)
                                                .background(risk_bg),
                                            ),
                                    )
                                    .push(
                                        Row::new()
                                            .width(Length::Percent(100.0))
                                            .justify_content(Justify::SpaceBetween)
                                            .align_items(Align::Center)
                                            .spacing(6.0)
                                            .push(
                                                Text::new(model_line)
                                                    .size(11.0)
                                                    .mono()
                                                    .color(model_col)
                                                    .truncate()
                                                    .flex_grow(1.0),
                                            )
                                            .push(
                                                Text::new(item.date_range.clone())
                                                    .size(10.5)
                                                    .mono()
                                                    .muted()
                                                    .nowrap(),
                                            ),
                                    )
                                    .push(row3),
                            ),
                    )
                    .width(Length::Percent(100.0))
                    .padding(Edges::xy(10.0, 9.0))
                    .corner_radius(8.0)
                    .background(bg)
                    .border(1.0, border_col)
                    .on_click(move || st_click.select_session(id_for_click.clone())),
                )
            }
        },
    );

    let panel_border = Property::derived({
        let dark = state.is_dark.clone();
        move || palette_for(dark.get()).border
    });

    let empty_hint = Dynamic::new(
        Property::derived({
            let st = state.clone();
            move || st.filtered_session_indices().is_empty()
        }),
        {
            let st = state.clone();
            move |&is_empty: &bool| {
                if !is_empty {
                    return AnyWidget::new(Empty);
                }
                let st_reset = st.clone();
                AnyWidget::new(
                    Container::new(
                        Column::new()
                            .spacing(6.0)
                            .width(Length::Percent(100.0))
                            .align_items(Align::Center)
                            .padding(Edges::xy(12.0, 28.0))
                            .push(Text::new("当前筛选下暂无会话").size(12.5).semibold().secondary())
                            .push(
                                Text::new("可清空搜索、切换状态标签或取消日期筛选")
                                    .size(11.0)
                                    .muted()
                                    .align_center(),
                            )
                            .push(
                                Button::new("重置筛选")
                                    .ghost()
                                    .font_size(11.5)
                                    .padding(Edges::xy(10.0, 4.0))
                                    .on_click(move || {
                                        st_reset.search_query.set(String::new());
                                        st_reset.status_filter.set(StatusFilter::All);
                                        st_reset.selected_day.set(None);
                                        st_reset.model_filter.set(String::new());
                                        st_reset.model_filter_idx.set(0);
                                    }),
                            ),
                    )
                    .width(Length::Percent(100.0)),
                )
            }
        },
    );

    Container::new(
        Column::new()
            .spacing(8.0)
            .width(Length::Percent(100.0))
            .height(Length::Percent(100.0))
            .push(
                Container::new(
                    TextInput::new(state.search_query.clone())
                        .placeholder("搜索会话标题、仓库、模型或 ID..."),
                )
                .width(Length::Percent(100.0))
                .flex_shrink(0.0),
            )
            .push(
                Row::new()
                    .width(Length::Percent(100.0))
                    .justify_content(Justify::SpaceBetween)
                    .align_items(Align::Center)
                    .spacing(4.0)
                    .flex_shrink(0.0)
                    .push(
                        Row::new()
                            .spacing(2.0)
                            .align_items(Align::Center)
                            .push(filter_pill(StatusFilter::All))
                            .push(filter_pill(StatusFilter::Degraded))
                            .push(filter_pill(StatusFilter::Warning))
                            .push(filter_pill(StatusFilter::Healthy)),
                    )
                    .push(sort_select),
            )
            .push(
                Row::new()
                    .width(Length::Percent(100.0))
                    .justify_content(Justify::SpaceBetween)
                    .align_items(Align::Center)
                    .padding(Edges::xy(2.0, 0.0))
                    .flex_shrink(0.0)
                    .push(Text::new(count_text).size(11.0).muted().truncate())
                    .push(Text::new("↑↓ 切换").size(10.5).muted().nowrap()),
            )
            .push(
                ScrollView::new(
                    Column::new()
                        .spacing(6.0)
                        .width(Length::Percent(100.0))
                        .padding(Edges::trbl(0.0, 8.0, 8.0, 0.0))
                        .push(empty_hint)
                        .push(list_view),
                )
                .flex_grow(1.0)
                .controller(state.session_scroll.clone()),
            ),
    )
    .surface()
    .padding(Edges::all(10.0))
    .corner_radius(10.0)
    .border(1.0, panel_border)
    .clip(true)
    .width(Length::Percent(100.0))
    .height(Length::Percent(100.0))
}
