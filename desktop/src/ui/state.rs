//! Reactive application state for ModelTrace Studio with lazy per-session
//! deep-dive caching and async background reload support.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use wanxiang::prelude::*;

use crate::ui::card_config::AnnualCardConfig;
use crate::engine::{
    AnalysisDataset, BankSummary, DataSourceInfo, LoadOptions, RawSession, SegmentMode,
    SessionAnalysis, SeverityLevel, UnifiedPassiveModel,
    analyzer::{analyze_dataset, analyze_session_detail},
    current_local_year, filter_raw_sessions_by_year,
    loader::{discover_banks, load_source},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimeScope {
    #[default]
    CurrentYear,
    AllTime,
}

impl TimeScope {
    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => TimeScope::AllTime,
            _ => TimeScope::CurrentYear,
        }
    }

    pub fn to_index(self) -> usize {
        match self {
            TimeScope::CurrentYear => 0,
            TimeScope::AllTime => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    All,
    Degraded,
    Warning,
    Healthy,
}

impl StatusFilter {
    pub fn label(self) -> &'static str {
        match self {
            StatusFilter::All => "全部",
            StatusFilter::Degraded => "高危降智",
            StatusFilter::Warning => "疑似偏移",
            StatusFilter::Healthy => "健康",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionSort {
    #[default]
    RiskDesc,
    RecentDesc,
    MessagesDesc,
}

impl SessionSort {
    pub fn label(self) -> &'static str {
        match self {
            SessionSort::RiskDesc => "风险 ↓",
            SessionSort::RecentDesc => "最近 ↑",
            SessionSort::MessagesDesc => "消息数 ↓",
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => SessionSort::RecentDesc,
            2 => SessionSort::MessagesDesc,
            _ => SessionSort::RiskDesc,
        }
    }

    pub fn next(self) -> Self {
        match self {
            SessionSort::RiskDesc => SessionSort::RecentDesc,
            SessionSort::RecentDesc => SessionSort::MessagesDesc,
            SessionSort::MessagesDesc => SessionSort::RiskDesc,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageFilter {
    #[default]
    All,
    AnomalousOnly,
    SelectedSegment,
}

/// Payload produced off the UI thread by the background loader worker.
pub struct LoadedBundle {
    pub bank_idx: usize,
    pub scope: TimeScope,
    pub bank_model: UnifiedPassiveModel,
    pub all_raw_sessions: Vec<RawSession>,
    pub raw_sessions: Vec<RawSession>,
    pub source_info: DataSourceInfo,
    pub dataset: AnalysisDataset,
    pub default_session_id: Option<String>,
    pub default_detail: Option<SessionAnalysis>,
    pub elapsed_ms: u128,
}

#[derive(Clone)]
pub struct AppState {
    pub target_year: i32,
    pub banks: Rc<Vec<BankSummary>>,
    pub active_bank_idx: Signal<usize>,
    pub active_bank_model: Rc<RefCell<Arc<UnifiedPassiveModel>>>,
    pub scope: Signal<TimeScope>,
    pub scope_idx: Signal<usize>,
    pub all_raw_sessions: Signal<Rc<Vec<RawSession>>>,
    pub raw_sessions: Signal<Rc<Vec<RawSession>>>,
    pub source_info: Signal<DataSourceInfo>,
    pub dataset: Signal<Rc<AnalysisDataset>>,
    pub dataset_cache:
        Rc<RefCell<HashMap<(usize, TimeScope), (Rc<Vec<RawSession>>, Rc<AnalysisDataset>)>>>,
    pub detail_cache: Rc<RefCell<HashMap<(usize, TimeScope, String), Rc<SessionAnalysis>>>>,
    pub detail_request_gen: Rc<Cell<u64>>,
    pub on_detail_request: Rc<RefCell<Option<Rc<dyn Fn(u64, usize, TimeScope, String)>>>>,
    pub on_reload_request: Rc<RefCell<Option<Rc<dyn Fn(TimeScope)>>>>,

    // Async loading & 2026 annual reveal state
    pub is_loading: Signal<bool>,
    pub show_annual_reveal: Signal<bool>,
    pub loading_message: Signal<String>,
    pub loading_phase: Signal<f32>,
    /// Hot-updatable annual keyword card threshold/copy config (loaded instantly from
    /// cache or built-in default, and updated asynchronously via bounded-timeout OTA).
    pub card_config: Signal<Arc<AnnualCardConfig>>,

    // Global & overview UI state
    pub overview_expanded: Signal<bool>,
    pub selected_day: Signal<Option<String>>,
    pub hovered_day_idx: Signal<Option<usize>>,
    pub model_filter: Signal<String>,
    pub model_filter_idx: Signal<usize>,

    // Session browser state
    pub search_query: Signal<String>,
    pub status_filter: Signal<StatusFilter>,
    pub sort_mode: Signal<SessionSort>,
    pub sort_idx: Signal<usize>,
    pub selected_session_id: Signal<Option<String>>,
    /// Decoupled right-pane active session (summary immediately on Frame 0, enriched async!).
    /// Keeping this separate from `dataset` guarantees clicking a session NEVER mutates,
    /// re-sorts, or rebuilds the left session list or heatmap.
    pub selected_session_detail: Signal<Option<Rc<SessionAnalysis>>>,

    // Segment chart & per-message breakdown state
    pub segment_mode: Signal<SegmentMode>,
    pub show_cusum_overlay: Signal<bool>,
    pub hovered_segment_idx: Signal<Option<usize>>,
    pub selected_segment_idx: Signal<Option<usize>>,
    pub message_filter: Signal<MessageFilter>,
    pub message_limit: Signal<usize>,
    pub expanded_messages: Signal<HashSet<(String, usize)>>,
    pub message_scroll: ScrollController,
    pub session_scroll: ScrollController,
    pub is_dark: Signal<bool>,
}

impl AppState {
    /// Instant (< 5ms) placeholder state for zero-delay first frame while background
    /// thread indexes SQLite and analyzes sessions.
    pub fn loading_placeholder(ctx: &AppContext, banks: Vec<BankSummary>) -> Self {
        let target_year = current_local_year();
        let bank_name = banks
            .first()
            .map(|b| b.name.clone())
            .unwrap_or_else(|| "4D Unified Bank".to_string());
        let empty_ds = AnalysisDataset::empty_loading(&bank_name);
        let rt = &ctx.runtime;
        Self {
            target_year,
            banks: Rc::new(banks),
            active_bank_idx: rt.create_signal(0usize),
            active_bank_model: Rc::new(RefCell::new(Arc::new(
                UnifiedPassiveModel::default_empty(),
            ))),
            scope: rt.create_signal(TimeScope::CurrentYear),
            scope_idx: rt.create_signal(0usize),
            all_raw_sessions: rt.create_signal(Rc::new(Vec::new())),
            raw_sessions: rt.create_signal(Rc::new(Vec::new())),
            source_info: rt.create_signal(empty_ds.source_info.clone()),
            dataset: rt.create_signal(Rc::new(empty_ds)),
            dataset_cache: Rc::new(RefCell::new(HashMap::new())),
            detail_cache: Rc::new(RefCell::new(HashMap::new())),
            detail_request_gen: Rc::new(Cell::new(0)),
            on_detail_request: Rc::new(RefCell::new(None)),
            on_reload_request: Rc::new(RefCell::new(None)),
            is_loading: rt.create_signal(true),
            show_annual_reveal: rt.create_signal(false),
            loading_message: rt.create_signal(format!(
                "正在扫描 {target_year} 年度本地对话数据库…"
            )),
            loading_phase: rt.create_signal(0.18f32),
            card_config: rt.create_signal(Arc::new(AnnualCardConfig::load_initial())),
            overview_expanded: rt.create_signal(true),
            selected_day: rt.create_signal(None),
            hovered_day_idx: rt.create_signal(None),
            model_filter: rt.create_signal(String::new()),
            model_filter_idx: rt.create_signal(0usize),
            search_query: rt.create_signal(String::new()),
            status_filter: rt.create_signal(StatusFilter::All),
            sort_mode: rt.create_signal(SessionSort::RiskDesc),
            sort_idx: rt.create_signal(0usize),
            selected_session_id: rt.create_signal(None),
            selected_session_detail: rt.create_signal(None),
            segment_mode: rt.create_signal(SegmentMode::Windowed),
            show_cusum_overlay: rt.create_signal(true),
            hovered_segment_idx: rt.create_signal(None),
            selected_segment_idx: rt.create_signal(None),
            message_filter: rt.create_signal(MessageFilter::All),
            message_limit: rt.create_signal(40usize),
            expanded_messages: rt.create_signal(HashSet::new()),
            message_scroll: ScrollController::new(rt),
            session_scroll: ScrollController::new(rt),
            // Default to Year-End Festive Light Theme (warm ivory + cinnabar-gold)
            is_dark: rt.create_signal(false),
        }
    }

    /// Synchronous initializer used by headless tests & snapshot rendering.
    pub fn initialize(
        ctx: &AppContext,
        all_raw_sessions: Vec<RawSession>,
        source_info: DataSourceInfo,
        banks: Vec<BankSummary>,
        initial_bank_idx: usize,
    ) -> Self {
        let state = Self::loading_placeholder(ctx, banks);
        let bank_idx = initial_bank_idx.min(state.banks.len().saturating_sub(1));
        let (bank_model, bank_name) = state
            .banks
            .get(bank_idx)
            .and_then(|b| {
                UnifiedPassiveModel::load(&b.path)
                    .ok()
                    .map(|m| (m, b.name.clone()))
            })
            .unwrap_or_else(|| (UnifiedPassiveModel::default_empty(), "Empty Bank".to_string()));

        let scope = TimeScope::CurrentYear;
        let scoped_raw = filter_raw_sessions_by_year(&all_raw_sessions, state.target_year);
        let (effective_scope, raw_sessions) = if scoped_raw.is_empty() && !all_raw_sessions.is_empty()
        {
            (TimeScope::AllTime, all_raw_sessions.clone())
        } else {
            (scope, scoped_raw)
        };
        let analyzed = analyze_dataset(&raw_sessions, source_info.clone(), &bank_model, &bank_name);
        let default_sid = pick_default_session(&analyzed.sessions);

        // Pre-populate full detail for the single initially selected session (without mutating `analyzed.sessions`!)
        let default_detail = default_sid.as_ref().and_then(|sid| {
            let codex_dir = if source_info.kind == "codex_sqlite" {
                Some(PathBuf::from(&source_info.path))
            } else {
                None
            };
            raw_sessions.iter().find(|r| &r.id == sid).map(|raw_s| {
                analyze_session_detail(
                    raw_s,
                    &bank_model,
                    &analyzed.domain_offsets,
                    codex_dir.as_deref(),
                )
            })
        });

        state.apply_loaded_bundle(
            LoadedBundle {
                bank_idx,
                scope: effective_scope,
                bank_model,
                all_raw_sessions,
                raw_sessions,
                source_info,
                dataset: analyzed,
                default_session_id: default_sid,
                default_detail,
                elapsed_ms: 0,
            },
            false,
        );
        state
    }

    pub fn from_default_sources(ctx: &AppContext) -> Self {
        let banks = discover_banks();
        let (raw, info) = load_source(None, &LoadOptions::default());
        Self::initialize(ctx, raw, info, banks, 0)
    }

    /// Apply a `LoadedBundle` computed on a background thread into reactive signals.
    pub fn apply_loaded_bundle(&self, bundle: LoadedBundle, show_reveal: bool) {
        self.dataset_cache.borrow_mut().clear();
        self.detail_cache.borrow_mut().clear();
        self.detail_request_gen
            .set(self.detail_request_gen.get().wrapping_add(1));

        let scope = bundle.scope;
        let initial_detail: Option<Rc<SessionAnalysis>> = if let Some(det) = bundle.default_detail {
            let rc = Rc::new(det);
            self.detail_cache
                .borrow_mut()
                .insert((bundle.bank_idx, scope, rc.id.clone()), rc.clone());
            Some(rc)
        } else {
            bundle
                .default_session_id
                .as_ref()
                .and_then(|sid| bundle.dataset.sessions.iter().find(|s| &s.id == sid))
                .map(|s| Rc::new(s.clone()))
        };

        let next_mode = initial_detail
            .as_ref()
            .map(|s| {
                if s.daily_segments.len() >= 4 {
                    SegmentMode::Daily
                } else {
                    SegmentMode::Windowed
                }
            })
            .unwrap_or(SegmentMode::Windowed);

        let raw_rc = Rc::new(bundle.raw_sessions);
        let ds_rc = Rc::new(bundle.dataset);
        self.dataset_cache
            .borrow_mut()
            .insert((bundle.bank_idx, scope), (raw_rc.clone(), ds_rc.clone()));

        *self.active_bank_model.borrow_mut() = Arc::new(bundle.bank_model);
        self.active_bank_idx.set(bundle.bank_idx);
        self.scope.set(scope);
        self.scope_idx.set(scope.to_index());
        self.model_filter.set(String::new());
        self.model_filter_idx.set(0);
        self.all_raw_sessions.set(Rc::new(bundle.all_raw_sessions));
        self.raw_sessions.set(raw_rc);
        self.source_info.set(bundle.source_info);
        self.dataset.set(ds_rc);
        self.selected_session_id.set(bundle.default_session_id);
        self.selected_session_detail.set(initial_detail);
        self.segment_mode.set(next_mode);
        self.selected_day.set(None);
        self.selected_segment_idx.set(None);
        self.hovered_segment_idx.set(None);
        self.message_filter.set(MessageFilter::All);
        self.message_limit.set(40);
        self.message_scroll.scroll_to_top();
        self.show_annual_reveal.set(show_reveal);
        self.is_loading.set(false);
    }

    /// Return the currently active session for the right-hand inspector pane (O(1)).
    pub fn active_session(&self) -> Option<Rc<SessionAnalysis>> {
        self.selected_session_detail.get_cloned()
    }

    /// Apply an asynchronously computed session detail arriving from the background worker.
    /// Always caches the result; only updates the UI if the request generation still matches!
    pub fn apply_session_detail(
        &self,
        req_gen: u64,
        bank_idx: usize,
        scope: TimeScope,
        sid: String,
        detail: SessionAnalysis,
    ) {
        let rc = Rc::new(detail);
        self.detail_cache
            .borrow_mut()
            .insert((bank_idx, scope, sid.clone()), rc.clone());
        if req_gen == self.detail_request_gen.get()
            && bank_idx == self.active_bank_idx.get()
            && scope == self.scope.get()
            && self.selected_session_id.get_cloned().as_deref() == Some(sid.as_str())
        {
            self.selected_session_detail.set(Some(rc));
        }
    }

    /// Switch active time range (`2026 年度` <-> `全部记录`), caching analyzed datasets per scope.
    pub fn switch_scope(&self, next_scope: TimeScope) {
        if self.scope.get() == next_scope {
            return;
        }
        let bank_idx = self.active_bank_idx.get();
        let (raw_rc, ds_rc) = if let Some(cached) = self
            .dataset_cache
            .borrow()
            .get(&(bank_idx, next_scope))
            .cloned()
        {
            cached
        } else {
            let all_raw = self.all_raw_sessions.get_cloned();
            let filtered_raw = match next_scope {
                TimeScope::CurrentYear => filter_raw_sessions_by_year(&all_raw, self.target_year),
                TimeScope::AllTime => (*all_raw).clone(),
            };
            let info = self.source_info.get_cloned();
            let bank_arc = self.active_bank_model.borrow().clone();
            let bank_name = self
                .banks
                .get(bank_idx)
                .map(|b| b.name.as_str())
                .unwrap_or("Codex Domain Bank");
            let analyzed = analyze_dataset(&filtered_raw, info, &bank_arc, bank_name);
            let pair = (Rc::new(filtered_raw), Rc::new(analyzed));
            self.dataset_cache
                .borrow_mut()
                .insert((bank_idx, next_scope), pair.clone());
            pair
        };

        self.scope.set(next_scope);
        self.scope_idx.set(next_scope.to_index());
        self.selected_day.set(None);
        self.model_filter.set(String::new());
        self.model_filter_idx.set(0);
        self.raw_sessions.set(raw_rc);
        self.dataset.set(ds_rc.clone());

        let keep_sid = self.selected_session_id.get_cloned();
        let next_sid = keep_sid
            .filter(|id| ds_rc.sessions.iter().any(|s| &s.id == id))
            .or_else(|| pick_default_session(&ds_rc.sessions));
        if let Some(sid) = next_sid {
            self.select_session(sid);
        } else {
            self.selected_session_id.set(None);
            self.selected_session_detail.set(None);
        }
    }

    /// Re-score currently loaded raw sessions against the bank at `bank_idx`.
    pub fn switch_bank(&self, bank_idx: usize) {
        let Some(summary) = self.banks.get(bank_idx) else {
            return;
        };
        let Ok(model) = UnifiedPassiveModel::load(&summary.path) else {
            return;
        };
        let scope = self.scope.get();
        self.active_bank_idx.set(bank_idx);
        let model_arc = Arc::new(model);
        *self.active_bank_model.borrow_mut() = model_arc.clone();

        let raw = self.raw_sessions.get_cloned();
        let info = self.source_info.get_cloned();
        let analyzed = analyze_dataset(&raw, info.clone(), &model_arc, &summary.name);

        let keep_sid = self.selected_session_id.get_cloned();
        let next_sid = keep_sid
            .filter(|id| analyzed.sessions.iter().any(|s| &s.id == id))
            .or_else(|| pick_default_session(&analyzed.sessions));

        let next_detail = next_sid.as_ref().and_then(|sid| {
            let codex_dir = if info.kind == "codex_sqlite" {
                Some(PathBuf::from(&info.path))
            } else {
                None
            };
            raw.iter().find(|r| &r.id == sid).map(|raw_s| {
                let det = Rc::new(analyze_session_detail(
                    raw_s,
                    &model_arc,
                    &analyzed.domain_offsets,
                    codex_dir.as_deref(),
                ));
                self.detail_cache
                    .borrow_mut()
                    .insert((bank_idx, scope, sid.clone()), det.clone());
                det
            })
        });

        let ds_rc = Rc::new(analyzed);
        self.dataset_cache
            .borrow_mut()
            .insert((bank_idx, scope), (raw, ds_rc.clone()));
        self.dataset.set(ds_rc);
        self.selected_session_id.set(next_sid);
        self.selected_session_detail.set(next_detail);
        self.selected_segment_idx.set(None);
        self.hovered_segment_idx.set(None);
        self.message_filter.set(MessageFilter::All);
        self.message_limit.set(40);
        self.message_scroll.scroll_to_top();
    }

    /// Trigger asynchronous reload (if hosted with background worker) or synchronous reload.
    pub fn reload_data(&self) {
        let scope = self.scope.get();
        if let Some(cb) = self.on_reload_request.borrow().clone() {
            self.is_loading.set(true);
            self.loading_message
                .set("正在后台刷新本地会话与年度模型指纹...".to_string());
            cb(scope);
            return;
        }
        let (all_raw, info) = load_source(None, &LoadOptions::default());
        let scoped = match scope {
            TimeScope::CurrentYear => filter_raw_sessions_by_year(&all_raw, self.target_year),
            TimeScope::AllTime => all_raw.clone(),
        };
        self.dataset_cache.borrow_mut().clear();
        self.all_raw_sessions.set(Rc::new(all_raw));
        self.raw_sessions.set(Rc::new(scoped));
        self.source_info.set(info);
        self.switch_bank(self.active_bank_idx.get());
    }

    /// Compute the currently filtered and sorted session indices inside `dataset.sessions`.
    pub fn filtered_session_indices(&self) -> Vec<usize> {
        let ds = self.dataset.get_cloned();
        let day_filter = self.selected_day.get_cloned();
        let model_filter = self.model_filter.get_cloned();
        let query = self.search_query.get_cloned().trim().to_ascii_lowercase();
        let status_f = self.status_filter.get();
        let sort_mode = self.sort_mode.get();

        let mut indices: Vec<usize> = ds
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                if let Some(ref day) = day_filter {
                    if !s.active_days.iter().any(|d| d == day) {
                        return false;
                    }
                }
                if !model_filter.is_empty() && s.expected_model != model_filter {
                    return false;
                }
                let eff_status = day_filter
                    .as_ref()
                    .and_then(|day| s.daily_segments.iter().find(|d| &d.day == day))
                    .map(|d| d.status)
                    .unwrap_or(s.status);
                match status_f {
                    StatusFilter::All => {}
                    StatusFilter::Degraded => {
                        if eff_status != SeverityLevel::Degraded {
                            return false;
                        }
                    }
                    StatusFilter::Warning => {
                        if !matches!(eff_status, SeverityLevel::Warning | SeverityLevel::Degraded) {
                            return false;
                        }
                    }
                    StatusFilter::Healthy => {
                        if !matches!(eff_status, SeverityLevel::Healthy | SeverityLevel::Mild) {
                            return false;
                        }
                    }
                }
                if !query.is_empty() {
                    let hay = format!(
                        "{} {} {} {} {} {}",
                        s.title, s.id, s.cwd, s.expected_model, s.top_model, s.first_day
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(&query) {
                        return false;
                    }
                }
                true
            })
            .map(|(i, _)| i)
            .collect();

        indices.sort_by(|&a, &b| {
            let sa = &ds.sessions[a];
            let sb = &ds.sessions[b];
            match sort_mode {
                SessionSort::RiskDesc => {
                    // When drilling into a specific heatmap day, sort by that session's
                    // actual status & risk ON THAT DAY instead of another day's peak!
                    let eff_status_risk = |s: &SessionAnalysis| -> (SeverityLevel, f64) {
                        if let Some(ref day) = day_filter {
                            if let Some(dseg) = s.daily_segments.iter().find(|d| &d.day == day) {
                                return (dseg.status, dseg.risk);
                            }
                        }
                        (s.status, s.overall_risk)
                    };
                    let (sta, ra) = eff_status_risk(sa);
                    let (stb, rb) = eff_status_risk(sb);
                    stb.cmp(&sta)
                        .then_with(|| rb.partial_cmp(&ra).unwrap_or(std::cmp::Ordering::Equal))
                        .then_with(|| sb.message_count.cmp(&sa.message_count))
                }
                SessionSort::RecentDesc => sb.updated_ts_ms.cmp(&sa.updated_ts_ms),
                SessionSort::MessagesDesc => sb
                    .message_count
                    .cmp(&sa.message_count)
                    .then_with(|| {
                        sb.overall_risk
                            .partial_cmp(&sa.overall_risk)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }),
            }
        });

        indices
    }

    pub fn select_session(&self, sid: String) {
        let bank_idx = self.active_bank_idx.get();
        let scope = self.scope.get();
        let ds = self.dataset.get_cloned();
        let Some(summary) = ds.sessions.iter().find(|s| s.id == sid) else {
            return;
        };

        let next_mode = if summary.daily_segments.len() >= 4 {
            SegmentMode::Daily
        } else {
            SegmentMode::Windowed
        };

        let req_gen = self.detail_request_gen.get().wrapping_add(1);
        self.detail_request_gen.set(req_gen);

        // Update selection signals WITHOUT mutating `self.dataset` — guarantees zero
        // left-list re-sorting, zero order jumps, and zero redundant heatmap/list rebuilds!
        self.selected_session_id.set(Some(sid.clone()));
        self.segment_mode.set(next_mode);
        self.selected_segment_idx.set(None);
        self.hovered_segment_idx.set(None);
        self.message_filter.set(MessageFilter::All);
        self.message_limit.set(40);
        self.message_scroll.scroll_to_top();

        // 1. O(1) cache hit -> instant zero-copy display!
        if let Some(cached) = self
            .detail_cache
            .borrow()
            .get(&(bank_idx, scope, sid.clone()))
            .cloned()
        {
            self.selected_session_detail.set(Some(cached));
            return;
        }

        // 2. Hosted app -> show summary immediately (< 2ms) & compute detail off UI thread!
        if let Some(cb) = self.on_detail_request.borrow().clone() {
            self.selected_session_detail.set(Some(Rc::new(summary.clone())));
            cb(req_gen, bank_idx, scope, sid);
            return;
        }

        // 3. Synchronous fallback for headless tests (`TestHarness`)
        let raw_all = self.raw_sessions.get_cloned();
        if let Some(raw_s) = raw_all.iter().find(|r| r.id == sid) {
            let info = self.source_info.get_cloned();
            let codex_dir = if info.kind == "codex_sqlite" {
                Some(PathBuf::from(&info.path))
            } else {
                None
            };
            let bank = self.active_bank_model.borrow().clone();
            let det = Rc::new(analyze_session_detail(
                raw_s,
                &bank,
                &ds.domain_offsets,
                codex_dir.as_deref(),
            ));
            self.detail_cache
                .borrow_mut()
                .insert((bank_idx, scope, sid), det.clone());
            self.selected_session_detail.set(Some(det));
        } else {
            self.selected_session_detail.set(Some(Rc::new(summary.clone())));
        }
    }

    pub fn step_session(&self, delta: isize) {
        let filtered = self.filtered_session_indices();
        if filtered.is_empty() {
            return;
        }
        let ds = self.dataset.get_cloned();
        let cur_sid = self.selected_session_id.get_cloned();
        let cur_pos = cur_sid
            .as_ref()
            .and_then(|sid| filtered.iter().position(|&idx| &ds.sessions[idx].id == sid))
            .unwrap_or(0);
        let next_pos = if delta < 0 {
            cur_pos.saturating_sub(delta.unsigned_abs())
        } else {
            (cur_pos + delta as usize).min(filtered.len() - 1)
        };
        let next_id = ds.sessions[filtered[next_pos]].id.clone();
        self.select_session(next_id);
    }

    pub fn toggle_segment_selection(&self, seg_idx: usize) {
        let cur = self.selected_segment_idx.get();
        if cur == Some(seg_idx) {
            self.selected_segment_idx.set(None);
            if self.message_filter.get() == MessageFilter::SelectedSegment {
                self.message_filter.set(MessageFilter::All);
            }
        } else {
            self.selected_segment_idx.set(Some(seg_idx));
            self.message_filter.set(MessageFilter::SelectedSegment);
            self.message_scroll.scroll_to_top();
        }
    }

    pub fn toggle_message_expanded(&self, sid: &str, msg_idx: usize) {
        let key = (sid.to_string(), msg_idx);
        self.expanded_messages.update(|set| {
            if !set.remove(&key) {
                set.insert(key);
            }
        });
    }
}

impl UnifiedPassiveModel {
    pub fn default_empty() -> Self {
        Self {
            schema: String::new(),
            metadata: serde_json::Value::Null,
            tier1: std::collections::HashMap::new(),
            tier0: crate::engine::bank::Tier0Baseline::default(),
        }
    }
}

pub fn pick_default_session(sessions: &[SessionAnalysis]) -> Option<String> {
    if sessions.is_empty() {
        return None;
    }
    // Prefer a rich multi-segment degraded session so the dashboard tells an immediate story.
    sessions
        .iter()
        .max_by(|a, b| {
            let score = |s: &SessionAnalysis| -> f64 {
                let sev_w = match s.status {
                    SeverityLevel::Degraded => 100.0,
                    SeverityLevel::Warning => 60.0,
                    SeverityLevel::Mild => 25.0,
                    SeverityLevel::Healthy => 10.0,
                    SeverityLevel::NoData => 0.0,
                };
                let span_bonus = (s.span_days.min(14) as f64) * 3.0;
                let seg_bonus = (s.window_segments.len().min(12) as f64) * 2.0;
                sev_w + s.overall_risk * 8.0 + span_bonus + seg_bonus
            };
            score(a)
                .partial_cmp(&score(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|s| s.id.clone())
}

/// Run the full fast indexed load + summary analysis + default-session deep dive on a background thread.
pub fn load_bundle_blocking(
    explicit_path: Option<PathBuf>,
    banks: Vec<BankSummary>,
    bank_idx: usize,
    scope: TimeScope,
) -> LoadedBundle {
    load_bundle_with_progress(explicit_path, banks, bank_idx, scope, |_| {})
}

/// Same as [`load_bundle_blocking`], emitting human-readable stage progress updates
/// for the animated year-end draw card.
pub fn load_bundle_with_progress(
    explicit_path: Option<PathBuf>,
    banks: Vec<BankSummary>,
    bank_idx: usize,
    scope: TimeScope,
    mut on_progress: impl FnMut(String),
) -> LoadedBundle {
    let t0 = std::time::Instant::now();
    let target_year = current_local_year();
    on_progress(format!("① 正在定位本地 {target_year} 年度会话数据库…"));
    let idx = bank_idx.min(banks.len().saturating_sub(1));
    let (bank_model, bank_name) = banks
        .get(idx)
        .and_then(|b| {
            UnifiedPassiveModel::load(&b.path)
                .ok()
                .map(|m| (m, b.name.clone()))
        })
        .unwrap_or_else(|| (UnifiedPassiveModel::default_empty(), "Empty Bank".to_string()));

    let (all_raw_sessions, source_info) =
        load_source(explicit_path.as_deref(), &LoadOptions::default());
    let raw_sessions = match scope {
        TimeScope::CurrentYear => filter_raw_sessions_by_year(&all_raw_sessions, target_year),
        TimeScope::AllTime => all_raw_sessions.clone(),
    };
    on_progress(format!(
        "② 已读取 {} 个会话，正在提取语言指纹与分段趋势…",
        raw_sessions.len()
    ));
    let analyzed = analyze_dataset(&raw_sessions, source_info.clone(), &bank_model, &bank_name);
    let default_sid = pick_default_session(&analyzed.sessions);

    on_progress(format!("③ 正在揭晓你的 {target_year} 专属年度关键词签卡…"));
    let default_detail = default_sid.as_ref().and_then(|sid| {
        let codex_dir = if source_info.kind == "codex_sqlite" {
            Some(PathBuf::from(&source_info.path))
        } else {
            None
        };
        raw_sessions.iter().find(|r| &r.id == sid).map(|raw_s| {
            analyze_session_detail(
                raw_s,
                &bank_model,
                &analyzed.domain_offsets,
                codex_dir.as_deref(),
            )
        })
    });

    LoadedBundle {
        bank_idx: idx,
        scope,
        bank_model,
        all_raw_sessions,
        raw_sessions,
        source_info,
        dataset: analyzed,
        default_session_id: default_sid,
        default_detail,
        elapsed_ms: t0.elapsed().as_millis(),
    }
}
