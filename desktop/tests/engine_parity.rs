use std::path::Path;

use modeltrace_studio::engine::{
    analyzer::{SegmentMode, SeverityLevel, analyze_dataset},
    bank::{
        CanonicalContext, UnifiedPassiveModel, is_degradation_target, variant_tier,
    },
    features::{PURE_EN_BG, PURE_EN_FUNC, PURE_ZH_BG, PURE_ZH_FUNC, StreamingTextCounter, extract_text_vector},
    loader::{LoadOptions, build_demo_sessions, discover_banks, load_source},
};

#[test]
fn capability_hierarchy_astra_sol_terra_luna_is_enforced() {
    assert_eq!(variant_tier("gpt-6.3-astra"), Some(3));
    assert_eq!(variant_tier("gpt-6.1-sol"), Some(2));
    assert_eq!(variant_tier("gpt-6.1-terra"), Some(1));
    assert_eq!(variant_tier("gpt-5.6-luna"), Some(0));

    // Normal / same-base / upgrade pairs: MUST NEVER be flagged as degradation!
    assert!(!is_degradation_target("gpt-6.1-sol", "gpt-6-astra"));
    assert!(!is_degradation_target("gpt-6-sol", "gpt-6-astra"));
    assert!(!is_degradation_target("gpt-6.2-sol", "gpt-6-astra"));
    assert!(!is_degradation_target("gpt-6-astra", "gpt-6.1-sol"));
    assert!(!is_degradation_target("gpt-6.2-astra", "gpt-6.3-astra"));
    assert!(!is_degradation_target("gpt-5.6-luna", "gpt-5.6-terra"));
    assert!(!is_degradation_target("gpt-5.6-luna", "gpt-5.6-sol"));
    assert!(!is_degradation_target("gpt-5.6-luna", "gpt-6-astra"));

    // True downgrade pairs along `astra > sol > terra > luna` + generation
    assert!(is_degradation_target("gpt-6.3-astra", "gpt-5.6-luna"));
    assert!(is_degradation_target("gpt-6.3-astra", "gpt-6-sol"));
    assert!(is_degradation_target("gpt-6-astra", "gpt-6-sol"));
    assert!(is_degradation_target("gpt-6.1-sol", "gpt-5.6-terra"));
    assert!(is_degradation_target("gpt-6.1-sol", "gpt-5.6-luna"));
    assert!(is_degradation_target("gpt-5.6-terra", "gpt-5.6-luna"));
    assert!(is_degradation_target("gpt-5.6-sol", "gpt-5.6-terra"));
}

#[test]
fn embedded_builtin_banks_load_without_external_files() {
    let codex_bank = UnifiedPassiveModel::load(
        modeltrace_studio::engine::bank::EMBEDDED_CODEX_DOMAIN_BANK_ID,
    )
    .expect("load embedded Codex domain bank");
    let univ_bank = UnifiedPassiveModel::load(
        modeltrace_studio::engine::bank::EMBEDDED_UNIVERSAL_4D_BANK_ID,
    )
    .expect("load embedded universal 4D bank");
    assert!(codex_bank.tier1.contains_key("zh"));
    assert!(codex_bank.tier1.contains_key("en"));
    assert_eq!(codex_bank.tier1["zh"].models.len(), 8);
    assert_eq!(univ_bank.models().len(), 11);
}

#[test]
fn bank_dimensions_and_streaming_counter_match_python_exact() {
    let bank_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("banks/unified_bank_v1.json");
    let bank = UnifiedPassiveModel::load(&bank_path).expect("load unified_bank_v1.json");

    assert_eq!(bank.models().len(), 11);
    let zh = bank.tier1.get("zh").expect("zh bank");
    let en = bank.tier1.get("en").expect("en bank");
    assert_eq!(zh.mean.len(), PURE_ZH_FUNC.len() + PURE_ZH_BG.len());
    assert_eq!(en.mean.len(), PURE_EN_FUNC.len() + PURE_EN_BG.len());

    // Streaming delta equivalence (1-char chunks vs full batch!)
    let sample = "当前我们已核对全部节点，但是因为上游配置尚未收敛，因此这里需要直接验证。In addition, we should verify that it is not only consistent, but also accurate.";
    let batch = extract_text_vector(sample, Some("zh")).unwrap();
    let mut streamed = StreamingTextCounter::new();
    for ch in sample.chars() {
        let mut s = String::new();
        s.push(ch);
        streamed.feed(&s);
    }
    streamed.finish_turn();
    let svec = streamed.to_vector(Some("zh"));
    assert_eq!(batch.len(), svec.len());
    for (a, b) in batch.iter().zip(svec.iter()) {
        assert!((a - b).abs() < 1e-12, "streaming mismatch: {a} vs {b}");
    }

    // Score healthy vs degraded prose + verify additive feature attribution sums cleanly!
    let healthy = "已按要求核对全部服务节点与容器挂载路径。先从上游入口开始逐项验证，均未发现异常回源或证书漂移。直接执行增量发布后，所有接口响应保持稳定，未出现超时或重试峰值。全部检查均已通过，记录归档完毕。".repeat(3);
    let degraded = "当前我已经检查了相关的配置文件，因此现在可以确认这里存在一些需要注意的情况。不过目前看来，这些改动并不会直接影响主要流程，但是我们仍然需要进一步观察当前的运行状态。此外，如果之后出现新的异常，另外还需要重新核对当前的日志记录，因此建议先保持观察。".repeat(3);

    let ctx = CanonicalContext {
        expected_model: "gpt-6.3-astra".to_string(),
        effort: "high".to_string(),
        complexity: "M".to_string(),
        client_family: "agent_codex".to_string(),
        lang: "zh".to_string(),
    };
    let vh = extract_text_vector(&healthy, Some("zh")).unwrap();
    let vd = extract_text_vector(&degraded, Some("zh")).unwrap();
    let rh = bank.score_text_and_telemetry(Some(&vh), healthy.chars().count(), &ctx, &[], None, 200);
    let rd = bank.score_text_and_telemetry(Some(&vd), degraded.chars().count(), &ctx, &[], None, 200);

    assert!(
        rd.expected_deficit.unwrap() > rh.expected_deficit.unwrap(),
        "degraded prose should have higher expected deficit than healthy prose ({:?} vs {:?})",
        rd.expected_deficit,
        rh.expected_deficit
    );
    assert!(!rd.top_markers.is_empty(), "should explain contributing linguistic markers");

    // Verify CUSUM never fires on a recovering/healthy segment and decays across idle gaps
    let mut cm = modeltrace_studio::engine::bank::CusumMonitor::new(1.30, 5.5);
    let (s1, a1) = cm.update(4.5);
    assert!(s1 > 3.0 && !a1);
    let (s2, a2) = cm.update(4.5);
    assert!(s2 >= 5.5 && a2, "active upward drift past threshold must alert");
    let (s3, a3) = cm.update(0.5);
    assert!(
        s3 >= 5.5 && !a3,
        "recovering healthy segment (delta < 0) must NOT alert even while state decays ({s3})"
    );
    cm.decay_for_gap(5);
    assert!(cm.state < 1.0, "multi-day idle gap must decay stale CUSUM state");

    // Verify mid-day degradation flip inside a busy healthy day is NEVER diluted to Healthy
    // on `daily_segments` or `DailyRollup`!
    let codex_bank = UnifiedPassiveModel::load(
        modeltrace_studio::engine::bank::EMBEDDED_CODEX_DOMAIN_BANK_ID,
    )
    .expect("load embedded codex bank");
    let healthy_msg = "已按要求核对全部服务节点与容器挂载路径。先从上游入口开始逐项验证，均未发现异常回源或证书漂移。直接执行增量发布后，所有接口响应保持稳定，未出现超时或重试峰值。全部检查均已通过，记录归档完毕。".repeat(3);
    let degraded_msg = "现在最后然后这里不再直接继续处理，因为当前状态已经完全不同，但是目前看来仍然需要重新核对，不过实际上这并不会改变现在的结果，因此最后还是建议先保持观察，然后再决定是否调整。".repeat(3);
    let mut msgs = Vec::new();
    // Construct local-calendar Day 1 (10:00) and Day 2 (10:00) so this test is 100% timezone-independent
    // on both UTC+8 developer machines and UTC+0 GitHub Actions runners.
    let day1_base: i64 = {
        use chrono::{Local, TimeZone};
        Local
            .with_ymd_and_hms(2026, 12, 22, 10, 0, 0)
            .single()
            .expect("valid local timestamp")
            .timestamp_millis()
    };
    let day2_base: i64 = day1_base + 24 * 3600_000;
    // 10 healthy messages (~12k chars) on Day 1 daytime
    for k in 0..10 {
        msgs.push(modeltrace_studio::engine::loader::RawMessage {
            turn_id: format!("t-h-{k}"),
            timestamp_ms: day1_base + k * 60_000,
            phase: "reply".to_string(),
            text: healthy_msg.clone(),
            reasoning_steps: 0,
            output_tokens: None,
            reasoning_tokens: None,
            duration_ms: None,
            first_token_ms: None,
            tool_calls: 0,
            tool_bugs: 0,
            effort: Some("max".to_string()),
            model: Some("gpt-6.3-astra".to_string()),
        });
    }
    // 4 degraded messages (~2.2k chars) on Day 1 late night + 4 degraded messages on Day 2
    for k in 0..4 {
        msgs.push(modeltrace_studio::engine::loader::RawMessage {
            turn_id: format!("t-d1-{k}"),
            timestamp_ms: day1_base + (6 * 3600 + k * 60) * 1000,
            phase: "reply".to_string(),
            text: degraded_msg.clone(),
            reasoning_steps: 0,
            output_tokens: None,
            reasoning_tokens: None,
            duration_ms: None,
            first_token_ms: None,
            tool_calls: 0,
            tool_bugs: 0,
            effort: Some("max".to_string()),
            model: Some("gpt-6.3-astra".to_string()),
        });
    }
    for k in 0..4 {
        msgs.push(modeltrace_studio::engine::loader::RawMessage {
            turn_id: format!("t-d2-{k}"),
            timestamp_ms: day2_base + k * 60_000,
            phase: "reply".to_string(),
            text: degraded_msg.clone(),
            reasoning_steps: 0,
            output_tokens: None,
            reasoning_tokens: None,
            duration_ms: None,
            first_token_ms: None,
            tool_calls: 0,
            tool_bugs: 0,
            effort: Some("max".to_string()),
            model: Some("gpt-6.3-astra".to_string()),
        });
    }
    let raw_flip = modeltrace_studio::engine::loader::RawSession {
        id: "synthetic-midday-flip".to_string(),
        title: "Synthetic Mid-Day Flip".to_string(),
        cwd: "reports".to_string(),
        expected_model: "gpt-6.3-astra".to_string(),
        effort: "max".to_string(),
        client_family: "agent_codex".to_string(),
        rollout_path: None,
        created_at_ms: day1_base,
        updated_at_ms: day2_base + 300_000,
        messages: msgs,
    };
    let info = modeltrace_studio::engine::loader::DataSourceInfo {
        label: "synthetic".to_string(),
        kind: "synthetic".to_string(),
        path: String::new(),
        loaded_sessions: 1,
        loaded_messages: 18,
        warning: None,
    };
    let ds_flip = analyze_dataset(&[raw_flip], info, &codex_bank, "embedded");
    let s_flip = &ds_flip.sessions[0];
    assert_eq!(s_flip.daily_segments.len(), 2);
    assert_eq!(
        s_flip.daily_segments[0].status,
        SeverityLevel::Degraded,
        "Day 1 mid-day degradation flip MUST be promoted to Degraded on daily_segments (got {:?}, risk={:.2})",
        s_flip.daily_segments[0].status,
        s_flip.daily_segments[0].risk
    );
    assert_eq!(
        s_flip.daily_segments[1].status,
        SeverityLevel::Degraded,
        "Day 2 continuation MUST remain Degraded"
    );
    assert!(
        ds_flip
            .daily_grid
            .iter()
            .filter(|d| d.severity == SeverityLevel::Degraded)
            .count()
            == 2,
        "BOTH Day 1 (mid-day flip) AND Day 2 MUST be Degraded on the daily heatmap!"
    );
}

#[test]
fn demo_and_discovered_banks_analyze_all_four_levels() {
    let banks = discover_banks();
    assert!(!banks.is_empty(), "must discover at least unified_bank_v1.json");
    let bank = UnifiedPassiveModel::load(&banks[0].path).expect("load discovered bank");

    let (raw, info) = build_demo_sessions();
    let ds = analyze_dataset(&raw, info, &bank, &banks[0].name);
    assert_eq!(ds.sessions.len(), 2);
    assert!(ds.daily_grid.len() >= 14 * 7);

    let flip_summary = &ds.sessions[0];
    assert_eq!(flip_summary.daily_segments.len(), 14);
    assert!(!flip_summary.segments(SegmentMode::Windowed).is_empty());
    assert!(!flip_summary.detail_loaded, "startup pass should defer per-message detail");

    // Verify lazy on-demand detail populates all 56 messages + per-turn segments!
    let flip_detail = modeltrace_studio::engine::analyze_session_detail(
        &raw[0],
        &bank,
        &ds.domain_offsets,
        None,
    );
    assert!(flip_detail.detail_loaded);
    assert!(!flip_detail.segments(SegmentMode::PerTurn).is_empty());
    assert_eq!(flip_detail.messages.len(), 56);
    assert!(
        flip_detail.status >= SeverityLevel::Warning,
        "demo Dec 23 flip session should trigger warning/degraded, got {:?}",
        flip_detail.status
    );

    // Also benchmark real local ~/.codex indexed fast load (should finish in a few seconds!)
    let t0 = std::time::Instant::now();
    let (real_raw, real_info) = load_source(None, &LoadOptions::default());
    let real_ds = analyze_dataset(&real_raw, real_info, &bank, &banks[0].name);
    let elapsed = t0.elapsed();
    println!(
        "Real ~/.codex fast load + 260-session analysis completed in {:.2}s ({} sessions, {} messages) | degraded={}, warning={}, healthy={}",
        elapsed.as_secs_f64(),
        real_ds.sessions.len(),
        real_ds.stats.total_messages,
        real_ds.stats.degraded_sessions,
        real_ds.stats.warning_sessions,
        real_ds.stats.healthy_sessions,
    );
    let deg_days: Vec<&str> = real_ds
        .daily_grid
        .iter()
        .filter(|d| d.severity == SeverityLevel::Degraded)
        .map(|d| d.date.as_str())
        .collect();
    let warn_days: Vec<&str> = real_ds
        .daily_grid
        .iter()
        .filter(|d| d.severity == SeverityLevel::Warning)
        .map(|d| d.date.as_str())
        .collect();
    println!("  Degraded heatmap days ({}): {:?}", deg_days.len(), deg_days);
    println!("  Warning  heatmap days ({}): {:?}", warn_days.len(), warn_days);
    println!("  Top flagged sessions:");
    let mut ranked: Vec<_> = real_ds
        .sessions
        .iter()
        .filter(|s| s.status >= SeverityLevel::Warning)
        .collect();
    ranked.sort_by(|a, b| {
        b.status
            .cmp(&a.status)
            .then_with(|| b.overall_risk.partial_cmp(&a.overall_risk).unwrap())
    });
    for s in ranked.iter().take(15) {
        println!(
            "    {:?} {:4.2}σ {} {} -> {} (cusum={:.2}, cp={:?}) {}",
            s.status,
            s.overall_risk,
            s.short_id,
            s.expected_model,
            s.top_model,
            s.cusum_peak,
            s.changepoint_label,
            s.title.chars().take(36).collect::<String>()
        );
    }
    if let Some(flip) = real_ds
        .sessions
        .iter()
        .find(|s| s.status == SeverityLevel::Degraded && s.daily_segments.len() >= 4)
    {
        println!(
            "  [Multi-Day Degraded Sample] status={:?} risk={:.2}σ cusum={:.2} cp={:?} days={}",
            flip.status,
            flip.overall_risk,
            flip.cusum_peak,
            flip.changepoint_label,
            flip.daily_segments.len()
        );
    }
    assert!(!real_ds.sessions.is_empty());
    assert!(real_ds.stats.total_messages > 0);
}

#[test]
fn evening_coding_agent_cliff_after_idle_pause_is_detected() {
    use chrono::{Local, TimeZone};
    let codex_bank = UnifiedPassiveModel::load(
        modeltrace_studio::engine::bank::EMBEDDED_CODEX_DOMAIN_BANK_ID,
    )
    .expect("load embedded codex bank");

    let healthy_chunk = "已按要求核对全部服务节点与容器挂载路径。先从上游入口开始逐项验证，均未发现异常回源或证书漂移。直接执行增量发布后，所有接口响应保持稳定，未出现超时或重试峰值。全部检查均已通过，记录归档完毕。".repeat(2);
    let degraded_commentary = "现在最后然后这里不再直接继续处理，因为当前状态已经完全不同，但是目前看来仍然需要重新核对，不过实际上这并不会改变现在的结果，因此最后还是建议先保持观察，然后再决定是否调整。".repeat(2);

    let day1 = Local
        .with_ymd_and_hms(2026, 12, 29, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let day2 = day1 + 24 * 3600_000;
    let day3_morning = day1 + 48 * 3600_000;
    let day3_evening = day3_morning + 9 * 3600_000; // 9h idle pause on Day 3

    let make_msg = |tid: &str, ts: i64, text: &str| modeltrace_studio::engine::loader::RawMessage {
        turn_id: tid.to_string(),
        timestamp_ms: ts,
        phase: "commentary".to_string(),
        text: text.to_string(),
        reasoning_steps: 0,
        output_tokens: None,
        reasoning_tokens: None,
        duration_ms: None,
        first_token_ms: None,
        tool_calls: 0,
        tool_bugs: 0,
        effort: Some("max".to_string()),
        model: Some("gpt-6.3-astra".to_string()),
    };

    let mut msgs = Vec::new();
    // Days 1 & 2: healthy prose (2k chars each)
    for k in 0..8 {
        msgs.push(make_msg(&format!("d1-{k}"), day1 + k * 60_000, &healthy_chunk));
    }
    for k in 0..8 {
        msgs.push(make_msg(&format!("d2-{k}"), day2 + k * 60_000, &healthy_chunk));
    }
    // Day 3 morning: ~1,100 healthy chars (< 1800 target!) so without idle-gap splitting it
    // would have merged into evening degraded text!
    for k in 0..5 {
        msgs.push(make_msg(
            &format!("d3m-{k}"),
            day3_morning + k * 60_000,
            &healthy_chunk,
        ));
    }
    // Day 3 evening (after 9h pause): 6 short degraded coding-agent updates (~1,080 chars)
    for k in 0..6 {
        msgs.push(make_msg(
            &format!("d3e-{k}"),
            day3_evening + k * 120_000,
            &degraded_commentary,
        ));
    }

    let raw = modeltrace_studio::engine::loader::RawSession {
        id: "synthetic-evening-cliff".to_string(),
        title: "Synthetic Multi-Day Evening Cliff".to_string(),
        cwd: "repo".to_string(),
        expected_model: "gpt-6.3-astra".to_string(),
        effort: "max".to_string(),
        client_family: "agent_codex".to_string(),
        rollout_path: None,
        created_at_ms: day1,
        updated_at_ms: day3_evening + 600_000,
        messages: msgs,
    };
    let info = modeltrace_studio::engine::loader::DataSourceInfo {
        label: "synthetic".to_string(),
        kind: "synthetic".to_string(),
        path: String::new(),
        loaded_sessions: 1,
        loaded_messages: 27,
        warning: None,
    };
    let ds = analyze_dataset(&[raw], info, &codex_bank, "embedded");
    let sess = &ds.sessions[0];
    assert_eq!(sess.daily_segments.len(), 3);
    assert_eq!(sess.daily_segments[0].status, SeverityLevel::Healthy);
    assert_eq!(sess.daily_segments[1].status, SeverityLevel::Healthy);
    assert_eq!(
        sess.daily_segments[2].status,
        SeverityLevel::Degraded,
        "Day 3 unrecovered evening degradation cliff after 9h pause MUST promote to Degraded (got {:?}, risk={:.2})",
        sess.daily_segments[2].status,
        sess.daily_segments[2].risk
    );
    assert_eq!(sess.status, SeverityLevel::Degraded);
    assert_eq!(sess.changepoint_label.as_deref(), Some("12-31"));
    assert_eq!(
        ds.daily_grid
            .iter()
            .filter(|d| d.severity == SeverityLevel::Degraded)
            .count(),
        1,
        "Day 3 must show as Degraded on the daily heatmap"
    );
}

#[test]
fn isolated_mid_session_blip_in_two_day_thread_does_not_false_positive() {
    use chrono::{Local, TimeZone};
    let codex_bank = UnifiedPassiveModel::load(
        modeltrace_studio::engine::bank::EMBEDDED_CODEX_DOMAIN_BANK_ID,
    )
    .expect("load embedded codex bank");

    let healthy_chunk = "已按要求核对全部服务节点与容器挂载路径。先从上游入口开始逐项验证，均未发现异常回源或证书漂移。直接执行增量发布后，所有接口响应保持稳定，未出现超时或重试峰值。全部检查均已通过，记录归档完毕。".repeat(2);
    let blip_chunk = "现在最后然后这里不再直接继续处理，因为当前状态已经完全不同，但是目前看来仍然需要重新核对，不过实际上这并不会改变现在的结果，因此最后还是建议先保持观察，然后再决定是否调整。".repeat(2);

    let day1 = Local
        .with_ymd_and_hms(2026, 12, 13, 8, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let day2 = day1 + 24 * 3600_000;

    let make_msg = |tid: &str, ts: i64, text: &str| modeltrace_studio::engine::loader::RawMessage {
        turn_id: tid.to_string(),
        timestamp_ms: ts,
        phase: "commentary".to_string(),
        text: text.to_string(),
        reasoning_steps: 0,
        output_tokens: None,
        reasoning_tokens: None,
        duration_ms: None,
        first_token_ms: None,
        tool_calls: 0,
        tool_bugs: 0,
        effort: Some("high".to_string()),
        model: Some("gpt-6.3-astra".to_string()),
    };

    let mut msgs = Vec::new();
    // Day 1 morning: 2 healthy windows (~4k chars)
    for k in 0..16 {
        msgs.push(make_msg(&format!("h1-{k}"), day1 + k * 60_000, &healthy_chunk));
    }
    // Day 1 mid-morning after 60m pause: 1 isolated 1.1k-char noisy window
    let blip_t = day1 + 2 * 3600_000;
    for k in 0..6 {
        msgs.push(make_msg(&format!("blip-{k}"), blip_t + k * 60_000, &blip_chunk));
    }
    // Day 1 afternoon after 60m pause: immediately recovers into 3 healthy windows (~6k chars)
    let rec_t = blip_t + 90 * 60_000;
    for k in 0..24 {
        msgs.push(make_msg(&format!("h2-{k}"), rec_t + k * 60_000, &healthy_chunk));
    }
    // Day 2: 2 healthy windows (~4k chars)
    for k in 0..16 {
        msgs.push(make_msg(&format!("h3-{k}"), day2 + k * 60_000, &healthy_chunk));
    }

    let raw = modeltrace_studio::engine::loader::RawSession {
        id: "synthetic-isolated-blip".to_string(),
        title: "Synthetic 2-Day Healthy Session With Single Blip".to_string(),
        cwd: "web".to_string(),
        expected_model: "gpt-6.3-astra".to_string(),
        effort: "high".to_string(),
        client_family: "agent_codex".to_string(),
        rollout_path: None,
        created_at_ms: day1,
        updated_at_ms: day2 + 960_000,
        messages: msgs,
    };
    let info = modeltrace_studio::engine::loader::DataSourceInfo {
        label: "synthetic".to_string(),
        kind: "synthetic".to_string(),
        path: String::new(),
        loaded_sessions: 1,
        loaded_messages: 62,
        warning: None,
    };
    let ds = analyze_dataset(&[raw], info, &codex_bank, "embedded");
    let sess = &ds.sessions[0];
    assert_eq!(sess.daily_segments.len(), 2);
    assert!(
        sess.window_segments.len() >= 6,
        "expected multi-window 2-day session, got {}",
        sess.window_segments.len()
    );
    assert!(
        sess.status < SeverityLevel::Degraded,
        "isolated mid-session blip immediately followed by healthy windows must NOT flag Degraded (got {:?}, risk={:.2}, cp={:?})",
        sess.status,
        sess.overall_risk,
        sess.changepoint_label
    );
    assert!(
        sess.changepoint_label.is_none(),
        "non-degraded session must not emit a changepoint badge (got {:?})",
        sess.changepoint_label
    );
    assert_eq!(
        ds.daily_grid
            .iter()
            .filter(|d| d.severity == SeverityLevel::Degraded)
            .count(),
        0,
        "daily heatmap must remain clean on an isolated mid-session blip"
    );
}

#[test]
fn degraded_cliff_is_never_erased_by_nodata_or_mild_trailing_window() {
    use chrono::{Local, TimeZone};
    let codex_bank = UnifiedPassiveModel::load(
        modeltrace_studio::engine::bank::EMBEDDED_CODEX_DOMAIN_BANK_ID,
    )
    .expect("load embedded codex bank");

    let healthy_chunk = "已按要求核对全部服务节点与容器挂载路径。先从上游入口开始逐项验证，均未发现异常回源或证书漂移。直接执行增量发布后，所有接口响应保持稳定，未出现超时或重试峰值。全部检查均已通过，记录归档完毕。".repeat(2);
    let degraded_chunk = "现在最后然后这里不再直接继续处理，因为当前状态已经完全不同，但是目前看来仍然需要重新核对，不过实际上这并不会改变现在的结果，因此最后还是建议先保持观察，然后再决定是否调整。".repeat(2);
    // Neutral / mild trailing commentary (~200 chars each; 3 msgs = ~600 chars)
    let mild_tail = "当前配置与发布流水线仍在运行中，已经完成安全扫描和容器构建，接下来会继续观察部署目标是否出现异常。";

    let day1 = Local
        .with_ymd_and_hms(2026, 12, 29, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let day2 = day1 + 24 * 3600_000;
    let day3_morning = day1 + 48 * 3600_000;
    let day3_evening = day3_morning + 9 * 3600_000;

    let make_msg = |tid: &str, ts: i64, text: &str| modeltrace_studio::engine::loader::RawMessage {
        turn_id: tid.to_string(),
        timestamp_ms: ts,
        phase: "commentary".to_string(),
        text: text.to_string(),
        reasoning_steps: 0,
        output_tokens: None,
        reasoning_tokens: None,
        duration_ms: None,
        first_token_ms: None,
        tool_calls: 0,
        tool_bugs: 0,
        effort: Some("max".to_string()),
        model: Some("gpt-6.3-astra".to_string()),
    };

    let build_base = || {
        let mut msgs = Vec::new();
        for k in 0..8 {
            msgs.push(make_msg(&format!("d1-{k}"), day1 + k * 60_000, &healthy_chunk));
        }
        for k in 0..8 {
            msgs.push(make_msg(&format!("d2-{k}"), day2 + k * 60_000, &healthy_chunk));
        }
        // Day 3 morning: ~4,000 healthy chars
        for k in 0..18 {
            msgs.push(make_msg(
                &format!("d3m-{k}"),
                day3_morning + k * 60_000,
                &healthy_chunk,
            ));
        }
        // Day 3 evening: 11 degraded messages (~1,980 chars -> closes a full ~1,900ch degraded window)
        for k in 0..11 {
            msgs.push(make_msg(
                &format!("d3e-{k}"),
                day3_evening + k * 120_000,
                &degraded_chunk,
            ));
        }
        msgs
    };

    // Case A: followed by an unscored <450ch NoData stub after a 50m gap (must NEVER count as recovery!)
    let mut msgs_nodata = build_base();
    msgs_nodata.push(make_msg(
        "d3-stub",
        day3_evening + 90 * 60_000,
        &mild_tail.repeat(4),
    ));
    // Case B: followed immediately by a ~600ch Mild/short trailing tail (must NEVER erase the 5σ cliff!)
    let mut msgs_mild = build_base();
    for k in 0..12 {
        msgs_mild.push(make_msg(
            &format!("d3-tail-{k}"),
            day3_evening + (24 + k * 2) * 60_000,
            mild_tail,
        ));
    }

    for (label, msgs) in [("nodata_stub", msgs_nodata), ("mild_tail", msgs_mild)] {
        let last_ts = msgs.last().unwrap().timestamp_ms;
        let raw = modeltrace_studio::engine::loader::RawSession {
            id: format!("synthetic-tail-{label}"),
            title: format!("Synthetic Tail {label}"),
            cwd: "repo".to_string(),
            expected_model: "gpt-6.3-astra".to_string(),
            effort: "max".to_string(),
            client_family: "agent_codex".to_string(),
            rollout_path: None,
            created_at_ms: day1,
            updated_at_ms: last_ts,
            messages: msgs,
        };
        let info = modeltrace_studio::engine::loader::DataSourceInfo {
            label: "synthetic".to_string(),
            kind: "synthetic".to_string(),
            path: String::new(),
            loaded_sessions: 1,
            loaded_messages: raw.messages.len(),
            warning: None,
        };
        let ds = analyze_dataset(&[raw], info, &codex_bank, "embedded");
        let sess = &ds.sessions[0];
        assert_eq!(
            sess.daily_segments[2].status,
            SeverityLevel::Degraded,
            "[{label}] Day 3 degraded cliff MUST NOT be erased by trailing stub/tail (got {:?}, risk={:.2})",
            sess.daily_segments[2].status,
            sess.daily_segments[2].risk
        );
        assert_eq!(
            sess.status,
            SeverityLevel::Degraded,
            "[{label}] session must remain Degraded"
        );
        assert_eq!(
            ds.daily_grid
                .iter()
                .filter(|d| d.severity == SeverityLevel::Degraded)
                .count(),
            1,
            "[{label}] Day 3 heatmap cell must remain Degraded"
        );
    }

    // Also verify a Tier-1-healthy `agent_codex` day with 2/5 zero-reasoning status turns
    // does NOT emit an inconsistent >3.5σ blue dot above the red degradation line.
    let healthy_day_text = healthy_chunk.repeat(4);
    let vec_h = extract_text_vector(&healthy_day_text, Some("zh")).unwrap();
    let ctx = CanonicalContext {
        expected_model: "gpt-6.3-astra".to_string(),
        effort: "high".to_string(),
        complexity: "M".to_string(),
        client_family: "agent_codex".to_string(),
        lang: "zh".to_string(),
    };
    let tel = vec![
        modeltrace_studio::engine::bank::Tier0Telemetry {
            output_tokens: Some(4300),
            reasoning_tokens: Some(100),
            duration_ms: None,
            first_token_ms: None,
            n_tools: 0,
            n_tool_bugs: 0,
        },
        modeltrace_studio::engine::bank::Tier0Telemetry {
            output_tokens: Some(2700),
            reasoning_tokens: Some(50),
            duration_ms: None,
            first_token_ms: None,
            n_tools: 0,
            n_tool_bugs: 0,
        },
        modeltrace_studio::engine::bank::Tier0Telemetry {
            output_tokens: Some(530),
            reasoning_tokens: Some(0),
            duration_ms: None,
            first_token_ms: None,
            n_tools: 0,
            n_tool_bugs: 0,
        },
        modeltrace_studio::engine::bank::Tier0Telemetry {
            output_tokens: Some(600),
            reasoning_tokens: Some(0),
            duration_ms: None,
            first_token_ms: None,
            n_tools: 0,
            n_tool_bugs: 0,
        },
        modeltrace_studio::engine::bank::Tier0Telemetry {
            output_tokens: Some(6500),
            reasoning_tokens: Some(200),
            duration_ms: None,
            first_token_ms: None,
            n_tools: 0,
            n_tool_bugs: 0,
        },
    ];
    let res = codex_bank.score_text_and_telemetry(
        Some(&vec_h),
        healthy_day_text.chars().count(),
        &ctx,
        &tel,
        None,
        450,
    );
    assert_eq!(res.status, "ok");
    assert!(
        res.combined_risk <= 2.2,
        "Tier-1 healthy agent day with 2/5 z0 turns must NOT plot >2.2σ (got {:.2}σ)",
        res.combined_risk
    );
}
