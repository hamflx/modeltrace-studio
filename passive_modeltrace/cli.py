"""Command-line interface for passive-modeltrace."""

from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
import os
import sys
from typing import Dict, List, Sequence
import numpy as np

from .collector import probe_models_and_efforts, run_orthogonal_collection
from .detector import OfflineAuditDetector
from .features import extract_text_vector
from .model import UnifiedPassiveModel, roc_auc
from .prompts import DEFAULT_EFFORTS, DEFAULT_SHELLS
from .schema import SampleRecord, infer_generation


def _load_records(paths: Sequence[str]) -> List[SampleRecord]:
    recs: List[SampleRecord] = []
    for p in paths:
        with open(p, "r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                recs.append(SampleRecord.from_dict(json.loads(line)))
    return recs


def _cmd_probe(args: argparse.Namespace) -> int:
    api_key = args.api_key or os.environ.get("PASSIVE_MT_API_KEY") or os.environ.get("OPENAI_API_KEY")
    if not api_key:
        print("Error: set --api-key or PASSIVE_MT_API_KEY", file=sys.stderr)
        return 2
    models = [m.strip() for m in args.models.split(",") if m.strip()]
    efforts = [e.strip() for e in args.efforts.split(",") if e.strip()]
    res = probe_models_and_efforts(
        base_url=args.base_url,
        api_key=api_key,
        models=models,
        efforts=efforts,
        api_mode=args.api_mode,
        timeout_sec=args.timeout,
    )
    print(json.dumps(res, ensure_ascii=False, indent=2))
    if args.out:
        with open(args.out, "w", encoding="utf-8") as f:
            json.dump(res, f, ensure_ascii=False, indent=2)
    return 0


def _cmd_collect(args: argparse.Namespace) -> int:
    api_key = args.api_key or os.environ.get("PASSIVE_MT_API_KEY") or os.environ.get("OPENAI_API_KEY")
    if not api_key:
        print("Error: set --api-key or PASSIVE_MT_API_KEY", file=sys.stderr)
        return 2
    models = [m.strip() for m in args.models.split(",") if m.strip()]
    efforts = [e.strip() for e in args.efforts.split(",") if e.strip()]
    shells = [s.strip() for s in args.shells.split(",") if s.strip()]
    langs = [l.strip() for l in args.langs.split(",") if l.strip()]

    model_efforts = None
    if args.probe_file:
        pdata = json.load(open(args.probe_file, "r", encoding="utf-8"))
        model_efforts = {
            m: (pdata[m]["supported_efforts"] or ["none"])
            for m in models
            if m in pdata and pdata[m].get("live")
        }
        models = [m for m in models if m in model_efforts]

    def _on_progress(done: int, total: int, rec: SampleRecord) -> None:
        tag = "OK " if rec.status == "ok" else "ERR"
        rt = f"rt={rec.reasoning_tokens}" if rec.reasoning_tokens is not None else "rt=n/a"
        tps = f"tps={rec.tps}" if rec.tps is not None else "tps=n/a"
        msg = f"[{done:4d}/{total:4d}] {tag} {rec.model:15s} {rec.prompt_id:6s} eff={rec.effort:6s} sh={rec.client_shell:14s} ch={len(rec.text):4d} {rt:8s} {tps}"
        if rec.status != "ok":
            msg += f" :: {rec.error[:90]}"
        print(msg, flush=True)

    stats = run_orthogonal_collection(
        base_url=args.base_url,
        api_key=api_key,
        models=models,
        output_jsonl=args.out,
        design=args.design,
        efforts=efforts,
        model_efforts=model_efforts,
        shells=shells,
        langs=langs,
        api_mode=args.api_mode,
        concurrency=args.concurrency,
        delay_ms=args.delay_ms,
        timeout_sec=args.timeout,
        account_tag=args.account_tag,
        progress_cb=_on_progress,
    )
    print(f"\nCollection summary: {json.dumps(stats, ensure_ascii=False)}")
    return 0


def _cmd_fit(args: argparse.Namespace) -> int:
    recs = _load_records(args.inputs)
    ok_recs = [r for r in recs if r.status == "ok"]
    print(f"Loaded {len(ok_recs)} valid records from {len(args.inputs)} file(s).")
    model = UnifiedPassiveModel().fit(
        ok_recs,
        nuisance_rank=args.nuisance_rank,
        chunk_chars=args.chunk_chars,
        metadata={"source_files": [os.path.basename(p) for p in args.inputs]},
    )
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    model.save(args.out)
    print(f"Saved unified 4D bank -> {args.out}")
    print(f"  Models ({len(model.models)}): {model.models}")
    print(f"  Languages: {sorted(model.tier1.keys())} | Tier-0 cells: {len(model.tier0.cells)}")
    if args.eval:
        _run_cv_diagnostics(ok_recs, nuisance_rank=args.nuisance_rank, chunk_chars=args.chunk_chars)
    return 0


def _run_cv_diagnostics(
    recs: Sequence[SampleRecord],
    *,
    nuisance_rank: int = 12,
    chunk_chars: int = 800,
) -> None:
    """Strict prompt/session-disjoint validation: Cross-Complexity, Cross-Effort, Cross-Shell, & NxN AUC."""
    for lg in ("zh", "en"):
        sub = [r for r in recs if r.status == "ok" and r.lang == lg and len(r.text.strip()) >= 80]
        models = sorted({r.model for r in sub})
        if len(models) < 2:
            continue
        print(f"\n================ VALIDATION REPORT (lang={lg}, n={len(sub)}, models={len(models)}) ================")
        # Split strictly by prompt_id (or session_id) so zero prompt leakage!
        pids = sorted({r.prompt_id or r.session_id for r in sub})
        tr_pids = set(pids[::2])
        te_pids = set(pids[1::2])
        if not tr_pids or not te_pids:
            print("  Not enough distinct prompts/sessions for held-out split.")
            continue

        tr = [r for r in sub if (r.prompt_id or r.session_id) in tr_pids]
        te = [r for r in sub if (r.prompt_id or r.session_id) in te_pids]
        m_cv = UnifiedPassiveModel().fit(tr, nuisance_rank=nuisance_rank, chunk_chars=chunk_chars)
        t1 = m_cv.tier1.get(lg)
        if not t1:
            continue

        # 1. Per-model pooled test accuracy & NxN pairwise AUC
        by_m: Dict[str, List[np.ndarray]] = defaultdict(list)
        for r in te:
            vec = extract_text_vector(r.text, lang=lg)
            if vec is not None:
                by_m[r.model].append(vec)
        # Pool 3 responses (~2400 chars) per model
        pooled_by_m: Dict[str, List[np.ndarray]] = {}
        for m in t1.models:
            xs = by_m.get(m, [])
            pooled_by_m[m] = (
                [np.mean(xs[i : i + 3], axis=0) for i in range(0, len(xs) - 2, 3)]
                if len(xs) >= 6
                else xs
            )

        # Print NxN pairwise ROC-AUC matrix (pooled ~2400 chars)
        print("  [NxN Pairwise ROC-AUC Matrix (held-out prompts, ~2400-char pooled)]")
        hdr = "    " + f"{'Model':15s} | " + " | ".join(f"{m[-6:]:>6s}" for m in t1.models)
        print(hdr)
        for mi in t1.models:
            vals = []
            for mj in t1.models:
                if mi == mj:
                    vals.append("   -- ")
                elif not pooled_by_m[mi] or not pooled_by_m[mj]:
                    vals.append("   n/a")
                else:
                    si = [t1.score_models(x)[mi] - t1.score_models(x)[mj] for x in pooled_by_m[mi]]
                    sj = [t1.score_models(x)[mi] - t1.score_models(x)[mj] for x in pooled_by_m[mj]]
                    vals.append(f"{roc_auc([0]*len(sj) + [1]*len(si), sj + si):6.3f}")
            print(f"    {mi:15s} | " + " | ".join(vals))

        hits = 0
        gen_hits = 0
        tot = 0
        print("  [Held-out prompt/session model classification (~2400-char pooled)]")
        for m in t1.models:
            xs = pooled_by_m[m]
            if not xs:
                continue
            preds = [max(t1.score_models(x).items(), key=lambda kv: kv[1])[0] for x in xs]
            m_hit = sum(1 for p in preds if p == m)
            g_hit = sum(1 for p in preds if infer_generation(p) == infer_generation(m))
            hits += m_hit
            gen_hits += g_hit
            tot += len(xs)
            print(f"    {m:16s} (n={len(xs):3d}) | Exact={100*m_hit/len(xs):5.1f}% | Gen={100*g_hit/len(xs):5.1f}% | top={Counter(preds).most_common(3)}")
        if tot:
            print(f"  OVERALL (n={tot}): Exact={100*hits/tot:.1f}% | Generation={100*gen_hits/tot:.1f}%")

        # 2. Cross-Complexity (Simple 'S' ONLY held-out!)
        s_recs = [r for r in te if r.complexity == "S"]
        if len({r.model for r in s_recs}) >= 2:
            s_hits = 0
            s_gen = 0
            s_tot = 0
            for r in s_recs:
                vec = extract_text_vector(r.text, lang=lg)
                if vec is None:
                    continue
                pred = max(t1.score_models(vec).items(), key=lambda kv: kv[1])[0]
                s_hits += int(pred == r.model)
                s_gen += int(infer_generation(pred) == infer_generation(r.model))
                s_tot += 1
            if s_tot:
                print(f"  [SIMPLE-ONLY (single short reply!) n={s_tot}] Exact={100*s_hits/s_tot:.1f}% | Gen={100*s_gen/s_tot:.1f}%")

        # 3. Cross-Effort (Train ONLY high/xhigh/max -> Test ONLY low/medium!)
        tr_hi = [r for r in sub if r.effort in ("high", "xhigh", "max")]
        te_lo = [r for r in sub if r.effort in ("low", "medium")]
        if len({r.model for r in tr_hi}) >= 2 and len(te_lo) >= 6:
            m_eff = UnifiedPassiveModel().fit(tr_hi, nuisance_rank=nuisance_rank, chunk_chars=chunk_chars)
            t1e = m_eff.tier1.get(lg)
            if t1e:
                e_hits = e_gen = e_tot = 0
                for r in te_lo:
                    vec = extract_text_vector(r.text, lang=lg)
                    if vec is None or r.model not in t1e.models:
                        continue
                    pred = max(t1e.score_models(vec).items(), key=lambda kv: kv[1])[0]
                    e_hits += int(pred == r.model)
                    e_gen += int(infer_generation(pred) == infer_generation(r.model))
                    e_tot += 1
                if e_tot:
                    print(f"  [CROSS-EFFORT (Train high..max -> Test low/med, single reply n={e_tot})] Exact={100*e_hits/e_tot:.1f}% | Gen={100*e_gen/e_tot:.1f}%")

        # 4. Cross-Shell (Train bare_api+chat_assistant -> Test agent_codex!)
        tr_sh = [r for r in sub if r.client_shell in ("bare_api", "chat_assistant")]
        te_sh = [r for r in sub if r.client_shell == "agent_codex"]
        if len({r.model for r in tr_sh}) >= 2 and len(te_sh) >= 6:
            m_sh = UnifiedPassiveModel().fit(tr_sh, nuisance_rank=nuisance_rank, chunk_chars=chunk_chars)
            t1s = m_sh.tier1.get(lg)
            if t1s:
                sh_hits = sh_gen = sh_tot = 0
                for r in te_sh:
                    vec = extract_text_vector(r.text, lang=lg)
                    if vec is None or r.model not in t1s.models:
                        continue
                    pred = max(t1s.score_models(vec).items(), key=lambda kv: kv[1])[0]
                    sh_hits += int(pred == r.model)
                    sh_gen += int(infer_generation(pred) == infer_generation(r.model))
                    sh_tot += 1
                if sh_tot:
                    print(f"  [CROSS-SHELL (Train bare+chat -> Test agent_codex, single reply n={sh_tot})] Exact={100*sh_hits/sh_tot:.1f}% | Gen={100*sh_gen/sh_tot:.1f}%")


def _cmd_detect(args: argparse.Namespace) -> int:
    model = UnifiedPassiveModel.load(args.bank)
    det = OfflineAuditDetector(model)
    if args.jsonl:
        recs = _load_records([args.jsonl])
        res = det.detect_records(recs, expected_model=args.expected_model or "", window_chars=args.window_chars)
        print(json.dumps([r.to_dict() for r in res], ensure_ascii=False, indent=2))
        return 0

    if args.file:
        text = open(args.file, "r", encoding="utf-8").read()
    else:
        text = sys.stdin.read()

    res = det.detect_text(
        text,
        expected_model=args.expected_model or "",
        effort=args.effort,
        complexity=args.complexity,
        client_family=args.client,
        min_chars=args.min_chars,
    )
    print(json.dumps(res.to_dict(), ensure_ascii=False, indent=2))
    return 0


def _cmd_audit_codex(args: argparse.Namespace) -> int:
    model = UnifiedPassiveModel.load(args.bank)
    det = OfflineAuditDetector(model)
    codex_dir = os.path.expanduser(args.codex_dir)
    res = det.audit_codex_thread(codex_dir, args.thread_id, expected_model=args.expected_model or "")
    for day, r in res.items():
        print(
            f"{day} | status={r.status:16s} | top={r.top_model:15s} ({r.top_generation:7s}) "
            f"| def={str(r.expected_deficit):>7s} (z={str(r.expected_deficit_z):>6s}) "
            f"| risk={r.combined_risk:5.2f} | cusum={str(r.cusum_stat):>5s} | chars={r.text_chars}"
        )
    return 0


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="passive-modeltrace", description="Universal 4D Passive Model Fingerprinting & Degradation Detection")
    sub = p.add_subparsers(dest="cmd", required=True)

    sp = sub.add_parser("probe-models", help="Probe which models & reasoning efforts are live on an endpoint")
    sp.add_argument("--base-url", required=True)
    sp.add_argument("--api-key", default="")
    sp.add_argument("--models", required=True, help="Comma-separated model IDs")
    sp.add_argument("--efforts", default=",".join(DEFAULT_EFFORTS))
    sp.add_argument("--api-mode", choices=["responses", "chat"], default="responses")
    sp.add_argument("--timeout", type=float, default=45.0)
    sp.add_argument("--out", default="")
    sp.set_defaults(func=_cmd_probe)

    sc = sub.add_parser("collect", help="Run resumable orthogonal calibration exam against healthy API endpoint")
    sc.add_argument("--base-url", required=True)
    sc.add_argument("--api-key", default="")
    sc.add_argument("--models", required=True, help="Comma-separated model IDs")
    sc.add_argument("--out", required=True, help="Output JSONL checkpoint path")
    sc.add_argument("--design", choices=["orthogonal90", "compact30", "full"], default="orthogonal90")
    sc.add_argument("--efforts", default=",".join(DEFAULT_EFFORTS))
    sc.add_argument("--shells", default=",".join(DEFAULT_SHELLS))
    sc.add_argument("--langs", default="zh,en")
    sc.add_argument("--probe-file", default="", help="Optional JSON from probe-models to restrict per-model efforts")
    sc.add_argument("--api-mode", choices=["responses", "chat"], default="responses")
    sc.add_argument("--concurrency", type=int, default=4)
    sc.add_argument("--delay-ms", type=int, default=200)
    sc.add_argument("--timeout", type=float, default=240.0)
    sc.add_argument("--account-tag", default="")
    sc.set_defaults(func=_cmd_collect)

    sf = sub.add_parser("fit", help="Build unified 4D fingerprint bank from calibration JSONL(s)")
    sf.add_argument("--inputs", nargs="+", required=True)
    sf.add_argument("--out", required=True)
    sf.add_argument("--nuisance-rank", type=int, default=8)
    sf.add_argument("--chunk-chars", type=int, default=800)
    sf.add_argument("--eval", action="store_true", help="Run strict prompt-disjoint & cross-factor validation")
    sf.set_defaults(func=_cmd_fit)

    sd = sub.add_parser("detect", help="Detect model identity & degradation on text file, stdin, or JSONL")
    sd.add_argument("--bank", required=True)
    sd.add_argument("--file", default="")
    sd.add_argument("--jsonl", default="")
    sd.add_argument("--expected-model", default="")
    sd.add_argument("--effort", default="none")
    sd.add_argument("--complexity", default=None)
    sd.add_argument("--client", default="bare_api")
    sd.add_argument("--min-chars", type=int, default=300)
    sd.add_argument("--window-chars", type=int, default=2400)
    sd.set_defaults(func=_cmd_detect)

    sa = sub.add_parser("audit-codex", help="Audit a local Codex thread day-by-day against a unified bank")
    sa.add_argument("--bank", required=True)
    sa.add_argument("--thread-id", required=True)
    sa.add_argument("--codex-dir", default=r"~\.codex")
    sa.add_argument("--expected-model", default="")
    sa.set_defaults(func=_cmd_audit_codex)

    return p


def main(argv: Sequence[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
