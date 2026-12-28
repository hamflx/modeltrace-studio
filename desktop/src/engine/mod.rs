pub mod analyzer;
pub mod bank;
pub mod features;
pub mod loader;

pub use analyzer::{
    AnalysisDataset, DailyRollup, DatasetStats, FeatureAttribution, MessageAnalysis,
    SegmentAnalysis, SegmentMode, SessionAnalysis, SeverityLevel, analyze_session_detail,
};
pub use bank::{
    BankSummary, CanonicalContext, CusumMonitor, DetectionResult, Tier0Telemetry,
    UnifiedPassiveModel, generation_tier, infer_complexity, infer_generation, infer_language,
    is_degradation_target, normalize_client_family, normalize_effort, variant_tier,
};
pub use features::{
    PURE_EN_BG, PURE_EN_FUNC, PURE_ZH_BG, PURE_ZH_FUNC, StreamingTextCounter, extract_text_vector,
    feature_names,
};
pub use loader::{
    DataSourceInfo, LoadOptions, RawMessage, RawSession, current_local_year, discover_banks,
    enrich_session_on_demand, filter_raw_sessions_by_year, load_source,
};
