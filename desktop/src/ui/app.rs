//! Root ModelTrace Studio Application Shell.
//!
//! Combines:
//! - Crisp top header bar (data source status, bank switcher, model filter, refresh, theme toggle)
//! - Collapsible Daily Overview strip (GitHub-style Daily Heatmap + 2x2 KPI Bento Grid)
//! - Resizable Master-Detail SplitPane (Session Browser | Session Inspector + Segment Chart + Message Breakdown)
//! - Global keyboard shortcuts (`Up/Down` sessions, `Esc` clear filters)

use wanxiang::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use super::annual_card::{
    annual_loading_view, annual_reveal_view, brand_icon_canvas, overview_keyword_card,
};
use super::heatmap::daily_heatmap_card;
use super::message_view::session_detail_panel;
use super::palette::{StudioPalette, studio_dark_theme, studio_light_theme};
use super::session_list::session_browser_panel;
use super::state::{AppState, TimeScope};
use crate::engine::SeverityLevel;

fn palette_for(is_dark: bool) -> StudioPalette {
    let t = if is_dark {
        studio_dark_theme()
    } else {
        studio_light_theme()
    };
    StudioPalette::from_theme(&t)
}

pub struct ModelTraceApp {
    pub state: AppState,
    pub theme: Signal<Theme>,
}

impl ModelTraceApp {
    pub fn new(ctx: &AppContext, state: AppState) -> Self {
        let initial_dark = state.is_dark.get();
        ctx.theme.set(if initial_dark {
            studio_dark_theme()
        } else {
            studio_light_theme()
        });
        Self {
            state,
            theme: ctx.theme.clone(),
        }
    }

    pub fn from_defaults(ctx: &AppContext) -> Self {
        let state = AppState::from_default_sources(ctx);
        Self::new(ctx, state)
    }
}

impl View for ModelTraceApp {
    type Body = Container;

    fn body(&self) -> Self::Body {
        let state = self.state.clone();
        let theme_sig = self.theme.clone();

        // Top Header Toolbar
        let header = top_header_bar(state.clone(), theme_sig.clone());

        let stage_key = Property::derived({
            let loading = state.is_loading.clone();
            let reveal = state.show_annual_reveal.clone();
            move || (loading.get(), reveal.get())
        });

        let body_content = Dynamic::new(stage_key, {
            let st = state.clone();
            move |&(loading, reveal): &(bool, bool)| {
                if loading {
                    AnyWidget::new(annual_loading_view(st.clone()))
                } else if reveal {
                    AnyWidget::new(annual_reveal_view(st.clone()))
                } else {
                    let overview = Dynamic::new(st.overview_expanded.clone(), {
                        let st2 = st.clone();
                        move |expanded| {
                            if *expanded {
                                AnyWidget::new(
                                    Row::new()
                                        .width(Length::Percent(100.0))
                                        .flex_shrink(0.0)
                                        .spacing(10.0)
                                        .align_items(Align::Stretch)
                                        .push(daily_heatmap_card(st2.clone()))
                                        .push(overview_keyword_card(st2.clone()))
                                        .push(kpi_bento_panel(st2.clone())),
                                )
                            } else {
                                AnyWidget::new(Empty)
                            }
                        }
                    });
                    let workspace = SplitPane::horizontal(
                        session_browser_panel(st.clone()),
                        session_detail_panel(st.clone()),
                    )
                    .initial_size(348.0)
                    .min_size(268.0)
                    .max_size(490.0)
                    .min_second_size(520.0)
                    .divider_thickness(8.0);

                    AnyWidget::new(
                        Column::new()
                            .spacing(10.0)
                            .width(Length::Percent(100.0))
                            .flex_grow(1.0)
                            .push(overview)
                            .push(
                                Container::new(workspace)
                                    .width(Length::Percent(100.0))
                                    .flex_grow(1.0),
                            ),
                    )
                }
            }
        });

        let bg_app = Property::derived({
            let dark = state.is_dark.clone();
            move || palette_for(dark.get()).bg_app
        });

        let st_keys = state.clone();
        Container::new(
            Column::new()
                .spacing(10.0)
                .width(Length::Percent(100.0))
                .height(Length::Percent(100.0))
                .padding(Edges::all(12.0))
                .push(header)
                .push(body_content),
        )
        .width(Length::Percent(100.0))
        .height(Length::Percent(100.0))
        .background(bg_app)
        .on_key_event(move |ev| {
            if ev.kind != KeyEventKind::Down {
                return false;
            }
            match ev.key_code.0 {
                WinitKeyCode::Enter => {
                    if st_keys.show_annual_reveal.get() && !st_keys.is_loading.get() {
                        st_keys.show_annual_reveal.set(false);
                        return true;
                    }
                    false
                }
                WinitKeyCode::ArrowDown => {
                    if st_keys.show_annual_reveal.get() {
                        return false;
                    }
                    st_keys.step_session(1);
                    true
                }
                WinitKeyCode::ArrowUp => {
                    if st_keys.show_annual_reveal.get() {
                        return false;
                    }
                    st_keys.step_session(-1);
                    true
                }
                WinitKeyCode::Escape => {
                    if st_keys.show_annual_reveal.get() && !st_keys.is_loading.get() {
                        st_keys.show_annual_reveal.set(false);
                        return true;
                    }
                    if st_keys.selected_segment_idx.get().is_some() {
                        st_keys.selected_segment_idx.set(None);
                        st_keys.message_filter.set(super::state::MessageFilter::All);
                        return true;
                    }
                    if st_keys.selected_day.get_cloned().is_some() {
                        st_keys.selected_day.set(None);
                        return true;
                    }
                    false
                }
                _ => false,
            }
        })
    }
}

fn top_header_bar(state: AppState, theme_sig: Signal<Theme>) -> impl Widget {
    let source_subtitle = Property::derived({
        let ds = state.dataset.clone();
        let sc = state.scope.clone();
        let loading = state.is_loading.clone();
        let src_info = state.source_info.clone();
        let year = state.target_year;
        move || {
            if loading.get() {
                return format!("正在离线扫描本地 {year} 年度对话记录与模型指纹…");
            }
            let d = ds.get_cloned();
            let scope_tag = match sc.get() {
                TimeScope::CurrentYear => format!("{year} 年度"),
                TimeScope::AllTime => "全部记录".to_string(),
            };
            let demo_suffix = if src_info.get_cloned().kind == "demo" {
                " · 内置演示数据"
            } else {
                ""
            };
            format!(
                "{scope_tag} · {} 个会话 · {} 条消息 · 活跃 {} 天{demo_suffix}",
                d.stats.total_sessions, d.stats.total_messages, d.stats.active_days
            )
        }
    });

    let year = state.target_year;
    let pill_bg = Property::derived({
        let dark = state.is_dark.clone();
        move || palette_for(dark.get()).festive_red_soft
    });
    let pill_fg = Property::derived({
        let dark = state.is_dark.clone();
        move || palette_for(dark.get()).festive_red
    });
    let border_col = Property::derived({
        let dark = state.is_dark.clone();
        move || palette_for(dark.get()).border
    });

    // Only show workspace toolbar controls once data is ready and user is inside the workspace
    // (keeps the loading & reveal stages serene and free of irrelevant 0-state controls).
    let toolbar_stage = Property::derived({
        let loading = state.is_loading.clone();
        let reveal = state.show_annual_reveal.clone();
        move || {
            if loading.get() {
                0u8
            } else if reveal.get() {
                1u8
            } else {
                2u8
            }
        }
    });

    let right_controls = Dynamic::new(toolbar_stage, {
        let state = state.clone();
        let theme_sig = theme_sig.clone();
        let year = state.target_year;
        move |&stage: &u8| {
            let theme_lbl = Property::derived({
                let dark = state.is_dark.clone();
                move || {
                    if dark.get() {
                        "浅色主题".to_string()
                    } else {
                        "深色主题".to_string()
                    }
                }
            });
            let dark_toggle = state.is_dark.clone();
            let theme_sig_c = theme_sig.clone();
            let theme_btn = Button::new(theme_lbl)
                .ghost()
                .font_size(11.5)
                .padding(Edges::xy(9.0, 5.0))
                .on_click(move || {
                    let next_dark = !dark_toggle.get();
                    dark_toggle.set(next_dark);
                    theme_sig_c.set(if next_dark {
                        studio_dark_theme()
                    } else {
                        studio_light_theme()
                    });
                });

            if stage == 0 {
                return AnyWidget::new(
                    Row::new()
                        .spacing(6.0)
                        .align_items(Align::Center)
                        .push(theme_btn),
                );
            }

            let st_scope = state.clone();
            let scope_select = Select::new(
                state.scope_idx.clone(),
                vec![
                    SelectOption::new(format!("{year} 年度"))
                        .description(format!("仅统计 {year} 年内对话与年度关键词"))
                        .badge("默认"),
                    SelectOption::new("全部记录")
                        .description("跨年度完整本地历史对话"),
                ],
            )
            .prefix("范围:")
            .compact()
            .width(Length::Px(134.0))
            .popup_min_width(214.0)
            .align_right(true)
            .on_change(move |idx| {
                st_scope.switch_scope(TimeScope::from_index(idx));
            });

            if stage == 1 {
                return AnyWidget::new(
                    Row::new()
                        .spacing(6.0)
                        .align_items(Align::Center)
                        .push(scope_select)
                        .push(theme_btn),
                );
            }

            let model_options = Property::derived({
                let ds = state.dataset.clone();
                move || {
                    let d = ds.get_cloned();
                    let mut models_with_counts: Vec<(String, usize)> = d
                        .stats
                        .distinct_models
                        .iter()
                        .map(|m| {
                            let count =
                                d.sessions.iter().filter(|s| &s.expected_model == m).count();
                            (m.clone(), count)
                        })
                        .collect();
                    models_with_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
                    let mut opts = Vec::with_capacity(models_with_counts.len() + 1);
                    opts.push(
                        SelectOption::new("全部")
                            .description("显示所有声明模型的会话")
                            .badge(format!("{} 模型", models_with_counts.len())),
                    );
                    for (m, count) in models_with_counts {
                        opts.push(SelectOption::new(m).badge(format!("{count} 会话")));
                    }
                    opts
                }
            });
            let st_model = state.clone();
            let model_select = Select::dynamic(state.model_filter_idx.clone(), model_options)
                .prefix("模型:")
                .compact()
                .width(Length::Px(174.0))
                .popup_min_width(230.0)
                .max_popup_height(360.0)
                .align_right(true)
                .on_change(move |idx| {
                    if idx == 0 {
                        st_model.model_filter.set(String::new());
                    } else {
                        let d = st_model.dataset.get_cloned();
                        let mut models_with_counts: Vec<(String, usize)> = d
                            .stats
                            .distinct_models
                            .iter()
                            .map(|m| {
                                let count =
                                    d.sessions.iter().filter(|s| &s.expected_model == m).count();
                                (m.clone(), count)
                            })
                            .collect();
                        models_with_counts
                            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
                        if let Some((m, _)) = models_with_counts.get(idx - 1) {
                            st_model.model_filter.set(m.clone());
                        } else {
                            st_model.model_filter.set(String::new());
                        }
                    }
                });

            let ov_lbl = Property::derived({
                let ov = state.overview_expanded.clone();
                move || {
                    if ov.get() {
                        "收起概览".to_string()
                    } else {
                        "展开概览".to_string()
                    }
                }
            });
            let ov_click = state.overview_expanded.clone();
            let ov_btn = Button::new(ov_lbl)
                .ghost()
                .font_size(11.5)
                .padding(Edges::xy(9.0, 5.0))
                .on_click(move || ov_click.update(|v| *v = !*v));

            let st_reload = state.clone();
            let refresh_btn = Button::new("刷新数据")
                .ghost()
                .font_size(11.5)
                .padding(Edges::xy(9.0, 5.0))
                .on_click(move || st_reload.reload_data());

            AnyWidget::new(
                Row::new()
                    .spacing(6.0)
                    .align_items(Align::Center)
                    .push(scope_select)
                    .push(model_select)
                    .push(ov_btn)
                    .push(refresh_btn)
                    .push(theme_btn),
            )
        }
    });

    Container::new(
        Row::new()
            .width(Length::Percent(100.0))
            .justify_content(Justify::SpaceBetween)
            .align_items(Align::Center)
            .spacing(12.0)
            .push(
                Row::new()
                    .spacing(10.0)
                    .align_items(Align::Center)
                    .push(brand_icon_canvas(30.0, state.is_dark.clone()))
                    .push(
                        Column::new()
                            .spacing(1.0)
                            .push(
                                Row::new()
                                    .spacing(8.0)
                                    .align_items(Align::Center)
                                    .push(
                                        Text::new("ModelTrace Studio")
                                            .size(14.5)
                                            .bold()
                                            .nowrap(),
                                    )
                                    .push(
                                        Container::new(
                                            Text::new(format!("{year} 岁末限定"))
                                                .size(10.5)
                                                .semibold()
                                                .color(pill_fg)
                                                .nowrap(),
                                        )
                                        .padding(Edges::xy(7.0, 2.0))
                                        .corner_radius(999.0)
                                        .background(pill_bg),
                                    ),
                            )
                            .push(
                                Text::new(source_subtitle)
                                    .size(11.0)
                                    .secondary()
                                    .truncate(),
                            ),
                    ),
            )
            .push(right_controls),
    )
    .surface()
    .padding(Edges::xy(14.0, 9.0))
    .corner_radius(10.0)
    .border(1.0, border_col)
    .flex_shrink(0.0)
    .width(Length::Percent(100.0))
}

fn kpi_bento_panel(state: AppState) -> impl Widget {
    let ds1 = state.dataset.clone();
    let deg_val = Property::derived(move || format!("{}", ds1.get_cloned().stats.degraded_sessions));
    let ds1b = state.dataset.clone();
    let deg_sub = Property::derived(move || {
        let s = &ds1b.get_cloned().stats;
        format!("偏移 {} · 健康 {}", s.warning_sessions, s.healthy_sessions)
    });

    let ds2 = state.dataset.clone();
    let peak_val = Property::derived(move || {
        let d = ds2.get_cloned();
        d.stats
            .peak_degraded_day
            .as_deref()
            .and_then(|s| s.get(5..))
            .unwrap_or("无告警")
            .to_string()
    });
    let ds2b = state.dataset.clone();
    let peak_sub = Property::derived(move || {
        format!("日均偏离 {:.2}σ", ds2b.get_cloned().stats.avg_risk)
    });

    let ds3 = state.dataset.clone();
    let msg_val = Property::derived(move || {
        let m = ds3.get_cloned().stats.total_messages;
        if m >= 1000 {
            format!("{:.1}k", m as f64 / 1000.0)
        } else {
            format!("{m}")
        }
    });
    let ds3b = state.dataset.clone();
    let msg_sub = Property::derived(move || {
        let s = &ds3b.get_cloned().stats;
        format!("{} 会话 · {} 模型", s.total_sessions, s.distinct_models.len())
    });

    let ds4 = state.dataset.clone();
    let health_val = Property::derived(move || {
        let s = &ds4.get_cloned().stats;
        let scored = s.degraded_sessions + s.warning_sessions + s.healthy_sessions;
        if scored > 0 {
            format!("{:.1}%", 100.0 * s.healthy_sessions as f64 / scored as f64)
        } else {
            "—".to_string()
        }
    });
    let ds4b = state.dataset.clone();
    let health_sub = Property::derived(move || {
        let s = &ds4b.get_cloned().stats;
        format!("健康 {} · 活跃 {} 天", s.healthy_sessions, s.active_days)
    });

    let dark = state.is_dark.clone();
    let border_col = Property::derived({
        let dark = dark.clone();
        move || palette_for(dark.get()).border
    });

    Container::new(
        Column::new()
            .spacing(8.0)
            .width(Length::Percent(100.0))
            .height(Length::Percent(100.0))
            .push(
                Row::new()
                    .spacing(8.0)
                    .width(Length::Percent(100.0))
                    .flex_grow(1.0)
                    .push(kpi_tile(
                        "高危降智会话",
                        deg_val,
                        deg_sub,
                        SeverityLevel::Degraded,
                        dark.clone(),
                    ))
                    .push(kpi_tile(
                        "峰值异常日",
                        peak_val,
                        peak_sub,
                        SeverityLevel::Warning,
                        dark.clone(),
                    )),
            )
            .push(
                Row::new()
                    .spacing(8.0)
                    .width(Length::Percent(100.0))
                    .flex_grow(1.0)
                    .push(kpi_tile(
                        "已扫描消息",
                        msg_val,
                        msg_sub,
                        SeverityLevel::Mild,
                        dark.clone(),
                    ))
                    .push(kpi_tile(
                        "会话健康率",
                        health_val,
                        health_sub,
                        SeverityLevel::Healthy,
                        dark,
                    )),
            ),
    )
    .surface()
    .padding(Edges::all(10.0))
    .corner_radius(10.0)
    .border(1.0, border_col)
    .width(Length::Px(296.0))
}

fn kpi_tile(
    title: &str,
    value: Property<String>,
    sub: Property<String>,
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
            .spacing(3.0)
            .justify_content(Justify::Center)
            .push(Text::new(title.to_string()).size(10.5).muted().nowrap())
            .push(
                Text::new(value)
                    .size(18.0)
                    .mono()
                    .bold()
                    .color(val_col)
                    .nowrap(),
            )
            .push(Text::new(sub).size(10.5).secondary().truncate()),
    )
    .padding(Edges::xy(10.0, 8.0))
    .corner_radius(8.0)
    .background(bg)
    .border(1.0, border)
    .flex_grow(1.0)
    .height(Length::Percent(100.0))
}
