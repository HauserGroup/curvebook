//! Text normalization, section isolation, sentence splitting, negation-aware matching,
//! and numeric parameter extraction for PlainText, Markdown, and LaTeX methods reports.

/// Normalize a methods report or table label (PlainText, Markdown, or LaTeX) into
/// canonical lowercase ASCII prose with collapsed whitespace.
#[must_use]
pub(super) fn normalize_text(raw: &str) -> String {
    let stripped_latex = strip_latex_markup(raw);
    let mut out = String::with_capacity(stripped_latex.len());
    let mut prev_space = true;
    for ch in stripped_latex.chars() {
        if let Some(mapped) = map_unicode_to_ascii(ch) {
            for c in mapped.chars() {
                push_norm_char(&mut out, c, &mut prev_space);
            }
        } else {
            push_norm_char(&mut out, ch, &mut prev_space);
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out.replace(" ^2", "^2").replace(" ^3", "^3")
}

fn push_norm_char(out: &mut String, c: char, prev_space: &mut bool) {
    if matches!(c, '`' | '$' | '{' | '}') {
        return;
    }
    if c.is_whitespace() {
        if !*prev_space {
            out.push(' ');
            *prev_space = true;
        }
    } else {
        out.push(c.to_ascii_lowercase());
        *prev_space = false;
    }
}

fn strip_latex_markup(raw: &str) -> String {
    let mut s = raw
        .replace("\\\\%", "%")
        .replace("\\%", "%")
        .replace("\\_", "_")
        .replace("\\&", "&")
        .replace("\\$", "$")
        .replace("\\#", "#")
        .replace("\\alpha", " alpha ")
        .replace("\\beta", " beta ")
        .replace("\\gamma", " gamma ")
        .replace("\\delta", " delta ")
        .replace("\\varepsilon", " epsilon ")
        .replace("\\epsilon", " epsilon ")
        .replace("\\eta", " eta ")
        .replace("\\theta", " theta ")
        .replace("\\kappa", " kappa ")
        .replace("\\lambda", " lambda ")
        .replace("\\mu", " mu ")
        .replace("\\rho", " rho ")
        .replace("\\sigma", " sigma ")
        .replace("\\tau", " tau ")
        .replace("\\phi", " phi ")
        .replace("\\chi", " chi ")
        .replace("\\omega", " omega ")
        .replace("\\ge", " >= ")
        .replace("\\le", " <= ")
        .replace("\\ne", " != ")
        .replace("\\times", " x ")
        .replace("\\infty", " inf ")
        .replace("\\textless{}", "<")
        .replace("\\textgreater{}", ">")
        .replace("\\textasciitilde{}", "~")
        .replace("\\textasciicircum{}", "^")
        .replace("\\textsuperscript{2}", "^2")
        .replace("\\textsuperscript{3}", "^3")
        .replace("\\mathrm{", "")
        .replace("\\textrm{", "")
        .replace("\\textbf{", "")
        .replace("\\texttt{", "")
        .replace("\\textit{", "")
        .replace("\\mbox{", "")
        .replace("\\section*{", "\n")
        .replace("\\subsection*{", "\n")
        .replace("\\paragraph*{", "\n")
        .replace("\\begin{itemize}", "\n")
        .replace("\\end{itemize}", "\n")
        .replace("\\item ", "\n- ")
        .replace("---", "-")
        .replace("--", "-");
    // Strip Markdown bold markers without altering numeric expressions like `2 * 3`.
    s = s.replace("**", "");
    s
}

const fn map_unicode_to_ascii(ch: char) -> Option<&'static str> {
    match ch {
        'Š' | 'š' => Some("s"),
        'Í' | 'í' => Some("i"),
        'Á' | 'á' | 'Ä' | 'ä' => Some("a"),
        'É' | 'é' => Some("e"),
        'Ö' | 'ö' | 'Ø' | 'ø' => Some("o"),
        'Ü' | 'ü' => Some("u"),
        'Ç' | 'ç' => Some("c"),
        'α' => Some(" alpha "),
        'β' => Some(" beta "),
        'γ' => Some(" gamma "),
        'δ' | 'Δ' => Some(" delta "),
        'ε' => Some(" epsilon "),
        'η' => Some(" eta "),
        'θ' => Some(" theta "),
        'κ' => Some(" kappa "),
        'λ' => Some(" lambda "),
        'μ' => Some(" mu "),
        'ρ' => Some(" rho "),
        'σ' => Some(" sigma "),
        'τ' => Some(" tau "),
        'φ' => Some(" phi "),
        'χ' => Some(" chi "),
        'ω' => Some(" omega "),
        '²' => Some("^2"),
        '³' => Some("^3"),
        '×' => Some(" x "),
        '–' | '—' | '−' => Some("-"),
        '≤' => Some("<="),
        '≥' => Some(">="),
        '≠' => Some("!="),
        '’' | '‘' => Some("'"),
        '“' | '”' => Some("\""),
        _ => None,
    }
}

/// Extract ONLY the statistical methods prose from `raw`, stripping verbatim `Stored Results Summary`
/// and `Assumption and Quality Diagnostics` sections when `raw` is a `FullReport`.
///
/// For `ReportScope::Methods` (or short standalone narratives), returns the entire normalized text.
#[must_use]
pub(super) fn extract_methods_prose(raw: &str) -> String {
    let lower_raw = raw.to_ascii_lowercase();
    let end_markers = ["stored results summary", "assumption and quality diagnostics"];
    let mut end_idx = raw.len();
    for marker in end_markers {
        if let Some(pos) = lower_raw.find(marker)
            && pos < end_idx
        {
            end_idx = pos;
        }
    }
    let slice_before_results = raw.get(..end_idx).unwrap_or(raw);
    let lower_slice = slice_before_results.to_ascii_lowercase();
    let methods_slice = if let Some(pos) = lower_slice.find("statistical and mathematical methods") {
        let after_header = pos.saturating_add("statistical and mathematical methods".len());
        slice_before_results.get(after_header..).unwrap_or(slice_before_results)
    } else {
        slice_before_results
    };
    let mut norm = normalize_text(methods_slice);
    // Strip leading underline dashes produced by PlainText section headers.
    while norm.starts_with('-') || norm.starts_with('=') || norm.starts_with(' ') {
        norm.remove(0);
    }
    norm
}

/// Split normalized lowercase prose into clause/sentence segments without breaking on decimals
/// or common abbreviations (`vs.`, `al.`, `e.g.`, `i.e.`, `adj.`, `diff.`).
#[must_use]
pub(super) fn split_sentences(norm: &str) -> Vec<&str> {
    let bytes = norm.as_bytes();
    let mut out = Vec::new();
    let mut start = 0_usize;
    let mut i = 0_usize;
    while i < bytes.len() {
        let b = bytes[i];
        let is_split = if b == b';' || b == b'\n' {
            true
        } else if b == b'.' && bytes.get(i + 1).is_some_and(|&nb| nb == b' ') {
            let prev_is_digit = i > 0 && bytes[i - 1].is_ascii_digit();
            let next_is_digit = bytes.get(i + 2).is_some_and(u8::is_ascii_digit);
            !prev_is_digit && !next_is_digit && !ends_with_abbrev(norm.get(start..i).unwrap_or(""))
        } else {
            false
        };
        if is_split {
            if let Some(seg) = norm.get(start..i) {
                let trimmed = seg.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed);
                }
            }
            start = i + 1;
        }
        i += 1;
    }
    if let Some(tail) = norm.get(start..) {
        let trimmed = tail.trim();
        if !trimmed.is_empty() {
            out.push(trimmed);
        }
    }
    out
}

fn ends_with_abbrev(prefix: &str) -> bool {
    let word = prefix.rsplit(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
    matches!(word, "vs" | "al" | "eg" | "ie" | "st" | "dr" | "no" | "fig" | "adj" | "diff" | "std" | "approx" | "etc")
}

/// Find the byte offset of the first word-bounded occurrence of `needle` in `haystack`.
#[must_use]
pub(super) fn find_word(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let bytes = haystack.as_bytes();
    let mut offset = 0_usize;
    while let Some(rel) = haystack.get(offset..).and_then(|s| s.find(needle)) {
        let pos = offset + rel;
        let end = pos + needle.len();
        let left_ok = pos == 0 || !is_word_byte(bytes[pos - 1]);
        let right_ok = end == bytes.len() || !is_word_byte(bytes[end]);
        if left_ok && right_ok {
            return Some(pos);
        }
        offset = pos + 1;
    }
    None
}

const fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Return `true` when `sentence` negates, disclaims, or attributes `match_pos` to a fallback/request
/// rather than affirming it as the executed calculation.
#[must_use]
pub(super) fn clause_is_negated(sentence: &str, match_pos: usize) -> bool {
    let before = sentence.get(..match_pos).unwrap_or("");
    let after = sentence.get(match_pos..).unwrap_or("");

    let before_negators = [
        "not ",
        "no ",
        "without ",
        "never ",
        "neither ",
        "nor ",
        "rather than ",
        "instead of ",
        "not from ",
        "fallback from ",
        "clamped from ",
        "mapped from ",
        "incompatible with ",
        "invalid for ",
        "omitted",
        "withheld",
        "skipped",
        "undefined",
        "not applicable",
        "not computed",
        "not reported",
        "not requested",
        "not adjusted",
        "does not ",
        "do not ",
        "did not ",
        "cannot ",
        "could not ",
        "were not ",
        "was not ",
        "are not ",
        "is not ",
    ];
    let window_start = before.len().saturating_sub(64);
    let near_before = safe_suffix_from(before, window_start);
    if before_negators.iter().any(|neg| near_before.contains(neg)) {
        return true;
    }

    let after_negators = [
        " were requested, but",
        " was requested, but",
        " was requested but",
        " were requested but",
        " were not computed",
        " was not computed",
        " were not reported",
        " was not reported",
        " are not reported",
        " is not reported",
        " are undefined",
        " is undefined",
        " were omitted",
        " was omitted",
        " are omitted",
        " were withheld",
        " was withheld",
        " was skipped",
        " were skipped",
        " is not applicable",
        " are not applicable",
        " was marked not applicable",
        " could not be computed",
        " did not complete",
        " failed",
        " not applicable",
    ];
    let window_end = after.len().min(96);
    let near_after = safe_prefix_to(after, window_end);
    after_negators.iter().any(|neg| near_after.contains(neg))
}

fn safe_suffix_from(s: &str, approx_start: usize) -> &str {
    let mut idx = approx_start.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    s.get(idx..).unwrap_or("")
}

fn safe_prefix_to(s: &str, approx_end: usize) -> &str {
    let mut idx = approx_end.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    s.get(..idx).unwrap_or("")
}

/// Return `true` if `norm` contains ANY needle anywhere (ignoring negation).
#[must_use]
pub(super) fn mentions_any(norm: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| norm.contains(n))
}

/// Return `true` if ANY sentence in `norm` affirms ANY substring in `needles` without negation.
#[must_use]
pub(super) fn affirms_any(norm: &str, needles: &[&str]) -> bool {
    for sentence in split_sentences(norm) {
        for &needle in needles {
            if let Some(pos) = sentence.find(needle)
                && !clause_is_negated(sentence, pos)
            {
                return true;
            }
        }
    }
    false
}

/// Return `true` if ANY sentence in `norm` affirms ANY phrase in `needles` on ASCII word boundaries without negation.
#[must_use]
pub(super) fn affirms_any_word(norm: &str, needles: &[&str]) -> bool {
    for sentence in split_sentences(norm) {
        for &needle in needles {
            if let Some(pos) = find_word(sentence, needle)
                && !clause_is_negated(sentence, pos)
            {
                return true;
            }
        }
    }
    false
}

/// Return `true` if ANY sentence in `norm` affirms `needle` on word boundaries without negation.
#[must_use]
pub(super) fn affirms_word(norm: &str, needle: &str) -> bool {
    for sentence in split_sentences(norm) {
        if let Some(pos) = find_word(sentence, needle)
            && !clause_is_negated(sentence, pos)
        {
            return true;
        }
    }
    false
}

/// Parse all unsigned integers immediately following `prefix` (skipping optional spaces).
#[must_use]
pub(super) fn parse_unsigned_after(haystack: &str, prefix: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut offset = 0_usize;
    while let Some(rel) = haystack.get(offset..).and_then(|s| s.find(prefix)) {
        let start = offset + rel;
        let after_idx = start + prefix.len();
        let tail = haystack.get(after_idx..).unwrap_or("").trim_start();
        let digits_len = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len > 0
            && !tail.as_bytes().get(digits_len).is_some_and(|&b| b == b'.')
            && let Some(num_str) = tail.get(..digits_len)
            && let Ok(val) = num_str.parse::<usize>()
        {
            out.push((start, val));
        }
        offset = after_idx.max(start + 1);
    }
    out
}

/// Parse all finite `f64` literals immediately following `prefix` (returning `(match_pos, value, has_percent_suffix)`).
#[must_use]
pub(super) fn parse_f64_after(haystack: &str, prefix: &str) -> Vec<(usize, f64, bool)> {
    let mut out = Vec::new();
    let mut offset = 0_usize;
    while let Some(rel) = haystack.get(offset..).and_then(|s| s.find(prefix)) {
        let start = offset + rel;
        let left_ok = start == 0 || !is_word_byte(haystack.as_bytes()[start - 1]);
        let after_idx = start + prefix.len();
        if left_ok {
            let tail = haystack.get(after_idx..).unwrap_or("").trim_start();
            let (num_opt, rest) = parse_leading_f64(tail);
            if let Some(val) = num_opt {
                let pct = rest.trim_start().starts_with('%');
                out.push((start, val, pct));
            }
        }
        offset = after_idx.max(start + 1);
    }
    out
}

fn parse_leading_f64(s: &str) -> (Option<f64>, &str) {
    let bytes = s.as_bytes();
    let mut i = 0_usize;
    let mut saw_digit = false;
    let mut saw_dot = false;
    let mut saw_exp = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            saw_digit = true;
            i += 1;
        } else if b == b'.' && !saw_dot && !saw_exp {
            saw_dot = true;
            i += 1;
        } else if (b == b'e' || b == b'E') && saw_digit && !saw_exp {
            saw_exp = true;
            i += 1;
            if bytes.get(i).is_some_and(|&sb| sb == b'+' || sb == b'-') {
                i += 1;
            }
        } else {
            break;
        }
    }
    if !saw_digit {
        return (None, s);
    }
    let slice = s.get(..i).unwrap_or("");
    let rest = s.get(i..).unwrap_or("");
    let val = slice.parse::<f64>().ok().filter(|v| v.is_finite());
    (val, rest)
}

/// Extract confidence-interval percentages from normalized text (e.g. `"95% confidence"`,
/// `"90% simultaneous confidence"`, `"99% limits of agreement"`, `"95% ci"`).
#[must_use]
pub(super) fn extract_confidence_percents(norm: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let bytes = norm.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b != b'%' {
            continue;
        }
        // Scan backwards for numeric literal immediately before `%`.
        let mut num_start = idx;
        while num_start > 0 && (bytes[num_start - 1].is_ascii_digit() || bytes[num_start - 1] == b'.') {
            num_start -= 1;
        }
        if num_start == idx {
            continue;
        }
        let Ok(pct) = norm.get(num_start..idx).unwrap_or("").parse::<f64>() else {
            continue;
        };
        if !pct.is_finite() || !(50.0..100.0).contains(&pct) {
            continue;
        }
        let after = norm.get(idx + 1..).unwrap_or("").trim_start();
        let after_window = safe_prefix_to(after, 48);
        let is_ci_phrase = after_window.starts_with("confidence")
            || after_window.starts_with("simultaneous confidence")
            || after_window.starts_with("marginal confidence")
            || after_window.starts_with("limits of agreement")
            || after_window.starts_with("profile-likelihood")
            || after_window.starts_with("reparameterized profile")
            || after_window.starts_with("joint-covariance")
            || after_window.starts_with("simultaneous ci")
            || after_window.starts_with("marginal ci")
            || after_window.starts_with("per-slice simultaneous ci")
            || after_window.starts_with("ci ")
            || after_window == "ci"
            || after_window.starts_with("ci.")
            || after_window.starts_with("ci)")
            || after_window.starts_with("ci,");
        if is_ci_phrase {
            out.push(pct);
        }
    }
    out
}

/// Extract numeric `alpha = <val>` or `alpha=<val>` values from normalized text
/// (excluding product expressions such as `S * alpha = 0.15` or `m * alpha = 0.25`).
#[must_use]
pub(super) fn extract_alpha_values(norm: &str) -> Vec<f64> {
    let mut out = Vec::new();
    for prefix in ["alpha =", "alpha="] {
        for (pos, v, pct) in parse_f64_after(norm, prefix) {
            let preceded_by_mul = norm.get(..pos).is_some_and(|before| before.trim_end().ends_with('*'));
            if !pct && !preceded_by_mul && v > 0.0 && v < 1.0 {
                out.push(v);
            }
        }
    }
    out
}

/// Extract non-percentage FDR `q = <val>` or `q=<val>` values (excluding ROUT `q = <val>%`).
#[must_use]
pub(super) fn extract_fdr_q_values(norm: &str) -> Vec<f64> {
    let mut out = Vec::new();
    for prefix in ["q =", "q="] {
        for (_, v, pct) in parse_f64_after(norm, prefix) {
            if !pct && v > 0.0 && v < 1.0 {
                out.push(v);
            }
        }
    }
    out
}
