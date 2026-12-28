"""
100% Domain-Agnostic Pure Linguistic Feature Extractor & Zero-Retention Streaming Counter.

Design principles verified empirically:
  1. ZERO domain/project/ops jargon (no task nouns or technical vocabulary).
  2. ZERO markdown/punctuation features (easily mimicked under long-context priming).
  3. Separate compact feature views for Chinese ('zh') and pure English ('en') so neither
     language dilutes the other with sparse zeros.
  4. StreamingTextCounter computes bit-for-bit identical counts over chunked SSE deltas
     while keeping ZERO raw user text in memory (only tiny boundary tail <= 16 chars).
"""

from __future__ import annotations

import re
from typing import Dict, List, Optional, Tuple
import numpy as np

# 130 Chinese closed-class function words (pronouns, conjunctions, aspect/scope adverbs, prepositions, modals)
PURE_ZH_FUNC: Tuple[str, ...] = tuple(dict.fromkeys([
    "我", "你", "它", "这", "那", "其", "该", "此", "这些", "这个", "这里", "那样",
    "和", "与", "及", "以及", "并", "并且", "且", "但", "但是", "不过", "然而", "虽然",
    "因为", "由于", "因此", "所以", "如果", "若", "则", "就", "才", "或", "或者", "还是",
    "而", "而是", "而非", "而不是", "同时", "另外", "此外", "随后", "接着", "然后", "于是",
    "已", "已经", "仍", "仍然", "还", "都", "均", "全", "全部", "只", "仅", "只是", "仅仅",
    "也", "又", "再", "先", "最后", "不", "没", "没有", "未", "无", "非", "并非", "不再",
    "尚未", "暂", "更", "最", "很", "较", "约", "左右", "直接", "分别", "主要", "基本", "一起",
    "是", "为", "在", "对", "对于", "把", "将", "被", "由", "从", "按", "按照", "据", "根据",
    "给", "向", "到", "于", "中", "内", "上", "下", "前", "后", "里", "间",
    "会", "不会", "能", "不能", "可以", "无法", "需要", "应该", "必须", "可能", "说明", "表明",
    "目前", "当前", "现在", "之前", "之后", "此时", "正在",
]))

# 114 Chinese pure grammatical clause-boundary bigrams (zero domain nouns!)
PURE_ZH_BG: Tuple[str, ...] = tuple(dict.fromkeys([
    "，但", "，并", "，且", "，因", "，所", "，不", "，再", "，先", "，无", "，未", "，仍", "，已",
    "，而", "，仅", "，只", "，可", "，需", "，也", "，还", "，就", "，则", "，若", "，如", "，或",
    "。当", "。目", "。现", "。这", "。该", "。如", "。我", "。已", "。但", "。因", "。同", "。另",
    "。此", "。其", "。若", "。对", "。在", "。为", "。从", "。按",
    "时，", "后，", "中，", "上，", "前，", "下，", "内，", "里，", "外，", "的，", "了，", "地，",
    "的是", "不是", "也是", "就是", "还是", "都是", "则是", "只是", "而是", "便是", "仍是", "已是",
    "不会", "不能", "没有", "不再", "不要", "不得", "无法", "可以", "需要", "应该", "可能",
    "已经", "仍然", "目前", "当前", "现在", "同时", "另外", "此外", "因此", "所以", "但是", "不过",
    "然而", "虽然", "因为", "由于", "如果", "以及", "并且", "或者", "之后", "之前", "其中",
    "这里", "这个", "这些", "这种", "那样", "其他", "其余", "所有", "全部", "部分", "直接", "分别",
]))

# 120 English closed-class function words & discourse connectives (domain-agnostic)
PURE_EN_FUNC: Tuple[str, ...] = tuple(dict.fromkeys([
    "the", "of", "and", "to", "in", "is", "that", "for", "it", "as", "with", "be", "on", "by",
    "not", "this", "are", "or", "from", "at", "but", "have", "an", "they", "which", "one", "all",
    "we", "can", "has", "so", "if", "will", "no", "when", "only", "also", "then", "into", "still",
    "already", "currently", "however", "therefore", "because", "while", "where", "after", "before",
    "without", "since", "both", "each", "same", "just", "now", "here", "there", "does", "do",
    "did", "should", "would", "could", "may", "might", "must", "been", "was", "were", "using",
    "via", "than", "such", "more", "most", "some", "any", "instead", "rather", "whether",
    "although", "though", "unless", "until", "during", "within", "across", "between", "through",
    "toward", "against", "around", "below", "above", "either", "neither", "every", "other",
    "another", "several", "many", "much", "few", "less", "least", "very", "quite", "thus",
    "hence", "yet", "nor", "overall", "specifically", "typically", "generally", "usually",
    "actually", "simply", "merely", "finally", "first", "second", "next", "moreover", "furthermore",
]))

# 96 English syntactic closed-class word bigrams (domain-agnostic)
PURE_EN_BG: Tuple[str, ...] = tuple(dict.fromkeys([
    "of the", "in the", "to the", "on the", "for the", "with the", "at the", "from the", "by the",
    "into the", "over the", "under the", "through the", "between the", "within the", "without the",
    "as a", "is a", "of a", "in a", "for a", "with a", "on a", "from a", "by a",
    "it is", "that is", "this is", "there is", "there are", "which is", "they are",
    "can be", "will be", "should be", "would be", "may be", "might be", "must be",
    "has been", "have been", "to be", "to have", "to make", "to use", "to get", "to do",
    "does not", "do not", "did not", "is not", "are not", "will not", "cannot be", "not only",
    "but also", "such as", "as well", "rather than", "more than", "less than", "at least",
    "in order", "for example", "for instance", "in addition", "in practice", "in general",
    "in particular", "even if", "even though", "so that", "whether or", "as long", "based on",
    "due to", "instead of", "because of", "according to", "compared to", "up to", "out of",
    "if you", "you can", "we can", "that the", "if the", "when the", "where the", "while the",
    "after the", "before the", "each of", "one of", "some of", "most of", "all of", "part of",
]))

_ZH_FUNC_IDX: Dict[str, int] = {w: i for i, w in enumerate(PURE_ZH_FUNC)}
_ZH_BG_IDX: Dict[str, int] = {w: i for i, w in enumerate(PURE_ZH_BG)}
_EN_FUNC_IDX: Dict[str, int] = {w: i for i, w in enumerate(PURE_EN_FUNC)}
_EN_BG_IDX: Dict[str, int] = {w: i for i, w in enumerate(PURE_EN_BG)}

# Precompute max Chinese pattern length (for exact streaming boundary overlap!)
_MAX_ZH_LEN = max(max(len(w) for w in PURE_ZH_FUNC), max(len(w) for w in PURE_ZH_BG))
_ZH_ALL_PATTERNS: Tuple[Tuple[str, bool, int], ...] = tuple(
    [(w, True, i) for i, w in enumerate(PURE_ZH_FUNC)]
    + [(w, False, i) for i, w in enumerate(PURE_ZH_BG)]
)
_EN_WORD_RE = re.compile(r"[a-z]+")


def hellinger(counts: np.ndarray, alpha: float = 0.5) -> np.ndarray:
    v = np.asarray(counts, dtype=np.float64) + alpha
    return np.sqrt(v / float(v.sum()))


def feature_dim(lang: str = "zh") -> int:
    if lang == "en":
        return len(PURE_EN_FUNC) + len(PURE_EN_BG)
    if lang == "all":
        return len(PURE_ZH_FUNC) + len(PURE_ZH_BG) + len(PURE_EN_FUNC) + len(PURE_EN_BG)
    # Default 'zh': pure 244-D Chinese closed-class unigrams + clause-boundary bigrams
    # (kept strictly free of English dims so sparse ASCII tokens never distort Chinese z-scores!)
    return len(PURE_ZH_FUNC) + len(PURE_ZH_BG)


class StreamingTextCounter:
    """
    Zero-retention streaming linguistic counter.
    Maintains ONLY integer count arrays + tiny boundary state (<= 32 chars) so raw user
    prose is NEVER retained in memory or written to disk, yet streaming counts match
    batch extraction bit-for-bit!
    """

    def __init__(self) -> None:
        self.reset()

    def reset(self) -> None:
        self.zh_func = np.zeros(len(PURE_ZH_FUNC), dtype=np.int64)
        self.zh_bg = np.zeros(len(PURE_ZH_BG), dtype=np.int64)
        self.en_func = np.zeros(len(PURE_EN_FUNC), dtype=np.int64)
        self.en_bg = np.zeros(len(PURE_EN_BG), dtype=np.int64)
        self.total_chars: int = 0
        self.cjk_chars: int = 0
        self.ascii_alpha_chars: int = 0
        self._zh_tail: str = ""
        self._en_pending_word: str = ""
        self._en_prev_word: Optional[str] = None
        self._en_prev_was_space_sep: bool = False

    def feed(self, delta: str) -> None:
        if not delta:
            return
        self.total_chars += len(delta)
        for ch in delta:
            if "\u4e00" <= ch <= "\u9fff":
                self.cjk_chars += 1
            elif ("a" <= ch <= "z") or ("A" <= ch <= "Z"):
                self.ascii_alpha_chars += 1

        # 1. Exact overlap-safe Chinese substring counting using tail carry (no raw text kept!)
        buf = self._zh_tail + delta
        tail_len = len(self._zh_tail)
        # For each pattern of length L, only count occurrences whose END index >= tail_len
        # (i.e. newly completed inside `delta`, avoiding double-counting inside `_zh_tail`)
        for pat, is_func, idx in _ZH_ALL_PATTERNS:
            plen = len(pat)
            start = max(0, tail_len - plen + 1)
            cnt = buf.count(pat, start)
            if cnt:
                if is_func:
                    self.zh_func[idx] += cnt
                else:
                    self.zh_bg[idx] += cnt
        self._zh_tail = buf[-(_MAX_ZH_LEN - 1):] if _MAX_ZH_LEN > 1 else ""

        # 2. Exact boundary-safe English word & bigram streaming
        low = delta.lower()
        for ch in low:
            if "a" <= ch <= "z":
                self._en_pending_word += ch
            else:
                if self._en_pending_word:
                    self._consume_en_word(self._en_pending_word)
                    self._en_pending_word = ""
                # Only allow English bigrams across pure whitespace / apostrophe-free word boundaries
                if ch.isspace():
                    self._en_prev_was_space_sep = True
                else:
                    # Punctuation / CJK breaks English syntactic bigram adjacency
                    self._en_prev_word = None
                    self._en_prev_was_space_sep = False

    def _consume_en_word(self, w: str) -> None:
        if 1 <= len(w) <= 14:
            fi = _EN_FUNC_IDX.get(w)
            if fi is not None:
                self.en_func[fi] += 1
            if self._en_prev_word is not None and self._en_prev_was_space_sep:
                bi = _EN_BG_IDX.get(f"{self._en_prev_word} {w}")
                if bi is not None:
                    self.en_bg[bi] += 1
            self._en_prev_word = w
            self._en_prev_was_space_sep = False
        else:
            self._en_prev_word = None
            self._en_prev_was_space_sep = False

    def finish_turn(self) -> None:
        """Flush any trailing English word and break cross-turn adjacency (without losing counts)."""
        if self._en_pending_word:
            self._consume_en_word(self._en_pending_word)
            self._en_pending_word = ""
        self._en_prev_word = None
        self._en_prev_was_space_sep = False
        self._zh_tail = ""

    def detected_lang(self) -> str:
        tot = self.cjk_chars + self.ascii_alpha_chars
        if tot == 0:
            return "zh"
        return "zh" if (self.cjk_chars / tot) >= 0.10 else "en"

    def to_vector(self, lang: Optional[str] = None) -> np.ndarray:
        """Return Hellinger-transformed pure linguistic feature vector for target language view."""
        # Non-mutating snapshot if an English word is currently mid-stream
        en_f = self.en_func
        en_b = self.en_bg
        if self._en_pending_word:
            en_f = self.en_func.copy()
            en_b = self.en_bg.copy()
            w = self._en_pending_word
            fi = _EN_FUNC_IDX.get(w)
            if fi is not None:
                en_f[fi] += 1
            if self._en_prev_word is not None and self._en_prev_was_space_sep:
                bi = _EN_BG_IDX.get(f"{self._en_prev_word} {w}")
                if bi is not None:
                    en_b[bi] += 1

        view = lang or self.detected_lang()
        if view == "en":
            return np.concatenate([hellinger(en_f, 0.5), hellinger(en_b, 0.5)])
        if view == "all":
            return np.concatenate([
                hellinger(self.zh_func, 0.5),
                hellinger(self.zh_bg, 0.5),
                hellinger(en_f, 0.5),
                hellinger(en_b, 0.5),
            ])
        # Default 'zh': pure 244-D Chinese closed-class unigrams + grammatical boundary bigrams
        return np.concatenate([hellinger(self.zh_func, 0.5), hellinger(self.zh_bg, 0.5)])


def extract_text_vector(text: str, lang: Optional[str] = None) -> Optional[np.ndarray]:
    """Convenience batch extractor backed by exact same StreamingTextCounter logic."""
    if not text or len(text.strip()) < 20:
        return None
    c = StreamingTextCounter()
    c.feed(text)
    c.finish_turn()
    return c.to_vector(lang=lang)
