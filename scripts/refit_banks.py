"""
Refit both fingerprint banks with the 2D directional capability hierarchy
(`astra > sol > terra > luna` + generation) and balanced per-thread sampling:
  1. `banks/unified_bank_v1.json`       — Universal 11-model ZH+EN bank from `calibration_live.jsonl`
  2. `banks/codex_domain_bank_v1.json`  — Codex Domain Bank (pure single-model ZH threads across
                                          all 8 active Codex models + EN & Tier-0 from live exam)
"""

from __future__ import annotations

import datetime
import json
import os
import sqlite3
import sys
from compression import zstd
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from passive_modeltrace.model import UnifiedMultiFactorNAP, UnifiedPassiveModel
from passive_modeltrace.schema import (
    SampleRecord,
    infer_complexity,
    infer_language,
    normalize_effort,
)


def first_rollout_model(rp: str) -> str | None:
    if not rp:
        return None
    clean = rp[4:] if rp.startswith("\\\\?\\") else rp
    path = clean if os.path.exists(clean) else (clean + ".zst" if os.path.exists(clean + ".zst") else None)
    if not path:
        return None
    opener = (lambda p: zstd.open(p, "rb")) if path.endswith(".zst") else (lambda p: open(p, "rb"))
    try:
        with opener(path) as f:
            seen = 0
            for line in f:
                seen += len(line)
                if b'"type":"turn_context"' in line:
                    idx = line.find(b'"model":"')
                    if idx != -1:
                        end = line.find(b'"', idx + 9)
                        if end != -1:
                            return line[idx + 9 : end].decode("utf-8", "ignore")
                if seen > 512 * 1024:
                    break
    except Exception:
        return None
    return None


def refit_universal_bank() -> UnifiedPassiveModel:
    calib_path = ROOT / "raw_runs" / "calibration_live.jsonl"
    recs: list[SampleRecord] = []
    with open(calib_path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            recs.append(SampleRecord.from_dict(json.loads(line)))
    bank = UnifiedPassiveModel().fit(
        recs,
        nuisance_rank=8,
        chunk_chars=800,
        metadata={
            "source": "live-orthogonal-11models-directional-v2",
            "source_files": ["orthogonal_calibration_v1.jsonl"],
            "hierarchy": "astra > sol > terra > luna",
        },
    )
    out = ROOT / "banks" / "unified_bank_v1.json"
    bank.save(str(out))
    print(f"[OK] Saved universal bank -> {out} ({len(bank.models)} models)")
    for lg, t1 in bank.tier1.items():
        print(f"  [{lg}] {len(t1.models)} models")
        for m, cal in t1.deficit_calibration.items():
            print(f"    {m:15s}: med={cal['median']:+.4f} mad={cal['mad']:.4f} p95={cal['p95']:+.4f} n={cal['n_windows']}")
    return bank


def refit_codex_domain_bank(universal_bank: UnifiedPassiveModel) -> None:
    codex_dir = Path(os.environ.get("CODEX_HOME") or os.path.expanduser("~/.codex"))
    st_path = codex_dir / "state_5.sqlite"
    th_path = codex_dir / "thread_history_1.sqlite"
    if not st_path.exists() or not th_path.exists():
        print(f"[SKIP] Codex DB not found at {codex_dir}")
        return

    st_con = sqlite3.connect(str(st_path))
    th_con = sqlite3.connect(str(th_path))
    dec23_s = int(
        datetime.datetime(
            2026, 12, 23, 0, 0, tzinfo=datetime.timezone(datetime.timedelta(hours=8))
        ).timestamp()
    )

    targets = [
        "gpt-5.6-luna",
        "gpt-5.6-sol",
        "gpt-6-astra",
        "gpt-6-sol",
        "gpt-6.1-sol",
        "gpt-6.2-astra",
        "gpt-6.2-sol",
        "gpt-6.3-astra",
    ]
    records: list[SampleRecord] = []
    skipped_switched = 0

    for m in targets:
        if m == "gpt-6.3-astra":
            threads = st_con.execute(
                "SELECT id, reasoning_effort, COALESCE(rollout_path,''), created_at, updated_at "
                "FROM threads WHERE model = ? AND updated_at < ? ORDER BY updated_at DESC LIMIT 160",
                (m, dec23_s),
            ).fetchall()
        else:
            threads = st_con.execute(
                "SELECT id, reasoning_effort, COALESCE(rollout_path,''), created_at, updated_at "
                "FROM threads WHERE model = ? ORDER BY updated_at DESC LIMIT 160",
                (m,),
            ).fetchall()

        used = 0
        for tid, eff, rp, cat, uat in threads:
            if used >= 60:
                break
            # Skip multi-day threads that manually switched models mid-thread so centroids stay 100% pure!
            if (uat - cat) >= 43200:
                fm = first_rollout_model(rp)
                if fm and fm != m:
                    skipped_switched += 1
                    continue

            rows = th_con.execute(
                "SELECT item_json FROM thread_items WHERE thread_id = ? AND item_type = 'agentMessage' "
                "ORDER BY rollout_ordinal ASC LIMIT 80",
                (tid,),
            ).fetchall()
            texts, tot = [], 0
            for (ij,) in rows:
                try:
                    txt = json.loads(ij).get("text") or ""
                except Exception:
                    continue
                if txt.strip():
                    texts.append(txt)
                    tot += len(txt)
                    if tot >= 8000:
                        break
            if tot < 300:
                continue
            full = "\n".join(texts)[:8000]
            if infer_language(full) != "zh":
                continue
            used += 1
            records.append(
                SampleRecord(
                    model=m,
                    session_id=tid,
                    prompt_id=tid,
                    text=full,
                    lang="zh",
                    complexity=infer_complexity(text_chars=len(full)),
                    effort=normalize_effort(eff),
                    client_shell="agent_codex",
                    client_version="codex",
                    status="ok",
                )
            )
        print(f"  sampled {m:15s}: {used:2d} pure zh threads")

    print(f"  (excluded {skipped_switched} mixed-model multi-day threads from training centroids)")
    zh_nap = UnifiedMultiFactorNAP(lang="zh", nuisance_rank=8).fit(records, chunk_chars=800)

    domain_bank = UnifiedPassiveModel()
    domain_bank.tier1 = {"zh": zh_nap}
    if "en" in universal_bank.tier1:
        domain_bank.tier1["en"] = universal_bank.tier1["en"]
    domain_bank.tier0 = universal_bank.tier0
    domain_bank.metadata = {
        "schema": UnifiedPassiveModel.SCHEMA_VERSION,
        "source": "codex-domain-8models-pure-directional-v2",
        "en_source": "live-orthogonal-11models-directional-v2",
        "hierarchy": "astra > sol > terra > luna",
        "n_zh_threads": len(records),
        "zh_models": zh_nap.models,
        "en_models": domain_bank.tier1["en"].models if "en" in domain_bank.tier1 else [],
    }
    out = ROOT / "banks" / "codex_domain_bank_v1.json"
    domain_bank.save(str(out))
    print(f"\n[OK] Saved Codex domain bank -> {out}")
    for m, cal in zh_nap.deficit_calibration.items():
        print(f"  {m:15s}: med={cal['median']:+.4f} mad={cal['mad']:.4f} p95={cal['p95']:+.4f} n_win={cal['n_windows']}")


if __name__ == "__main__":
    ub = refit_universal_bank()
    refit_codex_domain_bank(ub)
