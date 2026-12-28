"""
Unified 4D Analytical Model:
  - Tier-1: UnifiedMultiFactorNAP (per-language 4D nuisance-orthogonal model & generation embedding)
  - Tier-0: Tier0ConditionalBaseline (hierarchical (model, effort, complexity) reasoning & TPS baseline)
  - Stateful: CUSUMDriftMonitor (Page-Hinkley / CUSUM for primed long conversations & gradual swaps)
  - UnifiedPassiveModel: complete serializable bank + joint scoring engine.
"""

from __future__ import annotations

from collections import Counter, defaultdict
from dataclasses import dataclass, field
import json
import math
from typing import Any, Dict, List, Optional, Sequence, Tuple
import numpy as np

from .features import extract_text_vector, feature_dim
from .schema import (
    COMPLEXITY_TIERS,
    CanonicalContext,
    DetectionResult,
    SampleRecord,
    generation_tier,
    infer_generation,
    is_degradation_target,
    normalize_client_family,
    normalize_effort,
    variant_tier,
)


def roc_auc(y_true: Sequence[int], y_score: Sequence[float]) -> float:
    """Exact Mann-Whitney / ROC-AUC with tie-aware average ranks."""
    pairs = sorted(zip(y_score, y_true), key=lambda x: x[0])
    n1 = sum(1 for y in y_true if y == 1)
    n0 = len(y_true) - n1
    if n1 == 0 or n0 == 0:
        return 0.5
    rank_sum = 0.0
    i = 0
    while i < len(pairs):
        j = i
        while j < len(pairs) and pairs[j][0] == pairs[i][0]:
            j += 1
        avg_rank = (i + j + 1) / 2.0
        for k in range(i, j):
            if pairs[k][1] == 1:
                rank_sum += avg_rank
        i = j
    return (rank_sum - n1 * (n1 + 1) / 2.0) / (n1 * n0)


def _mad(vals: Sequence[float], floor: float = 0.05) -> Tuple[float, float]:
    arr = np.asarray(vals, dtype=np.float64)
    med = float(np.median(arr))
    mad = float(np.median(np.abs(arr - med))) * 1.4826
    return med, max(mad, floor)


class UnifiedMultiFactorNAP:
    """
    Per-language 4D Nuisance-Attribute-Projection (Unified-NAP) model.

    Explicitly normalizes and projects out within-model nuisance subspaces across:
      1. Task Complexity (S / M / C)
      2. Reasoning Effort (none / low / medium / high / xhigh / max)
      3. Client Prompt Shell / Interface (bare_api / chat_assistant / agent_codex / subagent)
      4. Client Version drift (when multi-version metadata is present)
      5. Topic / prompt variance (within-cell residuals)
    """

    def __init__(
        self,
        lang: str = "zh",
        nuisance_rank: int = 8,
        scale_floor: float = 0.015,
        w_cplx: float = 1.5,
        w_eff: float = 1.0,
        w_client: float = 1.0,
        w_cli_ver: float = 1.0,
    ) -> None:
        self.lang = lang
        self.nuisance_rank = nuisance_rank
        self.scale_floor = scale_floor
        self.w_cplx = w_cplx
        self.w_eff = w_eff
        self.w_client = w_client
        self.w_cli_ver = w_cli_ver

        self.models: List[str] = []
        self.generations: List[str] = []
        self.mean: Optional[np.ndarray] = None
        self.scale: Optional[np.ndarray] = None
        self.nuisance_basis: Optional[np.ndarray] = None
        self.centroids: Optional[np.ndarray] = None
        self.gen_centroids: Optional[np.ndarray] = None
        # Per-model healthy calibration stats for Anchor-Bank Expected Deficit
        self.deficit_calibration: Dict[str, Dict[str, float]] = {}

    def fit(self, records: Sequence[SampleRecord], chunk_chars: int = 800) -> "UnifiedMultiFactorNAP":
        """Fit Unified-NAP from labeled SampleRecords (filtered to self.lang)."""
        # Slice texts into uniform chunks so response length doesn't confound S vs C
        chunks: List[Dict[str, Any]] = []
        by_cell: Dict[Tuple[str, str, str, str, str, str], List[str]] = defaultdict(list)
        for r in records:
            if r.status != "ok" or not r.text:
                continue
            if r.lang != self.lang:
                continue
            key = (r.model, r.session_id or r.prompt_id or "s0", r.complexity, r.effort, r.client_shell, r.client_version)
            by_cell[key].append(r.text)

        # Match word density across languages (~400-500 words/chunk: 800 chars ZH vs 2400 chars EN)
        eff_chunk_chars = chunk_chars * 3 if self.lang == "en" else chunk_chars
        for (m, sid, tier, eff, sh, cv), texts in by_cell.items():
            buf = "\n".join(texts)
            if len(buf) < eff_chunk_chars:
                vec = extract_text_vector(buf, lang=self.lang)
                if vec is not None and len(buf.strip()) >= 120:
                    chunks.append({"m": m, "sid": sid, "tier": tier, "eff": eff, "sh": sh, "cv": cv, "x": vec})
            else:
                # Cap chunks per cell (<= 3) so one unusually long response cannot dominate model centroids
                n_avail = (len(buf) - eff_chunk_chars) // eff_chunk_chars + 1
                starts = [int(x) for x in np.linspace(0, len(buf) - eff_chunk_chars, min(n_avail, 3))]
                for i in starts:
                    vec = extract_text_vector(buf[i : i + eff_chunk_chars], lang=self.lang)
                    if vec is not None:
                        chunks.append({"m": m, "sid": sid, "tier": tier, "eff": eff, "sh": sh, "cv": cv, "x": vec})

        self.models = sorted({c["m"] for c in chunks})
        if len(self.models) < 2:
            raise ValueError(f"UnifiedMultiFactorNAP(lang={self.lang}) requires >= 2 models, found {self.models}")

        # 1. Complexity-balanced global standardization with variance shrinkage floor
        bal_rows = []
        for m in self.models:
            for tier in COMPLEXITY_TIERS:
                sub = [c["x"] for c in chunks if c["m"] == m and c["tier"] == tier]
                if sub:
                    arr = np.vstack(sub)
                    idx = np.linspace(0, len(arr) - 1, min(len(arr), 50), dtype=int)
                    bal_rows.append(arr[idx])
        bal_X = np.vstack(bal_rows)
        self.mean = bal_X.mean(axis=0)
        self.scale = np.sqrt(bal_X.var(axis=0) + self.scale_floor ** 2)

        def z_of(sub_chunks: Sequence[Dict[str, Any]]) -> np.ndarray:
            return (np.vstack([c["x"] for c in sub_chunks]) - self.mean) / self.scale

        # 2. Construct balanced multi-factor within-model nuisance matrix
        # Always include full within-model residuals (captures topic/prompt + natural factor variance),
        # plus moderate explicit complexity/effort/client shifts for robustness on unbalanced logs.
        nuis_rows: List[np.ndarray] = []
        for m in self.models:
            msub = [c for c in chunks if c["m"] == m]
            if len(msub) >= 2:
                Zm = z_of(msub)
                idx_m = np.linspace(0, len(Zm) - 1, min(len(Zm), 60), dtype=int)
                nuis_rows.append(Zm[idx_m] - Zm.mean(axis=0, keepdims=True))
            Z_tier: Dict[str, np.ndarray] = {}
            for tier in COMPLEXITY_TIERS:
                tsub = [c for c in msub if c["tier"] == tier]
                if len(tsub) >= 2:
                    Z_tier[tier] = z_of(tsub)
            # (b) Explicit Complexity shifts (moderate weight so topic residuals remain in top SVD!)
            if "S" in Z_tier and "C" in Z_tier:
                d = Z_tier["S"].mean(axis=0) - Z_tier["C"].mean(axis=0)
                nuis_rows.append(np.repeat(d[None, :], max(1, int(round(self.w_cplx * 2))), axis=0))
            if "S" in Z_tier and "M" in Z_tier:
                d = Z_tier["S"].mean(axis=0) - Z_tier["M"].mean(axis=0)
                nuis_rows.append(np.repeat(d[None, :], max(1, int(round(self.w_cplx))), axis=0))
            # (c) Explicit Effort shifts
            eff_groups: Dict[str, List[Dict[str, Any]]] = defaultdict(list)
            for c in msub:
                eff_groups[c["eff"]].append(c)
            eff_keys = [e for e, lst in sorted(eff_groups.items()) if len(lst) >= 3]
            if len(eff_keys) >= 2:
                m_eff_means = [z_of(eff_groups[e]).mean(axis=0) for e in eff_keys]
                grand_eff = np.mean(m_eff_means, axis=0)
                for em in m_eff_means:
                    nuis_rows.append((em - grand_eff)[None, :] * self.w_eff)
            # (d) Explicit Client Shell shifts
            sh_groups: Dict[str, List[Dict[str, Any]]] = defaultdict(list)
            for c in msub:
                sh_groups[c["sh"]].append(c)
            sh_keys = [sh for sh, lst in sorted(sh_groups.items()) if len(lst) >= 3]
            if len(sh_keys) >= 2:
                m_sh_means = [z_of(sh_groups[sh]).mean(axis=0) for sh in sh_keys]
                grand_sh = np.mean(m_sh_means, axis=0)
                for sm in m_sh_means:
                    nuis_rows.append((sm - grand_sh)[None, :] * self.w_client)
            # (e) Explicit CLI Version shifts (when multi-version data exists)
            cv_groups: Dict[str, List[Dict[str, Any]]] = defaultdict(list)
            for c in msub:
                cv_groups[c["cv"]].append(c)
            cv_keys = [cv for cv, lst in sorted(cv_groups.items()) if len(lst) >= 5]
            if len(cv_keys) >= 2:
                mid = cv_keys[len(cv_keys) // 2]
                early = [c for c in msub if c["cv"] < mid]
                late = [c for c in msub if c["cv"] >= mid]
                if len(early) >= 5 and len(late) >= 5:
                    d = z_of(early).mean(axis=0) - z_of(late).mean(axis=0)
                    nuis_rows.append(d[None, :] * self.w_cli_ver)

        if nuis_rows and self.nuisance_rank > 0:
            N_mat = np.vstack(nuis_rows)
            _, _, Vt = np.linalg.svd(N_mat, full_matrices=False)
            rank = min(self.nuisance_rank, Vt.shape[0], max(1, Vt.shape[1] - len(self.models) - 2))
            self.nuisance_basis = Vt[:rank]
        else:
            self.nuisance_basis = np.zeros((0, bal_X.shape[1]), dtype=np.float64)

        # 3. Tier-balanced unit centroids per model & per generation
        centroids = []
        for m in self.models:
            tier_cs = []
            for tier in COMPLEXITY_TIERS:
                tsub = [c for c in chunks if c["m"] == m and c["tier"] == tier]
                if tsub:
                    P = self._project(z_of(tsub))
                    P /= np.maximum(np.linalg.norm(P, axis=1, keepdims=True), 1e-12)
                    tc = P.mean(axis=0)
                    tc /= max(float(np.linalg.norm(tc)), 1e-12)
                    tier_cs.append(tc)
            c_vec = np.mean(tier_cs, axis=0)
            c_vec /= max(float(np.linalg.norm(c_vec)), 1e-12)
            centroids.append(c_vec)
        self.centroids = np.vstack(centroids)

        gen_map: Dict[str, List[np.ndarray]] = defaultdict(list)
        for m, cv in zip(self.models, centroids):
            gen_map[infer_generation(m)].append(cv)
        self.generations = sorted(gen_map.keys())
        gen_cs = []
        for g in self.generations:
            gc = np.mean(gen_map[g], axis=0)
            gc /= max(float(np.linalg.norm(gc)), 1e-12)
            gen_cs.append(gc)
        self.gen_centroids = np.vstack(gen_cs)

        # 4. Calibrate healthy Anchor-Bank Expected Deficit per model
        self.deficit_calibration = {}
        for m in self.models:
            msub = [c["x"] for c in chunks if c["m"] == m]
            # Pool non-overlapping 3-chunk (~2400 char) windows when possible, else single chunks
            pooled = (
                [np.mean(msub[i : i + 3], axis=0) for i in range(0, len(msub) - 2, 3)]
                if len(msub) >= 9
                else msub
            )
            defs = [self.expected_deficit(x, m) for x in pooled]
            med, mad = _mad(defs, floor=0.04)
            self.deficit_calibration[m] = {
                "median": round(med, 5),
                "mad": round(mad, 5),
                "p95": round(float(np.percentile(defs, 95)), 5),
                "n_windows": len(defs),
            }
        return self

    def _project(self, Z: np.ndarray) -> np.ndarray:
        if self.nuisance_basis is not None and self.nuisance_basis.size > 0:
            return Z - (Z @ self.nuisance_basis.T) @ self.nuisance_basis
        return Z

    def embed(self, x: np.ndarray) -> np.ndarray:
        assert self.mean is not None and self.scale is not None
        z = (x - self.mean) / self.scale
        p = self._project(z)
        return p / max(float(np.linalg.norm(p)), 1e-12)

    def raw_cosines(self, x: np.ndarray) -> np.ndarray:
        assert self.centroids is not None
        return self.embed(x) @ self.centroids.T

    def score_models(self, x: np.ndarray) -> Dict[str, float]:
        raw = self.raw_cosines(x)
        mu = float(raw.mean())
        sd = max(float(raw.std()), 1e-12)
        z = (raw - mu) / sd
        return {m: float(z[i]) for i, m in enumerate(self.models)}

    def score_generations(self, x: np.ndarray) -> Dict[str, float]:
        assert self.gen_centroids is not None
        raw = self.embed(x) @ self.gen_centroids.T
        if len(raw) <= 1:
            return {self.generations[0]: 0.0}
        mu = float(raw.mean())
        sd = max(float(raw.std()), 1e-12)
        z = (raw - mu) / sd
        return {g: float(z[i]) for i, g in enumerate(self.generations)}

    def expected_deficit(self, x: np.ndarray, expected_model: str) -> float:
        """
        Directional Anchor-Bank Expected Deficit (Non-Degraded Best-Anchor Dominance):
          max_{m in Degraded(expected)} cos(p, c_m) - max_{m not in Degraded(expected)} cos(p, c_m).
        Respects `astra > sol > terra > luna` + generation hierarchy so if a text sounds
        most like the expected model OR any higher-tier / shared-base model (e.g.
        `6.1-sol -> 6-astra`, `6-sol -> 6-astra`, `6.2-astra -> 6.3-astra`), deficit stays <= 0!
        """
        raw = self.raw_cosines(x)
        if expected_model not in self.models:
            eg = infer_generation(expected_model)
            exp_gen = generation_tier(expected_model)
            if eg in self.generations and self.gen_centroids is not None:
                graw = self.embed(x) @ self.gen_centroids.T
                gi = self.generations.index(eg)
                lower = [
                    graw[j]
                    for j, g in enumerate(self.generations)
                    if j != gi
                    and (
                        exp_gen is None
                        or generation_tier(g) is None
                        or generation_tier(g) < exp_gen - 0.05
                    )
                ]
                non_lower = [
                    graw[j]
                    for j, g in enumerate(self.generations)
                    if j == gi
                    or (
                        exp_gen is not None
                        and generation_tier(g) is not None
                        and generation_tier(g) >= exp_gen - 0.05
                    )
                ]
                return float(max(lower) - max(non_lower)) if lower and non_lower else 0.0
            return 0.0
        idx = self.models.index(expected_model)
        degraded_cands = [
            raw[j]
            for j, m in enumerate(self.models)
            if j != idx and is_degradation_target(expected_model, m)
        ]
        if not degraded_cands:
            # Expected model is already at the bottom capability tier in this bank
            return 0.0
        non_degraded_cands = [
            raw[j]
            for j, m in enumerate(self.models)
            if j == idx or not is_degradation_target(expected_model, m)
        ]
        return float(max(degraded_cands) - max(non_degraded_cands))

    def expected_deficit_z(self, x: np.ndarray, expected_model: str) -> Tuple[float, float]:
        d = self.expected_deficit(x, expected_model)
        if expected_model in self.models and not any(
            is_degradation_target(expected_model, m) for m in self.models if m != expected_model
        ):
            return 0.0, 0.0
        cal = self.deficit_calibration.get(expected_model)
        if not cal:
            z = d / 0.12
        else:
            # Guard against artificially tiny MAD on low-variance calibration sets
            scale = max(cal["mad"], 0.10)
            z = (d - cal["median"]) / scale
        # If expected or a higher-tier/shared-base model STILL beats all strictly degraded
        # competitors (d <= 0.0), cap z strictly below CUSUM allowance_k (1.15) so healthy
        # segments can never accumulate into a false CUSUM alarm.
        if d <= 0.0:
            z = min(z, 0.95)
        return d, float(z)

    def to_dict(self) -> Dict[str, Any]:
        return {
            "lang": self.lang,
            "feature_dim": feature_dim(self.lang),
            "nuisance_rank": self.nuisance_rank,
            "models": self.models,
            "generations": self.generations,
            "mean": self.mean.tolist() if self.mean is not None else [],
            "scale": self.scale.tolist() if self.scale is not None else [],
            "nuisance_basis": self.nuisance_basis.tolist() if self.nuisance_basis is not None else [],
            "centroids": self.centroids.tolist() if self.centroids is not None else [],
            "gen_centroids": self.gen_centroids.tolist() if self.gen_centroids is not None else [],
            "deficit_calibration": self.deficit_calibration,
        }

    @classmethod
    def from_dict(cls, d: Dict[str, Any]) -> "UnifiedMultiFactorNAP":
        obj = cls(lang=d["lang"], nuisance_rank=int(d.get("nuisance_rank", 12)))
        obj.models = list(d["models"])
        obj.generations = list(d["generations"])
        obj.mean = np.asarray(d["mean"], dtype=np.float64)
        obj.scale = np.asarray(d["scale"], dtype=np.float64)
        obj.nuisance_basis = np.asarray(d["nuisance_basis"], dtype=np.float64)
        obj.centroids = np.asarray(d["centroids"], dtype=np.float64)
        obj.gen_centroids = np.asarray(d["gen_centroids"], dtype=np.float64)
        obj.deficit_calibration = dict(d.get("deficit_calibration") or {})
        return obj


class Tier0ConditionalBaseline:
    """
    Hierarchical Tier-0 Telemetry Baseline conditioned on (model, effort, complexity).
    Tracks ONLY verified signals:
      - log1p(reasoning_tokens / output_tokens)
      - zero-reasoning rate (z0_rate)
      - streaming TPS (median & IQR)
    Explicitly EXCLUDES TTFT (proven unreliable under proxy/upstream congestion).
    """

    def __init__(self) -> None:
        self.cells: Dict[str, Dict[str, Any]] = {}

    @staticmethod
    def _cell_keys(model: str, effort: str, complexity: str) -> List[str]:
        return [
            f"{model}|{effort}|{complexity}",
            f"{model}|{effort}|*",
            f"{model}|*|*",
        ]

    def fit(self, records: Sequence[SampleRecord]) -> "Tier0ConditionalBaseline":
        buckets: Dict[str, List[SampleRecord]] = defaultdict(list)
        for r in records:
            if r.status != "ok":
                continue
            for k in self._cell_keys(r.model, r.effort, r.complexity):
                buckets[k].append(r)

        self.cells = {}
        for k, lst in buckets.items():
            r_outs = [math.log1p(r.reasoning_ratio) for r in lst if r.reasoning_ratio is not None]
            z0s = [1.0 if r.reasoning_tokens == 0 else 0.0 for r in lst if r.reasoning_tokens is not None]
            tpss = [r.visible_tps for r in lst if r.visible_tps is not None and r.visible_tps > 0]
            if len(r_outs) < 3 and len(tpss) < 3:
                continue
            entry: Dict[str, Any] = {"n": len(lst)}
            if len(r_outs) >= 3:
                med, mad = _mad(r_outs, floor=0.05)
                entry["log_rout_med"] = round(med, 5)
                entry["log_rout_mad"] = round(mad, 5)
                entry["z0_rate"] = round(float(np.mean(z0s)), 5)
                entry["n_reas"] = len(r_outs)
            if len(tpss) >= 3:
                tmed, tmad = _mad(tpss, floor=1.5)
                entry["tps_p50"] = round(tmed, 2)
                entry["tps_mad"] = round(tmad, 2)
                entry["tps_iqr"] = round(float(np.percentile(tpss, 75) - np.percentile(tpss, 25)), 2)
                entry["n_tps"] = len(tpss)
            self.cells[k] = entry
        return self

    def lookup(self, model: str, effort: str, complexity: str) -> Optional[Dict[str, Any]]:
        for k in self._cell_keys(model, normalize_effort(effort), complexity):
            if k in self.cells:
                return self.cells[k]
        return None

    def score_window(
        self,
        records: Sequence[SampleRecord],
        expected_model: str,
        effort: str,
        complexity: str,
    ) -> Tuple[Optional[float], Optional[float], Optional[float], Optional[float]]:
        """
        Return (r_out_z, z0_z, tps_z, combined_tier0_anomaly).
        Positive combined_tier0_anomaly indicates deviation from expected conditional baseline.
        """
        base = self.lookup(expected_model, effort, complexity)
        if not base or not records:
            return None, None, None, None

        r_out_z: Optional[float] = None
        z0_z: Optional[float] = None
        tps_z: Optional[float] = None
        parts: List[float] = []

        if "log_rout_med" in base:
            obs_r = [math.log1p(r.reasoning_ratio) for r in records if r.reasoning_ratio is not None]
            obs_z0 = [1.0 if r.reasoning_tokens == 0 else 0.0 for r in records if r.reasoning_tokens is not None]
            if obs_r:
                # Standard error scales with sqrt(n) up to cap of 3x so large windows don't over-explode
                scale_n = min(math.sqrt(len(obs_r)), 3.0)
                r_out_z = abs(float(np.median(obs_r)) - base["log_rout_med"]) / max(base["log_rout_mad"], 0.05) * (scale_n / 1.5)
                parts.append(r_out_z)
            if len(obs_z0) >= 3:
                p0 = base["z0_rate"]
                se = math.sqrt(max(p0 * (1.0 - p0), 0.02) / len(obs_z0))
                z0_z = abs(float(np.mean(obs_z0)) - p0) / max(se, 0.05)
                parts.append(0.7 * z0_z)

        if "tps_p50" in base:
            obs_t = [r.visible_tps for r in records if r.visible_tps is not None and r.visible_tps > 0]
            if len(obs_t) >= 2:
                tps_z = abs(float(np.median(obs_t)) - base["tps_p50"]) / max(base["tps_mad"], 1.5)
                parts.append(tps_z)

        if not parts:
            return r_out_z, z0_z, tps_z, None
        return r_out_z, z0_z, tps_z, float(np.mean(parts))

    def to_dict(self) -> Dict[str, Any]:
        return {"cells": self.cells}

    @classmethod
    def from_dict(cls, d: Dict[str, Any]) -> "Tier0ConditionalBaseline":
        obj = cls()
        obj.cells = dict(d.get("cells") or {})
        return obj


@dataclass
class CUSUMDriftMonitor:
    """
    One-sided Page-Hinkley / CUSUM drift monitor.
    Robust under long-context priming where absolute scores may stay near 0
    while relative drift shifts upward consistently across windows.
    """

    allowance_k: float = 1.30
    threshold_h: float = 5.5
    baseline_ema_alpha: float = 0.05
    state: float = 0.0
    baseline_mean: Optional[float] = None
    n_obs: int = 0

    def update(self, score: float, adapt_baseline: bool = False) -> Tuple[float, bool]:
        self.n_obs += 1
        if self.baseline_mean is None:
            self.baseline_mean = score
        centered = score - self.baseline_mean if adapt_baseline else score
        delta = centered - self.allowance_k
        base = self.state * 0.70 if centered <= 0.0 else self.state
        self.state = min(self.threshold_h + 6.5, max(0.0, base + delta))
        if adapt_baseline and self.state < self.threshold_h * 0.5:
            self.baseline_mean = (1.0 - self.baseline_ema_alpha) * self.baseline_mean + self.baseline_ema_alpha * score
        alert = self.state >= self.threshold_h and delta > 0.0
        return self.state, alert

    def decay_for_gap(self, gap_days: int) -> None:
        if gap_days >= 2:
            self.state = max(0.0, self.state - (gap_days - 1) * 1.5)

    def reset(self) -> None:
        self.state = 0.0
        self.n_obs = 0


class UnifiedPassiveModel:
    """
    Complete serializable 4D Unified Passive Fingerprint Bank & Scoring Engine.
    Contains:
      - Per-language Tier-1 UnifiedMultiFactorNAP ('zh', 'en')
      - Tier-0 Conditional Telemetry Baseline ((model, effort, complexity) -> r/out, z0%, TPS)
      - Metadata & calibration provenance.
    """

    SCHEMA_VERSION = "passive-modeltrace/unified-4d-v1"

    def __init__(self) -> None:
        self.tier1: Dict[str, UnifiedMultiFactorNAP] = {}
        self.tier0: Tier0ConditionalBaseline = Tier0ConditionalBaseline()
        self.metadata: Dict[str, Any] = {}

    @property
    def models(self) -> List[str]:
        ms = set()
        for t1 in self.tier1.values():
            ms.update(t1.models)
        return sorted(ms)

    def fit(
        self,
        records: Sequence[SampleRecord],
        *,
        nuisance_rank: int = 8,
        chunk_chars: int = 800,
        metadata: Optional[Dict[str, Any]] = None,
    ) -> "UnifiedPassiveModel":
        ok_recs = [r for r in records if r.status == "ok"]
        self.tier1 = {}
        for lg in ("zh", "en"):
            lg_recs = [r for r in ok_recs if r.lang == lg and len(r.text.strip()) >= 80]
            lg_models = {r.model for r in lg_recs}
            if len(lg_models) >= 2:
                self.tier1[lg] = UnifiedMultiFactorNAP(
                    lang=lg, nuisance_rank=nuisance_rank
                ).fit(lg_recs, chunk_chars=chunk_chars)

        self.tier0 = Tier0ConditionalBaseline().fit(ok_recs)
        self.metadata = {
            "schema": self.SCHEMA_VERSION,
            "n_records": len(ok_recs),
            "langs_available": sorted(self.tier1.keys()),
            "models": self.models,
            "model_counts": dict(Counter(r.model for r in ok_recs)),
            "effort_counts": dict(Counter(r.effort for r in ok_recs)),
            "shell_counts": dict(Counter(r.client_shell for r in ok_recs)),
            **(metadata or {}),
        }
        return self

    def score_text_and_telemetry(
        self,
        *,
        text_vec: Optional[np.ndarray],
        text_chars: int,
        ctx: CanonicalContext,
        telemetry_records: Optional[Sequence[SampleRecord]] = None,
        cusum: Optional[CUSUMDriftMonitor] = None,
        min_chars: int = 600,
    ) -> DetectionResult:
        c = ctx.normalized()
        reasons: List[str] = []

        # Tier-1 pure linguistic scoring
        t1 = self.tier1.get(c.lang)
        model_scores: Dict[str, float] = {}
        gen_scores: Dict[str, float] = {}
        top_model = "unknown"
        top_gen = "unknown"
        deficit: Optional[float] = None
        deficit_z: Optional[float] = None
        has_t1 = t1 is not None and text_vec is not None and text_chars >= min_chars

        if has_t1:
            assert t1 is not None and text_vec is not None
            model_scores = t1.score_models(text_vec)
            gen_scores = t1.score_generations(text_vec)
            top_model = max(model_scores, key=model_scores.get)
            top_gen = max(gen_scores, key=gen_scores.get)
            if c.expected_model:
                deficit, deficit_z = t1.expected_deficit_z(text_vec, c.expected_model)
                if deficit_z >= 2.2:
                    reasons.append(
                        f"Tier1 linguistic drift: deficit={deficit:+.3f} (z={deficit_z:+.2f}), top={top_model} ({top_gen})"
                    )
        elif text_chars < min_chars:
            reasons.append(f"Tier1 waiting for text window ({text_chars}/{min_chars} chars)")
        elif t1 is None:
            reasons.append(f"Tier1 bank missing language '{c.lang}'")

        # Tier-0 conditional telemetry scoring
        r_out_z = z0_z = tps_z = t0_score = None
        if telemetry_records and c.expected_model:
            r_out_z, z0_z, tps_z, t0_score = self.tier0.score_window(
                telemetry_records, c.expected_model, c.effort, c.complexity
            )
            if t0_score is not None and t0_score >= 2.5:
                reasons.append(
                    f"Tier0 telemetry drift (z={t0_score:.2f}: r/out_z={r_out_z}, z0_z={z0_z}, tps_z={tps_z})"
                )

        # Tier-2 optional agent tool bug rate (weight = 0 when zero tool calls!)
        t2_score: Optional[float] = None
        if telemetry_records:
            tot_tools = sum(r.n_tools for r in telemetry_records)
            tot_bugs = sum(r.n_tool_bugs for r in telemetry_records)
            if tot_tools >= 15:
                bug_rate = tot_bugs / float(tot_tools)
                # Baseline ~3.3% true bug rate; >7% raises soft risk
                t2_score = max(0.0, (bug_rate - 0.035) / 0.02)
                if t2_score >= 2.0:
                    reasons.append(f"Tier2 elevated agent tool bug rate: {100*bug_rate:.1f}% ({tot_bugs}/{tot_tools})")

        # Independent-detector fusion: a non-firing secondary tier (e.g. z0=0% when a
        # swapped model still emits reasoning tokens) must never dilute a strong Tier-1 signal!
        active_signals: List[float] = []
        if deficit_z is not None:
            w1 = 1.0 if text_chars >= 1800 else 0.92
            active_signals.append(w1 * max(0.0, deficit_z))
        if t0_score is not None:
            w0 = 1.0 if c.effort != "none" else 0.85
            active_signals.append(w0 * max(0.0, t0_score))
        if t2_score is not None and (active_signals or t2_score >= 2.0):
            active_signals.append(0.85 * max(0.0, t2_score))

        active_signals.sort(reverse=True)
        den = 1.0 if active_signals else 0.0
        if active_signals:
            primary = active_signals[0]
            boost = (
                0.20 * (active_signals[1] - 1.5)
                if len(active_signals) >= 2 and primary >= 2.0 and active_signals[1] >= 2.0
                else 0.0
            )
            combined_risk = primary + boost
        else:
            combined_risk = 0.0

        cusum_stat: Optional[float] = None
        cusum_alert = False
        if cusum is not None and den > 0:
            # Feed SIGNED deficit_z so healthy winning segments (`deficit <= 0.0`) actively clear CUSUM!
            if deficit is not None and deficit_z is not None and deficit <= 0.0:
                signed_signal = min(0.0, deficit_z)
            else:
                signed_signal = deficit_z if deficit_z is not None else combined_risk
            if t0_score is not None and t0_score > 2.2:
                signed_signal = max(signed_signal, t0_score)
            if t2_score is not None and t2_score > 2.2:
                signed_signal = max(signed_signal, t2_score)
            cusum_stat, cusum_alert = cusum.update(signed_signal)
            if cusum_alert:
                reasons.append(f"Stateful CUSUM drift triggered (S={cusum_stat:.2f} >= {cusum.threshold_h:.2f})")

        is_deg_top = is_degradation_target(c.expected_model, top_model) if c.expected_model else False
        ev_tier = variant_tier(c.expected_model) if c.expected_model else None
        tv_tier = variant_tier(top_model) if top_model else None
        is_same_tier_top = ev_tier is not None and tv_tier is not None and ev_tier == tv_tier
        warn_risk_thr = 3.3 if is_same_tier_top else 2.8
        warn_def_thr = 0.20 if is_same_tier_top else 0.14
        eff_def = deficit if deficit is not None else 0.0
        deg_min_chars = max(min_chars, 550) if min_chars >= 400 else min_chars
        if den == 0 and not has_t1:
            status = "insufficient_data"
        elif cusum_alert or (
            combined_risk >= 3.5
            and (deficit is None or eff_def >= 0.18)
            and (not has_t1 or text_chars >= deg_min_chars)
        ):
            status = "degraded_suspect"
        elif (
            combined_risk >= warn_risk_thr
            and (deficit is None or eff_def >= warn_def_thr)
            and (not has_t1 or text_chars >= min_chars)
        ) or (
            deficit is not None
            and combined_risk >= 2.6
            and eff_def > 0.22
            and text_chars >= min_chars
            and is_deg_top
            and not is_same_tier_top
        ):
            status = "drift_warning"
        else:
            status = "ok"

        return DetectionResult(
            status=status,
            lang=c.lang,
            expected_model=c.expected_model,
            top_model=top_model,
            top_generation=top_gen,
            expected_generation=infer_generation(c.expected_model) if c.expected_model else "",
            model_scores={k: round(v, 4) for k, v in model_scores.items()},
            generation_scores={k: round(v, 4) for k, v in gen_scores.items()},
            expected_deficit=round(deficit, 4) if deficit is not None else None,
            expected_deficit_z=round(deficit_z, 3) if deficit_z is not None else None,
            text_chars=text_chars,
            tier0_r_out_z=round(r_out_z, 3) if r_out_z is not None else None,
            tier0_z0_z=round(z0_z, 3) if z0_z is not None else None,
            tier0_tps_z=round(tps_z, 3) if tps_z is not None else None,
            tier0_score=round(t0_score, 3) if t0_score is not None else None,
            tier2_score=round(t2_score, 3) if t2_score is not None else None,
            combined_risk=round(combined_risk, 3),
            cusum_stat=round(cusum_stat, 3) if cusum_stat is not None else None,
            reasons=reasons,
        )

    def save(self, path: str) -> None:
        payload = {
            "schema": self.SCHEMA_VERSION,
            "metadata": self.metadata,
            "tier1": {lg: m.to_dict() for lg, m in self.tier1.items()},
            "tier0": self.tier0.to_dict(),
        }
        with open(path, "w", encoding="utf-8") as f:
            json.dump(payload, f, ensure_ascii=False, indent=2)

    @classmethod
    def load(cls, path: str) -> "UnifiedPassiveModel":
        with open(path, "r", encoding="utf-8") as f:
            data = json.load(f)
        obj = cls()
        obj.metadata = dict(data.get("metadata") or {})
        obj.tier1 = {
            lg: UnifiedMultiFactorNAP.from_dict(md)
            for lg, md in (data.get("tier1") or {}).items()
        }
        obj.tier0 = Tier0ConditionalBaseline.from_dict(data.get("tier0") or {})
        return obj
