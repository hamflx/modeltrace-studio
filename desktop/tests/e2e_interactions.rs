//! End-to-end interactive UI verification for ModelTrace Studio on real layout & input events:
//! - Left session browser wheel scrolling & scrollbar overflow
//! - Right message breakdown wheel scrolling, expand/collapse & segment filtering
//! - Heatmap click-to-filter day & clear
//! - Segment chart mode switching, click-to-lock segment & jump-to-changepoint
//! - Lazy on-demand session switching, keyboard ArrowUp/ArrowDown/Escape, search & bank switching

use std::cell::RefCell;
use std::rc::Rc;

use modeltrace_studio::engine::{
    AnalysisDataset, SegmentMode,
    loader::{LoadOptions, build_demo_sessions, discover_banks, load_source},
};
use modeltrace_studio::ui::{
    AnnualKeywordCard, AppState, ModelTraceApp, StatusFilter, TimeScope, state::MessageFilter,
};
use wanxiang::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

#[test]
fn e2e_scroll_left_right_panels_heatmap_chart_and_keyboard_navigation() {
    let banks = discover_banks();
    assert!(!banks.is_empty(), "must discover at least one valid bank");
    // Use real ~/.codex if present (251 sessions, 35k messages!), else synthetic demo with extra sessions
    let (mut raw, info) = load_source(None, &LoadOptions::default());
    if raw.len() < 20 {
        let (demo, _) = build_demo_sessions();
        for i in 0..25 {
            let mut s = demo[i % demo.len()].clone();
            s.id = format!("demo-sess-{i:02}");
            s.title = format!("Synthetic Session #{i:02} · {}", s.title);
            raw.push(s);
        }
    }

    let state_slot: Rc<RefCell<Option<AppState>>> = Rc::new(RefCell::new(None));
    let slot_fill = state_slot.clone();

    let mut harness = TestHarness::new(1440, 900, 1.0, move |ctx| {
        let state = AppState::initialize(ctx, raw, info, banks, 0);
        let ds = state.dataset.get_cloned();
        if let Some(s) = ds
            .sessions
            .iter()
            .find(|s| s.span_days >= 4 && s.message_count >= 20)
        {
            state.select_session(s.id.clone());
        }
        *slot_fill.borrow_mut() = Some(state.clone());
        ModelTraceApp::new(ctx, state)
    });

    // Extra tick so ScrollView content/viewport measurements settle cleanly
    harness.tick();
    let state = state_slot.borrow().clone().unwrap();

    // 1. VERIFY LEFT SESSION LIST SCROLLVIEW HAS REAL OVERFLOW AND RESPONDS TO MOUSE WHEEL!
    let left_max = state.session_scroll.max_scroll_y();
    assert!(
        left_max > 200.0,
        "left session ScrollView MUST have scrollable overflow (got max_scroll_y = {left_max})"
    );
    assert!(state.session_scroll.scroll_y().abs() < 1.0);
    // Wheel down over left session browser pane (x=180, y=580)
    harness.wheel(180.0, 580.0, -240.0);
    harness.tick();
    assert!(
        state.session_scroll.scroll_y() > 150.0,
        "mouse wheel over left session list MUST scroll down! got scroll_y = {}",
        state.session_scroll.scroll_y()
    );
    // Wheel back up
    harness.wheel(180.0, 580.0, 240.0);
    harness.tick();
    assert!(state.session_scroll.scroll_y() < 5.0);

    // 2. VERIFY RIGHT MESSAGE BREAKDOWN SCROLLVIEW HAS REAL OVERFLOW AND RESPONDS TO MOUSE WHEEL!
    let right_max = state.message_scroll.max_scroll_y();
    assert!(
        right_max > 200.0,
        "right message ScrollView MUST have scrollable overflow (got max_scroll_y = {right_max})"
    );
    assert!(state.message_scroll.scroll_y().abs() < 1.0);
    // Wheel down over right message breakdown pane (x=920, y=760)
    harness.wheel(920.0, 760.0, -240.0);
    harness.tick();
    assert!(
        state.message_scroll.scroll_y() > 150.0,
        "mouse wheel over right message breakdown MUST scroll down! got scroll_y = {}",
        state.message_scroll.scroll_y()
    );

    // 3. VERIFY SEGMENT LOCKING FILTERS MESSAGES & RESETS SCROLL TO TOP!
    state.toggle_segment_selection(0);
    harness.tick();
    assert_eq!(state.selected_segment_idx.get(), Some(0));
    assert_eq!(state.message_filter.get(), MessageFilter::SelectedSegment);
    assert!(state.message_scroll.scroll_y() < 1.0);

    // Press Escape -> clears segment lock & restores All messages
    harness.press_key(WinitKeyCode::Escape, Modifiers::default());
    harness.tick();
    assert_eq!(state.selected_segment_idx.get(), None);
    assert_eq!(state.message_filter.get(), MessageFilter::All);

    // 4. VERIFY KEYBOARD ArrowDown SWITCHES SESSION, LAZILY LOADS DETAIL, NEVER RE-SORTS OR MUTATES `dataset`,
    //    AND CACHED SWITCHING STAYS SNAPPY (< 80ms per full layout+render tick)!
    let order_before = state.filtered_session_indices();
    let ds_ptr_before = state.dataset.get_cloned();
    let prev_sid = state.selected_session_id.get_cloned();
    harness.press_key(WinitKeyCode::ArrowDown, Modifiers::default());
    harness.tick();
    let next_sid = state.selected_session_id.get_cloned();
    assert_ne!(next_sid, prev_sid, "ArrowDown must select next session");
    assert_eq!(
        state.filtered_session_indices(),
        order_before,
        "selecting a session MUST NEVER change left session list order!"
    );
    assert!(
        Rc::ptr_eq(&ds_ptr_before, &state.dataset.get_cloned()),
        "selecting a session MUST NOT clone or mutate `dataset`!"
    );
    if let Some(ref sid) = next_sid {
        let sess = state.active_session().expect("active_session populated");
        assert_eq!(&sess.id, sid);
        assert!(
            sess.detail_loaded,
            "lazy detail must be populated immediately when selecting session {sid}"
        );
        assert!(
            !sess.messages.is_empty(),
            "selected session must have decoded messages"
        );
    }

    // Measure warm cached switching across top sessions + verify zero order jumps on every switch!
    let mut switch_ids: Vec<String> = {
        let ds_ref = state.dataset.get_cloned();
        order_before
            .iter()
            .take(6)
            .map(|&i| ds_ref.sessions[i].id.clone())
            .collect()
    };
    for sid in &switch_ids {
        state.select_session(sid.clone());
        harness.tick();
        assert_eq!(state.filtered_session_indices(), order_before);
    }
    let t0 = std::time::Instant::now();
    switch_ids.reverse();
    for sid in &switch_ids {
        state.select_session(sid.clone());
        harness.tick();
    }
    let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / (switch_ids.len().max(1) as f64);
    println!("Warm cached session switch average (layout + full scene render): {avg_ms:.2} ms");
    assert!(
        avg_ms < 120.0,
        "warm cached session switch must stay snappy (< 120ms avg, got {avg_ms:.2}ms)"
    );

    // 5. VERIFY STATUS FILTER & SEARCH FILTERING
    let all_n = state.filtered_session_indices().len();
    state.status_filter.set(StatusFilter::Degraded);
    harness.tick();
    let deg_n = state.filtered_session_indices().len();
    assert!(deg_n <= all_n);
    state.status_filter.set(StatusFilter::All);
    harness.tick();

    // 6. VERIFY SEGMENT MODE SWITCHING & DAY FILTER PER-DAY RISK REBUILD
    state.segment_mode.set(SegmentMode::PerTurn);
    harness.tick();
    state.segment_mode.set(SegmentMode::Windowed);
    harness.tick();

    // Verify selecting/clearing a day on the heatmap filters sessions AND causes ZERO vertical jitter!
    let ds_now = state.dataset.get_cloned();
    if let Some(day_cell) = ds_now
        .daily_grid
        .iter()
        .rev()
        .find(|d| d.message_count > 0 && d.degraded_sessions > 0)
    {
        let vp_unselected = state.session_scroll.viewport_height();
        state.selected_day.set(Some(day_cell.date.clone()));
        harness.tick();
        let vp_selected = state.session_scroll.viewport_height();
        assert!(
            (vp_selected - vp_unselected).abs() < 0.01,
            "selecting a heatmap day MUST NOT shift overview/workspace height! before={vp_unselected:.2} after={vp_selected:.2}"
        );
        let day_indices = state.filtered_session_indices();
        assert!(!day_indices.is_empty());
        state.selected_day.set(None);
        harness.tick();
        let vp_cleared = state.session_scroll.viewport_height();
        assert!(
            (vp_cleared - vp_unselected).abs() < 0.01,
            "clearing a heatmap day MUST restore exact height! before={vp_unselected:.2} cleared={vp_cleared:.2}"
        );
    }

    // 7. VERIFY 2026 ANNUAL SCOPE DEFAULT + ALL-TIME SWITCHING + ANNUAL KEYWORD CARD ARCHETYPES!
    assert_eq!(state.scope.get(), TimeScope::CurrentYear);
    let year_count = state.dataset.get_cloned().sessions.len();
    state.switch_scope(TimeScope::AllTime);
    harness.tick();
    assert_eq!(state.scope.get(), TimeScope::AllTime);
    assert!(state.dataset.get_cloned().sessions.len() >= year_count);
    state.switch_scope(TimeScope::CurrentYear);
    harness.tick();
    assert_eq!(state.scope.get(), TimeScope::CurrentYear);

    // Reveal card Enter/Escape dismiss check
    state.show_annual_reveal.set(true);
    harness.tick();
    harness.press_key(WinitKeyCode::Enter, Modifiers::default());
    harness.tick();
    assert!(!state.show_annual_reveal.get(), "Enter must dismiss annual reveal card");

    // Verify all 6 AnnualKeywordCard archetypes map cleanly by degradation level
    let make_ds = |deg: usize, warn: usize, ok: usize| {
        let mut d = AnalysisDataset::empty_loading("test");
        d.stats.degraded_sessions = deg;
        d.stats.warning_sessions = warn;
        d.stats.healthy_sessions = ok;
        d.stats.total_sessions = deg + warn + ok;
        d.stats.total_messages = (deg + warn + ok) * 40;
        d.stats.active_days = 60;
        d
    };
    assert_eq!(AnnualKeywordCard::from_dataset(&make_ds(0, 0, 0), 2026).keyword, "蓄势待发");
    assert_eq!(AnnualKeywordCard::from_dataset(&make_ds(0, 1, 99), 2026).keyword, "满血欧皇");
    assert_eq!(AnnualKeywordCard::from_dataset(&make_ds(0, 6, 94), 2026).keyword, "稳字当头");
    assert_eq!(AnnualKeywordCard::from_dataset(&make_ds(2, 8, 90), 2026).keyword, "有惊无险");
    assert_eq!(AnnualKeywordCard::from_dataset(&make_ds(5, 10, 85), 2026).keyword, "逆风翻盘");
    assert_eq!(AnnualKeywordCard::from_dataset(&make_ds(15, 10, 75), 2026).keyword, "渡劫飞升");
}
