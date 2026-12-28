"""
High-Level Detectors:
  1. StreamingPassiveDetector: zero-raw-text-retention streaming monitor for live user traffic / gateways.
  2. OfflineAuditDetector: audit saved text, markdown reports, JSONL sessions, or Codex SQLite databases.
"""

from __future__ import annotations

from collections import defaultdict
import json
import os
import sqlite3
from typing import Dict, Iterable, List, Optional, Sequence, Tuple
import numpy as np

from .features import StreamingTextCounter, extract_text_vector
from .model import CUSUMDriftMonitor, UnifiedPassiveModel
from .schema import (
    CanonicalContext,
    DetectionResult,
    SampleRecord,
    infer_complexity,
    infer_language,
    normalize_client_family,
    normalize_effort,
)


class StreamingPassiveDetector:
    """
    Zero-privacy-retention streaming detector.
    Feed SSE text deltas incrementally via `feed_delta()` and optional per-turn usage
    via `end_turn()`. Raw user text is NEVER stored — only 364 integer counters + tiny
    <= 16-char boundary carry are held in memory and reset after every emitted window.
    """

    def __init__(
        self,
        model: UnifiedPassiveModel,
        *,
        window_chars: int = 2400,
        min_chars_for_emit: int = 800,
        cusum_allowance: float = 0.6,
        cusum_threshold: float = 4.0,
    ) -> None:
        self.model = model
        self.window_chars = window_chars
        self.min_chars_for_emit = min_chars_for_emit
        self._counters: Dict[str, StreamingTextCounter] = defaultdict(StreamingTextCounter)
        self._telemetry_buf: Dict[str, List[SampleRecord]] = defaultdict(list)
        self._cusums: Dict[str, CUSUMDriftMonitor] = defaultdict(
            lambda: CUSUMDriftMonitor(allowance_k=cusum_allowance, threshold_h=cusum_threshold)
        )

    def feed_delta(
        self,
        stream_key: str,
        delta_text: str,
        *,
        ctx: CanonicalContext,
    ) -> Optional[DetectionResult]:
        """Feed one SSE delta chunk; returns a DetectionResult once `window_chars` is reached."""
        counter = self._counters[stream_key]
        counter.feed(delta_text)
        if counter.total_chars >= self.window_chars:
            return self.flush(stream_key, ctx=ctx)
        return None

    def end_turn(
        self,
        stream_key: str,
        *,
        ctx: CanonicalContext,
        input_tokens: Optional[int] = None,
        output_tokens: Optional[int] = None,
        reasoning_tokens: Optional[int] = None,
        duration_ms: Optional[float] = None,
        first_token_ms: Optional[float] = None,
        n_tools: int = 0,
        n_tool_bugs: int = 0,
        force_emit: bool = False,
    ) -> Optional[DetectionResult]:
        """Mark turn boundary, attach optional Tier-0/Tier-2 numbers (NO text stored), and emit if ready."""
        counter = self._counters[stream_key]
        counter.finish_turn()
        c = ctx.normalized()
        self._telemetry_buf[stream_key].append(
            SampleRecord(
                model=c.expected_model,
                text="",
                effort=c.effort,
                complexity=c.complexity,
                client_shell=c.client_family,
                lang=counter.detected_lang(),
                input_tokens=input_tokens,
                output_tokens=output_tokens,
                reasoning_tokens=reasoning_tokens,
                duration_ms=duration_ms,
                first_token_ms=first_token_ms,
                n_tools=n_tools,
                n_tool_bugs=n_tool_bugs,
            )
        )
        if force_emit or counter.total_chars >= self.window_chars:
            return self.flush(stream_key, ctx=ctx)
        return None

    def flush(self, stream_key: str, *, ctx: CanonicalContext) -> DetectionResult:
        """Score accumulated window, update CUSUM, and wipe all counters immediately."""
        counter = self._counters[stream_key]
        counter.finish_turn()
        lang = counter.detected_lang()
        c = ctx.normalized()
        c.lang = lang
        n_chars = counter.total_chars
        vec = counter.to_vector(lang=lang) if n_chars >= 20 else None
        tbuf = self._telemetry_buf.pop(stream_key, [])
        res = self.model.score_text_and_telemetry(
            text_vec=vec,
            text_chars=n_chars,
            ctx=c,
            telemetry_records=tbuf,
            cusum=self._cusums[stream_key],
            min_chars=self.min_chars_for_emit,
        )
        counter.reset()
        return res


class OfflineAuditDetector:
    """Audit arbitrary saved text, markdown reports, JSONL sessions, or Codex SQLite logs."""

    def __init__(self, model: UnifiedPassiveModel) -> None:
        self.model = model

    def detect_text(
        self,
        text: str,
        *,
        expected_model: str = "",
        effort: str = "none",
        complexity: Optional[str] = None,
        client_family: str = "bare_api",
        min_chars: int = 300,
    ) -> DetectionResult:
        lang = infer_language(text)
        cplx = infer_complexity(tier_hint=complexity, text_chars=len(text))
        ctx = CanonicalContext(
            expected_model=expected_model,
            effort=effort,
            complexity=cplx,
            client_family=client_family,
            lang=lang,
        )
        vec = extract_text_vector(text, lang=lang)
        return self.model.score_text_and_telemetry(
            text_vec=vec,
            text_chars=len(text),
            ctx=ctx,
            min_chars=min_chars,
        )

    def detect_records(
        self,
        records: Sequence[SampleRecord],
        *,
        expected_model: str = "",
        window_chars: int = 2400,
    ) -> List[DetectionResult]:
        """Run windowed detection over an ordered sequence of SampleRecords with CUSUM tracking."""
        cusum = CUSUMDriftMonitor()
        counter = StreamingTextCounter()
        tbuf: List[SampleRecord] = []
        results: List[DetectionResult] = []
        last_ctx = CanonicalContext(expected_model=expected_model)

        for r in records:
            if r.status != "ok":
                continue
            counter.feed(r.text)
            counter.finish_turn()
            tbuf.append(r)
            last_ctx = CanonicalContext(
                expected_model=expected_model or r.model,
                effort=r.effort,
                complexity=r.complexity,
                client_family=r.client_shell,
                lang=counter.detected_lang(),
            )
            if counter.total_chars >= window_chars:
                vec = counter.to_vector(lang=last_ctx.lang)
                results.append(
                    self.model.score_text_and_telemetry(
                        text_vec=vec,
                        text_chars=counter.total_chars,
                        ctx=last_ctx,
                        telemetry_records=tbuf,
                        cusum=cusum,
                        min_chars=600,
                    )
                )
                counter.reset()
                tbuf = []

        if counter.total_chars >= 400 or tbuf:
            vec = counter.to_vector(lang=last_ctx.lang) if counter.total_chars >= 20 else None
            results.append(
                self.model.score_text_and_telemetry(
                    text_vec=vec,
                    text_chars=counter.total_chars,
                    ctx=last_ctx,
                    telemetry_records=tbuf,
                    cusum=cusum,
                    min_chars=400,
                )
            )
        return results

    def audit_codex_thread(
        self,
        codex_dir: str,
        thread_id: str,
        *,
        expected_model: str = "",
    ) -> Dict[str, DetectionResult]:
        """Audit a local Codex thread grouped by day directly from thread_history_1.sqlite."""
        from datetime import datetime, timezone, timedelta

        cst = timezone(timedelta(hours=8))
        st_path = os.path.join(codex_dir, "state_5.sqlite")
        th_path = os.path.join(codex_dir, "thread_history_1.sqlite")
        if not expected_model and os.path.exists(st_path):
            st = sqlite3.connect(f"file:{st_path}?mode=ro", uri=True)
            row = st.execute("SELECT model FROM threads WHERE id LIKE ?", (thread_id + "%",)).fetchone()
            st.close()
            if row and row[0]:
                expected_model = row[0]

        con = sqlite3.connect(f"file:{th_path}?mode=ro", uri=True)
        rows = con.execute(
            """
            SELECT created_at_ms, item_json FROM thread_items
            WHERE thread_id LIKE ? AND item_type='agentMessage'
            ORDER BY rollout_ordinal ASC
            """,
            (thread_id + "%",),
        ).fetchall()
        con.close()

        by_day: Dict[str, List[str]] = defaultdict(list)
        for ts_ms, raw in rows:
            day = datetime.fromtimestamp(ts_ms / 1000.0, cst).strftime("%Y-%m-%d")
            txt = (json.loads(raw).get("text") or "").strip()
            if txt:
                by_day[day].append(txt)

        cusum = CUSUMDriftMonitor()
        out: Dict[str, DetectionResult] = {}
        for day in sorted(by_day):
            joined = "\n".join(by_day[day])
            lang = infer_language(joined)
            ctx = CanonicalContext(
                expected_model=expected_model,
                client_family="agent_codex",
                lang=lang,
            )
            vec = extract_text_vector(joined, lang=lang)
            out[day] = self.model.score_text_and_telemetry(
                text_vec=vec,
                text_chars=len(joined),
                ctx=ctx,
                cusum=cusum,
                min_chars=300,
            )
        return out
