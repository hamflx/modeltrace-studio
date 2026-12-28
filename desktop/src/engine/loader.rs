//! Read-only data loaders for ModelTrace Studio:
//!   1. Local `~/.codex` SQLite (`state_5.sqlite` + `thread_history_1.sqlite`) with optional
//!      per-thread `.jsonl` / `.jsonl.zst` rollout token-telemetry enrichment.
//!   2. Standalone `passive-modeltrace` JSONL datasets (e.g. `calibration_live.jsonl`).
//!   3. Built-in realistic synthetic fallback dataset for zero-data machines & deterministic tests.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use chrono::{Datelike, Duration, Local, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};

use super::bank::{
    BankSummary, EMBEDDED_CODEX_DOMAIN_BANK_ID, UnifiedPassiveModel, normalize_client_family,
    normalize_effort,
};

#[derive(Clone, Debug)]
pub struct RawMessage {
    pub turn_id: String,
    pub timestamp_ms: i64,
    pub phase: String,
    pub text: String,
    pub reasoning_steps: usize,
    pub output_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub duration_ms: Option<f64>,
    pub first_token_ms: Option<f64>,
    pub tool_calls: usize,
    pub tool_bugs: usize,
    pub effort: Option<String>,
    /// Per-turn expected model extracted from rollout `turn_context` when a long thread
    /// manually switched models mid-session (`None` means use `RawSession.expected_model`).
    pub model: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RawSession {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub expected_model: String,
    pub effort: String,
    pub client_family: String,
    pub rollout_path: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub messages: Vec<RawMessage>,
}

#[derive(Clone, Debug)]
pub struct DataSourceInfo {
    pub label: String,
    pub kind: String,
    pub path: String,
    pub loaded_sessions: usize,
    pub loaded_messages: usize,
    pub warning: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LoadOptions {
    /// Maximum number of recent days to pull from Codex SQLite (default 180).
    pub max_days: i64,
    /// Maximum number of sessions to analyze in memory (default 220, most recent first).
    pub max_sessions: usize,
    /// Enrich top N sessions with exact token telemetry from rollout `.jsonl`/`.jsonl.zst`.
    pub enrich_rollout_limit: usize,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self {
            max_days: 366,
            max_sessions: 360,
            enrich_rollout_limit: 0,
        }
    }
}

/// Return the current local calendar year (e.g. `2026`).
pub fn current_local_year() -> i32 {
    Local::now().year()
}

/// Filter `RawSession`s down to messages generated strictly within local calendar `year`,
/// keeping every session that has at least one message in that year.
pub fn filter_raw_sessions_by_year(raw: &[RawSession], year: i32) -> Vec<RawSession> {
    let start_ms = Local
        .with_ymd_and_hms(year, 1, 1, 0, 0, 0)
        .earliest()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0);
    let end_ms = Local
        .with_ymd_and_hms(year + 1, 1, 1, 0, 0, 0)
        .earliest()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(i64::MAX);

    let mut out = Vec::with_capacity(raw.len());
    for s in raw {
        let msgs: Vec<RawMessage> = s
            .messages
            .iter()
            .filter(|m| m.timestamp_ms >= start_ms && m.timestamp_ms < end_ms)
            .cloned()
            .collect();
        if msgs.is_empty() {
            continue;
        }
        let first_ts = msgs.first().map(|m| m.timestamp_ms).unwrap_or(s.created_at_ms);
        let last_ts = msgs.last().map(|m| m.timestamp_ms).unwrap_or(s.updated_at_ms);
        let mut cloned = s.clone();
        cloned.created_at_ms = first_ts;
        cloned.updated_at_ms = last_ts;
        cloned.messages = msgs;
        out.push(cloned);
    }
    out
}

/// Locate the user's `~/.codex` directory without hardcoding any personal username.
pub fn default_codex_dir() -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var("CODEX_HOME") {
        let p = PathBuf::from(env_dir);
        if p.exists() {
            return Some(p);
        }
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()?;
    let p = PathBuf::from(home).join(".codex");
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

/// Discover available fingerprint banks relative to cwd or executable path,
/// and ALWAYS fall back to the compiled-in embedded banks so a standalone
/// `modeltrace-studio.exe` copied to any PC works immediately with zero external files!
pub fn discover_banks() -> Vec<BankSummary> {
    let mut candidates: Vec<(String, String)> = Vec::new();
    let mut roots: Vec<PathBuf> = Vec::new();

    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.clone());
        if let Some(p) = cwd.parent() {
            roots.push(p.to_path_buf());
        }
        if let Some(p) = cwd.parent().and_then(|p| p.parent()) {
            roots.push(p.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().take(5) {
            roots.push(ancestor.to_path_buf());
        }
    }
    // Compile-time manifest dir fallback ONLY for dev/test runs (never leak dev paths into release!)
    #[cfg(any(test, debug_assertions))]
    {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        roots.push(manifest_dir.clone());
        if let Some(p) = manifest_dir.parent() {
            roots.push(p.to_path_buf());
        }
    }

    let known = [(
        "Codex Domain Bank (8M ZH + 11M EN)",
        "banks/codex_domain_bank_v1.json",
        EMBEDDED_CODEX_DOMAIN_BANK_ID,
    )];

    let zh_expected = super::features::PURE_ZH_FUNC.len() + super::features::PURE_ZH_BG.len();
    let en_expected = super::features::PURE_EN_FUNC.len() + super::features::PURE_EN_BG.len();

    let is_valid_bank = |bank: &UnifiedPassiveModel| -> bool {
        let zh_ok = bank
            .tier1
            .get("zh")
            .map(|t| t.mean.len() == zh_expected)
            .unwrap_or(true);
        let en_ok = bank
            .tier1
            .get("en")
            .map(|t| t.mean.len() == en_expected)
            .unwrap_or(true);
        zh_ok && en_ok && !bank.tier1.is_empty()
    };

    let mut seen_canon = Vec::new();
    for (label, rel, builtin_id) in known {
        let mut found_on_disk = false;
        for root in &roots {
            let p = root.join(rel);
            if p.exists() {
                let canon = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
                if seen_canon.contains(&canon) {
                    found_on_disk = true;
                    break;
                }
                if let Ok(bank) = UnifiedPassiveModel::load(&canon) {
                    if !is_valid_bank(&bank) {
                        continue;
                    }
                    candidates.push((label.to_string(), canon.to_string_lossy().to_string()));
                    seen_canon.push(canon);
                    found_on_disk = true;
                    break;
                }
            }
        }
        // Standalone portable fallback: load directly from compiled-in embedded bank!
        if !found_on_disk {
            if let Ok(bank) = UnifiedPassiveModel::load(builtin_id) {
                if is_valid_bank(&bank) {
                    candidates.push((label.to_string(), builtin_id.to_string()));
                }
            }
        }
    }

    candidates
        .into_iter()
        .filter_map(|(name, path)| {
            let bank = UnifiedPassiveModel::load(&path).ok()?;
            let mut langs: Vec<String> = bank.tier1.keys().cloned().collect();
            langs.sort();
            Some(BankSummary {
                name,
                path,
                n_models: bank.models().len(),
                n_tier0_cells: bank.tier0.cells.len(),
                langs,
            })
        })
        .collect()
}

fn clean_windows_path(p: &str) -> PathBuf {
    let trimmed = p.strip_prefix(r"\\?\").unwrap_or(p);
    PathBuf::from(trimmed)
}

fn short_cwd_label(cwd: &str) -> String {
    let cleaned = cwd.strip_prefix(r"\\?\").unwrap_or(cwd);
    Path::new(cleaned)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| cleaned.to_string())
}

fn strip_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(lb) = rest.find('[') {
        out.push_str(&rest[..lb]);
        let after_lb = &rest[lb + 1..];
        if let Some(rb) = after_lb.find("](") {
            let label = &after_lb[..rb];
            let after_mid = &after_lb[rb + 2..];
            if let Some(rp) = after_mid.find(')') {
                let url = &after_mid[..rp];
                if !label.is_empty()
                    && (url.starts_with("codex://")
                        || url.starts_with("http://")
                        || url.starts_with("https://")
                        || url.contains(":\\")
                        || url.starts_with('/'))
                {
                    out.push_str(label);
                    rest = &after_mid[rp + 1..];
                    continue;
                }
            }
        }
        out.push('[');
        rest = after_lb;
    }
    out.push_str(rest);
    out
}

fn normalize_single_line(raw: &str, max_chars: usize) -> String {
    let cleaned = raw
        .replace('\t', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.chars().count() > max_chars {
        let truncated: String = cleaned.chars().take(max_chars).collect();
        format!("{truncated}…")
    } else {
        cleaned
    }
}

fn extract_meaningful_prompt_line(raw: &str) -> String {
    let is_boilerplate = |l: &str| {
        let low = l.to_ascii_lowercase();
        l.is_empty()
            || l.starts_with("The commentary channel")
            || low == "# selected text:"
            || low == "# files mentioned by the user:"
            || low == "## referenced chats with codex:"
            || low == "# response annotations:"
            || low == "# my request for codex:"
            || low.starts_with("## codex-clipboard-")
    };
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !is_boilerplate(l))
        .or_else(|| raw.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or("");
    let unlinked = strip_markdown_links(line);
    normalize_single_line(&unlinked, 72)
}

fn load_session_index_titles(codex_dir: &Path) -> HashMap<String, String> {
    #[derive(serde::Deserialize)]
    struct IndexRow {
        #[serde(default)]
        id: String,
        #[serde(default)]
        thread_name: String,
    }
    let mut map = HashMap::new();
    let path = codex_dir.join("session_index.jsonl");
    let Ok(file) = File::open(path) else {
        return map;
    };
    let reader = BufReader::new(file);
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(row) = serde_json::from_str::<IndexRow>(trimmed) {
            let name = row.thread_name.trim();
            if !row.id.is_empty() && !name.is_empty() {
                map.insert(row.id, name.to_string());
            }
        }
    }
    map
}

fn extract_parent_thread_id(source: &str) -> Option<&str> {
    if !source.contains("parent_thread_id") {
        return None;
    }
    extract_json_str_field(source, "\"parent_thread_id\":\"")
        .filter(|s| !s.is_empty())
}

fn resolve_codex_title(
    id: &str,
    explicit_name: &str,
    index_name: Option<&str>,
    raw_title: &str,
    raw_preview: &str,
    agent_nickname: &str,
    source: &str,
    cwd: &str,
    parent_titles: &HashMap<String, String>,
) -> String {
    // 1. Official Codex Desktop / CLI session name (`threads.name`)
    let norm_name = normalize_single_line(explicit_name, 72);
    if !norm_name.is_empty() {
        return norm_name;
    }
    // 2. Append-only `session_index.jsonl` latest `thread_name`
    if let Some(idx_name) = index_name {
        let norm_idx = normalize_single_line(idx_name, 72);
        if !norm_idx.is_empty() {
            return norm_idx;
        }
    }
    // 3. Subagent threads (`agent_nickname` + parent thread title)
    let nick = agent_nickname.trim();
    if let Some(parent_id) = extract_parent_thread_id(source) {
        if let Some(parent_title) = parent_titles.get(parent_id) {
            if !parent_title.is_empty() {
                let composed = if !nick.is_empty() {
                    format!("[子代理 {nick}] {parent_title}")
                } else {
                    format!("[子代理] {parent_title}")
                };
                return normalize_single_line(&composed, 72);
            }
        }
    }
    // 4. First meaningful line from `threads.title` or `threads.preview`
    let from_title = extract_meaningful_prompt_line(raw_title);
    if from_title.chars().count() >= 2 {
        return from_title;
    }
    let from_preview = extract_meaningful_prompt_line(raw_preview);
    if from_preview.chars().count() >= 2 {
        return from_preview;
    }
    // 5. Fallback with subagent nickname if available, else `repo · short_id`
    let repo = short_cwd_label(cwd);
    let sid: String = id.chars().take(13).collect();
    if !nick.is_empty() {
        if repo.is_empty() {
            format!("[子代理 {nick}] {sid}")
        } else {
            format!("[子代理 {nick}] {repo} · {sid}")
        }
    } else if repo.is_empty() {
        sid
    } else {
        format!("{repo} · {sid}")
    }
}

#[derive(Default, Clone, Copy)]
struct TurnTelemetryRollout {
    output_tokens: u64,
    reasoning_tokens: u64,
    has_tokens: bool,
    steps: usize,
    zero_reasoning_steps: usize,
}

/// Resolve a rollout path, automatically falling back to `<path>.zst` when Codex
/// compressed an older rollout in place without updating `state_5.sqlite`.
fn resolve_rollout_path(rp: &str) -> Option<PathBuf> {
    let p = PathBuf::from(rp);
    if p.exists() {
        return Some(p);
    }
    let zst = PathBuf::from(format!("{rp}.zst"));
    if zst.exists() {
        return Some(zst);
    }
    None
}

fn open_rollout_reader(path: &Path) -> Option<Box<dyn BufRead>> {
    let file = File::open(path).ok()?;
    let is_zst = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("zst"))
        .unwrap_or(false);
    if is_zst {
        let dec = zstd::Decoder::new(file).ok()?;
        Some(Box::new(BufReader::with_capacity(256 * 1024, dec)))
    } else {
        Some(Box::new(BufReader::with_capacity(256 * 1024, file)))
    }
}

#[inline]
fn bytes_contains(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let first = needle[0];
    let last_start = haystack.len() - needle.len();
    let mut i = 0;
    while i <= last_start {
        if let Some(rel) = haystack[i..=last_start].iter().position(|&b| b == first) {
            let pos = i + rel;
            if &haystack[pos..pos + needle.len()] == needle {
                return true;
            }
            i = pos + 1;
        } else {
            break;
        }
    }
    false
}

/// High-speed byte-level single-pass rollout recovery for threads whose `thread_history_1.sqlite`
/// projection lagged behind `state_5.sqlite` (e.g. after `edit_user_message` rollout rotation
/// `rollout-...-<thread_id>_<branch_id>.jsonl`, where SQLite stops projecting new turns).
///
/// Skips 98%+ of bytes (tool outputs, base64 images, encrypted reasoning) without UTF-8 or JSON
/// parsing, streaming a 700 MB file in ~0.4–0.8s. Extracts assistant messages strictly after
/// `after_ts_ms`, along with exact per-turn `model`, `effort`, and token counts.
fn parse_rollout_assistant_messages_after(
    path: &Path,
    after_ts_ms: i64,
    fallback_model: &str,
) -> Vec<RawMessage> {
    let Some(mut reader) = open_rollout_reader(path) else {
        return Vec::new();
    };
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut cur_turn = String::new();
    let mut cur_model = fallback_model.to_string();
    let mut cur_effort: Option<String> = None;
    let mut tok_by_turn: HashMap<String, TurnTelemetryRollout> = HashMap::new();
    let mut msgs: Vec<RawMessage> = Vec::new();

    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }

        if bytes_contains(&buf, b"\"type\":\"turn_context\"") {
            if let Ok(line) = std::str::from_utf8(&buf) {
                if let Some(tid) = extract_json_str_field(line, "\"turn_id\":\"") {
                    if !tid.is_empty() {
                        cur_turn = tid.to_string();
                    }
                }
                if let Some(m) = extract_json_str_field(line, "\"model\":\"") {
                    if !m.is_empty() {
                        cur_model = m.to_string();
                    }
                }
                if let Some(eff) = extract_json_str_field(line, "\"effort\":\"")
                    .or_else(|| extract_json_str_field(line, "\"reasoning_effort\":\""))
                {
                    if !eff.is_empty() {
                        cur_effort = Some(normalize_effort(Some(eff)));
                    }
                }
            }
        } else if bytes_contains(&buf, b"\"type\":\"token_count\"") {
            if !cur_turn.is_empty() {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&buf) {
                    if let Some(last) = val
                        .get("payload")
                        .and_then(|p| p.get("info"))
                        .and_then(|i| i.get("last_token_usage"))
                    {
                        let ot = last
                            .get("output_tokens")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        let rt = last
                            .get("reasoning_output_tokens")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        if ot > 0 {
                            let entry = tok_by_turn.entry(cur_turn.clone()).or_default();
                            entry.output_tokens += ot;
                            entry.reasoning_tokens += rt;
                            entry.has_tokens = true;
                            entry.steps += 1;
                            if rt == 0 {
                                entry.zero_reasoning_steps += 1;
                            }
                        }
                    }
                }
            }
        } else if bytes_contains(&buf, b"\"type\":\"response_item\"")
            && bytes_contains(&buf, b"\"role\":\"assistant\"")
        {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&buf) {
                let ts_ms = val
                    .get("timestamp")
                    .and_then(|v| v.as_str())
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|dt| dt.timestamp_millis())
                    .unwrap_or(0);
                if ts_ms <= after_ts_ms + 1_000 {
                    continue;
                }
                let Some(payload) = val.get("payload") else {
                    continue;
                };
                if payload.get("role").and_then(|v| v.as_str()) != Some("assistant") {
                    continue;
                }
                let mut parts = Vec::new();
                if let Some(arr) = payload.get("content").and_then(|v| v.as_array()) {
                    for c in arr {
                        if let Some(t) = c.get("text").and_then(|v| v.as_str()) {
                            let tr = t.trim();
                            if !tr.is_empty() {
                                parts.push(tr);
                            }
                        }
                    }
                }
                if parts.is_empty() {
                    continue;
                }
                let text = parts.join("\n");
                let phase = payload
                    .get("phase")
                    .and_then(|v| v.as_str())
                    .unwrap_or("reply")
                    .to_string();
                let turn_id = if cur_turn.is_empty() {
                    format!("rollout-{ts_ms}")
                } else {
                    cur_turn.clone()
                };
                msgs.push(RawMessage {
                    turn_id,
                    timestamp_ms: ts_ms,
                    phase,
                    text,
                    reasoning_steps: 0,
                    output_tokens: None,
                    reasoning_tokens: None,
                    duration_ms: None,
                    first_token_ms: None,
                    tool_calls: 0,
                    tool_bugs: 0,
                    effort: cur_effort.clone(),
                    model: if cur_model.is_empty() {
                        None
                    } else {
                        Some(cur_model.clone())
                    },
                });
            }
        }
    }

    // Attach accumulated per-turn token counts to the first message of each recovered turn
    let mut attached: HashMap<String, bool> = HashMap::new();
    for msg in &mut msgs {
        if !attached.contains_key(&msg.turn_id) {
            if let Some(t) = tok_by_turn.get(&msg.turn_id) {
                if t.has_tokens {
                    msg.output_tokens = Some(t.output_tokens);
                    msg.reasoning_tokens = Some(t.reasoning_tokens);
                    msg.reasoning_steps = t.steps;
                    attached.insert(msg.turn_id.clone(), true);
                }
            }
        }
    }
    msgs
}

fn extract_json_str_field<'a>(line: &'a str, needle: &str) -> Option<&'a str> {
    let start = line.find(needle)? + needle.len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Extract the `thread_id` UUID from a Codex rollout filename:
///   `rollout-2026-11-30T18-55-03-<thread_id>.jsonl[.zst]`
///   `rollout-2026-12-15T17-56-17-<thread_id>_<branch_id>.jsonl[.zst]`
fn rollout_filename_thread_id(path: &Path) -> Option<&str> {
    let fname = path.file_name()?.to_str()?;
    let rest = fname.strip_prefix("rollout-")?;
    // Skip `YYYY-MM-DDTHH-MM-SS-` (20 bytes)
    if rest.len() <= 20 || !rest.is_char_boundary(20) {
        return None;
    }
    let after_ts = &rest[20..];
    let end = after_ts.find(['_', '.'])?;
    let tid = &after_ts[..end];
    if tid.len() >= 16 { Some(tid) } else { None }
}

fn walk_rollouts_into(
    dir: &Path,
    wanted: &HashSet<&str>,
    out: &mut HashMap<String, Vec<PathBuf>>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                walk_rollouts_into(&p, wanted, out);
            } else if ft.is_file() {
                if let Some(tid) = rollout_filename_thread_id(&p) {
                    if wanted.contains(tid) {
                        out.entry(tid.to_string()).or_default().push(p);
                    }
                }
            }
        }
    }
}

/// Find ALL chronological rollout files (including pre-rotation `.jsonl.zst` files)
/// for a set of thread IDs in a single fast (~2 ms) directory walk of `sessions/`
/// and `archived_sessions/`.
fn collect_thread_rollouts(
    codex_dir: &Path,
    wanted_ids: &HashSet<&str>,
) -> HashMap<String, Vec<PathBuf>> {
    let mut map: HashMap<String, Vec<PathBuf>> = HashMap::new();
    if wanted_ids.is_empty() {
        return map;
    }
    for sub in ["sessions", "archived_sessions"] {
        let d = codex_dir.join(sub);
        if d.is_dir() {
            walk_rollouts_into(&d, wanted_ids, &mut map);
        }
    }
    for paths in map.values_mut() {
        paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
        paths.dedup();
    }
    map
}

/// Fast `<1ms` head-peek of a rollout `.jsonl`/`.jsonl.zst` to read the very first
/// `turn_context.payload.model` without decompressing the rest of the file.
fn peek_first_rollout_model(path: &Path) -> Option<String> {
    let mut reader = open_rollout_reader(path)?;
    let mut buf: Vec<u8> = Vec::with_capacity(32 * 1024);
    let mut seen_bytes = 0usize;
    while seen_bytes <= 2 * 1024 * 1024 {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf).ok()?;
        if n == 0 {
            break;
        }
        seen_bytes += n;
        if bytes_contains(&buf, b"\"type\":\"turn_context\"") {
            if let Ok(line) = std::str::from_utf8(&buf) {
                if let Some(m) = extract_json_str_field(line, "\"model\":\"") {
                    if !m.is_empty() {
                        return Some(m.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Fast byte-level scan of one or more chronological rollout files for ONLY `turn_context`
/// lines, returning merged `(turn_id -> model, ordered (ts_ms, model) timeline)`.
fn parse_rollout_models_multi(paths: &[PathBuf]) -> (HashMap<String, String>, Vec<(i64, String)>) {
    let mut by_turn: HashMap<String, String> = HashMap::new();
    let mut raw_timeline: Vec<(i64, String)> = Vec::new();
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    for path in paths {
        let Some(mut reader) = open_rollout_reader(path) else {
            continue;
        };
        loop {
            buf.clear();
            let Ok(n) = reader.read_until(b'\n', &mut buf) else {
                break;
            };
            if n == 0 {
                break;
            }
            if !bytes_contains(&buf, b"\"type\":\"turn_context\"") {
                continue;
            }
            if let Ok(line) = std::str::from_utf8(&buf) {
                if let Some(m) = extract_json_str_field(line, "\"model\":\"") {
                    if !m.is_empty() {
                        let m_str = m.to_string();
                        if let Some(tid) = extract_json_str_field(line, "\"turn_id\":\"") {
                            if !tid.is_empty() {
                                by_turn.insert(tid.to_string(), m_str.clone());
                            }
                        }
                        if let Some(ts_str) = extract_json_str_field(line, "\"timestamp\":\"") {
                            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts_str) {
                                raw_timeline.push((dt.timestamp_millis(), m_str));
                            }
                        }
                    }
                }
            }
        }
    }
    raw_timeline.sort_by_key(|(ts, _)| *ts);
    let mut timeline: Vec<(i64, String)> = Vec::new();
    for (ts, m) in raw_timeline {
        if timeline.last().map(|(_, pm)| pm != &m).unwrap_or(true) {
            timeline.push((ts, m));
        }
    }
    (by_turn, timeline)
}

fn apply_turn_models(
    messages: &mut [RawMessage],
    by_turn: &HashMap<String, String>,
    timeline: &[(i64, String)],
) {
    if by_turn.is_empty() && timeline.is_empty() {
        return;
    }
    let mut last_model: Option<String> = timeline.first().map(|(_, m)| m.clone());
    for msg in messages.iter_mut() {
        if let Some(m) = by_turn.get(&msg.turn_id) {
            msg.model = Some(m.clone());
            last_model = Some(m.clone());
        } else if !timeline.is_empty() {
            // Find the most recent turn_context switch at or before this message's timestamp
            let mut matched: Option<&str> = None;
            for (ts, m) in timeline {
                if *ts <= msg.timestamp_ms + 60_000 {
                    matched = Some(m.as_str());
                } else {
                    break;
                }
            }
            if let Some(m) = matched {
                msg.model = Some(m.to_string());
                last_model = Some(m.to_string());
            } else if let Some(ref lm) = last_model {
                msg.model = Some(lm.clone());
            }
        } else if let Some(ref lm) = last_model {
            msg.model = Some(lm.clone());
        }
    }
}

/// Stream a Codex rollout `.jsonl` or `.jsonl.zst` file to extract exact per-turn token counts,
/// reasoning effort, and per-turn model. Fails gracefully if the file is missing or malformed.
fn parse_rollout_telemetry(
    path: &Path,
) -> (
    HashMap<String, TurnTelemetryRollout>,
    HashMap<String, String>,
    HashMap<String, String>,
    Vec<(i64, String)>,
) {
    let mut by_turn: HashMap<String, TurnTelemetryRollout> = HashMap::new();
    let mut effort_by_turn: HashMap<String, String> = HashMap::new();
    let mut model_by_turn: HashMap<String, String> = HashMap::new();
    let mut model_timeline: Vec<(i64, String)> = Vec::new();

    let Some(mut reader) = open_rollout_reader(path) else {
        return (by_turn, effort_by_turn, model_by_turn, model_timeline);
    };

    let mut current_turn = String::new();
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        if !bytes_contains(&buf, b"\"turn_context\"") && !bytes_contains(&buf, b"\"token_count\"") {
            continue;
        }
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(&buf) else {
            continue;
        };
        let ty = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if ty == "turn_context" {
            if let Some(payload) = val.get("payload") {
                if let Some(tid) = payload.get("turn_id").and_then(|v| v.as_str()) {
                    current_turn = tid.to_string();
                }
                if let Some(m) = payload.get("model").and_then(|v| v.as_str()) {
                    if !m.is_empty() {
                        if !current_turn.is_empty() {
                            model_by_turn.insert(current_turn.clone(), m.to_string());
                        }
                        if let Some(ts_str) = val.get("timestamp").and_then(|v| v.as_str()) {
                            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts_str) {
                                if model_timeline.last().map(|(_, pm)| pm != m).unwrap_or(true) {
                                    model_timeline.push((dt.timestamp_millis(), m.to_string()));
                                }
                            }
                        }
                    }
                }
                if let Some(eff) = payload
                    .get("effort")
                    .or_else(|| payload.get("reasoning_effort"))
                    .and_then(|v| v.as_str())
                {
                    if !current_turn.is_empty() {
                        effort_by_turn.insert(current_turn.clone(), normalize_effort(Some(eff)));
                    }
                }
            }
        } else if ty == "event_msg" {
            let Some(payload) = val.get("payload") else {
                continue;
            };
            if payload.get("type").and_then(|v| v.as_str()) != Some("token_count") {
                continue;
            }
            if current_turn.is_empty() {
                continue;
            }
            let Some(last) = payload
                .get("info")
                .and_then(|i| i.get("last_token_usage"))
            else {
                continue;
            };
            let ot = last
                .get("output_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let rt = last
                .get("reasoning_output_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if ot > 0 {
                let entry = by_turn.entry(current_turn.clone()).or_default();
                entry.output_tokens += ot;
                entry.reasoning_tokens += rt;
                entry.has_tokens = true;
                entry.steps += 1;
                if rt == 0 {
                    entry.zero_reasoning_steps += 1;
                }
            }
        }
    }

    (by_turn, effort_by_turn, model_by_turn, model_timeline)
}

/// Load real sessions read-only from `~/.codex/state_5.sqlite` + `thread_history_1.sqlite`
/// using a single indexed range pass on `idx_thread_items_page(thread_id, rollout_ordinal)`.
///
/// Avoids full table scans on `thread_items` and avoids scanning multi-GB `commandExecution`
/// output blobs at startup (~1.5s for 260 sessions / 36,000+ messages). Per-session rollout
/// token counts and command error details are enriched lazily via [`enrich_session_on_demand`].
pub fn load_codex_dir(codex_dir: &Path, opts: &LoadOptions) -> Result<(Vec<RawSession>, DataSourceInfo), String> {
    let state_path = codex_dir.join("state_5.sqlite");
    let hist_path = codex_dir.join("thread_history_1.sqlite");
    if !state_path.exists() || !hist_path.exists() {
        return Err(format!(
            "Codex databases not found in {} (expected state_5.sqlite & thread_history_1.sqlite)",
            codex_dir.display()
        ));
    }

    let ro_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let st_con = Connection::open_with_flags(&state_path, ro_flags)
        .map_err(|e| format!("failed to open state_5.sqlite read-only: {e}"))?;
    let th_con = Connection::open_with_flags(&hist_path, ro_flags)
        .map_err(|e| format!("failed to open thread_history_1.sqlite read-only: {e}"))?;
    let _ = th_con.execute_batch("PRAGMA cache_size = -32768; PRAGMA temp_store = MEMORY;");

    // 1. Fetch top N recent threads from tiny `state_5.sqlite` (~2 ms!)
    // Inspect available `threads` columns for backward compatibility with older Codex DBs.
    let mut thread_cols: HashSet<String> = HashSet::new();
    if let Ok(mut cstmt) = st_con.prepare("PRAGMA table_info(threads)") {
        if let Ok(rows) = cstmt.query_map([], |row| row.get::<_, String>(1)) {
            for col in rows.flatten() {
                thread_cols.insert(col);
            }
        }
    }
    let name_col = if thread_cols.contains("name") {
        "COALESCE(name, '')"
    } else {
        "''"
    };
    let preview_col = if thread_cols.contains("preview") {
        "COALESCE(preview, '')"
    } else {
        "''"
    };
    let nick_col = if thread_cols.contains("agent_nickname") {
        "COALESCE(agent_nickname, '')"
    } else {
        "''"
    };

    // Load `session_index.jsonl` (~140 KB, <1ms) + parent thread titles map for subagents.
    let session_index_titles = load_session_index_titles(codex_dir);
    let mut parent_titles: HashMap<String, String> = session_index_titles.clone();
    {
        let parent_sql = format!(
            "SELECT id, {name_col}, COALESCE(title, '') FROM threads"
        );
        if let Ok(mut pstmt) = st_con.prepare(&parent_sql) {
            if let Ok(rows) = pstmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            }) {
                for (tid, tname, ttitle) in rows.flatten() {
                    let norm_name = normalize_single_line(&tname, 72);
                    if !norm_name.is_empty() {
                        parent_titles.insert(tid, norm_name);
                    } else if !parent_titles.contains_key(&tid) {
                        let fallback = extract_meaningful_prompt_line(&ttitle);
                        if fallback.chars().count() >= 2 {
                            parent_titles.insert(tid, fallback);
                        }
                    }
                }
            }
        }
    }

    struct ThreadMeta {
        id: String,
        name: String,
        title: String,
        preview: String,
        agent_nickname: String,
        cwd: String,
        model: String,
        effort: String,
        source: String,
        rollout_path: String,
        created_at_ms: i64,
        updated_at_ms: i64,
    }
    let fetch_limit = if opts.max_sessions > 0 {
        (opts.max_sessions as i64).min(800)
    } else {
        400
    };
    let mut meta_order: Vec<ThreadMeta> = Vec::with_capacity(fetch_limit as usize);
    {
        let query_sql = format!(
            "SELECT id, {name_col}, COALESCE(title, ''), {preview_col}, {nick_col}, cwd,
                    COALESCE(model, ''), COALESCE(reasoning_effort, ''),
                    COALESCE(source, 'agent_codex'), COALESCE(rollout_path, ''),
                    COALESCE(created_at_ms, created_at * 1000),
                    COALESCE(updated_at_ms, updated_at * 1000)
             FROM threads
             ORDER BY COALESCE(updated_at_ms, updated_at * 1000) DESC
             LIMIT ?1"
        );
        let mut stmt = st_con
            .prepare(&query_sql)
            .map_err(|e| format!("state_5 query failed: {e}"))?;
        let rows = stmt
            .query_map([fetch_limit], |row| {
                Ok(ThreadMeta {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    title: row.get(2)?,
                    preview: row.get(3)?,
                    agent_nickname: row.get(4)?,
                    cwd: row.get(5)?,
                    model: row.get(6)?,
                    effort: row.get(7)?,
                    source: row.get(8)?,
                    rollout_path: row.get(9)?,
                    created_at_ms: row.get(10)?,
                    updated_at_ms: row.get(11)?,
                })
            })
            .map_err(|e| format!("state_5 map failed: {e}"))?;
        for r in rows.flatten() {
            meta_order.push(r);
        }
    }

    if meta_order.is_empty() {
        return Ok((
            Vec::new(),
            DataSourceInfo {
                label: "Local Codex (0 sessions)".to_string(),
                kind: "codex_sqlite".to_string(),
                path: codex_dir.to_string_lossy().to_string(),
                loaded_sessions: 0,
                loaded_messages: 0,
                warning: None,
            },
        ));
    }

    // 2. Single indexed pass fetching ONLY `agentMessage` rows via `idx_thread_items_page`!
    // Skips 500k+ reasoning/tool rows at startup (loaded lazily on demand in ~40ms per clicked session).
    #[derive(serde::Deserialize)]
    struct AgentMsgJson {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        phase: Option<String>,
    }

    let mut msgs_by_thread: HashMap<String, Vec<RawMessage>> = HashMap::with_capacity(meta_order.len());
    {
        let placeholders = (1..=meta_order.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT thread_id, turn_id, created_at_ms, item_json
             FROM thread_items
             WHERE thread_id IN ({placeholders}) AND item_type = 'agentMessage'
             ORDER BY thread_id ASC, rollout_ordinal ASC"
        );
        let mut stmt = th_con
            .prepare(&sql)
            .map_err(|e| format!("indexed agentMessage query failed: {e}"))?;
        let params: Vec<&dyn rusqlite::ToSql> = meta_order
            .iter()
            .map(|m| &m.id as &dyn rusqlite::ToSql)
            .collect();
        let rows = stmt
            .query_map(params.as_slice(), |row| {
                let tid: String = row.get(0)?;
                let turn_id: String = row.get(1)?;
                let ts_ms: i64 = row.get(2)?;
                let raw_json: String = row.get(3)?;
                Ok((tid, turn_id, ts_ms, raw_json))
            })
            .map_err(|e| format!("indexed agentMessage map failed: {e}"))?;

        for row in rows.flatten() {
            let (tid, turn_id, ts_ms, raw_json) = row;
            let Ok(parsed) = serde_json::from_str::<AgentMsgJson>(&raw_json) else {
                continue;
            };
            let Some(raw_text) = parsed.text else {
                continue;
            };
            let trimmed = raw_text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let text = if trimmed.len() == raw_text.len() {
                raw_text
            } else {
                trimmed.to_string()
            };
            let phase = parsed.phase.unwrap_or_else(|| "reply".to_string());
            msgs_by_thread.entry(tid).or_default().push(RawMessage {
                turn_id,
                timestamp_ms: ts_ms,
                phase,
                text,
                reasoning_steps: 0,
                output_tokens: None,
                reasoning_tokens: None,
                duration_ms: None,
                first_token_ms: None,
                tool_calls: 0,
                tool_bugs: 0,
                effort: None,
                model: None,
            });
        }
    }

    // 3. Assemble RawSessions preserving most-recent-first order.
    // Also detect threads whose `thread_history_1.sqlite` projection lagged behind
    // `state_5.sqlite` (e.g. after `edit_user_message` rollout rotation `..._<branch_id>.jsonl`),
    // and recover their missing assistant messages directly from the rollout file in parallel!
    let mut sessions: Vec<RawSession> = Vec::with_capacity(meta_order.len());
    let mut stale_jobs: Vec<(usize, PathBuf, i64, String)> = Vec::new();

    for m in meta_order {
        let messages = msgs_by_thread.remove(&m.id).unwrap_or_default();
        let db_last_ts = messages.last().map(|x| x.timestamp_ms).unwrap_or(0);
        let rp = if m.rollout_path.trim().is_empty() {
            None
        } else {
            Some(clean_windows_path(&m.rollout_path).to_string_lossy().to_string())
        };
        let needs_rollout_recovery = rp.as_deref().and_then(resolve_rollout_path).filter(|resolved| {
            if messages.is_empty() || m.updated_at_ms > db_last_ts + 5 * 60_000 {
                return true;
            }
            // For active uncompressed `.jsonl` rollouts (e.g. rotated via `edit_user_message`),
            // also check file mtime in case `state_5.sqlite` hasn't flushed `updated_at_ms` yet.
            let is_zst = resolved
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("zst"))
                .unwrap_or(false);
            if !is_zst {
                let mtime_ms = std::fs::metadata(resolved)
                    .ok()
                    .and_then(|md| md.modified().ok())
                    .and_then(|st| st.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                return mtime_ms > db_last_ts + 5 * 60_000;
            }
            false
        });
        if messages.is_empty() && needs_rollout_recovery.is_none() {
            continue;
        }
        let first_ts = messages
            .first()
            .map(|x| x.timestamp_ms)
            .unwrap_or(m.created_at_ms);
        let last_ts = db_last_ts.max(m.updated_at_ms);
        let model_name = if m.model.trim().is_empty() {
            "unknown".to_string()
        } else {
            m.model.clone()
        };
        let s_idx = sessions.len();
        if let Some(resolved) = needs_rollout_recovery {
            stale_jobs.push((s_idx, resolved, db_last_ts, model_name.clone()));
        }
        let resolved_title = resolve_codex_title(
            &m.id,
            &m.name,
            session_index_titles.get(&m.id).map(String::as_str),
            &m.title,
            &m.preview,
            &m.agent_nickname,
            &m.source,
            &m.cwd,
            &parent_titles,
        );
        sessions.push(RawSession {
            id: m.id.clone(),
            title: resolved_title,
            cwd: short_cwd_label(&m.cwd),
            expected_model: model_name,
            effort: normalize_effort(Some(&m.effort)),
            client_family: normalize_client_family(Some(&m.source)),
            rollout_path: rp,
            created_at_ms: m.created_at_ms.min(first_ts),
            updated_at_ms: m.updated_at_ms.max(last_ts),
            messages,
        });
    }

    if !stale_jobs.is_empty() {
        let recovered: Vec<(usize, Vec<RawMessage>)> = std::thread::scope(|scope| {
            let n_workers = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
                .min(stale_jobs.len());
            let chunk_sz = (stale_jobs.len() + n_workers - 1) / n_workers.max(1);
            let mut handles = Vec::new();
            for chunk in stale_jobs.chunks(chunk_sz.max(1)) {
                handles.push(scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|(idx, path, after_ts, model_name)| {
                            (
                                *idx,
                                parse_rollout_assistant_messages_after(path, *after_ts, model_name),
                            )
                        })
                        .collect::<Vec<_>>()
                }));
            }
            let mut out = Vec::new();
            for h in handles {
                if let Ok(part) = h.join() {
                    out.extend(part);
                }
            }
            out
        });

        for (idx, mut extra) in recovered {
            if !extra.is_empty() {
                extra.sort_by_key(|m| m.timestamp_ms);
                if let Some(last) = extra.last() {
                    sessions[idx].updated_at_ms = sessions[idx].updated_at_ms.max(last.timestamp_ms);
                }
                if sessions[idx].messages.is_empty() {
                    if let Some(first) = extra.first() {
                        sessions[idx].created_at_ms =
                            sessions[idx].created_at_ms.min(first.timestamp_ms);
                    }
                }
                sessions[idx].messages.extend(extra);
            }
        }
        sessions.retain(|s| !s.messages.is_empty());
    }

    // 3b. Fast parallel head-peek across multi-day threads to detect manual mid-thread
    // model switches (`state_5.sqlite` only stores the FINAL model & latest rotated rollout!).
    // Collect ALL chronological rollout segments (including pre-rotation `.jsonl.zst` files)
    // in one ~2 ms directory walk, head-peek each, and ONLY stream the ~5–15 threads whose
    // opening model differs from `threads.model`.
    let wanted_ids: HashSet<&str> = sessions
        .iter()
        .filter(|s| s.updated_at_ms - s.created_at_ms >= 43_200_000)
        .map(|s| s.id.as_str())
        .collect();
    let mut rollouts_by_thread = collect_thread_rollouts(codex_dir, &wanted_ids);
    let candidates: Vec<(usize, Vec<PathBuf>)> = sessions
        .iter()
        .enumerate()
        .filter_map(|(idx, s)| {
            if s.updated_at_ms - s.created_at_ms < 43_200_000 {
                return None;
            }
            let mut paths = rollouts_by_thread.remove(&s.id).unwrap_or_default();
            if let Some(rp) = s.rollout_path.as_deref() {
                if let Some(resolved) = resolve_rollout_path(rp) {
                    if !paths.iter().any(|p| p == &resolved) {
                        paths.push(resolved);
                    }
                }
            }
            if paths.is_empty() {
                return None;
            }
            paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
            paths.dedup();
            Some((idx, paths))
        })
        .collect();

    if !candidates.is_empty() {
        let switched_results: Vec<(usize, HashMap<String, String>, Vec<(i64, String)>)> =
            std::thread::scope(|scope| {
                let n_workers = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(4)
                    .min(candidates.len());
                let chunk_sz = (candidates.len() + n_workers - 1) / n_workers.max(1);
                let sessions_ref = &sessions;
                let mut handles = Vec::new();
                for chunk in candidates.chunks(chunk_sz.max(1)) {
                    handles.push(scope.spawn(move || {
                        let mut local = Vec::new();
                        for (idx, paths) in chunk {
                            let expected = &sessions_ref[*idx].expected_model;
                            let has_switch = paths.iter().any(|p| {
                                peek_first_rollout_model(p)
                                    .map(|m| m != *expected)
                                    .unwrap_or(false)
                            });
                            if has_switch {
                                let (by_turn, timeline) = parse_rollout_models_multi(paths);
                                local.push((*idx, by_turn, timeline));
                            }
                        }
                        local
                    }));
                }
                let mut out = Vec::new();
                for h in handles {
                    if let Ok(part) = h.join() {
                        out.extend(part);
                    }
                }
                out
            });

        for (idx, by_turn, timeline) in switched_results {
            apply_turn_models(&mut sessions[idx].messages, &by_turn, &timeline);
        }
    }

    // Optional eager rollout enrichment ONLY if caller explicitly requests `enrich_rollout_limit > 0`
    if opts.enrich_rollout_limit > 0 {
        for s in sessions.iter_mut().take(opts.enrich_rollout_limit) {
            enrich_session_on_demand(s, Some(codex_dir));
        }
    }

    let total_msgs: usize = sessions.iter().map(|s| s.messages.len()).sum();
    let info = DataSourceInfo {
        label: format!("Local Codex ({} sessions)", sessions.len()),
        kind: "codex_sqlite".to_string(),
        path: codex_dir.to_string_lossy().to_string(),
        loaded_sessions: sessions.len(),
        loaded_messages: total_msgs,
        warning: None,
    };
    Ok((sessions, info))
}

/// Fast on-demand enrichment for ONE selected session (~15–80 ms):
/// 1. Reads exact per-turn `output_tokens` / `reasoning_tokens` / `effort` from its rollout `.jsonl`/`.jsonl.zst`.
/// 2. Queries `thread_history_1.sqlite` ONLY for this single `thread_id` (indexed!) to count genuine
///    `commandExecution` syntax/exit bugs.
pub fn enrich_session_on_demand(session: &mut RawSession, codex_dir: Option<&Path>) {
    // 1. Rollout token telemetry & exact per-turn models (supports both `.jsonl` and `.jsonl.zst`,
    //    plus chronological pre-rotation rollout files when `rollout_path` was rotated!).
    let mut rollout_paths: Vec<PathBuf> = Vec::new();
    if let Some(dir) = codex_dir {
        let is_rotated = session
            .rollout_path
            .as_deref()
            .map(|rp| rp.contains(&format!("{}_", session.id)))
            .unwrap_or(false);
        if is_rotated {
            let mut wanted = HashSet::new();
            wanted.insert(session.id.as_str());
            if let Some(found) = collect_thread_rollouts(dir, &wanted).remove(&session.id) {
                rollout_paths = found;
            }
        }
    }
    if let Some(ref rp) = session.rollout_path {
        if let Some(p) = resolve_rollout_path(rp) {
            if !rollout_paths.iter().any(|x| x == &p) {
                rollout_paths.push(p);
            }
        }
    }
    rollout_paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    rollout_paths.dedup();

    if !rollout_paths.is_empty() {
        // Avoid re-streaming massive (>64 MB) rotated rollouts synchronously on click
        // if messages already carry recovered per-turn token telemetry!
        let already_has_tokens = session.messages.iter().any(|m| m.output_tokens.is_some());
        let mut tok_by_turn: HashMap<String, TurnTelemetryRollout> = HashMap::new();
        let mut eff_by_turn: HashMap<String, String> = HashMap::new();
        let mut model_by_turn: HashMap<String, String> = HashMap::new();
        let mut raw_timeline: Vec<(i64, String)> = Vec::new();
        for p in &rollout_paths {
            let file_bytes = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            if already_has_tokens && file_bytes > 64 * 1024 * 1024 {
                continue;
            }
            let (t_map, e_map, m_map, tl) = parse_rollout_telemetry(p);
            tok_by_turn.extend(t_map);
            eff_by_turn.extend(e_map);
            model_by_turn.extend(m_map);
            raw_timeline.extend(tl);
        }
        raw_timeline.sort_by_key(|(ts, _)| *ts);
        let mut model_timeline: Vec<(i64, String)> = Vec::new();
        for (ts, m) in raw_timeline {
            if model_timeline.last().map(|(_, pm)| pm != &m).unwrap_or(true) {
                model_timeline.push((ts, m));
            }
        }
        apply_turn_models(&mut session.messages, &model_by_turn, &model_timeline);
        let mut attached_turn: HashMap<String, bool> = HashMap::new();
        for msg in session.messages.iter_mut() {
            if let Some(eff) = eff_by_turn.get(&msg.turn_id) {
                msg.effort = Some(eff.clone());
            }
            if !attached_turn.contains_key(&msg.turn_id) {
                if let Some(t) = tok_by_turn.get(&msg.turn_id) {
                    if t.has_tokens {
                        msg.output_tokens = Some(t.output_tokens);
                        msg.reasoning_tokens = Some(t.reasoning_tokens);
                        attached_turn.insert(msg.turn_id.clone(), true);
                    }
                }
            }
        }
        if session.effort == "none" {
            if let Some(first_eff) = eff_by_turn.values().next() {
                session.effort = first_eff.clone();
            }
        }
    }

    // 2. Single-thread indexed reasoning, tool count, and commandExecution bug classification
    if let Some(dir) = codex_dir {
        let hist_path = dir.join("thread_history_1.sqlite");
        if hist_path.exists() {
            let ro_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            if let Ok(con) = Connection::open_with_flags(&hist_path, ro_flags) {
                if let Ok(mut stmt) = con.prepare(
                    "SELECT turn_id,
                            SUM(CASE WHEN item_type = 'reasoning' THEN 1 ELSE 0 END),
                            SUM(CASE WHEN item_type IN ('commandExecution','mcpToolCall','fileChange','webSearch','collabAgentToolCall','dynamicToolCall') THEN 1 ELSE 0 END),
                            SUM(CASE WHEN item_type = 'commandExecution'
                                      AND instr(substr(item_json, -180), '\"exitCode\":0') = 0
                                      AND instr(substr(item_json, -180), '\"exitCode\":null') = 0
                                      AND (
                                          instr(substr(item_json, -180), '\"exitCode\":2') > 0
                                          OR instr(substr(item_json, -180), '\"exitCode\":126') > 0
                                          OR instr(substr(item_json, -180), '\"exitCode\":127') > 0
                                          OR instr(substr(item_json, -360), 'ParserError') > 0
                                          OR instr(substr(item_json, -360), 'SyntaxError') > 0
                                          OR instr(substr(item_json, -360), 'not recognized') > 0
                                          OR instr(substr(item_json, -360), 'command not found') > 0
                                      )
                                     THEN 1 ELSE 0 END)
                     FROM thread_items
                     WHERE thread_id = ?1
                       AND item_type IN ('reasoning','commandExecution','mcpToolCall','fileChange','webSearch','collabAgentToolCall','dynamicToolCall')
                     GROUP BY turn_id",
                ) {
                    let mut stats_by_turn: HashMap<String, (usize, usize, usize)> = HashMap::new();
                    if let Ok(rows) = stmt.query_map([&session.id], |row| {
                        let tid: String = row.get(0)?;
                        let reas: i64 = row.get(1)?;
                        let tools: i64 = row.get(2)?;
                        let bugs: i64 = row.get(3)?;
                        Ok((
                            tid,
                            (
                                reas.max(0) as usize,
                                tools.max(0) as usize,
                                bugs.max(0) as usize,
                            ),
                        ))
                    }) {
                        for r in rows.flatten() {
                            stats_by_turn.insert(r.0, r.1);
                        }
                    }
                    if !stats_by_turn.is_empty() {
                        let mut attached: HashMap<String, bool> = HashMap::new();
                        for msg in session.messages.iter_mut() {
                            if !attached.contains_key(&msg.turn_id) {
                                attached.insert(msg.turn_id.clone(), true);
                                if let Some(&(r, t, b)) = stats_by_turn.get(&msg.turn_id) {
                                    msg.reasoning_steps = r;
                                    msg.tool_calls = t;
                                    msg.tool_bugs = b;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Load a `passive-modeltrace` JSONL dataset (such as `calibration_live.jsonl`), grouping
/// records by `(model, client_shell)` or `session_id` into inspectable sessions.
pub fn load_jsonl_file(path: &Path) -> Result<(Vec<RawSession>, DataSourceInfo), String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let reader = BufReader::new(file);

    let mut groups: HashMap<String, Vec<(serde_json::Value, usize)>> = HashMap::new();
    for (idx, line_res) in reader.lines().enumerate() {
        let Ok(line) = line_res else {
            continue;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if v.get("status").and_then(|s| s.as_str()).unwrap_or("ok") != "ok" {
            continue;
        }
        let text = v.get("text").and_then(|s| s.as_str()).unwrap_or("");
        if text.trim().is_empty() {
            continue;
        }
        let model = v
            .get("model")
            .and_then(|s| s.as_str())
            .unwrap_or("unknown");
        let sid = v
            .get("session_id")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                let shell = v
                    .get("client_shell")
                    .and_then(|s| s.as_str())
                    .unwrap_or("bare_api");
                format!("{model} · {shell}")
            });
        groups.entry(sid).or_default().push((v, idx));
    }

    let base_ts = Utc::now().timestamp_millis() - 10 * 86_400_000;
    let mut sessions = Vec::new();
    let mut keys: Vec<String> = groups.keys().cloned().collect();
    keys.sort();

    for (g_idx, key) in keys.into_iter().enumerate() {
        let rows = groups.remove(&key).unwrap_or_default();
        if rows.is_empty() {
            continue;
        }
        let first = &rows[0].0;
        let model = first
            .get("model")
            .and_then(|s| s.as_str())
            .unwrap_or("unknown")
            .to_string();
        let effort = normalize_effort(first.get("effort").and_then(|s| s.as_str()));
        let shell = normalize_client_family(first.get("client_shell").and_then(|s| s.as_str()));

        let mut msgs = Vec::with_capacity(rows.len());
        for (m_idx, (v, _)) in rows.into_iter().enumerate() {
            let ts_ms = v
                .get("ts")
                .and_then(|x| x.as_f64())
                .map(|s| (s * 1000.0) as i64)
                .unwrap_or(base_ts + (g_idx as i64) * 3_600_000 + (m_idx as i64) * 120_000);
            let text = v
                .get("text")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let prompt_id = v
                .get("prompt_id")
                .and_then(|s| s.as_str())
                .unwrap_or("turn")
                .to_string();
            let ot = v.get("output_tokens").and_then(|x| x.as_u64());
            let rt = v.get("reasoning_tokens").and_then(|x| x.as_u64());
            let dur = v.get("duration_ms").and_then(|x| x.as_f64());
            let ttft = v.get("first_token_ms").and_then(|x| x.as_f64());
            let eff = v
                .get("effort")
                .and_then(|s| s.as_str())
                .map(|s| normalize_effort(Some(s)));
            msgs.push(RawMessage {
                turn_id: prompt_id,
                timestamp_ms: ts_ms,
                phase: "reply".to_string(),
                text,
                reasoning_steps: usize::from(rt.unwrap_or(0) > 0),
                output_tokens: ot,
                reasoning_tokens: rt,
                duration_ms: dur,
                first_token_ms: ttft,
                tool_calls: v.get("n_tools").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                tool_bugs: v.get("n_tool_bugs").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                effort: eff,
                model: None,
            });
        }
        let created = msgs.first().map(|m| m.timestamp_ms).unwrap_or(base_ts);
        let updated = msgs.last().map(|m| m.timestamp_ms).unwrap_or(base_ts);
        sessions.push(RawSession {
            id: format!("jsonl-{g_idx:03}"),
            title: key,
            cwd: path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("jsonl")
                .to_string(),
            expected_model: model,
            effort,
            client_family: shell,
            rollout_path: None,
            created_at_ms: created,
            updated_at_ms: updated,
            messages: msgs,
        });
    }

    let total_msgs: usize = sessions.iter().map(|s| s.messages.len()).sum();
    let info = DataSourceInfo {
        label: format!(
            "JSONL: {} ({} sessions)",
            path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("dataset"),
            sessions.len()
        ),
        kind: "jsonl".to_string(),
        path: path.to_string_lossy().to_string(),
        loaded_sessions: sessions.len(),
        loaded_messages: total_msgs,
        warning: None,
    };
    Ok((sessions, info))
}

/// Deterministic realistic demo sessions when no local Codex database is present.
pub fn build_demo_sessions() -> (Vec<RawSession>, DataSourceInfo) {
    let base = Local
        .with_ymd_and_hms(2026, 12, 13, 10, 0, 0)
        .single()
        .map(|d| d.timestamp_millis())
        .unwrap_or(1_797_127_200_000);

    let healthy_zh = "已按要求核对全部服务节点与容器挂载路径。先从上游入口开始逐项验证，均未发现异常回源或证书漂移。直接执行增量发布后，所有接口响应保持稳定，未出现超时或重试峰值。全部检查均已通过，记录归档完毕。";
    let degraded_zh = "当前我已经检查了相关的配置文件，因此现在可以确认这里存在一些需要注意的情况。不过目前看来，这些改动并不会直接影响主要流程，但是我们仍然需要进一步观察当前的运行状态。此外，如果之后出现新的异常，另外还需要重新核对当前的日志记录，因此建议先保持观察。";

    let mut multi_day_msgs = Vec::new();
    for day_off in 0..14i64 {
        let is_degraded = day_off >= 10; // Dec 23 flip!
        for k in 0..4i64 {
            let ts = base + day_off * 86_400_000 + k * 3_600_000;
            let text = if is_degraded {
                format!("{degraded_zh}\n\n{degraded_zh}")
            } else {
                format!("{healthy_zh}\n\n{healthy_zh}")
            };
            multi_day_msgs.push(RawMessage {
                turn_id: format!("turn-{day_off:02}-{k}"),
                timestamp_ms: ts,
                phase: "final_answer".to_string(),
                text,
                reasoning_steps: if is_degraded { 0 } else { 3 },
                output_tokens: Some(420),
                reasoning_tokens: Some(if is_degraded { 0 } else { 260 }),
                duration_ms: Some(if is_degraded { 9200.0 } else { 14200.0 }),
                first_token_ms: Some(600.0),
                tool_calls: 6,
                tool_bugs: if is_degraded { 1 } else { 0 },
                effort: Some("high".to_string()),
                model: None,
            });
        }
    }

    let sessions = vec![
        RawSession {
            id: "demo-2612-0001".to_string(),
            title: "生产运维日检与降智变点演示（12-13 ~ 12-26）".to_string(),
            cwd: "demo-ops-service".to_string(),
            expected_model: "gpt-6.3-astra".to_string(),
            effort: "high".to_string(),
            client_family: "agent_codex".to_string(),
            rollout_path: None,
            created_at_ms: base,
            updated_at_ms: base + 13 * 86_400_000 + 3 * 3_600_000,
            messages: multi_day_msgs,
        },
        RawSession {
            id: "demo-healthy-02".to_string(),
            title: "Rust Async Pipeline Refactoring".to_string(),
            cwd: "wanxiang".to_string(),
            expected_model: "gpt-6.3-astra".to_string(),
            effort: "medium".to_string(),
            client_family: "agent_codex".to_string(),
            rollout_path: None,
            created_at_ms: base + 5 * 86_400_000,
            updated_at_ms: base + 6 * 86_400_000,
            messages: (0..8)
                .map(|i| RawMessage {
                    turn_id: format!("t-{i}"),
                    timestamp_ms: base + 5 * 86_400_000 + i * 1_800_000,
                    phase: "final_answer".to_string(),
                    text: format!("{healthy_zh}\n{healthy_zh}"),
                    reasoning_steps: 2,
                    output_tokens: Some(360),
                    reasoning_tokens: Some(190),
                    duration_ms: Some(11800.0),
                    first_token_ms: Some(500.0),
                    tool_calls: 4,
                    tool_bugs: 0,
                    effort: Some("medium".to_string()),
                    model: None,
                })
                .collect(),
        },
    ];

    let total_msgs: usize = sessions.iter().map(|s| s.messages.len()).sum();
    let info = DataSourceInfo {
        label: format!("Demo Dataset ({} sessions)", sessions.len()),
        kind: "demo".to_string(),
        path: "built-in".to_string(),
        loaded_sessions: sessions.len(),
        loaded_messages: total_msgs,
        warning: Some("未检测到本地 ~/.codex 数据库，当前展示内置演示数据".to_string()),
    };
    (sessions, info)
}

/// Auto-load the best available data source: explicit path (dir or JSONL), default `~/.codex`,
/// or built-in demo dataset.
pub fn load_source(explicit_path: Option<&Path>, opts: &LoadOptions) -> (Vec<RawSession>, DataSourceInfo) {
    if let Some(p) = explicit_path {
        if p.is_dir() {
            if let Ok(res) = load_codex_dir(p, opts) {
                return res;
            }
        } else if p.is_file() {
            if let Ok(res) = load_jsonl_file(p) {
                return res;
            }
        }
    }
    if let Some(codex) = default_codex_dir() {
        match load_codex_dir(&codex, opts) {
            Ok((sessions, info)) if !sessions.is_empty() => return (sessions, info),
            Ok(_) | Err(_) => {}
        }
    }
    build_demo_sessions()
}

pub fn format_day_local(ts_ms: i64) -> String {
    Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .unwrap_or_else(|| Local.timestamp_millis_opt(0).single().unwrap())
        .format("%Y-%m-%d")
        .to_string()
}

pub fn format_time_local(ts_ms: i64) -> String {
    Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .unwrap_or_else(|| Local.timestamp_millis_opt(0).single().unwrap())
        .format("%H:%M:%S")
        .to_string()
}

pub fn add_days_ymd(date_str: &str, delta_days: i64) -> Option<String> {
    let naive = chrono::NaiveDate::parse_from_str(date_str, "%Y-%m-%d").ok()?;
    let next = naive + Duration::days(delta_days);
    Some(next.format("%Y-%m-%d").to_string())
}
