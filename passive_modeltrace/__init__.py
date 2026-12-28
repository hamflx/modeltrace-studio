"""Passive ModelTrace: 4D-normalized passive LLM fingerprinting & degradation detection."""

from .schema import (
    EFFORT_LEVELS,
    COMPLEXITY_TIERS,
    CLIENT_SHELLS,
    CanonicalContext,
    SampleRecord,
    DetectionResult,
    normalize_effort,
    infer_complexity,
    infer_language,
    infer_generation,
    normalize_client_family,
)
from .features import (
    StreamingTextCounter,
    extract_text_vector,
    feature_dim,
)
from .model import (
    UnifiedMultiFactorNAP,
    Tier0ConditionalBaseline,
    CUSUMDriftMonitor,
    UnifiedPassiveModel,
)
from .detector import (
    StreamingPassiveDetector,
    OfflineAuditDetector,
)

__all__ = [
    "EFFORT_LEVELS",
    "COMPLEXITY_TIERS",
    "CLIENT_SHELLS",
    "CanonicalContext",
    "SampleRecord",
    "DetectionResult",
    "normalize_effort",
    "infer_complexity",
    "infer_language",
    "infer_generation",
    "normalize_client_family",
    "StreamingTextCounter",
    "extract_text_vector",
    "feature_dim",
    "UnifiedMultiFactorNAP",
    "Tier0ConditionalBaseline",
    "CUSUMDriftMonitor",
    "UnifiedPassiveModel",
    "StreamingPassiveDetector",
    "OfflineAuditDetector",
]
