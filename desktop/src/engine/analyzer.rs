//! 4-Level Passive Model Performance & Degradation Analyzer:
//!   Level 1: `DailyRollup`      — GitHub contribution-style daily overview heatmap
//!   Level 2: `SessionAnalysis`  — Per-session health, CUSUM changepoint & Tier-0/1/2 summary
//!   Level 3: `SegmentAnalysis`  — Per-session segmented degradation timeline (Window / Turn / Daily)
//!   Level 4: `MessageAnalysis`  — Per-message degradation breakdown & top linguistic trigger words

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use chrono::{Datelike, Duration, NaiveDate};

use super::bank::{
    CanonicalContext, CusumMonitor, Tier0Telemetry, UnifiedPassiveModel, infer_complexity,
    infer_generation,
};
use super::features::StreamingTextCounter;
use super::loader::{
    DataSourceInfo, RawSession, enrich_session_on_demand, format_day_local, format_time_local,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum SeverityLevel {
    #[default]
    NoData = 0,
    Healthy = 1,
    Mild = 2,
    Warning = 3,
    Degraded = 4,
}

impl SeverityLevel {
    pub fn label_zh(self) -> &'static str {
        match self {
            SeverityLevel::NoData => "样本不足",
            SeverityLevel::Healthy => "健康",
            SeverityLevel::Mild => "轻微波动",
            SeverityLevel::Warning => "疑似偏移",
            SeverityLevel::Degraded => "高危降智",
        }
    }

    pub fn from_status_and_risk(status: &str, risk: f64) -> Self {
        match status {
            "insufficient_data" => SeverityLevel::NoData,
            "degraded_suspect" => SeverityLevel::Degraded,
            "drift_warning" => SeverityLevel::Warning,
            _ => {
                // Respect `bank.rs` guards (`eff_def`, `min_chars`): when the scoring engine
                // explicitly returns `"ok"`, never promote back into Warning/Degraded!
                if risk >= 1.5 {
                    SeverityLevel::Mild
                } else {
                    SeverityLevel::Healthy
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SegmentMode {
    #[default]
    Windowed,
    Daily,
    PerTurn,
}

impl SegmentMode {
    pub fn label(self) -> &'static str {
        match self {
            SegmentMode::Windowed => "按文本段 (~2k字)",
            SegmentMode::Daily => "按日期趋势",
            SegmentMode::PerTurn => "按对话轮次",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FeatureAttribution {
    pub token: String,
    /// Positive => pulls toward degraded/competitor model; Negative => pulls toward expected healthy model.
    pub weight: f64,
}

#[derive(Clone, Debug)]
pub struct MessageAnalysis {
    pub index: usize,
    pub turn_id: String,
    pub timestamp_ms: i64,
    pub day: String,
    pub time_hms: String,
    pub phase: String,
    pub text: String,
    pub preview: String,
    pub char_count: usize,
    pub lang: String,
    pub status: SeverityLevel,
    pub risk: f64,
    pub deficit: Option<f64>,
    pub deficit_z: Option<f64>,
    pub standalone_deficit_z: Option<f64>,
    pub is_context_estimated: bool,
    pub expected_model: String,
    pub top_model: String,
    pub top_generation: String,
    pub reasoning_steps: usize,
    pub reasoning_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub tool_calls: usize,
    pub tool_bugs: usize,
    pub top_markers: Vec<FeatureAttribution>,
    pub window_segment_idx: usize,
    pub daily_segment_idx: usize,
    pub turn_segment_idx: usize,
}

#[derive(Clone, Debug)]
pub struct SegmentAnalysis {
    pub index: usize,
    pub label: String,
    pub day: String,
    pub lang: String,
    pub timestamp_ms: i64,
    pub msg_start_idx: usize,
    pub msg_end_idx: usize,
    pub message_count: usize,
    pub text_chars: usize,
    pub status: SeverityLevel,
    pub risk: f64,
    pub deficit: f64,
    pub deficit_z: f64,
    pub cusum: f64,
    pub expected_model: String,
    pub top_model: String,
    pub top_generation: String,
    pub r_out: Option<f64>,
    pub z0_rate: Option<f64>,
    pub tool_calls: usize,
    pub tool_bugs: usize,
    pub top_markers: Vec<FeatureAttribution>,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SessionAnalysis {
    pub id: String,
    pub short_id: String,
    pub title: String,
    pub cwd: String,
    pub expected_model: String,
    pub expected_generation: String,
    pub effort: String,
    pub client_family: String,
    pub first_day: String,
    pub last_day: String,
    pub span_days: usize,
    pub updated_ts_ms: i64,
    pub lang: String,
    pub message_count: usize,
    pub turn_count: usize,
    pub total_chars: usize,
    pub status: SeverityLevel,
    pub overall_risk: f64,
    pub peak_segment_risk: f64,
    pub cusum_peak: f64,
    pub changepoint_label: Option<String>,
    pub top_model: String,
    pub top_generation: String,
    pub expected_deficit: Option<f64>,
    pub expected_deficit_z: Option<f64>,
    pub r_out_median: Option<f64>,
    pub z0_rate: Option<f64>,
    pub median_rtok: Option<u64>,
    pub tool_calls: usize,
    pub tool_bugs: usize,
    pub tool_bug_rate: f64,
    pub top_markers: Vec<FeatureAttribution>,
    pub reasons: Vec<String>,
    pub active_days: Vec<String>,
    pub window_segments: Vec<SegmentAnalysis>,
    pub daily_segments: Vec<SegmentAnalysis>,
    pub turn_segments: Vec<SegmentAnalysis>,
    pub messages: Vec<MessageAnalysis>,
    /// True once full per-message sliding-window scoring, turn segments, and rollout/tool
    /// telemetry enrichment have been computed for this session.
    pub detail_loaded: bool,
}

impl SessionAnalysis {
    pub fn segments(&self, mode: SegmentMode) -> &[SegmentAnalysis] {
        match mode {
            SegmentMode::Windowed => &self.window_segments,
            SegmentMode::Daily => &self.daily_segments,
            SegmentMode::PerTurn => &self.turn_segments,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DailyRollup {
    pub date: String,
    pub weekday: u32, // 0 = Mon .. 6 = Sun
    pub week_col: usize,
    pub session_count: usize,
    pub message_count: usize,
    pub total_chars: usize,
    pub degraded_sessions: usize,
    pub warning_sessions: usize,
    pub healthy_sessions: usize,
    pub avg_risk: f64,
    pub peak_risk: f64,
    pub pooled_deficit_z: Option<f64>,
    pub dominant_model: String,
    pub predicted_model: String,
    pub tool_calls: usize,
    pub tool_bugs: usize,
    pub zero_reasoning_rate: Option<f64>,
    pub severity: SeverityLevel,
}

#[derive(Clone, Debug, Default)]
pub struct DatasetStats {
    pub total_sessions: usize,
    pub total_messages: usize,
    pub active_days: usize,
    pub degraded_sessions: usize,
    pub warning_sessions: usize,
    pub healthy_sessions: usize,
    pub peak_degraded_day: Option<String>,
    pub avg_risk: f64,
    pub total_tool_calls: usize,
    pub total_tool_bugs: usize,
    pub distinct_models: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct AnalysisDataset {
    pub source_info: DataSourceInfo,
    pub bank_name: String,
    pub sessions: Vec<SessionAnalysis>,
    pub daily_grid: Vec<DailyRollup>,
    pub total_weeks: usize,
    pub stats: DatasetStats,
    pub domain_offsets: HashMap<String, f64>,
}

impl AnalysisDataset {
    pub fn empty_loading(bank_name: &str) -> Self {
        Self {
            source_info: DataSourceInfo {
                label: "正在扫描本地会话...".to_string(),
                kind: "loading".to_string(),
                path: String::new(),
                loaded_sessions: 0,
                loaded_messages: 0,
                warning: None,
            },
            bank_name: bank_name.to_string(),
            sessions: Vec::new(),
            daily_grid: Vec::new(),
            total_weeks: 14,
            stats: DatasetStats::default(),
            domain_offsets: HashMap::new(),
        }
    }
}

fn make_preview(text: &str, max_chars: usize) -> String {
    let single_line = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut out: String = single_line.chars().take(max_chars).collect();
    if single_line.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn median_f64_opt(mut vals: Vec<f64>) -> Option<f64> {
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = vals.len();
    if n % 2 == 1 {
        Some(vals[n / 2])
    } else {
        Some(0.5 * (vals[n / 2 - 1] + vals[n / 2]))
    }
}

fn median_u64_opt(mut vals: Vec<u64>) -> Option<u64> {
    if vals.is_empty() {
        return None;
    }
    vals.sort_unstable();
    Some(vals[vals.len() / 2])
}

/// Analyze all loaded sessions against the selected `UnifiedPassiveModel` bank,
/// producing the 4-level visualization model in a single fast pass.
///
/// Automatically estimates a conservative per-model unsupervised domain offset when
/// applying an out-of-domain universal exam bank (`live-orthogonal-*`) to real user logs,
/// so healthy baseline traffic never saturates with false alarms while true degradation
/// jumps stand out clearly.
pub fn analyze_dataset(
    raw_sessions: &[RawSession],
    source_info: DataSourceInfo,
    bank: &UnifiedPassiveModel,
    bank_name: &str,
) -> AnalysisDataset {
    let domain_offsets = estimate_domain_offsets(raw_sessions, bank);

    // Parallel single-pass session analysis across all CPU cores (eliminates duplicate text scanning!).
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(raw_sessions.len().max(1));
    let chunk_size = (raw_sessions.len() + n_threads - 1) / n_threads.max(1);

    let per_session_results: Vec<(
        SessionAnalysis,
        HashMap<String, (HashMap<String, StreamingTextCounter>, usize, usize)>,
    )> = if raw_sessions.len() <= 4 || n_threads <= 1 {
        raw_sessions
            .iter()
            .map(|raw| analyze_single_session_with_days(raw, bank, &domain_offsets, false))
            .collect()
    } else {
        let mut results = Vec::with_capacity(raw_sessions.len());
        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for chunk in raw_sessions.chunks(chunk_size.max(1)) {
                let offsets_ref = &domain_offsets;
                handles.push(s.spawn(move || {
                    chunk
                        .iter()
                        .map(|raw| analyze_single_session_with_days(raw, bank, offsets_ref, false))
                        .collect::<Vec<_>>()
                }));
            }
            for h in handles {
                if let Ok(part) = h.join() {
                    results.extend(part);
                }
            }
        });
        results
    };

    let mut sessions = Vec::with_capacity(per_session_results.len());
    let mut day_map: BTreeMap<String, DailyAccumulator> = BTreeMap::new();

    for (analyzed, day_counters) in per_session_results {
        for seg in &analyzed.daily_segments {
            let entry = day_map
                .entry(seg.day.clone())
                .or_insert_with(|| DailyAccumulator {
                    session_ids: HashMap::new(),
                    message_count: 0,
                    total_chars: 0,
                    risks: Vec::new(),
                    model_counts: HashMap::new(),
                    counter_by_model: HashMap::new(),
                    tool_calls: 0,
                    tool_bugs: 0,
                    reas_obs: 0,
                    zero_reas_obs: 0,
                    peak_degraded_pred: None,
                });
            let prev_sev = entry
                .session_ids
                .entry(analyzed.id.clone())
                .or_insert(SeverityLevel::NoData);
            if seg.status > *prev_sev {
                *prev_sev = seg.status;
            }
            if seg.status == SeverityLevel::Degraded
                && !seg.top_model.is_empty()
                && seg.top_model != "unknown"
            {
                let replace = entry
                    .peak_degraded_pred
                    .as_ref()
                    .map(|(r, _, _)| seg.risk > *r)
                    .unwrap_or(true);
                if replace {
                    entry.peak_degraded_pred = Some((
                        seg.risk,
                        seg.expected_model.clone(),
                        seg.top_model.clone(),
                    ));
                }
            }
            entry.message_count += seg.message_count;
            entry.total_chars += seg.text_chars;
            if seg.status != SeverityLevel::NoData {
                entry.risks.push(seg.risk);
            }
            *entry
                .model_counts
                .entry(seg.expected_model.clone())
                .or_insert(0) += seg.message_count;
            entry.tool_calls += seg.tool_calls;
            entry.tool_bugs += seg.tool_bugs;
        }
        // Merge pre-counted daily per-model counters in O(D) — ZERO redundant UTF-8 scanning!
        for (day, (by_model, reas_obs, zero_reas_obs)) in day_counters {
            if let Some(entry) = day_map.get_mut(&day) {
                for (model_name, counter) in by_model {
                    entry
                        .counter_by_model
                        .entry(model_name)
                        .or_default()
                        .add_counts_from(&counter);
                }
                entry.reas_obs += reas_obs;
                entry.zero_reas_obs += zero_reas_obs;
            }
        }

        sessions.push(analyzed);
    }

    // Build continuous GitHub-style Monday-to-Sunday daily calendar grid
    let (daily_grid, total_weeks) = build_daily_calendar_grid(&day_map, bank, &domain_offsets);

    // Compute global dataset KPI stats
    let mut stats = DatasetStats {
        total_sessions: sessions.len(),
        total_messages: sessions.iter().map(|s| s.message_count).sum(),
        active_days: daily_grid.iter().filter(|d| d.message_count > 0).count(),
        ..Default::default()
    };
    let mut risk_sum = 0.0;
    let mut risk_n = 0usize;
    let mut models_set: Vec<String> = Vec::new();
    for s in &sessions {
        match s.status {
            SeverityLevel::Degraded => stats.degraded_sessions += 1,
            SeverityLevel::Warning => stats.warning_sessions += 1,
            SeverityLevel::Healthy | SeverityLevel::Mild => stats.healthy_sessions += 1,
            SeverityLevel::NoData => {}
        }
        if s.status != SeverityLevel::NoData {
            risk_sum += s.overall_risk;
            risk_n += 1;
        }
        stats.total_tool_calls += s.tool_calls;
        stats.total_tool_bugs += s.tool_bugs;
        if !s.expected_model.is_empty() && s.expected_model != "unknown" {
            models_set.push(s.expected_model.clone());
        }
    }
    models_set.sort();
    models_set.dedup();
    stats.distinct_models = models_set;
    stats.avg_risk = if risk_n > 0 {
        risk_sum / risk_n as f64
    } else {
        0.0
    };
    stats.peak_degraded_day = daily_grid
        .iter()
        .filter(|d| d.message_count > 0 && d.severity >= SeverityLevel::Warning)
        .max_by(|a, b| {
            a.peak_risk
                .partial_cmp(&b.peak_risk)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|d| d.date.clone());

    AnalysisDataset {
        source_info,
        bank_name: bank_name.to_string(),
        sessions,
        daily_grid,
        total_weeks,
        stats,
        domain_offsets,
    }
}

/// Compute full deep-dive diagnostics for ONE selected session on demand (~15–80 ms):
/// enriches exact rollout token telemetry (`r/out`, `z0%`, `rtok`) + single-thread
/// `commandExecution` tool bugs, then scores all 3 segment modes + every individual message.
pub fn analyze_session_detail(
    raw: &RawSession,
    bank: &UnifiedPassiveModel,
    domain_offsets: &HashMap<String, f64>,
    codex_dir: Option<&Path>,
) -> SessionAnalysis {
    let mut enriched = raw.clone();
    enrich_session_on_demand(&mut enriched, codex_dir);
    analyze_single_session_with_days(&enriched, bank, domain_offsets, true).0
}

fn lookup_domain_offset(offsets: &HashMap<String, f64>, lang: &str, model: &str) -> f64 {
    let key = format!("{lang}|{model}");
    offsets
        .get(&key)
        .or_else(|| offsets.get(model))
        .copied()
        .unwrap_or(0.0)
}

fn estimate_domain_offsets(
    raw_sessions: &[RawSession],
    bank: &UnifiedPassiveModel,
) -> HashMap<String, f64> {
    let mut offsets = HashMap::new();
    let src_tag = bank
        .metadata
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let en_src_tag = bank
        .metadata
        .get("en_source")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let has_exam_file = bank
        .metadata
        .get("source_files")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter().any(|s| {
                s.as_str()
                    .map(|n| n.contains("calib_") || n.contains("live"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    let zh_is_exam = src_tag.contains("live-orthogonal") || has_exam_file;
    let en_is_exam = zh_is_exam || en_src_tag.contains("live-orthogonal");
    if !zh_is_exam && !en_is_exam {
        return offsets;
    }

    let mut defs_by_key: HashMap<(String, String), Vec<f64>> = HashMap::new();
    for raw in raw_sessions {
        if raw.expected_model.is_empty() || raw.expected_model == "unknown" {
            continue;
        }
        let mut c = StreamingTextCounter::new();
        for m in &raw.messages {
            c.feed(&m.text);
            c.finish_turn();
        }
        if c.total_chars < 400 {
            continue;
        }
        let lang = c.detected_lang();
        if (lang == "zh" && !zh_is_exam) || (lang == "en" && !en_is_exam) {
            continue;
        }
        let Some(t1) = bank.tier1.get(lang) else {
            continue;
        };
        let vec = c.to_vector(Some(lang));
        let (d, _, _, is_down) = t1.expected_deficit_detail(&vec, &raw.expected_model);
        if is_down {
            defs_by_key
                .entry((lang.to_string(), raw.expected_model.clone()))
                .or_default()
                .push(d);
        }
    }

    for ((lang, model), mut vals) in defs_by_key {
        if vals.len() < 3 {
            continue;
        }
        vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let q = if lang == "en" { 0.50 } else { 0.50 };
        let q_idx = ((vals.len() as f64 * q) as usize).min(vals.len() - 1);
        let baseline_q = vals[q_idx];
        let bank_med = bank
            .tier1
            .get(&lang)
            .and_then(|t1| t1.deficit_calibration.get(&model))
            .map(|c| c.median)
            .unwrap_or(-0.15);
        let shift = (baseline_q - bank_med).max(0.0);
        if shift > 0.08 {
            offsets.insert(format!("{lang}|{model}"), shift);
        }
    }
    offsets
}

fn build_daily_calendar_grid(
    day_map: &BTreeMap<String, impl DayAccView>,
    bank: &UnifiedPassiveModel,
    domain_offsets: &HashMap<String, f64>,
) -> (Vec<DailyRollup>, usize) {
    let parsed_dates: Vec<NaiveDate> = day_map
        .keys()
        .filter_map(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .collect();

    let (start_date, end_date) = if let (Some(&first), Some(&last)) =
        (parsed_dates.first(), parsed_dates.last())
    {
        let min_span_start = last - Duration::days(97);
        let max_span_start = last - Duration::days(167);
        let raw_start = first.min(min_span_start).max(max_span_start);
        let start_mon = raw_start - Duration::days(raw_start.weekday().num_days_from_monday() as i64);
        let end_sun = last + Duration::days((6 - last.weekday().num_days_from_monday()) as i64);
        (start_mon, end_sun)
    } else {
        let today = chrono::Local::now().date_naive();
        let start = today - Duration::days(97);
        let start_mon = start - Duration::days(start.weekday().num_days_from_monday() as i64);
        let end_sun = today + Duration::days((6 - today.weekday().num_days_from_monday()) as i64);
        (start_mon, end_sun)
    };

    let mut grid = Vec::new();
    let mut cur = start_date;
    let mut day_offset = 0usize;
    while cur <= end_date {
        let date_str = cur.format("%Y-%m-%d").to_string();
        let week_col = day_offset / 7;
        let weekday = cur.weekday().num_days_from_monday();

        if let Some(acc) = day_map.get(&date_str) {
            grid.push(acc.to_rollup(&date_str, weekday, week_col, bank, domain_offsets));
        } else {
            grid.push(DailyRollup {
                date: date_str,
                weekday,
                week_col,
                session_count: 0,
                message_count: 0,
                total_chars: 0,
                degraded_sessions: 0,
                warning_sessions: 0,
                healthy_sessions: 0,
                avg_risk: 0.0,
                peak_risk: 0.0,
                pooled_deficit_z: None,
                dominant_model: String::new(),
                predicted_model: String::new(),
                tool_calls: 0,
                tool_bugs: 0,
                zero_reasoning_rate: None,
                severity: SeverityLevel::NoData,
            });
        }
        cur += Duration::days(1);
        day_offset += 1;
    }

    let total_weeks = (day_offset + 6) / 7;
    (grid, total_weeks)
}

// Helper trait to keep `build_daily_calendar_grid` clean without duplicating struct fields.
trait DayAccView {
    fn to_rollup(
        &self,
        date: &str,
        weekday: u32,
        week_col: usize,
        bank: &UnifiedPassiveModel,
        domain_offsets: &HashMap<String, f64>,
    ) -> DailyRollup;
}

/// Effective expected model for a single message (honoring mid-thread model switches!).
fn msg_expected_model<'a>(raw: &'a RawSession, idx: usize) -> &'a str {
    raw.messages
        .get(idx)
        .and_then(|m| m.model.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or(&raw.expected_model)
}

/// Dominant expected model across a message slice `s..=e`.
fn dominant_model_in_range<'a>(raw: &'a RawSession, s: usize, e: usize) -> &'a str {
    let mut counts: HashMap<&'a str, usize> = HashMap::new();
    for i in s..=e {
        *counts.entry(msg_expected_model(raw, i)).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .max_by_key(|&(_, n)| n)
        .map(|(m, _)| m)
        .unwrap_or(&raw.expected_model)
}

/// Analyze one session and return its pre-accumulated per-day per-model counters so
/// `analyze_dataset` never scans message text twice!
fn analyze_single_session_with_days(
    raw: &RawSession,
    bank: &UnifiedPassiveModel,
    domain_offsets: &HashMap<String, f64>,
    include_messages: bool,
) -> (
    SessionAnalysis,
    HashMap<String, (HashMap<String, StreamingTextCounter>, usize, usize)>,
) {
    let n_msgs = raw.messages.len();
    let mut msg_counters: Vec<StreamingTextCounter> = Vec::with_capacity(n_msgs);
    let mut msg_days: Vec<String> = Vec::with_capacity(n_msgs);
    let mut msg_times: Vec<String> = Vec::with_capacity(n_msgs);
    let mut session_counter_all = StreamingTextCounter::new();
    let mut session_counter_latest_model = StreamingTextCounter::new();
    let mut day_counters: HashMap<String, (HashMap<String, StreamingTextCounter>, usize, usize)> =
        HashMap::new();
    let mut session_telemetry: Vec<Tier0Telemetry> = Vec::with_capacity(n_msgs);
    let mut distinct_turns: Vec<String> = Vec::new();
    let mut active_days: Vec<String> = Vec::new();
    let mut has_model_switch = false;

    for (idx, m) in raw.messages.iter().enumerate() {
        let mut c = StreamingTextCounter::new();
        c.feed(&m.text);
        c.finish_turn();
        session_counter_all.add_counts_from(&c);
        let eff_model = msg_expected_model(raw, idx);
        if eff_model == raw.expected_model {
            session_counter_latest_model.add_counts_from(&c);
        } else {
            has_model_switch = true;
        }

        let d = format_day_local(m.timestamp_ms);
        if active_days.last().map(|s| s.as_str()) != Some(d.as_str()) && !active_days.contains(&d) {
            active_days.push(d.clone());
        }
        let dc = day_counters
            .entry(d.clone())
            .or_insert_with(|| (HashMap::new(), 0, 0));
        dc.0.entry(eff_model.to_string())
            .or_default()
            .add_counts_from(&c);
        if let Some(rt) = m.reasoning_tokens {
            dc.1 += 1;
            if rt == 0 {
                dc.2 += 1;
            }
        }

        msg_counters.push(c);
        msg_days.push(d);
        msg_times.push(if include_messages {
            format_time_local(m.timestamp_ms)
        } else {
            String::new()
        });
        if distinct_turns.last().map(|s| s.as_str()) != Some(m.turn_id.as_str()) {
            distinct_turns.push(m.turn_id.clone());
        }
        session_telemetry.push(Tier0Telemetry {
            output_tokens: m.output_tokens,
            reasoning_tokens: m.reasoning_tokens,
            duration_ms: m.duration_ms,
            first_token_ms: m.first_token_ms,
            n_tools: m.tool_calls,
            n_tool_bugs: m.tool_bugs,
        });
    }

    let total_chars = session_counter_all.total_chars;
    // If a long thread manually switched models mid-way, evaluate the session-level summary
    // on the messages actually generated by `raw.expected_model` so earlier models never
    // trigger false degradation alerts!
    let eval_session_counter = if has_model_switch && session_counter_latest_model.total_chars >= 240
    {
        &session_counter_latest_model
    } else {
        &session_counter_all
    };
    let sess_lang = eval_session_counter.detected_lang().to_string();
    let total_tools: usize = raw.messages.iter().map(|m| m.tool_calls).sum();
    let total_bugs: usize = raw.messages.iter().map(|m| m.tool_bugs).sum();
    let sess_cplx = infer_complexity(
        None,
        total_tools,
        distinct_turns.len(),
        0,
        eval_session_counter.total_chars,
    );
    let sess_ctx = CanonicalContext {
        expected_model: raw.expected_model.clone(),
        effort: raw.effort.clone(),
        complexity: sess_cplx.to_string(),
        client_family: raw.client_family.clone(),
        lang: sess_lang.clone(),
    };
    let sess_vec = if eval_session_counter.total_chars >= 20 {
        Some(eval_session_counter.to_vector(Some(&sess_lang)))
    } else {
        None
    };
    let sess_offset = lookup_domain_offset(domain_offsets, &sess_lang, &raw.expected_model);
    let sess_res = bank.score_with_domain_offset(
        sess_vec.as_deref(),
        eval_session_counter.total_chars,
        &sess_ctx,
        &session_telemetry,
        None,
        450,
        sess_offset,
    );

    // 1. Build Windowed Segments (~1,800 chars per segment, respecting day & manual model-switch boundaries)
    let window_ranges = build_window_ranges(raw, &msg_counters, &msg_days, 1800);
    let (window_segments, msg_to_win) = score_segment_ranges(
        raw,
        &msg_counters,
        &msg_days,
        &session_telemetry,
        &window_ranges,
        SegmentMode::Windowed,
        bank,
        domain_offsets,
    );

    // 2. Build Daily Segments (1 segment per active day — ideal for multi-day threads!)
    let daily_ranges = build_daily_ranges(&msg_days);
    let (mut daily_segments, msg_to_day) = score_segment_ranges(
        raw,
        &msg_counters,
        &msg_days,
        &session_telemetry,
        &daily_ranges,
        SegmentMode::Daily,
        bank,
        domain_offsets,
    );

    // 2b. Promote confirmed intra-day degradation flips from `window_segments` into
    // `daily_segments` so a late-evening / mid-day flip inside an otherwise busy healthy day
    // (e.g. 16k healthy daytime chars + 2k degraded night chars) is NEVER drowned out on the
    // daily heatmap, daily trend chart, or session day-filter!
    promote_confirmed_intraday_flips(&window_segments, &mut daily_segments);

    // 3. Build Per-Turn Segments (only when computing full detail!)
    let (turn_segments, msg_to_turn) = if include_messages {
        let turn_ranges = build_turn_ranges(raw);
        score_segment_ranges(
            raw,
            &msg_counters,
            &msg_days,
            &session_telemetry,
            &turn_ranges,
            SegmentMode::PerTurn,
            bank,
            domain_offsets,
        )
    } else {
        (Vec::new(), vec![0usize; n_msgs])
    };

    // 4. Score every individual message (deferred to on-demand session selection for instant startup!)
    let mut messages = Vec::new();
    if include_messages {
        messages.reserve(n_msgs);
        for i in 0..n_msgs {
            let m = &raw.messages[i];
            let mc = &msg_counters[i];
            let m_chars = mc.total_chars;
            let m_lang = mc.detected_lang().to_string();
            let m_model = msg_expected_model(raw, i).to_string();
            let m_offset = lookup_domain_offset(domain_offsets, &m_lang, &m_model);

            let standalone_dz = if m_chars >= 180 {
                let v = mc.to_vector(Some(&m_lang));
                let m_ctx = CanonicalContext {
                    expected_model: m_model.clone(),
                    effort: m.effort.clone().unwrap_or_else(|| raw.effort.clone()),
                    complexity: infer_complexity(
                        None,
                        m.tool_calls,
                        1,
                        m.output_tokens.unwrap_or(0) as usize,
                        m_chars,
                    )
                    .to_string(),
                    client_family: raw.client_family.clone(),
                    lang: m_lang.clone(),
                };
                bank.score_with_domain_offset(
                    Some(&v),
                    m_chars,
                    &m_ctx,
                    &[],
                    None,
                    180,
                    m_offset,
                )
                .expected_deficit_z
            } else {
                None
            };

            let (eval_counter, is_ctx_est) = if m_chars >= 600 {
                (mc.clone(), false)
            } else {
                let mut ctx_c = mc.clone();
                let mut left = i;
                let mut right = i;
                while ctx_c.total_chars < 1200 {
                    let mut grew = false;
                    if left > 0
                        && msg_days[left - 1] == msg_days[i]
                        && msg_expected_model(raw, left - 1) == m_model
                    {
                        left -= 1;
                        ctx_c.add_counts_from(&msg_counters[left]);
                        grew = true;
                    }
                    if ctx_c.total_chars < 1200
                        && right + 1 < n_msgs
                        && msg_days[right + 1] == msg_days[i]
                        && msg_expected_model(raw, right + 1) == m_model
                    {
                        right += 1;
                        ctx_c.add_counts_from(&msg_counters[right]);
                        grew = true;
                    }
                    if !grew {
                        break;
                    }
                }
                (ctx_c, left != i || right != i)
            };

            let eval_lang = eval_counter.detected_lang().to_string();
            let eval_vec = if eval_counter.total_chars >= 20 {
                Some(eval_counter.to_vector(Some(&eval_lang)))
            } else {
                None
            };
            let eval_ctx = CanonicalContext {
                expected_model: m_model.clone(),
                effort: m.effort.clone().unwrap_or_else(|| raw.effort.clone()),
                complexity: infer_complexity(
                    None,
                    m.tool_calls,
                    1,
                    m.output_tokens.unwrap_or(0) as usize,
                    eval_counter.total_chars,
                )
                .to_string(),
                client_family: raw.client_family.clone(),
                lang: eval_lang.clone(),
            };
            let res = bank.score_with_domain_offset(
                eval_vec.as_deref(),
                eval_counter.total_chars,
                &eval_ctx,
                &session_telemetry[i..=i],
                None,
                160,
                lookup_domain_offset(domain_offsets, &eval_lang, &m_model),
            );
            let status = SeverityLevel::from_status_and_risk(&res.status, res.combined_risk);

            messages.push(MessageAnalysis {
                index: i,
                turn_id: m.turn_id.clone(),
                timestamp_ms: m.timestamp_ms,
                day: msg_days[i].clone(),
                time_hms: msg_times[i].clone(),
                phase: m.phase.clone(),
                text: m.text.clone(),
                preview: make_preview(&m.text, 140),
                char_count: m_chars,
                lang: m_lang,
                status,
                risk: res.combined_risk,
                deficit: res.expected_deficit,
                deficit_z: res.expected_deficit_z,
                standalone_deficit_z: standalone_dz,
                is_context_estimated: is_ctx_est,
                expected_model: m_model,
                top_model: res.top_model,
                top_generation: res.top_generation,
                reasoning_steps: m.reasoning_steps,
                reasoning_tokens: m.reasoning_tokens,
                output_tokens: m.output_tokens,
                tool_calls: m.tool_calls,
                tool_bugs: m.tool_bugs,
                top_markers: res
                    .top_markers
                    .into_iter()
                    .map(|(token, weight)| FeatureAttribution { token, weight })
                    .collect(),
                window_segment_idx: msg_to_win[i],
                daily_segment_idx: msg_to_day[i],
                turn_segment_idx: msg_to_turn[i],
            });
        }
    }

    // Aggregate session-level peak & changepoint from primary segmentation
    // (Use daily segments if multi-day >= 3 days, else windowed segments)
    let using_daily_primary = daily_segments.len() >= 3;
    let primary_segs = if using_daily_primary {
        &daily_segments
    } else {
        &window_segments
    };
    let scored_primary_count = primary_segs
        .iter()
        .filter(|s| s.status != SeverityLevel::NoData)
        .count();
    let peak_seg_risk = primary_segs
        .iter()
        .map(|s| s.risk)
        .fold(0.0f64, f64::max);
    let cusum_peak = primary_segs
        .iter()
        .map(|s| s.cusum)
        .fold(0.0f64, f64::max);

    // Filter out a single isolated foreign-language segment (e.g. one English checklist block
    // inside a healthy 28k-char Chinese session) from falsely promoting the entire session.
    let sess_healthy_dom = sess_res.expected_deficit.unwrap_or(0.0) <= 0.0;
    let foreign_warn_cnt = primary_segs
        .iter()
        .filter(|s| s.lang != sess_lang && s.status >= SeverityLevel::Warning)
        .count();
    let seg_eligible = |s: &SegmentAnalysis| -> bool {
        !(sess_healthy_dom && s.lang != sess_lang && foreign_warn_cnt <= 1)
    };
    // When primary segmentation is multi-window (`!using_daily_primary && scored_primary_count >= 3`),
    // require the exact same adjacent-corroboration or unrecovered-cliff confirmation used by
    // `promote_confirmed_intraday_flips` so one isolated mid-day blip surrounded by healthy
    // windows never triggers a false session-level Degraded alarm.
    let is_confirmed_primary_deg = |idx: usize, s: &SegmentAnalysis| -> bool {
        if !seg_eligible(s) || s.status != SeverityLevel::Degraded {
            return false;
        }
        if using_daily_primary || scored_primary_count <= 2 {
            true
        } else {
            is_confirmed_degraded_window(&window_segments, idx)
        }
    };

    let n_raw_deg_segs = primary_segs
        .iter()
        .filter(|s| seg_eligible(s) && s.status == SeverityLevel::Degraded)
        .count();
    let n_confirmed_deg_segs = primary_segs
        .iter()
        .enumerate()
        .filter(|&(idx, s)| is_confirmed_primary_deg(idx, s))
        .count();
    let n_warn_segs = primary_segs
        .iter()
        .filter(|s| seg_eligible(s) && s.status >= SeverityLevel::Warning)
        .count();
    let has_strong_deg_seg = primary_segs.iter().enumerate().any(|(idx, s)| {
        is_confirmed_primary_deg(idx, s)
            && s.risk >= 3.8
            && s.text_chars >= 600
            && s.deficit >= 0.18
    });

    // Require consecutive or CUSUM-corroborated drift for Warning promotion so multiple-testing
    // across 10-40 healthy segments doesn't flag random single-segment tail blips.
    let mut consecutive_warn = 0usize;
    let mut max_consecutive_warn = 0usize;
    let mut prev_primary_model: Option<&str> = None;
    for ps in primary_segs {
        if ps.status == SeverityLevel::NoData {
            continue;
        }
        let same_model = prev_primary_model == Some(ps.expected_model.as_str());
        if seg_eligible(ps) && ps.status >= SeverityLevel::Warning {
            consecutive_warn = if same_model { consecutive_warn + 1 } else { 1 };
            max_consecutive_warn = max_consecutive_warn.max(consecutive_warn);
        } else {
            consecutive_warn = 0;
        }
        prev_primary_model = Some(ps.expected_model.as_str());
    }

    // Also detect intra-day mid-session degradation flips (>= 2 consecutive degraded
    // ~2k-char windows on the same model) and sustained windowed CUSUM drift!
    let mut consecutive_win_deg = 0usize;
    let mut max_consecutive_win_deg = 0usize;
    let mut streak_start_label: Option<String> = None;
    let mut win_flip_label: Option<String> = None;
    let mut win_flip_risk = 0.0f64;
    let mut max_win_cusum = 0.0f64;
    let mut prev_win_model: Option<&str> = None;
    for ws in &window_segments {
        let same_model = prev_win_model == Some(ws.expected_model.as_str());
        if !(sess_healthy_dom && ws.lang != sess_lang) && ws.text_chars >= 450 {
            max_win_cusum = max_win_cusum.max(ws.cusum);
        }
        if ws.status == SeverityLevel::Degraded && ws.text_chars >= 600 && ws.deficit >= 0.16 {
            if same_model && consecutive_win_deg > 0 {
                consecutive_win_deg += 1;
            } else {
                consecutive_win_deg = 1;
                streak_start_label = Some(ws.label.clone());
            }
            if consecutive_win_deg > max_consecutive_win_deg {
                max_consecutive_win_deg = consecutive_win_deg;
                if consecutive_win_deg == 2 && win_flip_label.is_none() {
                    win_flip_label = streak_start_label.clone();
                }
            }
            win_flip_risk = win_flip_risk.max(ws.risk);
        } else {
            consecutive_win_deg = 0;
            streak_start_label = None;
        }
        prev_win_model = Some(ws.expected_model.as_str());
    }

    // Multi-evidence session status: prevents tiny 1-msg snippets or 1 isolated noisy chunk out of
    // 20-40 healthy segments from spamming false alarms while keeping sharp flip detection!
    let mut session_status =
        SeverityLevel::from_status_and_risk(&sess_res.status, sess_res.combined_risk);
    if session_status == SeverityLevel::Warning
        && (total_chars < 1200 || n_msgs < 3)
        && !(sess_res.combined_risk >= 3.4 && total_chars >= 800)
    {
        session_status = SeverityLevel::Mild;
    }
    if cusum_peak >= 5.5
        || n_confirmed_deg_segs >= 2
        || has_strong_deg_seg
        || max_consecutive_win_deg >= 2
    {
        session_status = session_status.max(SeverityLevel::Degraded);
    } else if n_confirmed_deg_segs >= 1
        || n_raw_deg_segs >= 2
        || max_consecutive_warn >= 2
        || cusum_peak >= 4.2
        || (max_win_cusum >= 5.5 && n_warn_segs >= 1)
    {
        session_status = session_status.max(SeverityLevel::Warning);
    }
    let changepoint_label = if session_status == SeverityLevel::Degraded {
        primary_segs
            .iter()
            .enumerate()
            .find(|&(idx, s)| s.cusum >= 5.5 || is_confirmed_primary_deg(idx, s))
            .map(|(_, s)| s.label.clone())
            .or_else(|| {
                if max_consecutive_win_deg >= 2 {
                    win_flip_label
                } else {
                    None
                }
            })
            .or_else(|| {
                primary_segs
                    .iter()
                    .find(|s| seg_eligible(s) && s.status == SeverityLevel::Degraded)
                    .map(|s| s.label.clone())
            })
    } else {
        None
    };
    let effective_peak = peak_seg_risk.max(if max_consecutive_win_deg >= 2 {
        win_flip_risk
    } else {
        0.0
    });
    let overall_risk = if session_status >= SeverityLevel::Warning {
        sess_res.combined_risk.max(effective_peak * 0.90)
    } else {
        sess_res.combined_risk.max(effective_peak * 0.65)
    };

    // Tier-0 aggregates
    let r_outs: Vec<f64> = session_telemetry
        .iter()
        .filter_map(|t| t.reasoning_ratio())
        .collect();
    let rtoks: Vec<u64> = session_telemetry
        .iter()
        .filter_map(|t| t.reasoning_tokens)
        .collect();
    let z0_rate = if !rtoks.is_empty() {
        Some(rtoks.iter().filter(|&&v| v == 0).count() as f64 / rtoks.len() as f64)
    } else {
        None
    };

    let first_day = active_days.first().cloned().unwrap_or_default();
    let last_day = active_days.last().cloned().unwrap_or_default();
    let short_id: String = raw.id.chars().take(13).collect();

    let session = SessionAnalysis {
        id: raw.id.clone(),
        short_id,
        title: raw.title.clone(),
        cwd: raw.cwd.clone(),
        expected_model: raw.expected_model.clone(),
        expected_generation: infer_generation(&raw.expected_model),
        effort: raw.effort.clone(),
        client_family: raw.client_family.clone(),
        first_day,
        last_day,
        span_days: active_days.len().max(1),
        updated_ts_ms: raw.updated_at_ms,
        lang: sess_lang,
        message_count: n_msgs,
        turn_count: distinct_turns.len().max(1),
        total_chars,
        status: session_status,
        overall_risk,
        peak_segment_risk: peak_seg_risk,
        cusum_peak,
        changepoint_label,
        top_model: sess_res.top_model,
        top_generation: sess_res.top_generation,
        expected_deficit: sess_res.expected_deficit,
        expected_deficit_z: sess_res.expected_deficit_z,
        r_out_median: median_f64_opt(r_outs),
        z0_rate,
        median_rtok: median_u64_opt(rtoks),
        tool_calls: total_tools,
        tool_bugs: total_bugs,
        tool_bug_rate: if total_tools > 0 {
            total_bugs as f64 / total_tools as f64
        } else {
            0.0
        },
        top_markers: sess_res
            .top_markers
            .into_iter()
            .map(|(token, weight)| FeatureAttribution { token, weight })
            .collect(),
        reasons: sess_res.reasons,
        active_days,
        window_segments,
        daily_segments,
        turn_segments,
        messages,
        detail_loaded: include_messages,
    };
    (session, day_counters)
}

fn build_window_ranges(
    raw: &RawSession,
    counters: &[StreamingTextCounter],
    days: &[String],
    target_chars: usize,
) -> Vec<(usize, usize, String)> {
    let n = raw.messages.len();
    if n == 0 {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0usize;
    let mut acc_chars = 0usize;

    // Break windows cleanly across multi-hour intra-day pauses (e.g. morning healthy work
    // followed by a degraded evening resume on the same calendar day) so healthy earlier
    // text never dilutes a newly flipped routing state.
    const IDLE_GAP_SPLIT_MS: i64 = 45 * 60_000;

    for i in 0..n {
        let day_changed = i > start && days[i] != days[start];
        let idle_gap = i > start
            && raw.messages[i]
                .timestamp_ms
                .saturating_sub(raw.messages[i - 1].timestamp_ms)
                >= IDLE_GAP_SPLIT_MS;
        let model_changed =
            i > start && msg_expected_model(raw, i) != msg_expected_model(raw, start);
        if (day_changed && acc_chars >= 400)
            || (idle_gap && acc_chars >= 600)
            || (model_changed && acc_chars > 0)
        {
            let seg_num = ranges.len() + 1;
            let day_short = days[start].get(5..).unwrap_or(&days[start]);
            ranges.push((start, i - 1, format!("S{seg_num} · {day_short}")));
            start = i;
            acc_chars = 0;
        }
        acc_chars += counters[i].total_chars;
        if acc_chars >= target_chars {
            let seg_num = ranges.len() + 1;
            let day_short = days[start].get(5..).unwrap_or(&days[start]);
            ranges.push((start, i, format!("S{seg_num} · {day_short}")));
            start = i + 1;
            acc_chars = 0;
        }
    }
    if start < n {
        let can_merge_tail = if let Some(&(_, prev_end, _)) = ranges.last() {
            let gap = raw.messages[start]
                .timestamp_ms
                .saturating_sub(raw.messages[prev_end].timestamp_ms);
            acc_chars < 450
                && days[start] == days[prev_end]
                && msg_expected_model(raw, start) == msg_expected_model(raw, prev_end)
                && gap < IDLE_GAP_SPLIT_MS
        } else {
            false
        };
        if can_merge_tail {
            if let Some(last) = ranges.last_mut() {
                last.1 = n - 1;
            }
        } else {
            let seg_num = ranges.len() + 1;
            let day_short = days[start].get(5..).unwrap_or(&days[start]);
            ranges.push((start, n - 1, format!("S{seg_num} · {day_short}")));
        }
    }
    ranges
}

fn build_daily_ranges(days: &[String]) -> Vec<(usize, usize, String)> {
    if days.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0usize;
    for i in 1..days.len() {
        if days[i] != days[start] {
            let label = days[start].get(5..).unwrap_or(&days[start]).to_string();
            ranges.push((start, i - 1, label));
            start = i;
        }
    }
    let label = days[start].get(5..).unwrap_or(&days[start]).to_string();
    ranges.push((start, days.len() - 1, label));
    ranges
}

fn build_turn_ranges(raw: &RawSession) -> Vec<(usize, usize, String)> {
    let n = raw.messages.len();
    if n == 0 {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0usize;
    for i in 1..n {
        if raw.messages[i].turn_id != raw.messages[start].turn_id {
            let idx = ranges.len() + 1;
            ranges.push((start, i - 1, format!("T{idx}")));
            start = i;
        }
    }
    let idx = ranges.len() + 1;
    ranges.push((start, n - 1, format!("T{idx}")));
    ranges
}

#[allow(clippy::too_many_arguments)]
fn score_segment_ranges(
    raw: &RawSession,
    counters: &[StreamingTextCounter],
    days: &[String],
    telemetry: &[Tier0Telemetry],
    ranges: &[(usize, usize, String)],
    mode: SegmentMode,
    bank: &UnifiedPassiveModel,
    domain_offsets: &HashMap<String, f64>,
) -> (Vec<SegmentAnalysis>, Vec<usize>) {
    let mut out: Vec<SegmentAnalysis> = Vec::with_capacity(ranges.len());
    let mut msg_to_seg = vec![0usize; raw.messages.len()];
    let mut cusum = CusumMonitor::new(1.30, 5.5);
    let mut prev_seg_model: Option<String> = None;
    let mut prev_seg_date: Option<NaiveDate> = None;
    let min_chars = match mode {
        SegmentMode::PerTurn => 240,
        SegmentMode::Windowed => 450,
        SegmentMode::Daily => 450,
    };

    for (seg_idx, &(s, e, ref label)) in ranges.iter().enumerate() {
        let seg_model = dominant_model_in_range(raw, s, e).to_string();
        let cur_date = NaiveDate::parse_from_str(&days[s], "%Y-%m-%d").ok();
        if prev_seg_model.as_deref() != Some(seg_model.as_str()) {
            // Reset CUSUM cleanly when the user manually switched models between segments!
            cusum.reset();
            prev_seg_model = Some(seg_model.clone());
            prev_seg_date = None;
        } else if let (Some(pd), Some(cd)) = (prev_seg_date, cur_date) {
            let gap_days = (cd - pd).num_days();
            if gap_days >= 2 {
                cusum.decay_for_gap(gap_days);
            }
        }
        let mut c = StreamingTextCounter::new();
        let mut tools = 0usize;
        let mut bugs = 0usize;
        for i in s..=e {
            msg_to_seg[i] = seg_idx;
            tools += raw.messages[i].tool_calls;
            bugs += raw.messages[i].tool_bugs;
            // On a day where the user switched models mid-day, score only the dominant model's messages
            if msg_expected_model(raw, i) == seg_model {
                c.add_counts_from(&counters[i]);
            }
        }

        let seg_lang = c.detected_lang().to_string();
        let seg_vec = if c.total_chars >= 20 {
            Some(c.to_vector(Some(&seg_lang)))
        } else {
            None
        };
        let seg_tel = &telemetry[s..=e];
        let seg_cplx = infer_complexity(None, tools, e - s + 1, 0, c.total_chars);
        let seg_ctx = CanonicalContext {
            expected_model: seg_model.clone(),
            effort: raw.messages[s]
                .effort
                .clone()
                .unwrap_or_else(|| raw.effort.clone()),
            complexity: seg_cplx.to_string(),
            client_family: raw.client_family.clone(),
            lang: seg_lang,
        };
        let seg_offset = lookup_domain_offset(domain_offsets, &seg_ctx.lang, &seg_model);
        let res = bank.score_with_domain_offset(
            seg_vec.as_deref(),
            c.total_chars,
            &seg_ctx,
            seg_tel,
            Some(&mut cusum),
            min_chars,
            seg_offset,
        );

        let r_outs: Vec<f64> = seg_tel.iter().filter_map(|t| t.reasoning_ratio()).collect();
        let rtoks: Vec<u64> = seg_tel.iter().filter_map(|t| t.reasoning_tokens).collect();
        let z0 = if !rtoks.is_empty() {
            Some(rtoks.iter().filter(|&&v| v == 0).count() as f64 / rtoks.len() as f64)
        } else {
            None
        };

        let mut status = SeverityLevel::from_status_and_risk(&res.status, res.combined_risk);
        let mut reasons = res.reasons;
        // Continuity corroboration: if the immediately preceding scored segment on the same
        // model was already `Degraded` and this segment continues strong upward drift
        // (e.g. z=+3.65σ / risk=3.36σ / CUSUM=5.47 right after a Degraded day), keep it
        // `Degraded` so a short-text 0.92 discount never causes a paradoxical Red -> Orange -> Red dip!
        if status == SeverityLevel::Warning
            && res.combined_risk >= 3.0
            && res.expected_deficit.unwrap_or(0.0) >= 0.20
            && res.cusum_stat.unwrap_or(cusum.state) >= 4.5
        {
            if let Some(prev) = out.iter().rev().find(|p| p.status != SeverityLevel::NoData) {
                if prev.expected_model == seg_model && prev.status == SeverityLevel::Degraded {
                    status = SeverityLevel::Degraded;
                    reasons.push("紧接降智段持续高偏移，维持高危降智".to_string());
                }
            }
        }
        if status != SeverityLevel::NoData {
            prev_seg_date = cur_date;
        }
        out.push(SegmentAnalysis {
            index: seg_idx,
            label: label.clone(),
            day: days[s].clone(),
            lang: res.lang,
            timestamp_ms: raw.messages[s].timestamp_ms,
            msg_start_idx: s,
            msg_end_idx: e,
            message_count: e - s + 1,
            text_chars: c.total_chars,
            status,
            risk: res.combined_risk,
            deficit: res.expected_deficit.unwrap_or(0.0),
            deficit_z: res.expected_deficit_z.unwrap_or(0.0),
            cusum: res.cusum_stat.unwrap_or(cusum.state),
            expected_model: seg_model,
            top_model: res.top_model,
            top_generation: res.top_generation,
            r_out: median_f64_opt(r_outs),
            z0_rate: z0,
            tool_calls: tools,
            tool_bugs: bugs,
            top_markers: res
                .top_markers
                .into_iter()
                .map(|(token, weight)| FeatureAttribution { token, weight })
                .collect(),
            reasons,
        });
    }

    (out, msg_to_seg)
}

/// Returns `true` if `window_segments[k]` represents a confirmed degradation episode
/// (either corroborated by an adjacent window on the same model within 1 calendar day,
/// or an unrecovered severe cliff at the tail of that day) rather than an isolated
/// mid-session single-window blip that immediately recovers.
fn is_confirmed_degraded_window(window_segments: &[SegmentAnalysis], k: usize) -> bool {
    let Some(ws) = window_segments.get(k) else {
        return false;
    };
    if ws.status != SeverityLevel::Degraded
        || ws.text_chars < 600
        || ws.deficit < 0.16
        || ws.risk < 3.5
    {
        return false;
    }

    let is_adj_corroborated = |a: &SegmentAnalysis, b: &SegmentAnalysis| -> bool {
        if a.expected_model != b.expected_model {
            return false;
        }
        let day_ok = match (
            NaiveDate::parse_from_str(&a.day, "%Y-%m-%d").ok(),
            NaiveDate::parse_from_str(&b.day, "%Y-%m-%d").ok(),
        ) {
            (Some(da), Some(db)) => (db - da).num_days().abs() <= 1,
            _ => a.day == b.day,
        };
        if !day_ok {
            return false;
        }
        b.status >= SeverityLevel::Warning
            || (b.deficit >= 0.14 && (b.risk >= 2.2 || b.deficit_z >= 2.5))
    };

    let prev_ok = k > 0 && is_adj_corroborated(ws, &window_segments[k - 1]);
    let next_ok =
        k + 1 < window_segments.len() && is_adj_corroborated(ws, &window_segments[k + 1]);
    // Only a substantive, genuinely healthy later window (`status == Healthy`, >= 800 chars,
    // `risk < 1.5`, `deficit <= 0.05`) counts as recovery — NEVER an unscored `NoData` stub
    // (`NoData <= Mild`!) and NEVER a `Mild` still-drifting tail window!
    let has_later_same_day_recovery = window_segments[k + 1..]
        .iter()
        .take_while(|later| later.day == ws.day && later.expected_model == ws.expected_model)
        .any(|later| {
            later.status == SeverityLevel::Healthy
                && later.text_chars >= 800
                && later.risk < 1.5
                && later.deficit <= 0.05
        });
    let unrecovered_cliff = !has_later_same_day_recovery
        && ws.deficit >= 0.30
        && (ws.risk >= 4.1 || ws.deficit_z >= 4.4)
        && ((ws.text_chars >= 1100 && ws.message_count >= 3)
            || (ws.text_chars >= 800 && ws.message_count >= 5));

    prev_ok || next_ok || unrecovered_cliff
}

/// Detect confirmed intra-day degradation episodes inside `window_segments` and propagate
/// them into the corresponding `daily_segments` entry so healthy earlier hours on the same
/// day cannot dilute a genuine mid-day or late-evening model flip to `0.0σ`.
///
/// Recomputes `daily_segments` CUSUM afterwards so multi-day flip accumulation is accurate.
fn promote_confirmed_intraday_flips(
    window_segments: &[SegmentAnalysis],
    daily_segments: &mut [SegmentAnalysis],
) {
    if window_segments.is_empty() || daily_segments.is_empty() {
        return;
    }

    let mut best_by_day: HashMap<&str, &SegmentAnalysis> = HashMap::new();
    for (k, ws) in window_segments.iter().enumerate() {
        if is_confirmed_degraded_window(window_segments, k) {
            let replace = best_by_day
                .get(ws.day.as_str())
                .map(|cur| ws.risk > cur.risk)
                .unwrap_or(true);
            if replace {
                best_by_day.insert(ws.day.as_str(), ws);
            }
        }
    }

    if best_by_day.is_empty() {
        return;
    }

    let mut promoted_any = false;
    for dseg in daily_segments.iter_mut() {
        if let Some(w_best) = best_by_day.get(dseg.day.as_str()) {
            if w_best.expected_model == dseg.expected_model
                && (w_best.status > dseg.status
                    || (w_best.status == dseg.status && w_best.risk > dseg.risk + 0.15))
            {
                dseg.status = SeverityLevel::Degraded;
                dseg.risk = w_best.risk;
                dseg.deficit = w_best.deficit;
                dseg.deficit_z = w_best.deficit_z;
                dseg.top_model = w_best.top_model.clone();
                dseg.top_generation = w_best.top_generation.clone();
                dseg.top_markers = w_best.top_markers.clone();
                dseg.reasons.insert(
                    0,
                    format!(
                        "当日局部持续降智变点 ({}: {:.2}σ → {})",
                        w_best.label, w_best.risk, w_best.top_model
                    ),
                );
                promoted_any = true;
            }
        }
    }

    if !promoted_any {
        return;
    }

    // Re-run daily CUSUM over the updated daily series so multi-day flip persistence is consistent.
    let mut cm = CusumMonitor::new(1.30, 5.5);
    let mut prev_model: Option<String> = None;
    let mut prev_date: Option<NaiveDate> = None;
    for dseg in daily_segments.iter_mut() {
        let cur_date = NaiveDate::parse_from_str(&dseg.day, "%Y-%m-%d").ok();
        if prev_model.as_deref() != Some(dseg.expected_model.as_str()) {
            cm.reset();
            prev_model = Some(dseg.expected_model.clone());
            prev_date = None;
        } else if let (Some(pd), Some(cd)) = (prev_date, cur_date) {
            let gap = (cd - pd).num_days();
            if gap >= 2 {
                cm.decay_for_gap(gap);
            }
        }
        if dseg.status == SeverityLevel::NoData {
            dseg.cusum = cm.state;
            continue;
        }
        prev_date = cur_date;
        let signed = if dseg.deficit_z != 0.0 {
            dseg.deficit_z
        } else {
            dseg.risk
        };
        let (st, alert) = cm.update(signed);
        dseg.cusum = st;
        if alert && dseg.status < SeverityLevel::Degraded {
            dseg.status = SeverityLevel::Degraded;
        }
    }
}

// Implement DayAccView for the local accumulator inside `analyze_dataset` cleanly via concrete struct!
struct DailyAccumulator {
    session_ids: HashMap<String, SeverityLevel>,
    message_count: usize,
    total_chars: usize,
    risks: Vec<f64>,
    model_counts: HashMap<String, usize>,
    counter_by_model: HashMap<String, StreamingTextCounter>,
    tool_calls: usize,
    tool_bugs: usize,
    reas_obs: usize,
    zero_reas_obs: usize,
    peak_degraded_pred: Option<(f64, String, String)>,
}

impl DayAccView for DailyAccumulator {
    fn to_rollup(
        &self,
        date: &str,
        weekday: u32,
        week_col: usize,
        bank: &UnifiedPassiveModel,
        domain_offsets: &HashMap<String, f64>,
    ) -> DailyRollup {
        let session_count = self.session_ids.len();
        let degraded_sessions = self
            .session_ids
            .values()
            .filter(|&&s| s == SeverityLevel::Degraded)
            .count();
        let warning_sessions = self
            .session_ids
            .values()
            .filter(|&&s| s == SeverityLevel::Warning)
            .count();
        let healthy_sessions = self
            .session_ids
            .values()
            .filter(|&&s| matches!(s, SeverityLevel::Healthy | SeverityLevel::Mild))
            .count();

        let avg_risk = if self.risks.is_empty() {
            0.0
        } else {
            self.risks.iter().sum::<f64>() / self.risks.len() as f64
        };
        let peak_risk = self.risks.iter().copied().fold(0.0f64, f64::max);

        let mut dominant_model = self
            .model_counts
            .iter()
            .max_by_key(|(_, c)| *c)
            .map(|(m, _)| m.clone())
            .unwrap_or_default();

        let mut pooled_deficit_z = None;
        let mut pooled_deficit = 0.0f64;
        let mut predicted_model = String::new();
        if let Some(counter) = self.counter_by_model.get(&dominant_model) {
            if counter.total_chars >= 300 {
                let lang = counter.detected_lang();
                let vec = counter.to_vector(Some(lang));
                let ctx = CanonicalContext {
                    expected_model: dominant_model.clone(),
                    effort: "none".to_string(),
                    complexity: "M".to_string(),
                    client_family: "agent_codex".to_string(),
                    lang: lang.to_string(),
                };
                let offset = lookup_domain_offset(domain_offsets, lang, &dominant_model);
                let res = bank.score_with_domain_offset(
                    Some(&vec),
                    counter.total_chars,
                    &ctx,
                    &[],
                    None,
                    300,
                    offset,
                );
                pooled_deficit_z = res.expected_deficit_z;
                pooled_deficit = res.expected_deficit.unwrap_or(0.0);
                predicted_model = res.top_model;
            }
        }

        let pz = pooled_deficit_z.unwrap_or(0.0);
        let active_scored = degraded_sessions + warning_sessions + healthy_sessions;
        let warn_ratio = if active_scored > 0 {
            warning_sessions as f64 / active_scored as f64
        } else {
            0.0
        };
        let severity = if self.message_count == 0
            || (self.risks.is_empty() && pooled_deficit_z.is_none())
        {
            SeverityLevel::NoData
        } else if (degraded_sessions > 0
            && (peak_risk >= 3.6 || (pz >= 3.3 && pooled_deficit >= 0.16)))
            || (pz >= 3.5 && pooled_deficit >= 0.18)
        {
            SeverityLevel::Degraded
        } else if degraded_sessions > 0
            || (pz >= 3.0 && pooled_deficit >= 0.16)
            || (warning_sessions >= 2 && (warn_ratio >= 0.20 || (peak_risk >= 3.2 && pz >= 1.2)))
            || (warning_sessions >= 1 && peak_risk >= 3.2 && avg_risk >= 1.5 && pz >= 0.8)
            || (active_scored <= 4 && warning_sessions >= 1 && peak_risk >= 3.0)
        {
            SeverityLevel::Warning
        } else if warning_sessions > 0 || avg_risk >= 1.5 || pz >= 1.5 {
            SeverityLevel::Mild
        } else {
            SeverityLevel::Healthy
        };

        // When a day is flagged Degraded via a confirmed intra-day flip (whose pooled full-day
        // vector was still diluted by earlier healthy hours), surface the degraded session's
        // expected -> predicted model pair on the daily heatmap tooltip!
        if severity == SeverityLevel::Degraded {
            if let Some((_, ref deg_exp, ref deg_top)) = self.peak_degraded_pred {
                if !super::bank::is_degradation_target(&dominant_model, &predicted_model) {
                    dominant_model = deg_exp.clone();
                    predicted_model = deg_top.clone();
                }
            }
        }

        let zero_reasoning_rate = if self.reas_obs > 0 {
            Some(self.zero_reas_obs as f64 / self.reas_obs as f64)
        } else {
            None
        };

        DailyRollup {
            date: date.to_string(),
            weekday,
            week_col,
            session_count,
            message_count: self.message_count,
            total_chars: self.total_chars,
            degraded_sessions,
            warning_sessions,
            healthy_sessions,
            avg_risk,
            peak_risk,
            pooled_deficit_z,
            dominant_model,
            predicted_model,
            tool_calls: self.tool_calls,
            tool_bugs: self.tool_bugs,
            zero_reasoning_rate,
            severity,
        }
    }
}
