"""Unified 4D canonical schema normalizing Model x Complexity x Effort x Client."""

from __future__ import annotations

from dataclasses import dataclass, field, asdict
import re
from typing import Any, Dict, List, Optional

EFFORT_LEVELS = ("none", "low", "medium", "high", "xhigh", "max")
COMPLEXITY_TIERS = ("S", "M", "C")
CLIENT_SHELLS = ("bare_api", "chat_assistant", "agent_codex")
LANG_BUCKETS = ("zh", "en")

_GEN_RE = re.compile(r"^(gpt-\d+(?:\.\d+)?|claude-[a-z]+-\d+(?:-\d+)?|gemini-\d+(?:\.\d+)?)", re.I)

# Capability tier ranking within a model family: astra > sol > terra > luna
VARIANT_TIER_ORDER: Dict[str, int] = {
    "astra": 3,
    "sol": 2,
    "terra": 1,
    "luna": 0,
}


def generation_tier(model_name: str) -> Optional[float]:
    """Parse numeric generation version (e.g. 'gpt-6.3-astra' -> 6.3, 'gpt-6-astra' -> 6.0)."""
    g = infer_generation(model_name)
    for prefix in ("gpt-", "gemini-"):
        if g.startswith(prefix):
            try:
                return float(g[len(prefix) :])
            except ValueError:
                return None
    return None


def variant_tier(model_name: str) -> Optional[int]:
    """Parse capability variant tier: astra (3) > sol (2) > terra (1) > luna (0)."""
    s = (model_name or "").strip().lower()
    if not s:
        return None
    for name, rank in VARIANT_TIER_ORDER.items():
        if f"-{name}" in s or s.endswith(name):
            return rank
    return None


def is_degradation_target(expected_model: str, candidate_model: str) -> bool:
    """
    Return True ONLY when routing `expected_model` -> `candidate_model` represents
    a genuine capability downgrade along the 2D (generation, variant_tier) hierarchy
    where `astra (3) > sol (2) > terra (1) > luna (0)`.

    Examples that return False (NOT degradation):
      - `gpt-6.1-sol -> gpt-6-astra`   (higher variant tier on shared 6.x base)
      - `gpt-6-sol -> gpt-6-astra`     (variant upgrade at same generation)
      - `gpt-6.2-sol -> gpt-6-astra`   (higher variant tier within 6.x)
      - `gpt-6-astra -> gpt-6.1-sol`   (newer generation, 1-tier adjacent shared base)
      - `gpt-6.2-astra -> gpt-6.3-astra` (generation upgrade)
      - `gpt-5.6-luna -> gpt-5.6-terra`  (variant upgrade: terra > luna)

    Examples that return True (TRUE degradation):
      - `gpt-6.3-astra -> gpt-5.6-luna` / `gpt-6-sol` / `gpt-6.1-terra`
      - `gpt-6-astra -> gpt-6-sol` / `gpt-5.6-luna`
      - `gpt-6.1-sol -> gpt-5.6-terra` / `gpt-5.6-luna`
      - `gpt-5.6-terra -> gpt-5.6-luna`
    """
    exp = (expected_model or "").strip().lower()
    cand = (candidate_model or "").strip().lower()
    if not exp or not cand or exp == cand:
        return False
    eg, cg = generation_tier(exp), generation_tier(cand)
    ev, cv = variant_tier(exp), variant_tier(cand)
    if eg is None or cg is None:
        return infer_generation(exp) != infer_generation(cand)
    if ev is not None and cv is not None:
        # Strictly higher variant within the same major family (e.g. 6.1-sol -> 6-astra)
        if cv > ev and cg >= eg - 0.35:
            return False
        # Strictly higher generation with same or higher variant (e.g. 6.2-astra -> 6.3-astra)
        if cg > eg + 0.05 and cv >= ev:
            return False
        # Same generation with same or higher variant (e.g. 6-sol -> 6-astra)
        if abs(cg - eg) <= 0.05 and cv >= ev:
            return False
        # Adjacent 1-tier lower variant but HIGHER generation (e.g. 6-astra -> 6.1-sol, shared base)
        if cv == ev - 1 and cg > eg + 0.05:
            return False
        # Strictly lower variant (at <= same generation, or dropping >= 2 tiers)
        if cv < ev:
            return True
        # Same variant, strictly lower generation
        if cv == ev and cg < eg - 0.05:
            return True
        return False
    return cg < eg - 0.05


def normalize_effort(effort: Optional[str]) -> str:
    """Map client-specific effort aliases into canonical {none,low,medium,high,xhigh,max}."""
    if not effort:
        return "none"
    e = str(effort).strip().lower()
    if e in ("", "null", "none", "off", "disabled", "minimal"):
        return "none"
    if e in ("low", "l"):
        return "low"
    if e in ("medium", "med", "m", "default"):
        return "medium"
    if e in ("high", "h"):
        return "high"
    if e in ("xhigh", "extra_high", "extra-high", "xh"):
        return "xhigh"
    if e in ("max", "ultra", "highest", "maximum"):
        return "max"
    return "medium"


def infer_complexity(
    *,
    tier_hint: Optional[str] = None,
    n_tools: int = 0,
    n_steps: int = 1,
    output_tokens: int = 0,
    text_chars: int = 0,
) -> str:
    """
    Client-agnostic complexity proxy (S / M / C).
    Works identically for zero-tool consumer chat AND multi-step coding agents.
    """
    if tier_hint and str(tier_hint).upper() in COMPLEXITY_TIERS:
        return str(tier_hint).upper()
    if n_tools > 10 or n_steps > 25:
        return "C"
    if n_tools >= 3 or n_steps >= 9:
        return "M"
    # Zero/low tool traffic: fall back to response length / output tokens
    tok = output_tokens if output_tokens > 0 else int(text_chars / 2.5)
    if tok > 1600:
        return "C"
    if tok > 550:
        return "M"
    return "S"


def infer_language(text: str) -> str:
    """Classify text into 'zh' (Chinese or ZH/EN mixed) vs 'en' (pure/dominant English)."""
    if not text:
        return "zh"
    cjk = sum(1 for ch in text if "\u4e00" <= ch <= "\u9fff")
    alpha = sum(1 for ch in text if ("a" <= ch <= "z") or ("A" <= ch <= "Z"))
    total_lang = cjk + alpha
    if total_lang == 0:
        return "zh"
    # Even 10% CJK characters indicates Chinese-dominant or Chinese technical prose
    return "zh" if (cjk / total_lang) >= 0.10 else "en"


def infer_generation(model_name: str) -> str:
    """Extract model generation family (e.g. 'gpt-6.3-astra' -> 'gpt-6.3', 'gpt-5.6-luna' -> 'gpt-5.6')."""
    if not model_name:
        return "unknown"
    m = _GEN_RE.match(model_name.strip().lower())
    return m.group(1) if m else model_name.strip().lower()


def normalize_client_family(client: Optional[str]) -> str:
    """Normalize heterogeneous client/User-Agent/shell strings into stable family buckets."""
    if not client:
        return "bare_api"
    s = str(client).strip().lower()
    if s in CLIENT_SHELLS:
        return s
    if s.startswith("{") and "subagent" in s:
        return "subagent"
    if "codex" in s or s in ("vscode", "cli", "exec"):
        return "agent_codex"
    if "ai-sdk" in s or "node" in s or "python" in s or "curl" in s or "http" in s:
        return "bare_api"
    if "chat" in s or "orca" in s or "openclaw" in s or "opencode" in s or "t3" in s:
        return "chat_assistant"
    return s.split("/", 1)[0][:32]


@dataclass
class CanonicalContext:
    expected_model: str = ""
    effort: str = "none"
    complexity: str = "S"
    client_family: str = "bare_api"
    client_version: str = "unknown"
    lang: str = "zh"

    def normalized(self) -> "CanonicalContext":
        return CanonicalContext(
            expected_model=self.expected_model.strip(),
            effort=normalize_effort(self.effort),
            complexity=self.complexity.upper() if self.complexity.upper() in COMPLEXITY_TIERS else "S",
            client_family=normalize_client_family(self.client_family),
            client_version=self.client_version or "unknown",
            lang="en" if self.lang == "en" else "zh",
        )


@dataclass
class SampleRecord:
    """Single canonical observation (usable for calibration, offline audit, or live telemetry)."""

    model: str
    text: str
    effort: str = "none"
    complexity: str = "S"
    client_shell: str = "bare_api"
    client_version: str = "live"
    lang: str = ""
    prompt_id: str = ""
    session_id: str = ""
    account_id: str = ""
    # Tier-0 telemetry (optional; None/0 when unavailable, e.g. pure offline text!)
    input_tokens: Optional[int] = None
    output_tokens: Optional[int] = None
    reasoning_tokens: Optional[int] = None
    duration_ms: Optional[float] = None
    first_token_ms: Optional[float] = None
    tps: Optional[float] = None
    # Tier-2 optional agent signals
    n_tools: int = 0
    n_tool_bugs: int = 0
    # Audit metadata
    upstream_response_model: str = ""
    status: str = "ok"
    error: str = ""
    timestamp: str = ""

    def __post_init__(self) -> None:
        self.effort = normalize_effort(self.effort)
        self.client_shell = normalize_client_family(self.client_shell)
        if not self.lang:
            self.lang = infer_language(self.text)
        self.complexity = infer_complexity(
            tier_hint=self.complexity if self.complexity in COMPLEXITY_TIERS else None,
            n_tools=self.n_tools,
            output_tokens=self.output_tokens or 0,
            text_chars=len(self.text),
        )
        if self.tps is None and self.output_tokens and self.duration_ms is not None:
            stream_ms = self.duration_ms - (self.first_token_ms or 0.0)
            vis_tok = max(0, self.output_tokens - (self.reasoning_tokens or 0))
            if stream_ms > 200.0 and vis_tok >= 20:
                self.tps = round(vis_tok * 1000.0 / stream_ms, 2)

    @property
    def visible_tps(self) -> Optional[float]:
        """True visible streaming token/s excluding hidden pre-stream reasoning tokens."""
        if self.output_tokens and self.duration_ms is not None and self.first_token_ms is not None:
            stream_ms = self.duration_ms - self.first_token_ms
            vis_tok = max(0, self.output_tokens - (self.reasoning_tokens or 0))
            if stream_ms > 200.0 and vis_tok >= 20:
                return round(vis_tok * 1000.0 / stream_ms, 2)
        return self.tps

    @property
    def reasoning_ratio(self) -> Optional[float]:
        if self.reasoning_tokens is None or not self.output_tokens or self.output_tokens <= 0:
            return None
        return self.reasoning_tokens / float(self.output_tokens)

    def to_dict(self) -> Dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, d: Dict[str, Any]) -> "SampleRecord":
        valid_keys = cls.__dataclass_fields__.keys()
        filtered = {k: v for k, v in d.items() if k in valid_keys}
        return cls(**filtered)


@dataclass
class DetectionResult:
    """Unified output across Tier-0, Tier-1, Tier-2, and stateful CUSUM drift."""

    status: str  # "ok" | "insufficient_data" | "drift_warning" | "degraded_suspect"
    lang: str
    expected_model: str
    top_model: str
    top_generation: str
    expected_generation: str
    # Tier-1 pure linguistic scores
    model_scores: Dict[str, float] = field(default_factory=dict)
    generation_scores: Dict[str, float] = field(default_factory=dict)
    expected_deficit: Optional[float] = None  # >0 means another anchor fits better than expected
    expected_deficit_z: Optional[float] = None  # standardized vs healthy baseline
    text_chars: int = 0
    # Tier-0 conditional telemetry z-scores (None if unavailable)
    tier0_r_out_z: Optional[float] = None
    tier0_z0_z: Optional[float] = None
    tier0_tps_z: Optional[float] = None
    tier0_score: Optional[float] = None
    # Tier-2 optional agent score
    tier2_score: Optional[float] = None
    # Combined risk & stateful drift
    combined_risk: float = 0.0
    cusum_stat: Optional[float] = None
    reasons: List[str] = field(default_factory=list)

    def to_dict(self) -> Dict[str, Any]:
        return asdict(self)
