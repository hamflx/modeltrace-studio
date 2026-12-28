use std::path::PathBuf;

use modeltrace_studio::engine::loader::{LoadOptions, discover_banks, load_source};
use modeltrace_studio::ui::{
    AppState, ModelTraceApp,
    palette::{studio_dark_theme, studio_light_theme},
};
use wanxiang::prelude::*;

#[test]
fn render_visual_gpu_snapshots_dark_hover_and_light() {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/visual_snapshots");
    std::fs::create_dir_all(&out_dir).expect("create snapshot dir");

    let banks = discover_banks();
    assert!(!banks.is_empty(), "must find at least one valid bank");
    let (raw, info) = load_source(None, &LoadOptions::default());

    let state_slot = std::rc::Rc::new(std::cell::RefCell::new(None::<AppState>));
    let slot_fill = state_slot.clone();

    let mut harness = TestHarness::new(1440, 900, 1.0, move |ctx| {
        let state = AppState::initialize(ctx, raw, info, banks, 0);
        // Prefer an illustrative multi-day session if present in local data
        let ds = state.dataset.get_cloned();
        if let Some(s) = ds
            .sessions
            .iter()
            .find(|s| s.span_days >= 5 && s.message_count >= 50)
        {
            state.select_session(s.id.clone());
        }
        *slot_fill.borrow_mut() = Some(state.clone());
        ModelTraceApp::new(ctx, state)
    });

    let state = state_slot.borrow().clone().unwrap();

    // 1. Default Festive Light Theme workspace (warm ivory + cinnabar-gold + 2026 Keyword Card!)
    let light_path = out_dir.join("03_light_theme.png");
    harness
        .render_to_png(&light_path)
        .expect("render 03_light_theme.png");
    assert!(light_path.exists());

    // 2. Waiting Phase 2026 Fortune Draw Card snapshot!
    state.is_loading.set(true);
    harness.tick();
    let loading_card_path = out_dir.join("07_year_end_loading_card.png");
    harness
        .render_to_png(&loading_card_path)
        .expect("render 07_year_end_loading_card.png");
    assert!(loading_card_path.exists());

    // 3. Unveiled Exclusive 2026 Keyword Card snapshot (Light festive default)!
    state.is_loading.set(false);
    state.show_annual_reveal.set(true);
    harness.tick();
    let reveal_card_path = out_dir.join("08_year_end_reveal_card.png");
    harness
        .render_to_png(&reveal_card_path)
        .expect("render 08_year_end_reveal_card.png");
    assert!(reveal_card_path.exists());

    // 4. Festive Dark Theme (Obsidian-Gold) overview snapshot!
    state.show_annual_reveal.set(false);
    state.is_dark.set(true);
    harness.theme().set(studio_dark_theme());
    harness.tick();
    let dark_path = out_dir.join("01_dark_overview.png");
    harness
        .render_to_png(&dark_path)
        .expect("render 01_dark_overview.png");
    assert!(dark_path.exists());

    // 5. Interactive hover on Daily Heatmap + Segment Chart click-to-filter on peak degraded segment!
    {
        let ds = state.dataset.get_cloned();
        if let Some(sid) = state.selected_session_id.get_cloned() {
            if let Some(sess) = ds.sessions.iter().find(|s| s.id == sid) {
                let segs = sess.segments(state.segment_mode.get());
                if !segs.is_empty() {
                    let peak_idx = segs
                        .iter()
                        .enumerate()
                        .max_by(|a, b| {
                            a.1.risk
                                .partial_cmp(&b.1.risk)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    state.toggle_segment_selection(peak_idx);
                    state.hovered_segment_idx.set(Some(peak_idx));
                }
            }
        }
        if let Some((didx, _)) = ds
            .daily_grid
            .iter()
            .enumerate()
            .rev()
            .find(|(_, d)| d.message_count > 0 && d.degraded_sessions > 0)
        {
            state.hovered_day_idx.set(Some(didx));
        }
    }
    harness.tick();
    let interact_path = out_dir.join("02_dark_interactive_tooltips.png");
    harness
        .render_to_png(&interact_path)
        .expect("render 02_dark_interactive_tooltips.png");

    // 6. Open Model dropdown in Light mode to verify floating popup alignment & edge-to-edge rows!
    state.hovered_day_idx.set(None);
    state.hovered_segment_idx.set(None);
    state.selected_segment_idx.set(None);
    state.message_filter.set(modeltrace_studio::ui::state::MessageFilter::All);
    state.is_dark.set(false);
    harness.theme().set(studio_light_theme());
    harness.tick();
    harness.click(1110.0, 34.0);
    harness.tick();
    let light_dd_path = out_dir.join("06_light_dropdown_open.png");
    harness
        .render_to_png(&light_dd_path)
        .expect("render 06_light_dropdown_open.png");
    harness.click(400.0, 400.0);
    harness.tick();
}
