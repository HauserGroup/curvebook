//! Stateless, Unicode-safe, typo-tolerant search matching backed by `frizbee` and
//! `unicode-normalization`.
//!
//! Shared across all five CurveBook UI search surfaces:
//! - Unified Search (`Cmd/Ctrl+K` & Top-Chrome Quick Jump)
//! - Command Palette command filter
//! - `Analyze...` dialog catalog
//! - Project Navigator & Portfolio Gallery filters
//! - Constant Hook Picker

use std::ops::Range;

use frizbee::{CaseMatching, Config, Matcher, UnicodeMatching};
use unicode_normalization::UnicodeNormalization;

// Deterministic tier scores keeping exact > prefix > word_boundary > substring > fuzzy > typo.
const SCORE_EXACT: i32 = 10_000;
const SCORE_PREFIX: i32 = 5_000;
const SCORE_WORD_BOUNDARY: i32 = 2_500;
const SCORE_SUBSTRING: i32 = 1_500;
const SCORE_FUZZY_BASE: i32 = 400;
const SCORE_FUZZY_CAP: i32 = 900;
const SCORE_TYPO_BASE: i32 = 50;
const SCORE_TYPO_CAP: i32 = 300;
const BONUS_ALL_IN_PRIMARY: i32 = 60;
const BONUS_IN_ORDER: i32 = 30;

/// Normalized UTF-8 text paired with a per-byte mapping back to original UTF-8 byte spans.
///
/// Every entry in `byte_spans` is guaranteed to lie on valid UTF-8 character boundaries of the
/// original input string (`byte_spans.len() == text.len()`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedText {
    pub text: String,
    byte_spans: Vec<Range<usize>>,
}

impl NormalizedText {
    /// Whether the normalized text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Map a UTF-8 byte index in `self.text` to its original UTF-8 byte span.
    #[must_use]
    pub fn original_span_at_byte(&self, norm_byte_idx: usize) -> Option<Range<usize>> {
        self.byte_spans.get(norm_byte_idx).cloned()
    }

    /// Collect merged original UTF-8 byte spans covering `byte_range` in `self.text`.
    #[must_use]
    pub fn original_spans_for_range(&self, byte_range: Range<usize>) -> Vec<Range<usize>> {
        let Some(slice) = self.byte_spans.get(byte_range) else {
            return Vec::new();
        };
        merge_spans(slice.to_vec())
    }
}

/// Weighted candidate field for [`match_multi_field`].
#[derive(Debug, Clone, Copy)]
pub struct WeightedField<'a> {
    pub text: &'a str,
    /// Additive score adjustment for matches in this field (e.g. `+30` title, `0` keywords, `-100` summary).
    pub weight: i32,
    /// When `true`, matched character spans from this field are projected into the returned `match_spans`.
    pub highlight: bool,
}

impl<'a> WeightedField<'a> {
    /// Construct a primary display field whose matched spans are highlighted.
    #[must_use]
    pub const fn primary(text: &'a str, weight: i32) -> Self {
        Self { text, weight, highlight: true }
    }

    /// Construct a secondary searchable field (keywords, id, category, summary) without title highlights.
    #[must_use]
    pub const fn secondary(text: &'a str, weight: i32) -> Self {
        Self { text, weight, highlight: false }
    }
}

/// Normalize `input` for scientific search while preserving a byte-exact map back to original
/// UTF-8 character spans:
/// - NFD diacritic folding (`Šidák` -> `sidak`, `İstanbul` -> `istanbul`)
/// - Unicode lowercase
/// - Scientific symbol folding (`χ` -> `chi`, `µ`/`μ` -> `u`, superscript/subscript digits -> ASCII)
/// - Apostrophe elision (`D'Agostino` -> `dagostino`, `Fisher's` -> `fishers`)
/// - Punctuation & dash collapsing to single ASCII separator spaces (`t-test` -> `t test`)
#[must_use]
pub fn normalize_with_spans(input: &str) -> NormalizedText {
    let mut text = String::with_capacity(input.len());
    let mut byte_spans: Vec<Range<usize>> = Vec::with_capacity(input.len());
    let mut prev_space = true;

    let push_char = |ch: char, span: &Range<usize>, text: &mut String, spans: &mut Vec<Range<usize>>| {
        let len = ch.len_utf8();
        text.push(ch);
        for _ in 0..len {
            spans.push(span.clone());
        }
    };

    for (byte_idx, ch) in input.char_indices() {
        let orig_span = byte_idx..(byte_idx + ch.len_utf8());

        // Elide intra-word apostrophes so "dagostino" matches "D'Agostino" cleanly.
        if matches!(ch, '\'' | '\u{2018}' | '\u{2019}') {
            continue;
        }

        // Collapse dashes, punctuation, and whitespace to a single separator space.
        if is_separator_char(ch) {
            if !prev_space {
                push_char(' ', &orig_span, &mut text, &mut byte_spans);
                prev_space = true;
            }
            continue;
        }

        // Fold common scientific symbols before general NFD/lowercase.
        if let Some(folded) = fold_scientific_symbol(ch) {
            for fc in folded.chars() {
                push_char(fc, &orig_span, &mut text, &mut byte_spans);
            }
            prev_space = false;
            continue;
        }

        for lower in ch.to_lowercase() {
            for decomp in lower.nfd() {
                if is_combining_mark(decomp) {
                    continue;
                }
                if is_separator_char(decomp) {
                    if !prev_space {
                        push_char(' ', &orig_span, &mut text, &mut byte_spans);
                        prev_space = true;
                    }
                } else {
                    push_char(decomp, &orig_span, &mut text, &mut byte_spans);
                    prev_space = false;
                }
            }
        }
    }

    if text.ends_with(' ') {
        let _ = text.pop();
        let _ = byte_spans.pop();
    }

    NormalizedText { text, byte_spans }
}

/// Normalize `input` to a folded string without span tracking.
#[must_use]
pub fn normalize_text(input: &str) -> String {
    normalize_with_spans(input).text
}

/// Maximum typo tolerance for a normalized query token, tiered by token length to avoid short-query
/// noise (`0` for <=3 Latin chars or <=2 CJK ideographs, `1` for 4–7 chars, `2` for >=8 chars).
#[must_use]
pub fn max_typos_for_token(token: &str) -> u16 {
    let char_count = token.chars().count();
    let cjk_count = token.chars().filter(|&c| is_cjk(c)).count();
    if cjk_count > 0 {
        if cjk_count <= 2 && char_count <= 3 {
            return 0;
        }
        return match char_count {
            0..=2 => 0,
            3..=6 => 1,
            _ => 2,
        };
    }
    match char_count {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// Match `query` against a single `haystack`, returning `(relevance_score, highlight_byte_spans)`.
///
/// Every returned `Range<usize>` lies on valid UTF-8 character boundaries of `haystack`.
#[must_use]
pub fn match_field(query: &str, haystack: &str) -> Option<(i32, Vec<Range<usize>>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    if haystack.is_empty() {
        return None;
    }

    let norm_query = normalize_with_spans(query);
    if norm_query.is_empty() {
        return Some((0, Vec::new()));
    }
    let norm_hay = normalize_with_spans(haystack);
    if norm_hay.is_empty() {
        return None;
    }

    match_normalized_field(&norm_query.text, &norm_hay, haystack.len())
}

/// Match `query` across multiple weighted fields, supporting reordered and cross-field multi-word
/// queries. Every whitespace-separated token must match at least one field.
///
/// Highlight spans are collected strictly from fields with `highlight == true` and projected to
/// valid UTF-8 character boundaries of the original field text.
#[must_use]
pub fn match_multi_field(query: &str, fields: &[WeightedField<'_>]) -> Option<(i32, Vec<Range<usize>>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let norm_query = normalize_with_spans(query);
    if norm_query.is_empty() {
        return Some((0, Vec::new()));
    }

    let norm_fields: Vec<(NormalizedText, WeightedField<'_>)> =
        fields.iter().copied().filter(|f| !f.text.is_empty()).map(|f| (normalize_with_spans(f.text), f)).filter(|(nf, _)| !nf.is_empty()).collect();
    if norm_fields.is_empty() {
        return None;
    }

    // 1. Direct single-field match (preserves exact/prefix/substring dominance on full query).
    let mut best_single: Option<(i32, Vec<Range<usize>>)> = None;
    let mut primary_spans: Vec<Range<usize>> = Vec::new();
    for (nf, wf) in &norm_fields {
        if let Some((score, spans)) = match_normalized_field(&norm_query.text, nf, wf.text.len()) {
            let weighted = score.saturating_add(wf.weight);
            if wf.highlight && !spans.is_empty() && primary_spans.is_empty() {
                primary_spans = spans.clone();
            }
            if best_single.as_ref().is_none_or(|(s, _)| weighted > *s) {
                best_single = Some((weighted, if wf.highlight { spans } else { Vec::new() }));
            }
        }
    }

    let tokens: Vec<&str> = norm_query.text.split_whitespace().collect();
    if tokens.len() <= 1 {
        return best_single.map(|(score, spans)| (score, if spans.is_empty() { primary_spans } else { spans }));
    }

    // 2. Cross-field multi-token match: every token must match at least one field.
    let multi_hit = match_tokens_across_fields(&tokens, &norm_fields);

    match (best_single, multi_hit) {
        (Some((s1, sp1)), Some((s2, sp2))) => {
            if s1 >= s2 {
                let spans = if !sp1.is_empty() {
                    sp1
                } else if !primary_spans.is_empty() {
                    primary_spans
                } else {
                    sp2
                };
                Some((s1, spans))
            } else {
                Some((s2, sp2))
            }
        }
        (Some((s1, sp1)), None) => Some((s1, if sp1.is_empty() { primary_spans } else { sp1 })),
        (None, Some((s2, sp2))) => Some((s2, sp2)),
        (None, None) => None,
    }
}

/// Fast boolean predicate for filter-only surfaces (Navigator, Gallery, Analyze catalog).
///
/// Returns `true` when `query` is empty or every normalized whitespace token matches at least one
/// field in `fields`.
#[must_use]
pub fn matches_filter(query: &str, fields: &[&str]) -> bool {
    let norm_query = normalize_with_spans(query);
    if norm_query.is_empty() {
        return true;
    }
    let tokens: Vec<&str> = norm_query.text.split_whitespace().collect();
    if tokens.is_empty() {
        return true;
    }
    let norm_fields: Vec<NormalizedText> =
        fields.iter().copied().filter(|s| !s.is_empty()).map(normalize_with_spans).filter(|nf| !nf.is_empty()).collect();
    if norm_fields.is_empty() {
        return false;
    }
    let sole_token = tokens.len() == 1;
    tokens.iter().all(|token| norm_fields.iter().any(|nf| match_single_token(token, nf, sole_token, false).is_some()))
}

// ============================================================================
// Internal Matching Helpers
// ============================================================================

struct TokenMatch {
    score: i32,
    spans: Vec<Range<usize>>,
    first_norm_byte: usize,
}

fn match_normalized_field(norm_query: &str, norm_hay: &NormalizedText, orig_hay_byte_len: usize) -> Option<(i32, Vec<Range<usize>>)> {
    let tokens: Vec<&str> = norm_query.split_whitespace().collect();
    if tokens.is_empty() {
        return Some((0, Vec::new()));
    }

    // Exact normalized match.
    if norm_hay.text == norm_query {
        let mut spans = Vec::new();
        if orig_hay_byte_len > 0 {
            spans.push(0..orig_hay_byte_len);
        }
        return Some((SCORE_EXACT, spans));
    }

    // Prefix normalized match (respecting single-char token guard on multi-token queries).
    if norm_hay.text.starts_with(norm_query) && prefix_respects_single_char_guard(&tokens, &norm_hay.text) {
        let spans = norm_hay.original_spans_for_range(0..norm_query.len());
        return Some((SCORE_PREFIX, spans));
    }

    // Single-token path (covers contiguous word-boundary/mid-word substring + frizbee fuzzy/typo).
    if tokens.len() == 1 {
        let token = tokens.first().copied()?;
        let hit = match_single_token(token, norm_hay, true, true)?;
        return Some((hit.score, hit.spans));
    }

    // Multi-token full-query contiguous substring check before per-token matching.
    if let Some((score, byte_pos)) = find_best_substring(norm_query, &norm_hay.text)
        && substring_respects_single_char_guard(&tokens, &norm_hay.text, byte_pos)
    {
        let spans = norm_hay.original_spans_for_range(byte_pos..(byte_pos + norm_query.len()));
        return Some((score, spans));
    }

    // Multi-token independent matching (allows reordered words like "anova repeated").
    let mut total_score: i32 = 0;
    let mut raw_spans: Vec<Range<usize>> = Vec::new();
    let mut prev_pos: Option<usize> = None;
    let mut in_order = true;

    for token in &tokens {
        let hit = match_single_token(token, norm_hay, false, true)?;
        total_score = total_score.saturating_add(hit.score);
        raw_spans.extend(hit.spans);
        if let Some(prev) = prev_pos
            && hit.first_norm_byte < prev
        {
            in_order = false;
        }
        prev_pos = Some(hit.first_norm_byte);
    }

    let token_count = i32::try_from(tokens.len()).unwrap_or(1).max(1);
    let mut avg_score = total_score / token_count;
    if in_order {
        avg_score = avg_score.saturating_add(BONUS_IN_ORDER);
    }
    Some((avg_score, merge_spans(raw_spans)))
}

fn match_tokens_across_fields(tokens: &[&str], norm_fields: &[(NormalizedText, WeightedField<'_>)]) -> Option<(i32, Vec<Range<usize>>)> {
    let mut total_score: i32 = 0;
    let mut primary_spans: Vec<Range<usize>> = Vec::new();
    let mut all_in_primary = true;
    let mut prev_primary_pos: Option<usize> = None;
    let mut primary_in_order = true;

    for token in tokens {
        let mut best_token_score: Option<i32> = None;
        let mut matched_primary = false;

        for (nf, wf) in norm_fields {
            if let Some(hit) = match_single_token(token, nf, false, wf.highlight) {
                let weighted = hit.score.saturating_add(wf.weight);
                if best_token_score.is_none_or(|s| weighted > s) {
                    best_token_score = Some(weighted);
                }
                if wf.highlight && !matched_primary {
                    matched_primary = true;
                    primary_spans.extend(hit.spans);
                    if let Some(prev) = prev_primary_pos
                        && hit.first_norm_byte < prev
                    {
                        primary_in_order = false;
                    }
                    prev_primary_pos = Some(hit.first_norm_byte);
                }
            }
        }

        let token_score = best_token_score?;
        total_score = total_score.saturating_add(token_score);
        if !matched_primary {
            all_in_primary = false;
        }
    }

    let token_count = i32::try_from(tokens.len()).unwrap_or(1).max(1);
    let mut score = total_score / token_count;
    if all_in_primary {
        score = score.saturating_add(BONUS_ALL_IN_PRIMARY);
        if primary_in_order {
            score = score.saturating_add(BONUS_IN_ORDER);
        }
    }
    Some((score, merge_spans(primary_spans)))
}

fn match_single_token(token: &str, norm_hay: &NormalizedText, sole_token: bool, need_spans: bool) -> Option<TokenMatch> {
    if token.is_empty() {
        return None;
    }

    // Single ASCII-alphanumeric character token guard:
    // - If sole token (e.g. "t"), must start a word in the haystack.
    // - If part of a multi-token query (e.g. "t-test" -> "t test", "paired t"), must match a whole word.
    if is_single_ascii_alnum(token) {
        return match_single_char_token(token, norm_hay, sole_token, need_spans);
    }

    // Contiguous substring fast-path (guarantees word-boundary > mid-substring > fuzzy).
    if let Some((score, byte_pos)) = find_best_substring(token, &norm_hay.text) {
        let spans = if need_spans { norm_hay.original_spans_for_range(byte_pos..(byte_pos + token.len())) } else { Vec::new() };
        return Some(TokenMatch { score, spans, first_norm_byte: byte_pos });
    }

    // Zero-typo frizbee subsequence match (Tier 5), gated for compactness or word-boundary
    // acronym alignment so short tokens never scatter across unrelated words in long keyword bags.
    if let Some((raw_score, indices)) = run_frizbee(token, &norm_hay.text, 0, true)
        && is_plausible_subsequence(token, &norm_hay.text, &indices)
    {
        let scaled = i32::from(raw_score / 2).min(SCORE_FUZZY_CAP);
        let first_norm_byte = indices.iter().copied().min().map_or(0, |v| v as usize);
        let spans = if need_spans { project_frizbee_indices(&indices, norm_hay) } else { Vec::new() };
        return Some(TokenMatch { score: SCORE_FUZZY_BASE.saturating_add(scaled), spans, first_norm_byte });
    }

    // Typo-tolerant frizbee match (Tier 6), strictly gated by token length and matched per word
    // so typo budgets never scatter across unrelated words (e.g. "Dose" on "Drug Concentration").
    let max_typos = max_typos_for_token(token);
    if max_typos == 0 {
        return None;
    }
    match_word_level_typo(token, norm_hay, max_typos, need_spans)
}

fn match_word_level_typo(token: &str, norm_hay: &NormalizedText, max_typos: u16, need_spans: bool) -> Option<TokenMatch> {
    let token_chars = token.chars().count();
    let mut best: Option<(i32, usize, Vec<u32>)> = None;
    let mut byte_offset = 0_usize;

    for word in norm_hay.text.split(' ') {
        let word_len = word.len();
        let word_chars = word.chars().count();
        let length_plausible =
            word_chars.saturating_add(max_typos as usize) >= token_chars && (token_chars > 5 || word_chars <= token_chars.saturating_add(3));
        if length_plausible && let Some((raw_score, indices)) = run_frizbee(token, word, max_typos, need_spans) {
            let scaled = i32::from(raw_score / 4).min(SCORE_TYPO_CAP);
            let score = SCORE_TYPO_BASE.saturating_add(scaled);
            if best.as_ref().is_none_or(|(b, _, _)| score > *b) {
                best = Some((score, byte_offset, indices));
            }
        }
        byte_offset = byte_offset.saturating_add(word_len).saturating_add(1);
    }

    best.map(|(score, word_start, indices)| {
        let first_norm_byte = indices.iter().copied().min().map_or(word_start, |v| word_start.saturating_add(v as usize));
        let spans = if need_spans {
            let mut raw = Vec::with_capacity(indices.len());
            for idx in indices {
                if let Some(span) = norm_hay.original_span_at_byte(word_start.saturating_add(idx as usize)) {
                    raw.push(span);
                }
            }
            merge_spans(raw)
        } else {
            Vec::new()
        };
        TokenMatch { score, spans, first_norm_byte }
    })
}

fn match_single_char_token(token: &str, norm_hay: &NormalizedText, sole_token: bool, need_spans: bool) -> Option<TokenMatch> {
    let mut byte_offset = 0_usize;
    for word in norm_hay.text.split(' ') {
        let matched = if sole_token { word.starts_with(token) } else { word == token };
        if matched {
            let pos_penalty = i32::try_from(byte_offset).unwrap_or(i32::MAX / 4);
            let score = if byte_offset == 0 { SCORE_PREFIX } else { SCORE_WORD_BOUNDARY.saturating_sub(pos_penalty) };
            let spans = if need_spans { norm_hay.original_spans_for_range(byte_offset..(byte_offset + token.len())) } else { Vec::new() };
            return Some(TokenMatch { score, spans, first_norm_byte: byte_offset });
        }
        byte_offset = byte_offset.saturating_add(word.len()).saturating_add(1);
    }
    None
}

fn run_frizbee(needle: &str, haystack: &str, max_typos: u16, need_indices: bool) -> Option<(u16, Vec<u32>)> {
    let config = Config::default().max_typos(Some(max_typos)).casing(CaseMatching::Ignore).unicode(UnicodeMatching::Always);
    let mut matcher = Matcher::new(needle, &config);
    if need_indices {
        matcher.match_one_indices(haystack, 0).map(|m| (m.score, m.indices))
    } else {
        matcher.match_one(haystack, 0).map(|m| (m.score, Vec::new()))
    }
}

fn project_frizbee_indices(indices: &[u32], norm_hay: &NormalizedText) -> Vec<Range<usize>> {
    let mut raw: Vec<Range<usize>> = Vec::with_capacity(indices.len());
    for &idx in indices {
        if let Some(span) = norm_hay.original_span_at_byte(idx as usize) {
            raw.push(span);
        }
    }
    merge_spans(raw)
}

fn find_best_substring(needle: &str, haystack: &str) -> Option<(i32, usize)> {
    let mut best: Option<(i32, usize)> = None;
    let mut search_from = 0_usize;

    while let Some(tail) = haystack.get(search_from..) {
        let Some(rel) = tail.find(needle) else {
            break;
        };
        let pos = search_from.saturating_add(rel);
        let at_word_boundary = pos == 0 || haystack.as_bytes().get(pos.saturating_sub(1)) == Some(&b' ');
        let base = if at_word_boundary { SCORE_WORD_BOUNDARY } else { SCORE_SUBSTRING };
        let pos_penalty = i32::try_from(pos / 4).unwrap_or(100).min(100);
        let score = base.saturating_sub(pos_penalty);
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, pos));
        }
        // Advance by one UTF-8 character from `pos` to find any later word-boundary occurrence.
        let step = haystack.get(pos..).and_then(|s| s.chars().next()).map_or(1, char::len_utf8);
        search_from = pos.saturating_add(step);
    }

    best
}

fn prefix_respects_single_char_guard(tokens: &[&str], norm_hay: &str) -> bool {
    if tokens.len() <= 1 {
        return true;
    }
    // If the final token is a single ASCII alphanumeric char (e.g. "paired t"), require a word
    // boundary right after the prefix so "paired t" doesn't prefix-match "paired test".
    if let Some(&last) = tokens.last()
        && is_single_ascii_alnum(last)
    {
        let prefix_len: usize = tokens.iter().map(|t| t.len()).sum::<usize>() + tokens.len().saturating_sub(1);
        return norm_hay.as_bytes().get(prefix_len).is_none_or(|&b| b == b' ');
    }
    true
}

fn substring_respects_single_char_guard(tokens: &[&str], norm_hay: &str, byte_pos: usize) -> bool {
    if tokens.len() <= 1 {
        return true;
    }
    if let Some(&first) = tokens.first()
        && is_single_ascii_alnum(first)
        && byte_pos > 0
        && norm_hay.as_bytes().get(byte_pos.saturating_sub(1)) != Some(&b' ')
    {
        return false;
    }
    if let Some(&last) = tokens.last()
        && is_single_ascii_alnum(last)
    {
        let query_len: usize = tokens.iter().map(|t| t.len()).sum::<usize>() + tokens.len().saturating_sub(1);
        let end = byte_pos.saturating_add(query_len);
        if norm_hay.as_bytes().get(end).is_some_and(|&b| b != b' ') {
            return false;
        }
    }
    true
}

fn merge_spans(mut raw: Vec<Range<usize>>) -> Vec<Range<usize>> {
    raw.retain(|r| !r.is_empty());
    raw.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(raw.len());
    for span in raw {
        if let Some(last) = merged.last_mut()
            && span.start <= last.end
        {
            last.end = last.end.max(span.end);
            continue;
        }
        merged.push(span);
    }
    merged
}

/// Reject wildly scattered cross-word subsequences (e.g. `"one"` matching across 30+ chars of
/// unrelated keywords) while accepting:
/// 1. Compact matches (intra-word subsequences or collapsed compounds like `"ttest"` -> `"t test"`),
/// 2. Word-boundary acronym matches (e.g. `"owa"` -> `"One-way ANOVA"`, `"km"` -> `"Kaplan-Meier"`),
///    where every non-contiguous jump lands on a word start.
fn is_plausible_subsequence(token: &str, norm_hay: &str, indices: &[u32]) -> bool {
    if indices.is_empty() {
        return false;
    }
    let mut sorted: Vec<usize> = indices.iter().map(|&i| i as usize).collect();
    sorted.sort_unstable();
    let Some(&first) = sorted.first() else {
        return false;
    };
    let Some(&last) = sorted.last() else {
        return false;
    };
    // Compact span: intra-word or adjacent compound (allows small gaps up to +4 bytes).
    if last.saturating_sub(first) <= token.len().saturating_add(4) {
        return true;
    }
    // Word-boundary acronym: every jump after a gap must start at a word boundary.
    let hay_bytes = norm_hay.as_bytes();
    let is_boundary = |pos: usize| pos == 0 || hay_bytes.get(pos.saturating_sub(1)) == Some(&b' ');
    if !is_boundary(first) {
        return false;
    }
    sorted.windows(2).all(|pair| {
        let prev = pair.first().copied().unwrap_or(0);
        let curr = pair.get(1).copied().unwrap_or(0);
        curr <= prev.saturating_add(1) || is_boundary(curr)
    })
}

const fn is_single_ascii_alnum(token: &str) -> bool {
    matches!(token.as_bytes(), [b] if b.is_ascii_alphanumeric())
}

fn is_separator_char(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(ch, '-' | '\u{2010}'..='\u{2015}' | '_' | '/' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ':' | ';' | '.' | '\u{00B7}')
}

const fn fold_scientific_symbol(ch: char) -> Option<&'static str> {
    match ch {
        'χ' | 'Χ' => Some("chi"),
        'µ' | 'μ' => Some("u"),
        '⁰' | '₀' => Some("0"),
        '¹' | '₁' => Some("1"),
        '²' | '₂' => Some("2"),
        '³' | '₃' => Some("3"),
        '⁴' | '₄' => Some("4"),
        '⁵' | '₅' => Some("5"),
        '⁶' | '₆' => Some("6"),
        '⁷' | '₇' => Some("7"),
        '⁸' | '₈' => Some("8"),
        '⁹' | '₉' => Some("9"),
        _ => None,
    }
}

const fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

const fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn normalize_folds_diacritics_scientific_symbols_and_punctuation() {
        assert_eq!(normalize_text("Šidák"), "sidak");
        assert_eq!(normalize_text("D'Agostino-Pearson"), "dagostino pearson");
        assert_eq!(normalize_text("IC₅₀"), "ic50");
        assert_eq!(normalize_text("χ² Test"), "chi2 test");
        assert_eq!(normalize_text("t-test"), "t test");
        assert_eq!(normalize_text("µM Concentration — İstanbul"), "um concentration istanbul");
    }

    #[test]
    fn max_typos_tiered_by_length_and_cjk() {
        assert_eq!(max_typos_for_token("t"), 0);
        assert_eq!(max_typos_for_token("log"), 0);
        assert_eq!(max_typos_for_token("pca"), 0);
        assert_eq!(max_typos_for_token("kapl"), 1);
        assert_eq!(max_typos_for_token("kaplen"), 1);
        assert_eq!(max_typos_for_token("shapro"), 1);
        assert_eq!(max_typos_for_token("michelis"), 2);
        assert_eq!(max_typos_for_token("bonferoni"), 2);
        assert_eq!(max_typos_for_token("方差"), 0);
        assert_eq!(max_typos_for_token("回归分析"), 1);
    }

    #[test]
    fn scoring_hierarchy_includes_typo_tier() {
        let exact = match_field("ANOVA", "ANOVA").expect("exact");
        let prefix = match_field("ANOVA", "ANOVA One-Way").expect("prefix");
        let word = match_field("ANOVA", "One-way ANOVA").expect("word boundary");
        let mid = match_field("nova", "Supernova").expect("mid substring");
        let fuzzy = match_field("owa", "One-way ANOVA").expect("subsequence");
        let typo = match_field("kaplen", "Kaplan–Meier").expect("typo");

        assert_eq!(exact.0, 10_000);
        assert_eq!(prefix.0, 5_000);
        assert!(exact.0 > prefix.0);
        assert!(prefix.0 > word.0);
        assert!(word.0 > mid.0);
        assert!(mid.0 > fuzzy.0);
        assert!(fuzzy.0 > typo.0);
    }

    #[test]
    fn scientific_regression_matrix() {
        // Typos (4+ chars)
        assert!(match_field("kaplen", "Kaplan–Meier Survival Analysis").is_some());
        assert!(match_field("michelis", "Michaelis-Menten").is_some());
        assert!(match_field("bonferoni", "Bonferroni Multiple Comparisons").is_some());
        assert!(match_field("shapro", "Shapiro-Wilk Normality Test").is_some());

        // Short-query typo guards (<=3 chars must NOT match with typos) and scattered subsequence guards
        assert!(match_field("log", "row").is_none());
        assert!(match_field("log", "box").is_none());
        assert!(match_field("pca", "pcr").is_none());
        assert!(match_field("t-test", "Normality and Lognormality Tests").is_none());
        assert!(match_field("one-sample", "normality lognormality shapiro wilk dagostino pearson anderson darling kolmogorov smirnov").is_none());

        // Reordered & cross-field queries
        assert!(match_field("anova repeated", "Repeated Measures One-Way ANOVA").is_some());
        let cross = match_multi_field(
            "log inhibition",
            &[
                WeightedField::primary("Dose-Response Curve Fit", 30),
                WeightedField::secondary("log10 concentration ec50 ic50", 0),
                WeightedField::secondary("Dose-Response (Inhibition)", -50),
            ],
        );
        assert!(cross.is_some());

        // Diacritics, symbols, punctuation
        assert!(match_field("sidak", "Šidák Multiple Comparisons").is_some());
        assert!(match_field("dagostino", "D'Agostino-Pearson Omnibus").is_some());
        assert!(match_field("ttest", "Two-Group t-test").is_some());
        assert!(match_field("ic50", "Log IC₅₀ Inhibition").is_some());
        assert!(match_field("chi2", "χ² Contingency Test").is_some());

        // Chinese + mixed English
        assert!(match_field("方差分析", "单因素方差分析 (ANOVA)").is_some());
        assert!(match_field("单因素 ANOVA", "单因素方差分析 (ANOVA)").is_some());
        assert!(match_field("ANOVA", "单因素方差分析 (ANOVA)").is_some());
    }

    proptest! {
        #[test]
        fn match_field_never_panics_and_returns_valid_utf8_spans(
            query in "\\PC{0,32}",
            haystack in "\\PC{0,64}",
        ) {
            if let Some((_, spans)) = match_field(&query, &haystack) {
                for span in spans {
                    prop_assert!(span.start <= span.end);
                    prop_assert!(span.end <= haystack.len());
                    prop_assert!(haystack.is_char_boundary(span.start));
                    prop_assert!(haystack.is_char_boundary(span.end));
                }
            }
        }
    }
}
