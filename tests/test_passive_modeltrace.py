import json
import os
import tempfile
import unittest
from collections import Counter
import numpy as np

from passive_modeltrace import (
    CanonicalContext,
    CUSUMDriftMonitor,
    OfflineAuditDetector,
    SampleRecord,
    StreamingPassiveDetector,
    StreamingTextCounter,
    UnifiedPassiveModel,
    extract_text_vector,
    infer_complexity,
    infer_generation,
    infer_language,
    normalize_effort,
)
from passive_modeltrace.prompts import EXAM_PROMPTS, build_calibration_plan


class TestSchemaAndFeatures(unittest.TestCase):
    def test_canonical_normalizers(self):
        self.assertEqual(normalize_effort("ultra"), "max")
        self.assertEqual(normalize_effort("XHIGH"), "xhigh")
        self.assertEqual(normalize_effort(None), "none")
        self.assertEqual(infer_generation("gpt-6.3-astra"), "gpt-6.3")
        self.assertEqual(infer_generation("gpt-5.6-luna"), "gpt-5.6")
        self.assertEqual(infer_complexity(n_tools=0, text_chars=300), "S")
        self.assertEqual(infer_complexity(n_tools=5, text_chars=300), "M")
        self.assertEqual(infer_complexity(n_tools=15, text_chars=300), "C")
        self.assertEqual(infer_language("当前状态稳定，因此无需重启服务。"), "zh")
        self.assertEqual(infer_language("However, in practice it is better to avoid global locks."), "en")

    def test_capability_hierarchy_astra_sol_terra_luna(self):
        from passive_modeltrace.schema import is_degradation_target, variant_tier

        self.assertEqual(variant_tier("gpt-6.3-astra"), 3)
        self.assertEqual(variant_tier("gpt-6.1-sol"), 2)
        self.assertEqual(variant_tier("gpt-6.1-terra"), 1)
        self.assertEqual(variant_tier("gpt-5.6-luna"), 0)

        # Normal / shared-base / upgrade pairs (NOT degradation)
        self.assertFalse(is_degradation_target("gpt-6.1-sol", "gpt-6-astra"))
        self.assertFalse(is_degradation_target("gpt-6-sol", "gpt-6-astra"))
        self.assertFalse(is_degradation_target("gpt-6.2-sol", "gpt-6-astra"))
        self.assertFalse(is_degradation_target("gpt-6-astra", "gpt-6.1-sol"))
        self.assertFalse(is_degradation_target("gpt-6.2-astra", "gpt-6.3-astra"))
        self.assertFalse(is_degradation_target("gpt-5.6-luna", "gpt-5.6-terra"))
        self.assertFalse(is_degradation_target("gpt-5.6-luna", "gpt-5.6-sol"))

        # Genuine downgrades along astra > sol > terra > luna + generation
        self.assertTrue(is_degradation_target("gpt-6.3-astra", "gpt-5.6-luna"))
        self.assertTrue(is_degradation_target("gpt-6-astra", "gpt-6-sol"))
        self.assertTrue(is_degradation_target("gpt-6.1-sol", "gpt-5.6-terra"))
        self.assertTrue(is_degradation_target("gpt-6.1-sol", "gpt-5.6-luna"))
        self.assertTrue(is_degradation_target("gpt-5.6-terra", "gpt-5.6-luna"))
        self.assertTrue(is_degradation_target("gpt-5.6-sol", "gpt-5.6-terra"))

    def test_streaming_counter_bit_for_bit_equivalence_zh_and_en(self):
        zh_text = (
            "当前整体运行平稳，但需要继续观察内存变化。因此我们建议先保留既有配置，"
            "并在随后三天内分别核对关键指标。如果出现异常，则不会直接重启，而是先收集日志。"
            "另外，这里已经排除了网络抖动，目前没有发现数据丢失。"
        )
        en_text = (
            "In practice, it is often better to use an adaptive limit rather than a fixed window. "
            "However, even if the gateway stays healthy, you can still experience tail latency spikes "
            "due to noisy neighbors. Therefore, in order to keep the service stable, we can combine "
            "token buckets with concurrency caps."
        )
        for txt, lg in [(zh_text, "zh"), (en_text, "en")]:
            batch_vec = extract_text_vector(txt, lang=lg)
            self.assertIsNotNone(batch_vec)
            # Feed via tiny adversarial chunk sizes (1, 2, 3, 5 chars) splitting multi-char bigrams!
            for step in (1, 2, 3, 5):
                sc = StreamingTextCounter()
                for i in range(0, len(txt), step):
                    sc.feed(txt[i : i + step])
                sc.finish_turn()
                stream_vec = sc.to_vector(lang=lg)
                np.testing.assert_allclose(batch_vec, stream_vec, atol=1e-12)
                # Verify zero raw-text retention
                self.assertLessEqual(len(sc._zh_tail), 8)
                self.assertEqual(sc._en_pending_word, "")

    def test_orthogonal_plan_balance(self):
        self.assertEqual(len(EXAM_PROMPTS), 18)
        plan90 = build_calibration_plan(["m1"], design="orthogonal90")
        self.assertEqual(len(plan90), 90)
        # Exact balance across every factor!
        self.assertEqual(Counter(t.prompt.lang for t in plan90), {"zh": 45, "en": 45})
        self.assertEqual(Counter(t.prompt.complexity for t in plan90), {"S": 30, "M": 30, "C": 30})
        self.assertEqual(len(set(Counter(t.effort for t in plan90).values())), 1)
        self.assertEqual(len(set(Counter(t.client_shell for t in plan90).values())), 1)
        self.assertEqual(set(Counter(t.prompt.prompt_id for t in plan90).values()), {5})
        # Every (lang, tier, effort, shell) appears exactly once!
        cells = {(t.prompt.lang, t.prompt.complexity, t.effort, t.client_shell) for t in plan90}
        self.assertEqual(len(cells), 90)

        plan_full = build_calibration_plan(["m1"], design="full")
        self.assertEqual(len(plan_full), 270)
        plan30 = build_calibration_plan(["m1"], design="compact30")
        self.assertEqual(len(plan30), 30)
        keys30 = {t.cell_key for t in plan30}
        keys90 = {t.cell_key for t in plan90}
        keys270 = {t.cell_key for t in plan_full}
        self.assertTrue(keys30.issubset(keys90))
        self.assertTrue(keys90.issubset(keys270))


class TestUnifiedModelAndDetectors(unittest.TestCase):
    def _make_synthetic_records(self):
        # Model A ("gpt-6.3-astra"): prefers 已/均/对/时，/后，, low reasoning on simple
        # Model B ("gpt-5.6-luna"): prefers 当前/因此/但/以及/。当, high reasoning on simple
        # Model C ("gpt-6-astra"): intermediate style
        recs = []
        base_a = "这里已分别完成检查，均无异常。对全部节点检查后，服务状态稳定。运行时，各项指标均正常。已确认没有错误。"
        base_b = "当前整体运行平稳，但仍需要观察。因此建议持续跟踪以及记录变化。当前没有中断，但是波动较大。当前状态如此。"
        base_c = "目前所有流程都可以正常执行，另外需要注意边界条件。由于负载较高，所以建议先分批观察，然后再决定是否调整。"
        # Complexity variation injected into ALL models equally!
        cplx_addon = {"S": "简单来说就是这样。", "M": "从多个方面来看，还需要注意细节。", "C": "进一步深入推导，在复杂并发场景下尤其如此。"}
        effs = ["low", "medium", "high", "xhigh", "max"]
        shells = ["bare_api", "chat_assistant", "agent_codex"]

        for model, base, rt_base, tps_base in [
            ("gpt-6.3-astra", base_a, 15, 50.0),
            ("gpt-5.6-luna", base_b, 140, 56.0),
            ("gpt-6-astra", base_c, 70, 45.0),
        ]:
            for idx in range(18):
                tier = ("S", "M", "C")[idx % 3]
                eff = effs[idx % len(effs)]
                sh = shells[idx % len(shells)]
                txt = (base + cplx_addon[tier]) * 6
                recs.append(
                    SampleRecord(
                        model=model,
                        text=txt,
                        effort=eff,
                        complexity=tier,
                        client_shell=sh,
                        lang="zh",
                        prompt_id=f"p{idx}",
                        session_id=f"{model}-s{idx}",
                        input_tokens=500,
                        output_tokens=300,
                        reasoning_tokens=rt_base if tier != "S" or model != "gpt-6.3-astra" else 0,
                        duration_ms=7000.0,
                        first_token_ms=1000.0,
                        tps=tps_base,
                    )
                )
        return recs

    def test_fit_save_load_and_streaming_detection(self):
        recs = self._make_synthetic_records()
        m = UnifiedPassiveModel().fit(recs, nuisance_rank=4, chunk_chars=300)
        self.assertEqual(sorted(m.models), ["gpt-5.6-luna", "gpt-6-astra", "gpt-6.3-astra"])
        self.assertIn("zh", m.tier1)
        self.assertGreater(len(m.tier0.cells), 5)

        with tempfile.TemporaryDirectory() as td:
            bank_path = os.path.join(td, "bank.json")
            m.save(bank_path)
            m2 = UnifiedPassiveModel.load(bank_path)

        det = OfflineAuditDetector(m2)
        # Healthy 6.3-astra simple text should match gpt-6.3-astra cleanly
        ok_txt = ("这里已分别完成检查，均无异常。对全部节点检查后，服务状态稳定。运行时，各项指标均正常。已确认没有错误。" * 8)
        r_ok = det.detect_text(ok_txt, expected_model="gpt-6.3-astra", effort="high", complexity="S")
        self.assertEqual(r_ok.top_model, "gpt-6.3-astra")
        self.assertEqual(r_ok.status, "ok")

        # Degraded 5.6-luna simple text fed when expecting 6.3-astra should flag degradation!
        bad_txt = ("当前整体运行平稳，但仍需要观察。因此建议持续跟踪以及记录变化。当前没有中断，但是波动较大。当前状态如此。" * 8)
        r_bad = det.detect_text(bad_txt, expected_model="gpt-6.3-astra", effort="high", complexity="S")
        self.assertEqual(r_bad.top_model, "gpt-5.6-luna")
        self.assertIn(r_bad.status, ("drift_warning", "degraded_suspect"))

        # StreamingPassiveDetector zero-retention CUSUM trigger
        sdet = StreamingPassiveDetector(m2, window_chars=400, min_chars_for_emit=300, cusum_threshold=2.5)
        ctx = CanonicalContext(expected_model="gpt-6.3-astra", effort="high", complexity="S", client_family="chat_assistant")
        alerts = []
        for _ in range(3):
            for i in range(0, len(bad_txt), 37):
                out = sdet.feed_delta("acct-1639", bad_txt[i : i + 37], ctx=ctx)
                if out:
                    alerts.append(out)
            out = sdet.end_turn(
                "acct-1639", ctx=ctx, output_tokens=300, reasoning_tokens=160, duration_ms=6500.0, first_token_ms=1000.0
            )
            if out:
                alerts.append(out)
        self.assertTrue(any(a.status == "degraded_suspect" for a in alerts))

        # Verify CUSUM does not fire on decaying healthy segments & decays across idle gaps
        cm = CUSUMDriftMonitor(allowance_k=1.30, threshold_h=5.5)
        s1, a1 = cm.update(4.5)
        self.assertFalse(a1)
        s2, a2 = cm.update(4.5)
        self.assertTrue(a2)
        s3, a3 = cm.update(0.5)
        self.assertGreaterEqual(s3, 5.5)
        self.assertFalse(a3)
        cm.decay_for_gap(5)
        self.assertLess(cm.state, 1.0)


if __name__ == "__main__":
    unittest.main()
