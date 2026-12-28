//! Read-only CLI audit tool using the exact `modeltrace_studio::engine`
//! (with compiled-in embedded banks) to inspect any machine's `~/.codex` sessions.

use std::path::PathBuf;

use modeltrace_studio::engine::{
    LoadOptions, SegmentMode, SeverityLevel, UnifiedPassiveModel, analyze_session_detail,
    analyzer::analyze_dataset, discover_banks, load_source,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut query: Option<String> = None;
    let mut bank_idx: usize = 0;
    let mut max_sessions: usize = 320;
    let mut list_cwd: Option<String> = None;
    let mut dec_audit = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--december-audit" | "--full" => {
                dec_audit = true;
                i += 1;
            }
            "--query" | "-q" if i + 1 < args.len() => {
                query = Some(args[i + 1].clone());
                i += 2;
            }
            "--bank" | "-b" if i + 1 < args.len() => {
                bank_idx = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--limit" | "-n" if i + 1 < args.len() => {
                max_sessions = args[i + 1].parse().unwrap_or(320);
                i += 2;
            }
            "--cwd" if i + 1 < args.len() => {
                list_cwd = Some(args[i + 1].clone());
                i += 2;
            }
            _ => {
                if query.is_none() {
                    query = Some(args[i].clone());
                }
                i += 1;
            }
        }
    }

    if let Some(ref cwd_sub) = list_cwd {
        if let Some(cdir) = modeltrace_studio::engine::loader::default_codex_dir() {
            let con = rusqlite::Connection::open_with_flags(
                cdir.join("state_5.sqlite"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .expect("open state_5.sqlite");
            let mut stmt = con
                .prepare(
                    "SELECT id, COALESCE(model,''), cwd, created_at, updated_at, archived, COALESCE(title,'')
                     FROM threads
                     WHERE lower(cwd) LIKE ?1 OR lower(title) LIKE ?1
                     ORDER BY COALESCE(updated_at_ms, updated_at * 1000) DESC
                     LIMIT 40",
                )
                .unwrap();
            let pat = format!("%{}%", cwd_sub.to_lowercase());
            println!("=== Threads matching cwd/title {:?} ===", cwd_sub);
            let rows = stmt
                .query_map([&pat], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                })
                .unwrap();
            for row in rows.flatten() {
                let (id, m, cwd, cat, uat, arch, title) = row;
                let c_day = modeltrace_studio::engine::loader::format_day_local(cat * 1000);
                let u_day = modeltrace_studio::engine::loader::format_day_local(uat * 1000);
                let u_tm = modeltrace_studio::engine::loader::format_time_local(uat * 1000);
                let t_clean: String = title
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("")
                    .chars()
                    .take(55)
                    .collect();
                println!(
                    "  {} arch={} {:13} {}..{} {} | {} | {}",
                    &id[..13.min(id.len())],
                    arch,
                    m,
                    c_day,
                    u_day,
                    u_tm,
                    cwd,
                    t_clean
                );
            }
            return;
        }
    }

    let banks = discover_banks();
    println!("Discovered {} bank(s):", banks.len());
    for (idx, b) in banks.iter().enumerate() {
        println!(
            "  [{idx}] {} ({} models, langs={:?}, path={})",
            b.name, b.n_models, b.langs, b.path
        );
    }
    let chosen = banks.get(bank_idx).expect("no bank available");
    let bank = UnifiedPassiveModel::load(&chosen.path).expect("load bank");

    let opts = LoadOptions {
        max_days: 180,
        max_sessions,
        enrich_rollout_limit: 0,
    };
    let t0 = std::time::Instant::now();
    let (raw_sessions, info) = load_source(None, &opts);
    let ds = analyze_dataset(&raw_sessions, info.clone(), &bank, &chosen.name);
    println!(
        "\nLoaded {} in {:.2}s | bank={} | degraded={}, warning={}, healthy={}, active_days={}",
        info.label,
        t0.elapsed().as_secs_f64(),
        ds.bank_name,
        ds.stats.degraded_sessions,
        ds.stats.warning_sessions,
        ds.stats.healthy_sessions,
        ds.stats.active_days
    );
    if !ds.domain_offsets.is_empty() {
        println!("Domain offsets: {:?}", ds.domain_offsets);
    }

    let deg_days: Vec<_> = ds
        .daily_grid
        .iter()
        .filter(|d| d.severity == SeverityLevel::Degraded)
        .collect();
    let warn_days: Vec<_> = ds
        .daily_grid
        .iter()
        .filter(|d| d.severity == SeverityLevel::Warning)
        .collect();
    println!("\n=== Degraded Heatmap Days ({}) ===", deg_days.len());
    for d in &deg_days {
        println!(
            "  {} | peak={:.2}σ avg={:.2}σ pool_z={:?} | deg={} warn={} ok={} | {} -> {}",
            d.date,
            d.peak_risk,
            d.avg_risk,
            d.pooled_deficit_z,
            d.degraded_sessions,
            d.warning_sessions,
            d.healthy_sessions,
            d.dominant_model,
            d.predicted_model
        );
    }
    println!("\n=== Warning Heatmap Days ({}) ===", warn_days.len());
    for d in &warn_days {
        println!(
            "  {} | peak={:.2}σ avg={:.2}σ pool_z={:?} | deg={} warn={} ok={} | {} -> {}",
            d.date,
            d.peak_risk,
            d.avg_risk,
            d.pooled_deficit_z,
            d.degraded_sessions,
            d.warning_sessions,
            d.healthy_sessions,
            d.dominant_model,
            d.predicted_model
        );
    }

    let mut ranked: Vec<_> = ds.sessions.iter().collect();
    ranked.sort_by(|a, b| {
        b.status
            .cmp(&a.status)
            .then_with(|| {
                b.overall_risk
                    .partial_cmp(&a.overall_risk)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    println!("\n=== Top 25 Sessions by Risk ===");
    for s in ranked.iter().take(25) {
        println!(
            "  {:?} {:5.2}σ cusum={:5.2} cp={:?} | {} {}..{} ({}d, {}m, {:.1}k) | {} -> {} | {}",
            s.status,
            s.overall_risk,
            s.cusum_peak,
            s.changepoint_label,
            s.short_id,
            s.first_day,
            s.last_day,
            s.span_days,
            s.message_count,
            s.total_chars as f64 / 1000.0,
            s.expected_model,
            s.top_model,
            s.title.chars().take(48).collect::<String>()
        );
    }

    if dec_audit {
        println!("\n=== ALL High-Risk Windowed Segments (Degraded or risk >= 3.4σ) ===");
        let mut win_hits = Vec::new();
        for s in &ds.sessions {
            let ws = &s.window_segments;
            for (idx, w) in ws.iter().enumerate() {
                if w.status == SeverityLevel::Degraded || w.risk >= 3.4 {
                    let prev_r = if idx > 0 { Some(ws[idx - 1].risk) } else { None };
                    let next_r = if idx + 1 < ws.len() { Some(ws[idx + 1].risk) } else { None };
                    let day_seg = s.daily_segments.iter().find(|d| d.day == w.day);
                    let day_r = day_seg.map(|d| d.risk).unwrap_or(0.0);
                    let day_ch = day_seg.map(|d| d.text_chars).unwrap_or(0);
                    win_hits.push((
                        w.day.clone(),
                        w.risk,
                        format!(
                            "  {} | {:13} {:11} {:5}ch {:2}m | {:13} -> {:13} | def={:+.3} z={:+5.2} risk={:4.2} cusum={:5.2} {:?} | prev={:?} next={:?} | day={:.2}σ({}ch)",
                            w.day,
                            s.short_id,
                            w.label,
                            w.text_chars,
                            w.message_count,
                            w.expected_model,
                            w.top_model,
                            w.deficit,
                            w.deficit_z,
                            w.risk,
                            w.cusum,
                            w.status,
                            prev_r.map(|v| (v * 100.0).round() / 100.0),
                            next_r.map(|v| (v * 100.0).round() / 100.0),
                            day_r,
                            day_ch,
                        ),
                    ));
                }
            }
        }
        win_hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.partial_cmp(&a.1).unwrap()));
        println!("Total high-risk windowed segments: {}", win_hits.len());
        for (_, _, line) in &win_hits {
            println!("{line}");
        }

        println!("\n=== December Daily Breakdown (2026-12-01..2026-12-28) ===");
        for d in &ds.daily_grid {
            if d.date < "2026-12-01".to_string() || d.message_count == 0 {
                continue;
            }
            let mut max_win = 0.0f64;
            let mut max_win_info = String::new();
            for s in &ds.sessions {
                for w in &s.window_segments {
                    if w.day == d.date && w.risk > max_win {
                        max_win = w.risk;
                        max_win_info = format!(
                            "{} {} ({}ch, def={:+.2}, {:?})",
                            s.short_id, w.label, w.text_chars, w.deficit, w.status
                        );
                    }
                }
            }
            println!(
                "  {} | {:8?} | sess={:2} msg={:4} | day_peak={:4.2}σ avg={:4.2}σ pool_z={:+6} | deg={} warn={} ok={:2} | win_peak={:4.2}σ [{}]",
                d.date,
                d.severity,
                d.session_count,
                d.message_count,
                d.peak_risk,
                d.avg_risk,
                d.pooled_deficit_z
                    .map(|v| format!("{v:+.2}"))
                    .unwrap_or_else(|| "  N/A ".to_string()),
                d.degraded_sessions,
                d.warning_sessions,
                d.healthy_sessions,
                max_win,
                max_win_info
            );
        }

        println!("\n=== Active Sessions on Dec 21..26 (sorted by max(day,win) risk) ===");
        for target_day in [
            "2026-12-21",
            "2026-12-22",
            "2026-12-23",
            "2026-12-24",
            "2026-12-25",
            "2026-12-26",
        ] {
            let mut rows = Vec::new();
            for s in &ds.sessions {
                let dseg = s.daily_segments.iter().find(|x| x.day == target_day);
                let wpeak = s
                    .window_segments
                    .iter()
                    .filter(|w| w.day == target_day)
                    .max_by(|a, b| a.risk.partial_cmp(&b.risk).unwrap());
                if let Some(dsg) = dseg {
                    let wr = wpeak.map(|w| w.risk).unwrap_or(0.0);
                    let ws = wpeak.map(|w| w.status).unwrap_or(SeverityLevel::NoData);
                    let wch = wpeak.map(|w| w.text_chars).unwrap_or(0);
                    let wdef = wpeak.map(|w| w.deficit).unwrap_or(0.0);
                    rows.push((
                        dsg.risk.max(wr),
                        format!(
                            "    {} | day={:4.2}σ {:?} ({:5}ch, def={:+.2}) | win={:4.2}σ {:?} ({:4}ch, def={:+.2}) | {} -> {} | {}",
                            s.short_id,
                            dsg.risk,
                            dsg.status,
                            dsg.text_chars,
                            dsg.deficit,
                            wr,
                            ws,
                            wch,
                            wdef,
                            dsg.expected_model,
                            wpeak.map(|w| w.top_model.as_str()).unwrap_or(dsg.top_model.as_str()),
                            s.title.chars().take(36).collect::<String>()
                        ),
                    ));
                }
            }
            rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            println!("  -- {target_day} ({} sessions) --", rows.len());
            for (_, line) in rows.iter().take(8) {
                println!("{line}");
            }
        }
    }

    // Deep-dive on matching query sessions (by title, cwd, id, or message text!)
    if let Some(q) = query {
        let ql = q.to_lowercase();
        let codex_dir = if info.kind == "codex_sqlite" {
            Some(PathBuf::from(&info.path))
        } else {
            None
        };
        let matches: Vec<&modeltrace_studio::engine::RawSession> = raw_sessions
            .iter()
            .filter(|r| {
                r.id.to_lowercase().contains(&ql)
                    || r.title.to_lowercase().contains(&ql)
                    || r.cwd.to_lowercase().contains(&ql)
                    || r.messages.iter().any(|m| m.text.contains(&q))
            })
            .collect();
        println!(
            "\n=== Deep-Dive Matches for {:?} ({} found) ===",
            q,
            matches.len()
        );
        for raw in matches.into_iter().take(5) {
            let det = analyze_session_detail(raw, &bank, &ds.domain_offsets, codex_dir.as_deref());
            println!("\n------------------------------------------------------------");
            println!("Session: {} ({})", det.title, det.id);
            println!(
                "  cwd={} | model={} (top={}) | effort={} | {}..{} ({}d, {} turns, {} msgs, {} chars)",
                det.cwd,
                det.expected_model,
                det.top_model,
                det.effort,
                det.first_day,
                det.last_day,
                det.span_days,
                det.turn_count,
                det.message_count,
                det.total_chars
            );
            println!(
                "  status={:?} overall_risk={:.2}σ peak_seg={:.2}σ cusum_peak={:.2} cp={:?}",
                det.status, det.overall_risk, det.peak_segment_risk, det.cusum_peak, det.changepoint_label
            );
            println!(
                "  Tier-1 deficit={:?} deficit_z={:?} | Tier-0 r_out={:?} z0={:?} med_rtok={:?} | Tier-2 bugs={}/{} ({:.1}%)",
                det.expected_deficit,
                det.expected_deficit_z,
                det.r_out_median,
                det.z0_rate,
                det.median_rtok,
                det.tool_bugs,
                det.tool_calls,
                det.tool_bug_rate * 100.0
            );
            println!("  Markers: {:?}", det.top_markers.iter().map(|m| format!("{}:{:+.3}", m.token, m.weight)).collect::<Vec<_>>());

            println!("\n  [Daily Segments ({})]:", det.daily_segments.len());
            for seg in &det.daily_segments {
                println!(
                    "    {} ({:5}ch, {:3}m) exp={:13} top={:13} def={:+.3} z={:+5.2} risk={:4.2} cusum={:5.2} r/out={:?} z0={:?} tools={}/{} {:?}",
                    seg.day,
                    seg.text_chars,
                    seg.message_count,
                    seg.expected_model,
                    seg.top_model,
                    seg.deficit,
                    seg.deficit_z,
                    seg.risk,
                    seg.cusum,
                    seg.r_out.map(|v| (v * 100.0).round() / 100.0),
                    seg.z0_rate.map(|v| (v * 100.0).round() / 100.0),
                    seg.tool_bugs,
                    seg.tool_calls,
                    seg.status
                );
            }

            println!("\n  [Windowed Segments ({})]:", det.window_segments.len());
            for seg in det.segments(SegmentMode::Windowed) {
                let mk: Vec<String> = seg
                    .top_markers
                    .iter()
                    .take(4)
                    .map(|m| format!("{}{:+.2}", m.token, m.weight))
                    .collect();
                println!(
                    "    {:12} #{}..#{} ({:5}ch) exp={:13} top={:13} def={:+.3} z={:+5.2} risk={:4.2} cusum={:5.2} r/out={:?} z0={:?} bugs={}/{} {:?} {:?}",
                    seg.label,
                    seg.msg_start_idx + 1,
                    seg.msg_end_idx + 1,
                    seg.text_chars,
                    seg.expected_model,
                    seg.top_model,
                    seg.deficit,
                    seg.deficit_z,
                    seg.risk,
                    seg.cusum,
                    seg.r_out.map(|v| (v * 100.0).round() / 100.0),
                    seg.z0_rate.map(|v| (v * 100.0).round() / 100.0),
                    seg.tool_bugs,
                    seg.tool_calls,
                    seg.status,
                    mk
                );
            }

            println!("\n  [Per-Turn Telemetry & Messages (matching or anomalous or last 40)]:");
            for m in &det.messages {
                let near_hit = m.text.contains(&q)
                    || m.text.contains("V27")
                    || m.text.contains("不再做")
                    || m.text.contains("架构图")
                    || m.status >= SeverityLevel::Mild
                    || m.index + 30 >= det.messages.len();
                if !near_hit {
                    continue;
                }
                let prev: String = m.preview.chars().take(54).collect();
                println!(
                    "    #{:03} {} {} {:4}ch exp={} top={:13} dz={:?} risk={:4.2} {:?} rtok={:?}/{:?} tools={}/{} | {}",
                    m.index + 1,
                    &m.day[5..],
                    m.time_hms,
                    m.char_count,
                    m.expected_model,
                    m.top_model,
                    m.deficit_z.map(|v| (v * 100.0).round() / 100.0),
                    m.risk,
                    m.status,
                    m.reasoning_tokens,
                    m.output_tokens,
                    m.tool_bugs,
                    m.tool_calls,
                    prev
                );
            }
        }
    }
}
