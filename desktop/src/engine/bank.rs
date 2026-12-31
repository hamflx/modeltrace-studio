//! Exact Rust port of `passive_modeltrace.model`:
//! Loads `banks/unified_bank_v1.json` (and domain-adapted banks), performs 4D
//! Unified-NAP projection, Anchor-Bank Expected Deficit scoring, Tier-0 Conditional
//! Baseline scoring, stateful CUSUM drift monitoring, and exact additive per-feature
//! linguistic drift attribution.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::features::feature_names;

pub fn normalize_effort(effort: Option<&str>) -> String {
    let Some(raw) = effort else {
        return "none".to_string();
    };
    let e = raw.trim().to_ascii_lowercase();
    match e.as_str() {
        "" | "null" | "none" | "off" | "disabled" | "minimal" => "none".to_string(),
        "low" | "l" => "low".to_string(),
        "medium" | "med" | "m" | "default" => "medium".to_string(),
        "high" | "h" => "high".to_string(),
        "xhigh" | "extra_high" | "extra-high" | "xh" => "xhigh".to_string(),
        "max" | "ultra" | "highest" | "maximum" => "max".to_string(),
        _ => "medium".to_string(),
    }
}

pub fn infer_complexity(
    tier_hint: Option<&str>,
    n_tools: usize,
    n_steps: usize,
    output_tokens: usize,
    text_chars: usize,
) -> &'static str {
    if let Some(h) = tier_hint {
        match h.trim().to_ascii_uppercase().as_str() {
            "S" => return "S",
            "M" => return "M",
            "C" => return "C",
            _ => {}
        }
    }
    if n_tools > 10 || n_steps > 25 {
        return "C";
    }
    if n_tools >= 3 || n_steps >= 9 {
        return "M";
    }
    let tok = if output_tokens > 0 {
        output_tokens
    } else {
        (text_chars as f64 / 2.5) as usize
    };
    if tok > 1600 {
        "C"
    } else if tok > 550 {
        "M"
    } else {
        "S"
    }
}

pub fn infer_language(text: &str) -> &'static str {
    if text.is_empty() {
        return "zh";
    }
    let mut cjk = 0usize;
    let mut alpha = 0usize;
    for ch in text.chars() {
        if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            cjk += 1;
        } else if ch.is_ascii_alphabetic() {
            alpha += 1;
        }
    }
    let total = cjk + alpha;
    if total == 0 || (cjk as f64 / total as f64) >= 0.10 {
        "zh"
    } else {
        "en"
    }
}

pub fn infer_generation(model_name: &str) -> String {
    let s = model_name.trim().to_ascii_lowercase();
    if s.is_empty() {
        return "unknown".to_string();
    }
    if let Some(rest) = s.strip_prefix("gpt-") {
        let ver: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if !ver.is_empty() {
            return format!("gpt-{ver}");
        }
    }
    if let Some(rest) = s.strip_prefix("gemini-") {
        let ver: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if !ver.is_empty() {
            return format!("gemini-{ver}");
        }
    }
    if s.starts_with("claude-") {
        let parts: Vec<&str> = s.split('-').collect();
        if parts.len() >= 3 {
            return parts[..3].join("-");
        }
    }
    s
}

/// Parse numeric generation tier for directional downgrade checks
/// (e.g. `gpt-5.6-luna` -> `Some(5.6)`, `gpt-6-astra` -> `Some(6.0)`, `gpt-6.3-astra` -> `Some(6.3)`).
pub fn generation_tier(model_name: &str) -> Option<f64> {
    let g = infer_generation(model_name);
    if let Some(rest) = g.strip_prefix("gpt-") {
        return rest.parse::<f64>().ok();
    }
    if let Some(rest) = g.strip_prefix("gemini-") {
        return rest.parse::<f64>().ok();
    }
    None
}

/// Parse capability variant tier within a model family:
/// `astra (3) > sol (2) > terra (1) > luna (0)`.
pub fn variant_tier(model_name: &str) -> Option<i32> {
    let s = model_name.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    for (name, rank) in [("astra", 3), ("sol", 2), ("terra", 1), ("luna", 0)] {
        if s.contains(&format!("-{name}")) || s.ends_with(name) {
            return Some(rank);
        }
    }
    None
}

/// Return `true` ONLY when routing `expected_model -> candidate_model` represents
/// a genuine capability downgrade along the 2D `(generation, variant_tier)` hierarchy
/// where `astra (3) > sol (2) > terra (1) > luna (0)`.
///
/// Never treats upward variant/generation matches or shared-base neighbors as degradation:
/// - `gpt-6.1-sol -> gpt-6-astra`   => `false` (higher tier `astra > sol` on shared 6.x base)
/// - `gpt-6-sol -> gpt-6-astra`     => `false` (variant upgrade at same generation)
/// - `gpt-6.2-sol -> gpt-6-astra`   => `false` (higher tier `astra > sol` within 6.x)
/// - `gpt-6-astra -> gpt-6.1-sol`   => `false` (newer generation, 1-tier adjacent shared base)
/// - `gpt-6.2-astra -> gpt-6.3-astra` => `false` (generation upgrade)
/// - `gpt-5.6-luna -> gpt-5.6-terra`  => `false` (variant upgrade `terra > luna`)
pub fn is_degradation_target(expected_model: &str, candidate_model: &str) -> bool {
    let exp = expected_model.trim().to_ascii_lowercase();
    let cand = candidate_model.trim().to_ascii_lowercase();
    if exp.is_empty() || cand.is_empty() || exp == cand {
        return false;
    }
    let (Some(eg), Some(cg)) = (generation_tier(&exp), generation_tier(&cand)) else {
        return infer_generation(&exp) != infer_generation(&cand);
    };
    if let (Some(ev), Some(cv)) = (variant_tier(&exp), variant_tier(&cand)) {
        // Strictly higher variant within the same major family (e.g. 6.1-sol -> 6-astra)
        if cv > ev && cg >= eg - 0.35 {
            return false;
        }
        // Strictly higher generation with same or higher variant (e.g. 6.2-astra -> 6.3-astra)
        if cg > eg + 0.05 && cv >= ev {
            return false;
        }
        // Same generation with same or higher variant (e.g. 6-sol -> 6-astra)
        if (cg - eg).abs() <= 0.05 && cv >= ev {
            return false;
        }
        // Adjacent 1-tier lower variant but HIGHER generation (e.g. 6-astra -> 6.1-sol, shared base)
        if cv == ev - 1 && cg > eg + 0.05 {
            return false;
        }
        // Strictly lower variant (at <= same generation, or dropping >= 2 tiers)
        if cv < ev {
            return true;
        }
        // Same variant, strictly lower generation
        if cv == ev && cg < eg - 0.05 {
            return true;
        }
        return false;
    }
    cg < eg - 0.05
}

pub fn normalize_client_family(client: Option<&str>) -> String {
    let Some(raw) = client else {
        return "bare_api".to_string();
    };
    let s = raw.trim().to_ascii_lowercase();
    if matches!(s.as_str(), "bare_api" | "chat_assistant" | "agent_codex") {
        return s;
    }
    if s.starts_with('{') && s.contains("subagent") {
        return "subagent".to_string();
    }
    if s.contains("codex") || matches!(s.as_str(), "vscode" | "cli" | "exec") {
        return "agent_codex".to_string();
    }
    if s.contains("ai-sdk")
        || s.contains("node")
        || s.contains("python")
        || s.contains("curl")
        || s.contains("http")
    {
        return "bare_api".to_string();
    }
    if s.contains("chat")
        || s.contains("orca")
        || s.contains("openclaw")
        || s.contains("opencode")
        || s.contains("t3")
    {
        return "chat_assistant".to_string();
    }
    s.split('/').next().unwrap_or("bare_api").chars().take(32).collect()
}

#[derive(Clone, Debug, Default)]
pub struct CanonicalContext {
    pub expected_model: String,
    pub effort: String,
    pub complexity: String,
    pub client_family: String,
    pub lang: String,
}

impl CanonicalContext {
    pub fn normalized(&self) -> Self {
        let cplx = match self.complexity.to_ascii_uppercase().as_str() {
            "S" => "S",
            "M" => "M",
            "C" => "C",
            _ => "S",
        };
        Self {
            expected_model: self.expected_model.trim().to_string(),
            effort: normalize_effort(Some(&self.effort)),
            complexity: cplx.to_string(),
            client_family: normalize_client_family(Some(&self.client_family)),
            lang: if self.lang == "en" {
                "en".to_string()
            } else {
                "zh".to_string()
            },
        }
    }
}

/// Optional per-turn/per-window Tier-0 & Tier-2 telemetry observation.
#[derive(Clone, Debug, Default)]
pub struct Tier0Telemetry {
    pub output_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub duration_ms: Option<f64>,
    pub first_token_ms: Option<f64>,
    pub n_tools: usize,
    pub n_tool_bugs: usize,
}

impl Tier0Telemetry {
    pub fn reasoning_ratio(&self) -> Option<f64> {
        let rt = self.reasoning_tokens?;
        let ot = self.output_tokens?;
        if ot == 0 {
            return None;
        }
        Some(rt as f64 / ot as f64)
    }

    pub fn visible_tps(&self) -> Option<f64> {
        let ot = self.output_tokens?;
        let dur = self.duration_ms?;
        if dur <= 0.0 || ot == 0 {
            return None;
        }
        let gen_ms = match self.first_token_ms {
            Some(ttft) if ttft > 0.0 && dur > ttft + 50.0 => dur - ttft,
            _ => dur,
        };
        let rt = self.reasoning_tokens.unwrap_or(0);
        let vis = ot.saturating_sub(rt).max(1) as f64;
        Some(vis / (gen_ms / 1000.0))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DeficitCalEntry {
    pub median: f64,
    pub mad: f64,
    #[serde(default)]
    pub p95: f64,
    #[serde(default)]
    pub n_windows: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Tier1Bank {
    pub lang: String,
    #[serde(default)]
    pub feature_dim: usize,
    #[serde(default)]
    pub nuisance_rank: usize,
    pub models: Vec<String>,
    pub generations: Vec<String>,
    pub mean: Vec<f64>,
    pub scale: Vec<f64>,
    pub nuisance_basis: Vec<Vec<f64>>,
    pub centroids: Vec<Vec<f64>>,
    pub gen_centroids: Vec<Vec<f64>>,
    #[serde(default)]
    pub deficit_calibration: HashMap<String, DeficitCalEntry>,
}

impl Tier1Bank {
    fn project(&self, z: &[f64]) -> Vec<f64> {
        let mut out = z.to_vec();
        for basis_row in &self.nuisance_basis {
            let dot: f64 = z.iter().zip(basis_row.iter()).map(|(a, b)| a * b).sum();
            for (o, b) in out.iter_mut().zip(basis_row.iter()) {
                *o -= dot * b;
            }
        }
        out
    }

    pub fn embed_with_norm(&self, x: &[f64]) -> (Vec<f64>, f64, Vec<f64>) {
        let d = self.mean.len().min(x.len());
        let mut z = Vec::with_capacity(d);
        for i in 0..d {
            z.push((x[i] - self.mean[i]) / self.scale[i].max(1e-12));
        }
        let p = self.project(&z);
        let norm = p.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);
        let unit: Vec<f64> = p.iter().map(|v| v / norm).collect();
        (unit, norm, z)
    }

    pub fn embed(&self, x: &[f64]) -> Vec<f64> {
        self.embed_with_norm(x).0
    }

    pub fn raw_cosines(&self, x: &[f64]) -> Vec<f64> {
        let u = self.embed(x);
        self.centroids
            .iter()
            .map(|c| u.iter().zip(c.iter()).map(|(a, b)| a * b).sum())
            .collect()
    }

    pub fn score_models(&self, x: &[f64]) -> Vec<(String, f64)> {
        let raw = self.raw_cosines(x);
        if raw.is_empty() {
            return Vec::new();
        }
        let n = raw.len() as f64;
        let mu = raw.iter().sum::<f64>() / n;
        let var = raw.iter().map(|v| (v - mu) * (v - mu)).sum::<f64>() / n;
        let sd = var.sqrt().max(1e-12);
        self.models
            .iter()
            .zip(raw.iter())
            .map(|(m, &r)| (m.clone(), (r - mu) / sd))
            .collect()
    }

    pub fn score_generations(&self, x: &[f64]) -> Vec<(String, f64)> {
        let u = self.embed(x);
        let raw: Vec<f64> = self
            .gen_centroids
            .iter()
            .map(|c| u.iter().zip(c.iter()).map(|(a, b)| a * b).sum())
            .collect();
        if raw.len() <= 1 {
            return self.generations.iter().map(|g| (g.clone(), 0.0)).collect();
        }
        let n = raw.len() as f64;
        let mu = raw.iter().sum::<f64>() / n;
        let var = raw.iter().map(|v| (v - mu) * (v - mu)).sum::<f64>() / n;
        let sd = var.sqrt().max(1e-12);
        self.generations
            .iter()
            .zip(raw.iter())
            .map(|(g, &r)| (g.clone(), (r - mu) / sd))
            .collect()
    }

    /// Return `(deficit, best_degraded_idx, best_non_degraded_idx, is_downgrade_direction)`.
    ///
    /// Uses 2D directional downgrade awareness (`astra > sol > terra > luna` + generation)
    /// with **Non-Degraded Best-Anchor Dominance**:
    /// `deficit = max_{m in Degraded(expected)} cos(p, c_m) - max_{m not in Degraded(expected)} cos(p, c_m)`.
    ///
    /// - If `gpt-6.1-sol` sounds like `gpt-6-astra` or `gpt-6.2-astra` (higher tier / shared base),
    ///   `max(NonDegraded)` includes `6-astra` / `6.2-astra`, so `deficit <= 0` automatically!
    /// - If `expected` is the top model (`gpt-6.3-astra`), `NonDegraded = { gpt-6.3-astra }`,
    ///   preserving 100% sensitivity to genuine downgrades!
    /// - When the expected model is already at the bottom tier (`gpt-5.6-luna`), returns
    ///   `(0.0, None, Some(idx), false)` so no false alarms fire.
    pub fn expected_deficit_detail(
        &self,
        x: &[f64],
        expected_model: &str,
    ) -> (f64, Option<usize>, Option<usize>, bool) {
        let raw = self.raw_cosines(x);
        if let Some(idx) = self.models.iter().position(|m| m == expected_model) {
            let mut best_lower: Option<(usize, f64)> = None;
            let mut best_non_degraded: (usize, f64) = (idx, raw[idx]);
            for (j, m) in self.models.iter().enumerate() {
                if j == idx {
                    continue;
                }
                if is_degradation_target(expected_model, m) {
                    if best_lower.map(|(_, v)| raw[j] > v).unwrap_or(true) {
                        best_lower = Some((j, raw[j]));
                    }
                } else if raw[j] > best_non_degraded.1 {
                    best_non_degraded = (j, raw[j]);
                }
            }

            if let Some((comp_j, comp_val)) = best_lower {
                return (
                    comp_val - best_non_degraded.1,
                    Some(comp_j),
                    Some(best_non_degraded.0),
                    true,
                );
            }
            return (0.0, None, Some(idx), false);
        }

        // Generation fallback when exact variant isn't in bank
        let eg = infer_generation(expected_model);
        let exp_tier = generation_tier(expected_model);
        if let Some(gi) = self.generations.iter().position(|g| g == &eg) {
            let u = self.embed(x);
            let graw: Vec<f64> = self
                .gen_centroids
                .iter()
                .map(|c| u.iter().zip(c.iter()).map(|(a, b)| a * b).sum())
                .collect();
            let mut best_lower = f64::NEG_INFINITY;
            let mut best_non_lower = graw[gi];
            for (j, g) in self.generations.iter().enumerate() {
                if j == gi {
                    continue;
                }
                let is_lower = match (exp_tier, generation_tier(g)) {
                    (Some(et), Some(mt)) => mt < et - 0.05,
                    _ => true,
                };
                if is_lower {
                    best_lower = best_lower.max(graw[j]);
                } else {
                    best_non_lower = best_non_lower.max(graw[j]);
                }
            }
            if best_lower.is_finite() {
                return (best_lower - best_non_lower, None, None, true);
            }
        }
        (0.0, None, None, false)
    }

    /// Compute `(deficit, deficit_z)` with optional unsupervised domain-offset adjustment.
    pub fn expected_deficit_z_with_offset(
        &self,
        x: &[f64],
        expected_model: &str,
        domain_offset: f64,
    ) -> (f64, f64) {
        let (d, _, _, is_downgrade) = self.expected_deficit_detail(x, expected_model);
        if !is_downgrade {
            return (0.0, 0.0);
        }
        let (cal_med, cal_mad) = match self.deficit_calibration.get(expected_model) {
            Some(cal) => (cal.median, cal.mad.max(0.10)),
            None => (0.0, 0.12),
        };
        if domain_offset > 0.0 {
            // Cross-domain exam bank calibrated to the local healthy baseline (`cal_med + domain_offset`).
            // Measure excess deficit above the local healthy baseline instead of double-subtracting `cal_med`.
            let local_base = cal_med + domain_offset;
            let eff_d = d - local_base.max(0.0);
            let mut z = (d - local_base) / cal_mad;
            if d <= 0.0 || eff_d <= 0.0 {
                z = z.min(0.95);
            }
            return (eff_d, z);
        }
        let mut z = (d - cal_med) / cal_mad;
        // If expected or a higher-tier/shared-base model STILL beats all strictly weaker
        // competitors (`d <= 0.0`), cap z strictly below CUSUM `allowance_k` (1.30)
        // so healthy non-degraded segments can NEVER accumulate into a false CUSUM alarm!
        if d <= 0.0 {
            z = z.min(0.95);
        }
        (d, z)
    }

    pub fn expected_deficit_z(&self, x: &[f64], expected_model: &str) -> (f64, f64) {
        self.expected_deficit_z_with_offset(x, expected_model, 0.0)
    }

    /// Exact additive linguistic feature attribution for `cos(p, c_competitor) - cos(p, c_expected)`.
    ///
    /// Positive contribution -> marker pulled this text toward the degraded/competitor model.
    /// Negative contribution -> marker pulled this text toward the expected healthy model.
    pub fn explain_top_markers(
        &self,
        x: &[f64],
        expected_model: &str,
        top_pos: usize,
        top_neg: usize,
    ) -> Vec<(String, f64)> {
        let (_def, comp_opt, exp_opt, _) = self.expected_deficit_detail(x, expected_model);
        let (Some(comp_idx), Some(exp_idx)) = (comp_opt, exp_opt) else {
            return Vec::new();
        };
        let (_u, norm, z) = self.embed_with_norm(x);
        let d = z.len();
        let mut w = Vec::with_capacity(d);
        for i in 0..d {
            w.push(self.centroids[comp_idx][i] - self.centroids[exp_idx][i]);
        }
        // Because P = I - B^T B is symmetric, w^T (P z) == (P w)^T z!
        let pw = self.project(&w);
        let names = feature_names(&self.lang);
        let mut scored: Vec<(String, f64)> = (0..d.min(names.len()))
            .map(|i| (names[i].to_string(), (pw[i] * z[i]) / norm))
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut out = Vec::with_capacity(top_pos + top_neg);
        for item in scored.iter().filter(|(_, v)| *v > 0.004).take(top_pos) {
            out.push(item.clone());
        }
        for item in scored
            .iter()
            .rev()
            .filter(|(_, v)| *v < -0.004)
            .take(top_neg)
        {
            out.push(item.clone());
        }
        out
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Tier0Cell {
    #[serde(default)]
    pub n: usize,
    pub log_rout_med: Option<f64>,
    pub log_rout_mad: Option<f64>,
    pub z0_rate: Option<f64>,
    pub tps_p50: Option<f64>,
    pub tps_mad: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Tier0Baseline {
    #[serde(default)]
    pub cells: HashMap<String, Tier0Cell>,
}

impl Tier0Baseline {
    pub fn lookup(&self, model: &str, effort: &str, complexity: &str) -> Option<&Tier0Cell> {
        let eff = normalize_effort(Some(effort));
        let keys = [
            format!("{model}|{eff}|{complexity}"),
            format!("{model}|{eff}|*"),
            format!("{model}|*|*"),
        ];
        for k in &keys {
            if let Some(cell) = self.cells.get(k) {
                return Some(cell);
            }
        }
        None
    }

    pub fn score_window(
        &self,
        records: &[Tier0Telemetry],
        expected_model: &str,
        effort: &str,
        complexity: &str,
    ) -> (Option<f64>, Option<f64>, Option<f64>, Option<f64>) {
        let Some(base) = self.lookup(expected_model, effort, complexity) else {
            return (None, None, None, None);
        };
        if records.is_empty() {
            return (None, None, None, None);
        }

        let mut r_out_z = None;
        let mut z0_z = None;
        let mut tps_z = None;
        let mut parts = Vec::new();

        if let (Some(med_ref), Some(mad_ref)) = (base.log_rout_med, base.log_rout_mad) {
            let mut obs_r: Vec<f64> = records
                .iter()
                .filter_map(|r| r.reasoning_ratio().map(|v| (1.0 + v).ln()))
                .collect();
            let obs_z0: Vec<f64> = records
                .iter()
                .filter_map(|r| r.reasoning_tokens.map(|rt| if rt == 0 { 1.0 } else { 0.0 }))
                .collect();
            if !obs_r.is_empty() {
                let scale_n = (obs_r.len() as f64).sqrt().min(3.0);
                let med = median_f64(&mut obs_r);
                let z = (med - med_ref).abs() / mad_ref.max(0.05) * (scale_n / 1.5);
                r_out_z = Some(z);
                parts.push(z);
            }
            if obs_z0.len() >= 3 {
                if let Some(p0) = base.z0_rate {
                    let mean_z0 = obs_z0.iter().sum::<f64>() / obs_z0.len() as f64;
                    let se = ((p0 * (1.0 - p0)).max(0.02) / obs_z0.len() as f64).sqrt();
                    let z = (mean_z0 - p0).abs() / se.max(0.05);
                    z0_z = Some(z);
                    parts.push(0.7 * z);
                }
            }
        }

        if let (Some(tps_ref), Some(tps_mad)) = (base.tps_p50, base.tps_mad) {
            let mut obs_t: Vec<f64> = records
                .iter()
                .filter_map(|r| r.visible_tps().filter(|&v| v > 0.0))
                .collect();
            if obs_t.len() >= 2 {
                let med = median_f64(&mut obs_t);
                let z = (med - tps_ref).abs() / tps_mad.max(1.5);
                tps_z = Some(z);
                parts.push(z);
            }
        }

        if parts.is_empty() {
            (r_out_z, z0_z, tps_z, None)
        } else {
            let avg = parts.iter().sum::<f64>() / parts.len() as f64;
            (r_out_z, z0_z, tps_z, Some(avg))
        }
    }
}

fn median_f64(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = vals.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        vals[n / 2]
    } else {
        0.5 * (vals[n / 2 - 1] + vals[n / 2])
    }
}

#[derive(Clone, Debug)]
pub struct CusumMonitor {
    pub allowance_k: f64,
    pub threshold_h: f64,
    pub state: f64,
    pub n_obs: usize,
}

impl Default for CusumMonitor {
    fn default() -> Self {
        Self::new(1.30, 5.5)
    }
}

impl CusumMonitor {
    pub fn new(allowance_k: f64, threshold_h: f64) -> Self {
        Self {
            allowance_k,
            threshold_h,
            state: 0.0,
            n_obs: 0,
        }
    }

    pub fn update(&mut self, score: f64) -> (f64, bool) {
        self.n_obs += 1;
        let delta = score - self.allowance_k;
        // Cap upper state at `threshold_h + 6.5` and apply gentle multiplicative damping
        // on genuinely healthy winning segments (`score <= 0.0`) so recovery clears within
        // 1–2 healthy segments (eliminating residual-heat false re-triggers) while staying
        // resilient to a single diluted window inside an ongoing degraded episode.
        let base = if score <= 0.0 {
            self.state * 0.70
        } else {
            self.state
        };
        self.state = (base + delta).clamp(0.0, self.threshold_h + 6.5);
        // Only alert on THIS segment when CUSUM >= threshold AND this segment itself
        // contributes upward drift (`score > allowance_k`), never on a recovering healthy day.
        let alert = self.state >= self.threshold_h && delta > 0.0;
        (self.state, alert)
    }

    /// Decay CUSUM state across multi-day idle gaps (`gap_days >= 2`), since upstream
    /// routing state after several idle days is independent of an earlier episode.
    pub fn decay_for_gap(&mut self, gap_days: i64) {
        if gap_days >= 2 {
            let decay = (gap_days - 1) as f64 * 1.5;
            self.state = (self.state - decay).max(0.0);
        }
    }

    pub fn reset(&mut self) {
        self.state = 0.0;
        self.n_obs = 0;
    }
}

#[derive(Clone, Debug)]
pub struct DetectionResult {
    pub status: String,
    pub lang: String,
    pub expected_model: String,
    pub top_model: String,
    pub top_generation: String,
    pub expected_generation: String,
    pub expected_deficit: Option<f64>,
    pub expected_deficit_z: Option<f64>,
    pub text_chars: usize,
    pub tier0_r_out_z: Option<f64>,
    pub tier0_z0_z: Option<f64>,
    pub tier0_tps_z: Option<f64>,
    pub tier0_score: Option<f64>,
    pub tier2_score: Option<f64>,
    pub combined_risk: f64,
    pub cusum_stat: Option<f64>,
    pub top_markers: Vec<(String, f64)>,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct BankSummary {
    pub name: String,
    pub path: String,
    pub n_models: usize,
    pub n_tier0_cells: usize,
    pub langs: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UnifiedPassiveModel {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub metadata: serde_json::Value,
    #[serde(default)]
    pub tier1: HashMap<String, Tier1Bank>,
    #[serde(default)]
    pub tier0: Tier0Baseline,
}

pub const EMBEDDED_CODEX_DOMAIN_BANK_ID: &str = "builtin://codex-domain-8m-zh-11m-en";
pub const EMBEDDED_UNIVERSAL_4D_BANK_ID: &str = "builtin://universal-4d-11m";

const EMBEDDED_CODEX_DOMAIN_BANK_JSON: &str =
    include_str!("../../../banks/codex_domain_bank_v1.json");
const EMBEDDED_UNIVERSAL_4D_BANK_JSON: &str =
    include_str!("../../../banks/unified_bank_v1.json");

impl UnifiedPassiveModel {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let p = path.as_ref();
        if let Some(s) = p.to_str() {
            if s == EMBEDDED_CODEX_DOMAIN_BANK_ID {
                return serde_json::from_str(EMBEDDED_CODEX_DOMAIN_BANK_JSON)
                    .map_err(|e| format!("failed to parse embedded Codex domain bank: {e}"));
            }
            if s == EMBEDDED_UNIVERSAL_4D_BANK_ID {
                return serde_json::from_str(EMBEDDED_UNIVERSAL_4D_BANK_JSON)
                    .map_err(|e| format!("failed to parse embedded universal 4D bank: {e}"));
            }
        }
        let content = std::fs::read_to_string(p)
            .map_err(|e| format!("failed to read bank {}: {e}", p.display()))?;
        serde_json::from_str(&content)
            .map_err(|e| format!("failed to parse bank JSON {}: {e}", p.display()))
    }

    pub fn models(&self) -> Vec<String> {
        let mut set: Vec<String> = self
            .tier1
            .values()
            .flat_map(|t| t.models.iter().cloned())
            .collect();
        set.sort();
        set.dedup();
        set
    }

    pub fn score_text_and_telemetry(
        &self,
        text_vec: Option<&[f64]>,
        text_chars: usize,
        ctx: &CanonicalContext,
        telemetry: &[Tier0Telemetry],
        cusum: Option<&mut CusumMonitor>,
        min_chars: usize,
    ) -> DetectionResult {
        self.score_with_domain_offset(text_vec, text_chars, ctx, telemetry, cusum, min_chars, 0.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn score_with_domain_offset(
        &self,
        text_vec: Option<&[f64]>,
        text_chars: usize,
        ctx: &CanonicalContext,
        telemetry: &[Tier0Telemetry],
        cusum: Option<&mut CusumMonitor>,
        min_chars: usize,
        domain_offset: f64,
    ) -> DetectionResult {
        let c = ctx.normalized();
        let mut reasons = Vec::new();

        let t1 = self.tier1.get(&c.lang);
        let mut top_model = "unknown".to_string();
        let mut top_gen = "unknown".to_string();
        let mut deficit = None;
        let mut deficit_z = None;
        let mut top_markers = Vec::new();
        let has_t1 = t1.is_some() && text_vec.is_some() && text_chars >= min_chars;

        if has_t1 {
            let bank = t1.unwrap();
            let vec = text_vec.unwrap();
            let m_scores = bank.score_models(vec);
            let g_scores = bank.score_generations(vec);
            if let Some((tm, _)) = m_scores
                .iter()
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            {
                top_model = tm.clone();
            }
            if let Some((tg, _)) = g_scores
                .iter()
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            {
                top_gen = tg.clone();
            }
            if !c.expected_model.is_empty() {
                let (d, dz) = bank.expected_deficit_z_with_offset(vec, &c.expected_model, domain_offset);
                deficit = Some(d);
                deficit_z = Some(dz);
                top_markers = bank.explain_top_markers(vec, &c.expected_model, 4, 3);
                if dz >= 2.2 {
                    reasons.push(format!(
                        "语言指纹漂移: deficit={d:+.3} (z={dz:+.2}σ), 最接近 {top_model}"
                    ));
                }
            }
        } else if text_chars < min_chars {
            reasons.push(format!("文本长度不足 ({text_chars}/{min_chars} 字符)"));
        } else {
            reasons.push(format!("指纹库缺少 '{}' 语言模型", c.lang));
        }

        let (r_out_z, z0_z, tps_z, t0_score) = if !telemetry.is_empty() && !c.expected_model.is_empty()
        {
            // Multi-step coding agent loops (`agent_codex`) accumulate many short tool calls per turn,
            // so comparing raw `r/out` against single-turn exam prompts causes domain bias; use Tier-0
            // `r/out` directly for single-turn/chat traffic or when `z0`/TPS are anomalous.
            let (rz, zz, tz, comb) = self.tier0.score_window(
                telemetry,
                &c.expected_model,
                &c.effort,
                &c.complexity,
            );
            if matches!(c.client_family.as_str(), "agent_codex" | "subagent") {
                let mut agent_parts = Vec::new();
                // On `agent_codex` multi-step loops, `low`/`medium`/`none` effort (and short
                // automation/status turns) naturally emits zero-reasoning turns. Only treat `z0`
                // as a Tier-0 anomaly on `high`/`xhigh`/`max` effort when >= 6 turns exist AND
                // at least half (`>= 50%`) drop reasoning tokens.
                let high_effort = matches!(c.effort.as_str(), "high" | "xhigh" | "max");
                if high_effort {
                    let reas_obs: Vec<u64> = telemetry
                        .iter()
                        .filter_map(|r| r.reasoning_tokens)
                        .collect();
                    let obs_z0_rate = if reas_obs.len() >= 6 {
                        reas_obs.iter().filter(|&&v| v == 0).count() as f64 / reas_obs.len() as f64
                    } else {
                        0.0
                    };
                    if obs_z0_rate >= 0.50 {
                        if let Some(z0) = zz {
                            agent_parts.push(0.7 * z0);
                        }
                    }
                }
                if let Some(tp) = tz {
                    agent_parts.push(tp);
                }
                let agent_t0 = if agent_parts.is_empty() {
                    None
                } else {
                    Some(agent_parts.iter().sum::<f64>() / agent_parts.len() as f64)
                };
                (rz, zz, tz, agent_t0)
            } else {
                (rz, zz, tz, comb)
            }
        } else {
            (None, None, None, None)
        };
        if let Some(t0) = t0_score {
            if t0 >= 2.5 {
                reasons.push(format!("Tier-0 思考/速率偏离基线 (z={t0:.2}σ)"));
            }
        }

        let mut t2_score = None;
        if !telemetry.is_empty() {
            let tot_tools: usize = telemetry.iter().map(|r| r.n_tools).sum();
            let tot_bugs: usize = telemetry.iter().map(|r| r.n_tool_bugs).sum();
            if tot_tools >= 15 {
                let bug_rate = tot_bugs as f64 / tot_tools as f64;
                let s = ((bug_rate - 0.035) / 0.02).max(0.0);
                t2_score = Some(s);
                if s >= 2.0 {
                    reasons.push(format!(
                        "Tier-2 工具调用异常率偏高: {:.1}% ({tot_bugs}/{tot_tools})",
                        bug_rate * 100.0
                    ));
                }
            }
        }

        // Independent-detector fusion: a non-firing secondary tier (e.g. `z0 = 0%` when a
        // swapped model still emits reasoning tokens) must NEVER dilute a strong Tier-1
        // linguistic degradation signal! Take the strongest firing tier plus a mild
        // corroboration boost when two independent tiers both exceed 2.0σ.
        let mut active_signals: Vec<f64> = Vec::with_capacity(3);
        let mut has_any_tier = false;
        if let Some(dz) = deficit_z {
            has_any_tier = true;
            let w1 = if text_chars >= 1800 { 1.0 } else { 0.92 };
            active_signals.push(w1 * dz.max(0.0));
        }
        if let Some(t0) = t0_score {
            has_any_tier = true;
            let w0 = if c.effort != "none" { 1.0 } else { 0.85 };
            let mut scaled = w0 * t0.max(0.0);
            // When Tier-1 text already strongly confirms the expected/higher-tier model
            // (`deficit <= 0.05`), cap standalone Tier-0 risk at `2.2σ` so a healthy day
            // never plots an inconsistent >3.5σ blue dot above the red degradation line.
            if has_t1 && deficit.unwrap_or(0.0) <= 0.05 {
                scaled = scaled.min(2.2);
            }
            active_signals.push(scaled);
        }
        if let Some(t2) = t2_score {
            // A non-firing Tier-2 check (0% tool bugs on a short <450-char heartbeat) must NOT
            // turn an `insufficient_data` segment into a scored `"ok"` observation — keeps
            // startup summary & on-demand deep-dive CUSUM 100% consistent!
            if has_any_tier || t2 >= 2.0 {
                has_any_tier = true;
                active_signals.push(0.85 * t2.max(0.0));
            }
        }
        active_signals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        let combined_risk = if let Some(&primary) = active_signals.first() {
            let boost = active_signals
                .get(1)
                .filter(|&&s| s >= 2.0 && primary >= 2.0)
                .map(|&s| 0.20 * (s - 1.5))
                .unwrap_or(0.0);
            primary + boost
        } else {
            0.0
        };
        let den = if has_any_tier { 1.0 } else { 0.0 };

        let mut cusum_stat = None;
        let mut cusum_alert = false;
        if let (Some(cm), true) = (cusum, den > 0.0) {
            // Feed SIGNED deficit_z so healthy winning segments (`deficit <= 0.0`, where
            // expected/higher-tier model beats every weaker model) actively clear CUSUM
            // instead of stalling decay at +0.95!
            let mut signed_signal = match (deficit, deficit_z) {
                (Some(d), Some(dz)) if d <= 0.0 => dz.min(0.0),
                (_, Some(dz)) => dz,
                _ => combined_risk,
            };
            if let Some(t0) = t0_score {
                if t0 > 2.2 {
                    signed_signal = signed_signal.max(t0);
                }
            }
            if let Some(t2) = t2_score {
                if t2 > 2.2 {
                    signed_signal = signed_signal.max(t2);
                }
            }
            let (st, alert) = cm.update(signed_signal);
            cusum_stat = Some(st);
            cusum_alert = alert;
            if alert {
                reasons.push(format!(
                    "CUSUM 累计漂移告警 (S={st:.2} >= {:.1})",
                    cm.threshold_h
                ));
            }
        }

        let exp_gen = if c.expected_model.is_empty() {
            String::new()
        } else {
            infer_generation(&c.expected_model)
        };

        let is_downgrade_top =
            !c.expected_model.is_empty() && is_degradation_target(&c.expected_model, &top_model);
        let is_same_tier_top = !c.expected_model.is_empty()
            && variant_tier(&top_model)
                .zip(variant_tier(&c.expected_model))
                .map(|(ct, et)| ct == et)
                .unwrap_or(false);
        // Same-tier generation drift (e.g. gpt-6.3-astra -> gpt-6-astra on prose/reports)
        // needs stronger deviation before warning, while cross-tier drops (astra -> sol/luna)
        // keep full sensitivity.
        let warn_risk_thr = if is_same_tier_top { 3.3 } else { 2.8 };
        let warn_def_thr = if is_same_tier_top { 0.20 } else { 0.14 };
        let eff_def = deficit.unwrap_or(0.0);
        let deg_min_chars = if min_chars >= 400 {
            min_chars.max(550)
        } else {
            min_chars
        };
        let status = if den == 0.0 && !has_t1 {
            "insufficient_data"
        } else if cusum_alert
            || (combined_risk >= 3.5
                && (deficit.is_none() || eff_def >= 0.18)
                && (!has_t1 || text_chars >= deg_min_chars))
        {
            "degraded_suspect"
        } else if (combined_risk >= warn_risk_thr
            && (deficit.is_none() || eff_def >= warn_def_thr)
            && (!has_t1 || text_chars >= min_chars))
            || (deficit.is_some()
                && combined_risk >= 2.6
                && eff_def > 0.22
                && text_chars >= min_chars
                && is_downgrade_top
                && !is_same_tier_top)
        {
            "drift_warning"
        } else {
            "ok"
        };

        DetectionResult {
            status: status.to_string(),
            lang: c.lang,
            expected_model: c.expected_model,
            top_model,
            top_generation: top_gen,
            expected_generation: exp_gen,
            expected_deficit: deficit,
            expected_deficit_z: deficit_z,
            text_chars,
            tier0_r_out_z: r_out_z,
            tier0_z0_z: z0_z,
            tier0_tps_z: tps_z,
            tier0_score: t0_score,
            tier2_score: t2_score,
            combined_risk,
            cusum_stat,
            top_markers,
            reasons,
        }
    }
}
