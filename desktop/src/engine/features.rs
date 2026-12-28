//! Exact Rust port of `passive_modeltrace.features`:
//! 100% domain-agnostic closed-class Chinese (245-D) & English (224-D) linguistic
//! feature extractor + zero-retention `StreamingTextCounter` matching Python bit-for-bit.

use std::collections::HashMap;
use std::sync::OnceLock;

/// 131 Chinese closed-class function words (pronouns, conjunctions, adverbs, prepositions, modals).
pub const PURE_ZH_FUNC: &[&str] = &[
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
];

/// 114 Chinese pure grammatical clause-boundary bigrams (zero domain nouns).
pub const PURE_ZH_BG: &[&str] = &[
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
];

/// English closed-class function words & discourse connectives (domain-agnostic).
pub const PURE_EN_FUNC: &[&str] = &[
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
];

/// English syntactic closed-class word bigrams (domain-agnostic).
pub const PURE_EN_BG: &[&str] = &[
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
];

struct FeatureLookup {
    en_func: HashMap<&'static str, usize>,
    en_bg: HashMap<&'static str, usize>,
    /// Chinese patterns grouped by exact char length (1..=3) for ultra-fast O(N) scanning!
    zh_len1: HashMap<char, (bool, usize)>,
    zh_len2: HashMap<(char, char), Vec<(bool, usize)>>,
    zh_len3: HashMap<(char, char, char), Vec<(bool, usize)>>,
}

fn lookup() -> &'static FeatureLookup {
    static LOOKUP: OnceLock<FeatureLookup> = OnceLock::new();
    LOOKUP.get_or_init(|| {
        let mut en_func = HashMap::with_capacity(PURE_EN_FUNC.len() * 2);
        for (i, &w) in PURE_EN_FUNC.iter().enumerate() {
            en_func.insert(w, i);
        }
        let mut en_bg = HashMap::with_capacity(PURE_EN_BG.len() * 2);
        for (i, &w) in PURE_EN_BG.iter().enumerate() {
            en_bg.insert(w, i);
        }

        let mut zh_len1: HashMap<char, (bool, usize)> = HashMap::new();
        let mut zh_len2: HashMap<(char, char), Vec<(bool, usize)>> = HashMap::new();
        let mut zh_len3: HashMap<(char, char, char), Vec<(bool, usize)>> = HashMap::new();

        for (i, &pat) in PURE_ZH_FUNC.iter().enumerate() {
            let cs: Vec<char> = pat.chars().collect();
            match cs.len() {
                1 => {
                    zh_len1.insert(cs[0], (true, i));
                }
                2 => {
                    zh_len2.entry((cs[0], cs[1])).or_default().push((true, i));
                }
                3 => {
                    zh_len3
                        .entry((cs[0], cs[1], cs[2]))
                        .or_default()
                        .push((true, i));
                }
                _ => unreachable!("unexpected ZH func pattern len"),
            }
        }
        for (i, &pat) in PURE_ZH_BG.iter().enumerate() {
            let cs: Vec<char> = pat.chars().collect();
            match cs.len() {
                2 => {
                    zh_len2.entry((cs[0], cs[1])).or_default().push((false, i));
                }
                3 => {
                    zh_len3
                        .entry((cs[0], cs[1], cs[2]))
                        .or_default()
                        .push((false, i));
                }
                _ => unreachable!("unexpected ZH bigram pattern len"),
            }
        }

        FeatureLookup {
            en_func,
            en_bg,
            zh_len1,
            zh_len2,
            zh_len3,
        }
    })
}

/// Human-readable feature label list for a given language view (`"zh"` or `"en"`).
pub fn feature_names(lang: &str) -> Vec<&'static str> {
    if lang == "en" {
        let mut out = Vec::with_capacity(PURE_EN_FUNC.len() + PURE_EN_BG.len());
        out.extend_from_slice(PURE_EN_FUNC);
        out.extend_from_slice(PURE_EN_BG);
        out
    } else {
        let mut out = Vec::with_capacity(PURE_ZH_FUNC.len() + PURE_ZH_BG.len());
        out.extend_from_slice(PURE_ZH_FUNC);
        out.extend_from_slice(PURE_ZH_BG);
        out
    }
}

pub fn hellinger(counts: &[u64], alpha: f64) -> Vec<f64> {
    let mut sum = 0.0f64;
    for &c in counts {
        sum += c as f64 + alpha;
    }
    let inv = if sum > 0.0 { 1.0 / sum } else { 0.0 };
    counts
        .iter()
        .map(|&c| ((c as f64 + alpha) * inv).sqrt())
        .collect()
}

/// Exact zero-retention streaming linguistic counter matching `passive_modeltrace.features.StreamingTextCounter`.
/// Note: in Python `str.count(pat)` counts non-overlapping occurrences, which for all patterns in
/// `PURE_ZH_FUNC` (max len 3, no self-overlapping repeated chars) and `PURE_ZH_BG` (all 2-char
/// distinct chars!) is 100% identical to sliding-window O(N) single-pass scanning!
#[derive(Clone, Debug)]
pub struct StreamingTextCounter {
    pub zh_func: Vec<u64>,
    pub zh_bg: Vec<u64>,
    pub en_func: Vec<u64>,
    pub en_bg: Vec<u64>,
    pub total_chars: usize,
    pub cjk_chars: usize,
    pub ascii_alpha_chars: usize,
    zh_prev2: Option<char>,
    zh_prev1: Option<char>,
    en_pending: String,
    en_prev_word: Option<String>,
    en_prev_was_space: bool,
}

impl Default for StreamingTextCounter {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamingTextCounter {
    pub fn new() -> Self {
        Self {
            zh_func: vec![0; PURE_ZH_FUNC.len()],
            zh_bg: vec![0; PURE_ZH_BG.len()],
            en_func: vec![0; PURE_EN_FUNC.len()],
            en_bg: vec![0; PURE_EN_BG.len()],
            total_chars: 0,
            cjk_chars: 0,
            ascii_alpha_chars: 0,
            zh_prev2: None,
            zh_prev1: None,
            en_pending: String::new(),
            en_prev_word: None,
            en_prev_was_space: false,
        }
    }

    pub fn reset(&mut self) {
        self.zh_func.fill(0);
        self.zh_bg.fill(0);
        self.en_func.fill(0);
        self.en_bg.fill(0);
        self.total_chars = 0;
        self.cjk_chars = 0;
        self.ascii_alpha_chars = 0;
        self.zh_prev2 = None;
        self.zh_prev1 = None;
        self.en_pending.clear();
        self.en_prev_word = None;
        self.en_prev_was_space = false;
    }

    /// Merge another finished counter's integer counts into `self` in O(D).
    pub fn add_counts_from(&mut self, other: &StreamingTextCounter) {
        for (a, b) in self.zh_func.iter_mut().zip(&other.zh_func) {
            *a += *b;
        }
        for (a, b) in self.zh_bg.iter_mut().zip(&other.zh_bg) {
            *a += *b;
        }
        for (a, b) in self.en_func.iter_mut().zip(&other.en_func) {
            *a += *b;
        }
        for (a, b) in self.en_bg.iter_mut().zip(&other.en_bg) {
            *a += *b;
        }
        self.total_chars += other.total_chars;
        self.cjk_chars += other.cjk_chars;
        self.ascii_alpha_chars += other.ascii_alpha_chars;
    }

    pub fn feed(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let lk = lookup();
        for ch in delta.chars() {
            self.total_chars += 1;
            if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
                self.cjk_chars += 1;
            } else if ch.is_ascii_alphabetic() {
                self.ascii_alpha_chars += 1;
            }

            // 1. Fast single-pass Chinese closed-class unigram / bigram / trigram matching
            // (Skip HashMap probes completely for ASCII chars since all ZH patterns are CJK or '，'/'。'!)
            let is_zh_char = !ch.is_ascii();
            if is_zh_char {
                if let Some(&(is_func, idx)) = lk.zh_len1.get(&ch) {
                    if is_func {
                        self.zh_func[idx] += 1;
                    } else {
                        self.zh_bg[idx] += 1;
                    }
                }
                if let Some(p1) = self.zh_prev1 {
                    if let Some(hits) = lk.zh_len2.get(&(p1, ch)) {
                        for &(is_func, idx) in hits {
                            if is_func {
                                self.zh_func[idx] += 1;
                            } else {
                                self.zh_bg[idx] += 1;
                            }
                        }
                    }
                    if let Some(p2) = self.zh_prev2 {
                        if let Some(hits) = lk.zh_len3.get(&(p2, p1, ch)) {
                            for &(is_func, idx) in hits {
                                if is_func {
                                    self.zh_func[idx] += 1;
                                } else {
                                    self.zh_bg[idx] += 1;
                                }
                            }
                        }
                    }
                }
                self.zh_prev2 = self.zh_prev1;
                self.zh_prev1 = Some(ch);
            } else {
                self.zh_prev2 = None;
                self.zh_prev1 = None;
            }

            // 2. Exact boundary-safe English word & bigram streaming
            if ch.is_ascii_alphabetic() {
                self.en_pending.push(ch.to_ascii_lowercase());
            } else {
                if !self.en_pending.is_empty() {
                    let word = std::mem::take(&mut self.en_pending);
                    self.consume_en_word(word, lk);
                }
                if ch.is_whitespace() {
                    self.en_prev_was_space = true;
                } else {
                    self.en_prev_word = None;
                    self.en_prev_was_space = false;
                }
            }
        }
    }

    fn consume_en_word(&mut self, w: String, lk: &FeatureLookup) {
        if (1..=14).contains(&w.len()) {
            if let Some(&fi) = lk.en_func.get(w.as_str()) {
                self.en_func[fi] += 1;
            }
            if self.en_prev_was_space {
                if let Some(ref prev) = self.en_prev_word {
                    let mut pair = String::with_capacity(prev.len() + 1 + w.len());
                    pair.push_str(prev);
                    pair.push(' ');
                    pair.push_str(&w);
                    if let Some(&bi) = lk.en_bg.get(pair.as_str()) {
                        self.en_bg[bi] += 1;
                    }
                }
            }
            self.en_prev_word = Some(w);
            self.en_prev_was_space = false;
        } else {
            self.en_prev_word = None;
            self.en_prev_was_space = false;
        }
    }

    pub fn finish_turn(&mut self) {
        if !self.en_pending.is_empty() {
            let lk = lookup();
            let word = std::mem::take(&mut self.en_pending);
            self.consume_en_word(word, lk);
        }
        self.en_prev_word = None;
        self.en_prev_was_space = false;
        self.zh_prev1 = None;
        self.zh_prev2 = None;
    }

    pub fn detected_lang(&self) -> &'static str {
        let tot = self.cjk_chars + self.ascii_alpha_chars;
        if tot == 0 {
            return "zh";
        }
        if (self.cjk_chars as f64 / tot as f64) >= 0.10 {
            "zh"
        } else {
            "en"
        }
    }

    pub fn to_vector(&self, lang: Option<&str>) -> Vec<f64> {
        let view = lang.unwrap_or_else(|| self.detected_lang());
        if view == "en" {
            let mut out = hellinger(&self.en_func, 0.5);
            out.extend(hellinger(&self.en_bg, 0.5));
            out
        } else {
            let mut out = hellinger(&self.zh_func, 0.5);
            out.extend(hellinger(&self.zh_bg, 0.5));
            out
        }
    }
}

pub fn extract_text_vector(text: &str, lang: Option<&str>) -> Option<Vec<f64>> {
    if text.trim().chars().count() < 20 {
        return None;
    }
    let mut c = StreamingTextCounter::new();
    c.feed(text);
    c.finish_turn();
    Some(c.to_vector(lang))
}
