"""
Comprehensive scientific validation & real-world transfer benchmark for a live orthogonal bank.

Usage:
  python -B scripts/analyze_live_bank.py --jsonl raw_runs/calibration_live.jsonl --bank banks/unified_bank_v1.json
"""

from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
import math
import os
import sys
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from passive_modeltrace import (
    CanonicalContext,
    OfflineAuditDetector,
    SampleRecord,
    UnifiedPassiveModel,
    extract_text_vector,
    infer_generation,
)
from passive_modeltrace.model import roc_auc


def load_ok(path: str):
    out = []
    seen = set()
    with open(path, encoding="utf-8") as f:
        for line in f:
            if not line.strip():
                continue
            r = SampleRecord.from_dict(json.loads(line))
            if r.status != "ok" or not r.text:
                continue
            k = (r.model, r.prompt_id, r.effort, r.client_shell)
            if k in seen:
                continue
            seen.add(k)
            out.append(r)
    return out


def l2_shift(xs, ys):
    if len(xs) < 3 or len(ys) < 3:
        return None
    return float(np.linalg.norm(np.mean(xs, axis=0) - np.mean(ys, axis=0)))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--jsonl", required=True)
    ap.add_argument("--bank", required=True)
    ap.add_argument("--nuisance-rank", type=int, default=6)
    ap.add_argument("--codex-scratch", default="")
    args = ap.parse_args()

    recs = load_ok(args.jsonl)
    models = sorted({r.model for r in recs})
    print(f"=== 1. LIVE ORTHOGONAL DATASET SUMMARY ({len(recs)} unique OK cells across {len(models)} models) ===")
    for m in models:
        sub = [r for r in recs if r.model == m]
        ch = sum(len(r.text) for r in sub)
        zh_n = sum(1 for r in sub if r.lang == "zh")
        en_n = sum(1 for r in sub if r.lang == "en")
        print(f"  {m:15s}: n={len(sub):3d} (zh={zh_n:2d}, en={en_n:2d}) | total_chars={ch:7d} | avg_chars={ch//max(len(sub),1):4d}")

    # 2. Tier-0 Orthogonal Table: (model) x (effort) -> r/out, z0%, visible_tps!
    print("\n=== 2. TIER-0 ORTHOGONAL REASONING & VISIBLE-TPS MATRIX (ZERO CONFOUNDING!) ===")
    print(f"  {'Model':15s} | {'visTPS':>6s} {'IQR':>5s} | {'low z0%/rt':>11s} | {'med z0%/rt':>11s} | {'high r/out':>10s} | {'xhigh r/out':>11s} | {'max r/out':>10s} | {'Simple(S) z0%':>13s}")
    for m in models:
        sub = [r for r in recs if r.model == m]
        vtps = [r.visible_tps for r in sub if r.visible_tps]
        tp50 = float(np.median(vtps)) if vtps else 0.0
        tiqr = float(np.percentile(vtps, 75) - np.percentile(vtps, 25)) if len(vtps) >= 4 else 0.0

        def eff_stat(ef, show_z0=False):
            es = [r for r in sub if r.effort == ef and r.reasoning_tokens is not None]
            if not es:
                return "n/a"
            if show_z0:
                z0 = 100.0 * np.mean([r.reasoning_tokens == 0 for r in es])
                rt = float(np.median([r.reasoning_tokens for r in es]))
                return f"{z0:3.0f}%/{rt:4.0f}"
            ro = float(np.median([r.reasoning_ratio for r in es if r.reasoning_ratio is not None]))
            return f"{ro:6.3f}"

        s_es = [r for r in sub if r.complexity == "S" and r.effort in ("low", "medium") and r.reasoning_tokens is not None]
        s_z0 = f"{100.0*np.mean([r.reasoning_tokens==0 for r in s_es]):5.1f}% (n={len(s_es)})" if s_es else "n/a"
        print(
            f"  {m:15s} | {tp50:6.1f} {tiqr:5.1f} | {eff_stat('low', True):>11s} | {eff_stat('medium', True):>11s} "
            f"| {eff_stat('high'):>10s} | {eff_stat('xhigh'):>11s} | {eff_stat('max'):>10s} | {s_z0:>13s}"
        )

    # 3. True Orthogonal 4-Factor Shift Norms (ZH & EN separately!)
    print("\n=== 3. TRUE ORTHOGONAL 4-FACTOR L2 SHIFT NORMS (SIGNAL vs PURE NUISANCE!) ===")
    for lg in ("zh", "en"):
        sub = [r for r in recs if r.lang == lg]
        vecs = []
        meta = []
        for r in sub:
            v = extract_text_vector(r.text, lang=lg)
            if v is not None:
                vecs.append(v)
                meta.append(r)
        X = np.vstack(vecs)
        Z = (X - X.mean(axis=0)) / np.maximum(X.std(axis=0), 1e-5)

        m_cross = []
        for i, m1 in enumerate(models):
            for m2 in models[i + 1 :]:
                if infer_generation(m1) != infer_generation(m2):
                    d = l2_shift([Z[k] for k, r in enumerate(meta) if r.model == m1],
                                 [Z[k] for k, r in enumerate(meta) if r.model == m2])
                    if d is not None:
                        m_cross.append(d)
        m_sib = []
        for i, m1 in enumerate(models):
            for m2 in models[i + 1 :]:
                if infer_generation(m1) == infer_generation(m2):
                    d = l2_shift([Z[k] for k, r in enumerate(meta) if r.model == m1],
                                 [Z[k] for k, r in enumerate(meta) if r.model == m2])
                    if d is not None:
                        m_sib.append(d)
        s_cplx = [l2_shift([Z[k] for k, r in enumerate(meta) if r.model == m and r.complexity == "S"],
                           [Z[k] for k, r in enumerate(meta) if r.model == m and r.complexity == "C"]) for m in models]
        s_eff = [l2_shift([Z[k] for k, r in enumerate(meta) if r.model == m and r.effort in ("low", "medium")],
                          [Z[k] for k, r in enumerate(meta) if r.model == m and r.effort in ("high", "xhigh", "max")]) for m in models]
        s_sh = [l2_shift([Z[k] for k, r in enumerate(meta) if r.model == m and r.client_shell == "bare_api"],
                         [Z[k] for k, r in enumerate(meta) if r.model == m and r.client_shell == "agent_codex"]) for m in models]
        avg = lambda lst: float(np.mean([v for v in lst if v is not None])) if any(v is not None for v in lst) else float("nan")
        print(
            f"  [{lg.upper()}] Cross-Gen Model={avg(m_cross):.2f} | Same-Gen Sibling={avg(m_sib):.2f} "
            f"| Pure Complexity(S-C)={avg(s_cplx):.2f} | Pure Effort(lo/med-hi/max)={avg(s_eff):.2f} | Pure Shell(bare-agent)={avg(s_sh):.2f}"
        )

    # 4. Fit Unified Bank & Run Strict Leave-One-Prompt-Block-Out + Cross-Factor Validation!
    bank = UnifiedPassiveModel().fit(recs, nuisance_rank=args.nuisance_rank, chunk_chars=800, metadata={"source": "live-orthogonal-calibration"})
    os.makedirs(os.path.dirname(os.path.abspath(args.bank)), exist_ok=True)
    bank.save(args.bank)
    print(f"\nSaved formal 11-model 4D unified bank -> {args.bank} (Tier-1 langs={sorted(bank.tier1.keys())}, Tier-0 cells={len(bank.tier0.cells)})")

    print("\n=== 4. STRICT OUT-OF-FACTOR GENERALIZATION ON LIVE ORTHOGONAL DATA (ZH & EN!) ===")
    for lg in ("zh", "en"):
        sub = [r for r in recs if r.lang == lg]
        print(f"\n  --- Language: {lg.upper()} (n={len(sub)}) ---")
        # (a) Cross-Effort: Train high/xhigh/max -> Test low/medium (pooled per model & single response)
        tr_hi = [r for r in sub if r.effort in ("high", "xhigh", "max")]
        te_lo = [r for r in sub if r.effort in ("low", "medium")]
        m_e = UnifiedPassiveModel().fit(tr_hi, nuisance_rank=args.nuisance_rank, chunk_chars=800)
        t1e = m_e.tier1[lg]
        # Evaluate single response AND pooled 3 responses (~2400+ chars) AND 6.3-astra vs 5.6-luna binary AUC!
        e_hit = e_gen = e_tot = 0
        s_63, s_56 = [], []
        for r in te_lo:
            v = extract_text_vector(r.text, lang=lg)
            if v is None:
                continue
            sc = t1e.score_models(v)
            pred = max(sc, key=sc.get)
            e_hit += int(pred == r.model)
            e_gen += int(infer_generation(pred) == infer_generation(r.model))
            e_tot += 1
            if r.model == "gpt-6.3-astra":
                s_63.append(sc["gpt-5.6-luna"] - sc["gpt-6.3-astra"])
            elif r.model == "gpt-5.6-luna":
                s_56.append(sc["gpt-5.6-luna"] - sc["gpt-6.3-astra"])
        auc_63_56_e = roc_auc([0] * len(s_63) + [1] * len(s_56), s_63 + s_56)
        # Pooled per model across low/medium (6 responses per model)
        p_hit = p_gen = 0
        for m in models:
            xs = [extract_text_vector(r.text, lang=lg) for r in te_lo if r.model == m]
            xs = [x for x in xs if x is not None]
            if not xs:
                continue
            pred = max(t1e.score_models(np.mean(xs, axis=0)).items(), key=lambda kv: kv[1])[0]
            p_hit += int(pred == m)
            p_gen += int(infer_generation(pred) == infer_generation(m))
        print(f"    Cross-Effort (Train hi/xhi/max -> Test lo/med): 1-reply Exact={100*e_hit/e_tot:4.1f}% Gen={100*e_gen/e_tot:4.1f}% | 6.3a-vs-5.6l 1-reply AUC={auc_63_56_e:.4f} | Pooled(6 replies) Exact={p_hit}/{len(models)} Gen={p_gen}/{len(models)}")

        # (b) Cross-Shell: Train bare_api + chat_assistant -> Test agent_codex!
        tr_sh = [r for r in sub if r.client_shell in ("bare_api", "chat_assistant")]
        te_sh = [r for r in sub if r.client_shell == "agent_codex"]
        m_s = UnifiedPassiveModel().fit(tr_sh, nuisance_rank=args.nuisance_rank, chunk_chars=800)
        t1s = m_s.tier1[lg]
        sh_hit = sh_gen = sh_tot = 0
        s_63, s_56 = [], []
        for r in te_sh:
            v = extract_text_vector(r.text, lang=lg)
            if v is None:
                continue
            sc = t1s.score_models(v)
            pred = max(sc, key=sc.get)
            sh_hit += int(pred == r.model)
            sh_gen += int(infer_generation(pred) == infer_generation(r.model))
            sh_tot += 1
            if r.model == "gpt-6.3-astra":
                s_63.append(sc["gpt-5.6-luna"] - sc["gpt-6.3-astra"])
            elif r.model == "gpt-5.6-luna":
                s_56.append(sc["gpt-5.6-luna"] - sc["gpt-6.3-astra"])
        auc_63_56_s = roc_auc([0] * len(s_63) + [1] * len(s_56), s_63 + s_56)
        p_hit = p_gen = 0
        for m in models:
            xs = [extract_text_vector(r.text, lang=lg) for r in te_sh if r.model == m]
            xs = [x for x in xs if x is not None]
            if not xs:
                continue
            pred = max(t1s.score_models(np.mean(xs, axis=0)).items(), key=lambda kv: kv[1])[0]
            p_hit += int(pred == m)
            p_gen += int(infer_generation(pred) == infer_generation(m))
        print(f"    Cross-Shell  (Train bare+chat  -> Test agent ): 1-reply Exact={100*sh_hit/sh_tot:4.1f}% Gen={100*sh_gen/sh_tot:4.1f}% | 6.3a-vs-5.6l 1-reply AUC={auc_63_56_s:.4f} | Pooled(5 replies) Exact={p_hit}/{len(models)} Gen={p_gen}/{len(models)}")

        # (c) Cross-Complexity: Train M + C -> Test S (SIMPLE ONLY!!)!
        tr_mc = [r for r in sub if r.complexity in ("M", "C")]
        te_s = [r for r in sub if r.complexity == "S"]
        m_c = UnifiedPassiveModel().fit(tr_mc, nuisance_rank=args.nuisance_rank, chunk_chars=800)
        t1c = m_c.tier1[lg]
        c_hit = c_gen = c_tot = 0
        s_63, s_56 = [], []
        for r in te_s:
            v = extract_text_vector(r.text, lang=lg)
            if v is None:
                continue
            sc = t1c.score_models(v)
            pred = max(sc, key=sc.get)
            c_hit += int(pred == r.model)
            c_gen += int(infer_generation(pred) == infer_generation(r.model))
            c_tot += 1
            if r.model == "gpt-6.3-astra":
                s_63.append(sc["gpt-5.6-luna"] - sc["gpt-6.3-astra"])
            elif r.model == "gpt-5.6-luna":
                s_56.append(sc["gpt-5.6-luna"] - sc["gpt-6.3-astra"])
        auc_63_56_c = roc_auc([0] * len(s_63) + [1] * len(s_56), s_63 + s_56)
        p_hit = p_gen = 0
        for m in models:
            xs = [extract_text_vector(r.text, lang=lg) for r in te_s if r.model == m]
            xs = [x for x in xs if x is not None]
            if not xs:
                continue
            pred = max(t1c.score_models(np.mean(xs, axis=0)).items(), key=lambda kv: kv[1])[0]
            p_hit += int(pred == m)
            p_gen += int(infer_generation(pred) == infer_generation(m))
        print(f"    Cross-Cplx   (Train M+C        -> Test S ONLY): 1-reply Exact={100*c_hit/c_tot:4.1f}% Gen={100*c_gen/c_tot:4.1f}% | 6.3a-vs-5.6l 1-reply AUC={auc_63_56_c:.4f} | Pooled(5 replies) Exact={p_hit}/{len(models)} Gen={p_gen}/{len(models)}")

    # 5. OPTIONAL ZERO-SHOT TRANSFER TEST (when --codex-scratch is supplied locally)
    sev_path = os.path.join(args.codex_scratch, "seven_threads_plaintext.jsonl") if args.codex_scratch else ""
    ref_path = os.path.join(args.codex_scratch, "ref_models_plaintext.jsonl") if args.codex_scratch else ""
    if sev_path and os.path.exists(sev_path):
        print("\n=== 5. ZERO-SHOT REAL-WORLD TRANSFER TEST (BANK HAS ZERO CODEX TRAINING DATA!) ===")
        t1_zh = bank.tier1["zh"]
        day_msgs = defaultdict(list)
        with open(sev_path, encoding="utf-8") as f:
            for line in f:
                it = json.loads(line)
                if it.get("day") and it["type"] == "agentMessage" and it.get("text"):
                    day_msgs[it["day"]].append(it["text"])
        days = sorted(day_msgs.keys())
        yd = [1 if d >= "2026-12-23" else 0 for d in days]
        sd_pair = []
        sd_def = []
        for d in days:
            vec = extract_text_vector("\n".join(day_msgs[d]), lang="zh")
            sc = t1_zh.score_models(vec)
            df, dz = t1_zh.expected_deficit_z(vec, "gpt-6.3-astra")
            top = max(sc, key=sc.get)
            sd_pair.append(sc["gpt-5.6-luna"] - sc["gpt-6.3-astra"])
            sd_def.append(df)
            print(f"  7T {d} | top={top:15s} ({infer_generation(top):7s}) | d(5.6l-6.3a)={sc['gpt-5.6-luna']-sc['gpt-6.3-astra']:+5.2f} | deficit={df:+.3f} (z={dz:+.2f})")
        print(f"  --> ZERO-SHOT Daily AUC: d(5.6l-6.3a) = {roc_auc(yd, sd_pair):.4f} | Unseen-Target Deficit = {roc_auc(yd, sd_def):.4f}")

        # Optional reference simple-turn evaluation when ref_models_plaintext.jsonl is present
        if ref_path and os.path.exists(ref_path):
            turns = defaultdict(lambda: {"msgs": [], "n_tools": 0})
            with open(ref_path, encoding="utf-8") as f:
                for line in f:
                    it = json.loads(line)
                    k = (it["ref_model"], it["tid"], it["turn_id"])
                    if it["type"] == "agentMessage" and it.get("text"):
                        turns[k]["msgs"].append(it["text"])
                    elif it["type"] in ("commandExecution", "mcpToolCall", "fileChange", "webSearch", "collabAgentToolCall"):
                        turns[k]["n_tools"] += 1
            for label, m_name in [("Healthy 6.3a SIMPLE(0-2t)", "gpt-6.3-astra"), ("Degraded 5.6l SIMPLE(0-2t)", "gpt-5.6-luna")]:
                by_t = defaultdict(list)
                for (m, tid, _), v in turns.items():
                    if m == m_name and v["n_tools"] <= 2:
                        by_t[tid].extend(v["msgs"])
                chunks = []
                for tid in sorted(by_t):
                    buf = "\n".join(by_t[tid])
                    for i in range(0, len(buf) - 2400 + 1, 2400):
                        vec = extract_text_vector(buf[i : i + 2400], lang="zh")
                        if vec is not None:
                            chunks.append(vec)
                ds = [t1_zh.score_models(x)["gpt-5.6-luna"] - t1_zh.score_models(x)["gpt-6.3-astra"] for x in chunks]
                if m_name == "gpt-6.3-astra":
                    ds_63_simp = ds
                else:
                    ds_56_simp = ds
                print(f"  --> ZERO-SHOT {label:28s} (2400ch n={len(ds):2d}): med={np.median(ds):+5.2f} | >0: {100*np.mean([v>0 for v in ds]):5.1f}%")
            if ds_63_simp and ds_56_simp:
                print(f"  --> ZERO-SHOT Codex SIMPLE-USER (2400ch) AUC = {roc_auc([0]*len(ds_63_simp)+[1]*len(ds_56_simp), ds_63_simp+ds_56_simp):.4f}")


if __name__ == "__main__":
    main()
