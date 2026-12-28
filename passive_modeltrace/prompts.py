"""
Complete Orthogonal Calibration Exam Bank ("统一考卷").

Axes:
  - 18 prompts: 9 Chinese + 9 English, 3 per complexity tier (Simple / Medium / Complex),
    spanning diverse everyday, analytical, and deep engineering topics so NO single domain biases the bank.
  - 5 reasoning efforts: low, medium, high, xhigh, max (plus graceful fallback for non-reasoning models).
  - 3 client prompt shells: bare_api (no system prompt), chat_assistant, agent_codex.

Supported experimental designs:
  - `full`: 18 prompts x 5 efforts x 3 shells = 270 cells / model (complete Cartesian product)
  - `orthogonal90` (default): 2 langs x 3 tiers x 5 efforts x 3 shells = 90 cells / model
      Exact 100% 4-way factorial balance across (lang, tier, effort, shell) using all 18 prompts evenly
      with ZERO pairwise correlation (r = 0.000) between any two nuisance factors!
  - `compact30`: 2 langs x 3 tiers x 5 efforts = 30 cells / model (Latin-square balanced across 3 shells)
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Dict, List, Optional, Sequence, Tuple

CLIENT_SHELL_PROMPTS: Dict[str, Optional[str]] = {
    "bare_api": None,
    "chat_assistant": (
        "You are a helpful, clear, and thoughtful general assistant. "
        "Respond naturally in the same language as the user's request."
    ),
    "agent_codex": (
        "You are a concise, precise technical assistant working in a terminal and IDE workflow. "
        "Be direct, structured, and concrete. Do not add filler or disclaimers. "
        "Respond in the same language as the user's message."
    ),
}

DEFAULT_EFFORTS: Tuple[str, ...] = ("low", "medium", "high", "xhigh", "max")
DEFAULT_SHELLS: Tuple[str, ...] = ("bare_api", "chat_assistant", "agent_codex")


@dataclass(frozen=True)
class ExamPrompt:
    prompt_id: str
    lang: str         # "zh" | "en"
    complexity: str   # "S" | "M" | "C"
    max_output_tokens: int
    user_prompt: str


EXAM_PROMPTS: Tuple[ExamPrompt, ...] = (
    # ================= CHINESE SIMPLE (S: everyday Q&A, concise explanation) =================
    ExamPrompt(
        prompt_id="zh_s1",
        lang="zh",
        complexity="S",
        max_output_tokens=600,
        user_prompt="请用通俗易懂的语言解释一下，为什么傍晚的夕阳和晚霞常常呈现出橙红色，而不是白天的淡蓝色？顺便举两三个生活中类似的光学现象。（篇幅控制在 300～500 字左右）",
    ),
    ExamPrompt(
        prompt_id="zh_s2",
        lang="zh",
        complexity="S",
        max_output_tokens=600,
        user_prompt="家里买了一周份的绿叶菜、番茄和菌菇，怎么放冰箱才能尽量保持新鲜、不蔫不烂？请给一套普通家庭照着就能做的实用建议。（篇幅控制在 300～500 字左右）",
    ),
    ExamPrompt(
        prompt_id="zh_s3",
        lang="zh",
        complexity="S",
        max_output_tokens=600,
        user_prompt="周末带家人去大约 800 公里外的城市玩两天，坐高铁和坐飞机各自有什么优缺点？怎么快速判断是否值得飞？（篇幅控制在 300～500 字左右）",
    ),
    # ================= CHINESE MEDIUM (M: structured trade-off analysis & planning) =================
    ExamPrompt(
        prompt_id="zh_m1",
        lang="zh",
        complexity="M",
        max_output_tokens=1100,
        user_prompt="一个 15 人的跨职能研发团队准备把日常协作从频繁即时会议转向异步文档协作。请分析迁移过程中最容易踩的坑，设计一套可落地的异步评审规范和四周过渡节奏，并说明如何评估迁移是否成功。（篇幅控制在 600～900 字左右）",
    ),
    ExamPrompt(
        prompt_id="zh_m2",
        lang="zh",
        complexity="M",
        max_output_tokens=1100,
        user_prompt="一家原本只做堂食和到店自提的社区精品烘焙店，打算新增“小程序次日预订 + 同城配送”。请从产能排期、损耗控制、包装与客诉风险以及毛利结构四个方面做全面权衡，并给出分阶段试运营方案。（篇幅控制在 600～900 字左右）",
    ),
    ExamPrompt(
        prompt_id="zh_m3",
        lang="zh",
        complexity="M",
        max_output_tokens=1100,
        user_prompt="如果要在单台服务器上做一个内部经营分析看板，每天凌晨批量导入 500 万行订单明细，白天有约 20 个并发分析查询，在 SQLite、PostgreSQL 和 DuckDB 之间应该如何选型？请对比写入、查询延迟、并发锁、备份运维及演进成本。（篇幅控制在 600～900 字左右）",
    ),
    # ================= CHINESE COMPLEX (C: deep multi-constraint engineering & reasoning) =================
    ExamPrompt(
        prompt_id="zh_c1",
        lang="zh",
        complexity="C",
        max_output_tokens=1600,
        user_prompt="线上一个 Go HTTP 反向代理服务在平稳流量下出现以下反常现象：容器 RSS 在一周内阶梯式缓慢上涨但堆内活跃对象并不大，GC 停顿正常，每当上游 TLS 证书轮换或短时闪断时会出现偶发 504 超时并伴随连接数突刺。请系统拆解所有可能的根因假设，给出不中断业务的线上排查顺序、关键观测指标以及满足不变量约束的修复设计。（请保持凝练，控制在 900～1400 字左右）",
    ),
    ExamPrompt(
        prompt_id="zh_c2",
        lang="zh",
        complexity="C",
        max_output_tokens=1600,
        user_prompt="请设计一个跨可用区的幂等账本转账协议，要求在允许局部网络分区、客户端乱序重试、节点间时钟偏差最高 2 秒的前提下，不使用全局两阶段提交锁（2PC）也能保证不重复记账、不出现负余额，并且支持任意时刻的复式记账对账审计。请详细说明状态机、幂等键生命周期、冲突处理和故障恢复边界。（请保持凝练，控制在 900～1400 字左右）",
    ),
    ExamPrompt(
        prompt_id="zh_c3",
        lang="zh",
        complexity="C",
        max_output_tokens=1600,
        user_prompt="一个 Python asyncio 后台任务池同时使用了有界队列、单任务超时取消（wait_for）以及多个协程共享的 SQLite WAL 连接封装。压测时偶发整个 worker 池假死（队列满且无新任务完成），但进程 CPU 接近 0%。请推导可能导致死锁或活锁的完整时序链路，给出可验证的最小复现思路，并重新设计具备取消安全性和背压正确性的状态机。（请保持凝练，控制在 900～1400 字左右）",
    ),
    # ================= ENGLISH SIMPLE (S: everyday Q&A, concise explanation) =================
    ExamPrompt(
        prompt_id="en_s1",
        lang="en",
        complexity="S",
        max_output_tokens=600,
        user_prompt="Explain in plain, everyday terms how active noise-canceling headphones work, why they handle airplane cabin hum much better than sudden human voices, and what trade-offs they introduce. Keep your response concise (around 220-350 words).",
    ),
    ExamPrompt(
        prompt_id="en_s2",
        lang="en",
        complexity="S",
        max_output_tokens=600,
        user_prompt="Give practical, step-by-step advice for improving a daily home pour-over coffee routine without buying expensive gear. Explain which two variables matter most and how to adjust when the cup tastes sour vs bitter. Keep your response concise (around 220-350 words).",
    ),
    ExamPrompt(
        prompt_id="en_s3",
        lang="en",
        complexity="S",
        max_output_tokens=600,
        user_prompt="Compare renting a commuter bicycle versus buying a used one for a six-month stay in a new city. Cover cost, maintenance hassle, theft risk, and a simple rule of thumb for deciding. Keep your response concise (around 220-350 words).",
    ),
    # ================= ENGLISH MEDIUM (M: structured trade-off analysis & planning) =================
    ExamPrompt(
        prompt_id="en_m1",
        lang="en",
        complexity="M",
        max_output_tokens=1100,
        user_prompt="Compare fixed-window rate limiting, token buckets, and adaptive concurrency limits for a multi-tenant public API gateway. Analyze burst handling, fairness under noisy neighbors, tail-latency protection, and how to combine them safely. Aim for a focused response around 450-650 words.",
    ),
    ExamPrompt(
        prompt_id="en_m2",
        lang="en",
        complexity="M",
        max_output_tokens=1100,
        user_prompt="Design a blame-free postmortem template and follow-up process for a 20-person SaaS engineering team after a two-hour billing pipeline outage. Address timeline reconstruction, distinguishing contributing factors from root causes, and preventing action items from rotting. Aim for a focused response around 450-650 words.",
    ),
    ExamPrompt(
        prompt_id="en_m3",
        lang="en",
        complexity="M",
        max_output_tokens=1100,
        user_prompt="Evaluate event sourcing versus a traditional relational CRUD schema with an append-only audit log for an e-commerce inventory system that must support partial shipments, returns, and retroactive stock adjustments. Highlight concrete operational trade-offs. Aim for a focused response around 450-650 words.",
    ),
    # ================= ENGLISH COMPLEX (C: deep multi-constraint engineering & reasoning) =================
    ExamPrompt(
        prompt_id="en_c1",
        lang="en",
        complexity="C",
        max_output_tokens=1600,
        user_prompt="Design a deterministic synchronization, conflict-resolution, and tombstone garbage-collection protocol for an offline-first collaborative task board with intermittent mobile clients and nested subtask reparenting. Specifically address cycle prevention on concurrent moves and avoiding deleted-item resurrection. Keep it tight and thorough (around 700-1000 words).",
    ),
    ExamPrompt(
        prompt_id="en_c2",
        lang="en",
        complexity="C",
        max_output_tokens=1600,
        user_prompt="A PostgreSQL read replica experiences abrupt query-plan regressions and multi-minute replication lag spikes exclusively after hourly bulk upsert batches, even though primary CPU and disk I/O stay moderate. Trace the competing root-cause hypotheses, exact diagnostic queries, and zero-downtime mitigations. Keep it tight and thorough (around 700-1000 words).",
    ),
    ExamPrompt(
        prompt_id="en_c3",
        lang="en",
        complexity="C",
        max_output_tokens=1600,
        user_prompt="Determine whether an earliest-deadline-first (EDF) scheduler extended with non-preemptive critical sections and shared reader-writer locks can guarantee bounded tardiness under general periodic task loads. Either prove the bound or construct an explicit counterexample, then derive sufficient schedulability conditions. Keep it tight and thorough (around 700-1000 words).",
    ),
)


@dataclass(frozen=True)
class CalibrationTask:
    model: str
    prompt: ExamPrompt
    effort: str
    client_shell: str

    @property
    def cell_key(self) -> str:
        return f"{self.model}|{self.prompt.prompt_id}|{self.effort}|{self.client_shell}"


def build_calibration_plan(
    models: Sequence[str],
    *,
    design: str = "orthogonal90",
    efforts: Sequence[str] = DEFAULT_EFFORTS,
    shells: Sequence[str] = DEFAULT_SHELLS,
    langs: Sequence[str] = ("zh", "en"),
) -> List[CalibrationTask]:
    """
    Generate a balanced orthogonal calibration schedule.

    - `full`: Complete Cartesian product (all prompts x all efforts x all shells = 270/model).
    - `orthogonal90`: Exact 4-way factorial over (lang x tier x effort x shell) = 90/model.
      Within each (lang, tier) block (which has 3 prompts p0,p1,p2), each (effort_i, shell_j)
      pair selects prompt p_{(i + j) % 3}, guaranteeing:
        * Every (lang, tier, effort, shell) cell appears EXACTLY once
        * Every one of the 18 prompts appears equally (5 times per model)
        * Exact zero pairwise correlation (r = 0.000) across lang, tier, effort, shell!
    - `compact30`: Latin-square slice over (lang x tier x effort) = 30/model, cycling prompts & shells.
    """
    eff_list = list(efforts)
    sh_list = list(shells)
    lang_set = set(langs)

    by_lt: Dict[Tuple[str, str], List[ExamPrompt]] = {}
    for p in EXAM_PROMPTS:
        if p.lang not in lang_set:
            continue
        by_lt.setdefault((p.lang, p.complexity), []).append(p)

    tier_order = {"S": 0, "M": 1, "C": 2}
    alpha_lt = sorted(by_lt.keys())
    latin_idx = {k: i for i, k in enumerate(alpha_lt)}
    ordered_lt = sorted(by_lt.items(), key=lambda kv: (tier_order.get(kv[0][1], 9), kv[0][0]))

    tasks: List[CalibrationTask] = []
    for m in models:
        if design == "full":
            for p in EXAM_PROMPTS:
                if p.lang not in lang_set:
                    continue
                for e in eff_list:
                    for sh in sh_list:
                        tasks.append(CalibrationTask(model=m, prompt=p, effort=e, client_shell=sh))
        elif design == "orthogonal90":
            for (lg, tier), plist in ordered_lt:
                np_len = len(plist)
                for ei, e in enumerate(eff_list):
                    for si, sh in enumerate(sh_list):
                        p = plist[(ei + si) % np_len]
                        tasks.append(CalibrationTask(model=m, prompt=p, effort=e, client_shell=sh))
        elif design == "compact30":
            for (lg, tier), plist in ordered_lt:
                t_idx = latin_idx[(lg, tier)]
                for ei, e in enumerate(eff_list):
                    si = (ei + t_idx) % len(sh_list)
                    sh = sh_list[si]
                    p = plist[(ei + si) % len(plist)]
                    tasks.append(CalibrationTask(model=m, prompt=p, effort=e, client_shell=sh))
        else:
            raise ValueError(f"Unknown calibration design: {design!r} (expected full|orthogonal90|compact30)")
    return tasks
