//! Audience-tier banner, internal-reference, and readability ceiling lint for published guides.

use std::path::Path;

use super::super::markdown::for_each_fenced_line;
use crate::scan_util::{HtmlEvent, HtmlWalkMode, is_regular_file, walk_html_events};

pub const READABILITY_LINT_EXEMPTIONS: &[&str] = &[];

const TIER1_MAX_AVG_SENTENCE: f64 = 21.0;
const TIER1_MAX_CODE_PER_100W: f64 = 10.0;
const TIER1_MAX_HTML_WORDS: usize = 900;

const TIER1_MD_GUIDES: &[(&str, &str)] = &[
    ("docs/reference/get-started.md", "docs/reference/files.md or docs/reference/troubleshooting.md"),
    ("docs/reference/desktop-gui.md", "docs/reference/tables.md, analyses.md, or graphs.md"),
    ("docs/mcp-for-beginners.md", "docs/reference/automation/mcp.md"),
    ("docs/reference/defaults.md", "docs/reference/analyses.md, docs/reference/graphs.md, or registry/defaults.html"),
    ("docs/reference/interpreting-results.md", "docs/reference/analyses.md"),
    ("docs/reference/workflows/convert-pzfx-files-to-csv.md", "docs/reference/automation/cli.md or docs/reference/files.md"),
    ("docs/reference/workflows/one-way-anova-tukey-export.md", "docs/reference/automation/batch-recipes.md or docs/reference/analyses/column.md"),
    ("docs/reference/workflows/dose-response-curve-ec50.md", "docs/reference/automation/batch-recipes.md or docs/reference/fitting.md"),
    (
        "docs/reference/workflows/kaplan-meier-survival-log-rank.md",
        "docs/reference/automation/batch-recipes.md or docs/reference/analyses/survival.md",
    ),
    ("docs/reference/workflows/make-a-publication-figure.md", "docs/reference/automation/batch-recipes.md or docs/reference/graphs.md"),
    ("docs/reference/workflows/two-group-comparisons.md", "docs/reference/analyses/column.md"),
    ("docs/reference/workflows/two-way-anova-interaction.md", "docs/reference/analyses/grouped.md"),
    ("docs/reference/workflows/qpcr-tidy-calculated-variables.md", "docs/reference/tables.md"),
    ("docs/reference/workflows/linear-regression-equation.md", "docs/reference/analyses/xy-regression.md or docs/reference/fitting.md"),
    ("docs/reference/workflows/contingency-and-roc-curve.md", "docs/reference/analyses/contingency.md or docs/reference/analyses/column.md"),
    ("docs/reference/workflows/nested-t-test-pseudoreplication.md", "docs/reference/analyses/column.md"),
];

const TIER1_HTML_GUIDES: &[(&str, &str)] = &[
    ("docs/index.html", "manual/latest/index.html"),
    ("docs/get-started.html", "manual/latest/get-started.html"),
    ("docs/open-pzfx-files.html", "docs/pzfx-format-specification.html or docs/reference/files.md"),
    ("docs/tutorials.html", "manual/latest/workflows/dose-response-curve-ec50.html"),
    ("docs/linux.html", "docs/reference/get-started.md"),
    ("docs/verification.html", "docs/statistical-methods.html or manual/latest/analyses.html"),
    ("docs/faq.html", "docs/reference/files.md or manual/latest/reference.html"),
];

pub fn check_guide_readability(root: &Path) -> Result<(), String> {
    let mut violations = Vec::new();
    for guide in super::super::sitemap::MANUAL_GUIDES {
        let full = root.join(guide.repo_path);
        if !is_regular_file(&full) {
            violations.push(format!("{}: guide source missing (CB-1142: restore it or fix its `MANUAL_GUIDES` repo_path)", guide.repo_path));
            continue;
        }
        let raw = std::fs::read_to_string(&full).map_err(|e| format!("read {}: {e}", guide.repo_path))?;
        let tier1_target = TIER1_MD_GUIDES.iter().find(|(p, _)| *p == guide.repo_path).map(|(_, t)| *t);
        if !READABILITY_LINT_EXEMPTIONS.contains(&guide.repo_path) {
            for (idx, line) in raw.lines().enumerate() {
                if let Some(tok) = find_forbidden_guide_id(line) {
                    violations.push(format!("{}:{}: forbidden internal ID `{tok}` in user guide", guide.repo_path, idx + 1));
                }
                if let Some(repo_pat) = find_repo_internal_path(line) {
                    let tier_desc = if tier1_target.is_some() { "Tier 1 scientist guide" } else { "Tier 2 user reference" };
                    violations.push(format!(
                        "{}:{}: {tier_desc} contains repo-internal path `{repo_pat}` (keep crate/workspace paths in Tier 3 evidence docs)",
                        guide.repo_path,
                        idx + 1
                    ));
                }
            }
        }
        let (avg_w, code_100, rs_n) = compute_guide_readability_stats(&raw);
        let tier_tag = if tier1_target.is_some() { "tier1" } else { "tier2" };
        println!(
            "docs-site readability ({tier_tag}): {}: avg_sentence={avg_w:.1} words, code_per_100w={code_100:.1}, rs_refs={rs_n}",
            guide.repo_path
        );
        check_audience_banner(guide.repo_path, &raw, tier1_target.is_some(), &mut violations);
        if let Some(target) = tier1_target {
            enforce_tier1_ceilings(guide.repo_path, None, avg_w, code_100, rs_n, target, &mut violations);
        } else if rs_n > 0 {
            violations.push(format!("{}: Tier 2 user reference contains {rs_n} `.rs` source reference(s)", guide.repo_path));
        }
    }
    for &page in super::super::seo::LANDING_PAGES {
        let repo_path = format!("docs/{page}");
        let full = root.join(&repo_path);
        if !is_regular_file(&full) {
            continue;
        }
        let raw = std::fs::read_to_string(&full).map_err(|e| format!("read {repo_path}: {e}"))?;
        let stats = compute_html_readability_stats(&raw);
        if let Some(tok) = stats.forbidden_id {
            violations.push(format!("{repo_path}: forbidden internal ID `{tok}` in visible page prose"));
        }
        let tier1_target = TIER1_HTML_GUIDES.iter().find(|(p, _)| *p == repo_path).map(|(_, t)| *t);
        let tier_tag = if tier1_target.is_some() { "tier1" } else { "tier2" };
        println!(
            "docs-site readability ({tier_tag}): {repo_path}: words={}, avg_sentence={:.1} words, code_per_100w={:.1}, rs_refs={}",
            stats.words, stats.avg_sentence, stats.code_per_100w, stats.rs_refs
        );
        check_audience_banner(&repo_path, &raw, tier1_target.is_some(), &mut violations);
        if let Some(target) = tier1_target {
            enforce_tier1_ceilings(&repo_path, Some(stats.words), stats.avg_sentence, stats.code_per_100w, stats.rs_refs, target, &mut violations);
        } else if stats.rs_refs > 0 {
            violations.push(format!("{repo_path}: Tier 2 user reference contains {} `.rs` source reference(s)", stats.rs_refs));
        }
        if let Some(repo_pat) = stats.repo_internal_path {
            let tier_desc = if tier1_target.is_some() { "Tier 1 landing page" } else { "Tier 2 user reference" };
            violations.push(format!(
                "{repo_path}: {tier_desc} contains repo-internal path `{repo_pat}` (keep crate/workspace paths in Tier 3 evidence docs)"
            ));
        }
    }
    if let Some(first) = violations.first() {
        return Err(format!("user-guide readability lint found {} violation(s) (first: {first})", violations.len()));
    }
    Ok(())
}

pub(super) fn check_audience_banner(repo_path: &str, raw: &str, is_tier1: bool, violations: &mut Vec<String>) {
    let expected = if is_tier1 { "<!-- Audience: Tier 1" } else { "<!-- Audience: Tier 2" };
    let Some(line) = raw.lines().take(35).find(|line| line.trim().starts_with(expected)) else {
        violations.push(format!("{repo_path}: missing `{expected} ... -->` audience banner near top of file (expected within first 35 lines)"));
        return;
    };
    if !["(tutorial)", "(how-to)", "(reference)", "(explanation)"].iter().any(|t| line.contains(t)) {
        violations.push(format!(
            "{repo_path}: audience banner `{expected} ... -->` must declare page type `(tutorial)`, `(how-to)`, `(reference)`, or `(explanation)`"
        ));
    }
}

pub(super) fn enforce_tier1_ceilings(
    repo_path: &str,
    html_words: Option<usize>,
    avg_w: f64,
    code_100: f64,
    rs_n: usize,
    tier2_target: &str,
    violations: &mut Vec<String>,
) {
    let mut exceeded = Vec::new();
    if let Some(w) = html_words.filter(|&w| w > TIER1_MAX_HTML_WORDS) {
        exceeded.push(format!("words={w} > {TIER1_MAX_HTML_WORDS}"));
    }
    if avg_w > TIER1_MAX_AVG_SENTENCE {
        exceeded.push(format!("avg_sentence={avg_w:.1} > {TIER1_MAX_AVG_SENTENCE:.1}"));
    }
    if code_100 > TIER1_MAX_CODE_PER_100W {
        exceeded.push(format!("code_per_100w={code_100:.1} > {TIER1_MAX_CODE_PER_100W:.1}"));
    }
    if rs_n > 0 {
        exceeded.push(format!("rs_refs={rs_n} > 0"));
    }
    if !exceeded.is_empty() {
        violations.push(format!("{repo_path}: Tier 1 scientist guide exceeds readability ceiling ({}); keep guides short and plain, and move technical detail to {tier2_target}", exceeded.join(", ")));
    }
}

fn count_rs_refs(text: &str) -> usize {
    let lb = text.as_bytes();
    text.match_indices(".rs")
        .filter(|&(d, _)| d > 0 && !is_word_boundary_byte(lb.get(d - 1).copied()) && is_word_boundary_byte(lb.get(d + 3).copied()))
        .count()
}

fn count_sentence_terminators(text: &str, mut in_code: bool, toggle_backtick: bool) -> usize {
    let (cb, mut n) = (text.as_bytes(), 0usize);
    for (i, &c) in cb.iter().enumerate() {
        if toggle_backtick && c == b'`' {
            in_code = !in_code;
        } else if !in_code
            && matches!(c, b'.' | b'!' | b'?')
            && !(c == b'.' && cb.get(i + 1).is_some_and(u8::is_ascii_digit))
            && matches!(cb.get(i + 1), None | Some(b' ' | b'\t' | b'\r' | b'\n' | b')' | b']' | b'"' | b'\'' | b'*'))
        {
            n += 1;
        }
    }
    n
}

pub(super) struct HtmlReadabilityStats {
    pub(super) words: usize,
    pub(super) avg_sentence: f64,
    pub(super) code_per_100w: f64,
    pub(super) rs_refs: usize,
    pub(super) forbidden_id: Option<String>,
    pub(super) repo_internal_path: Option<&'static str>,
}

pub(super) fn compute_html_readability_stats(raw: &str) -> HtmlReadabilityStats {
    let has_main = raw.contains("<main");
    let (mut in_main, mut seen_main_open, mut skip_depth, mut code_depth, mut pre_depth) = (!has_main, false, 0usize, 0usize, 0usize);
    let (mut words, mut sents, mut code_spans, mut rs_refs, mut bw, mut bs) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut forbidden_id, mut repo_internal_path) = (None::<String>, None::<&'static str>);
    let flush = |words: &mut usize, sents: &mut usize, bw: &mut usize, bs: &mut usize| {
        if *bw > 0 {
            (*words, *sents, *bw, *bs) = (*words + *bw, *sents + (*bs).max(usize::from(*bw >= 4)), 0, 0);
        }
    };
    let _ = walk_html_events(raw, HtmlWalkMode::Lenient, &["script", "style"], |ev| {
        match ev {
            HtmlEvent::Text { text, .. } => {
                repo_internal_path = repo_internal_path.or_else(|| find_repo_internal_path(text));
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    if forbidden_id.is_none() {
                        forbidden_id = find_forbidden_guide_id(trimmed).map(str::to_owned);
                    }
                    if !(in_main && pre_depth > 0) {
                        rs_refs += count_rs_refs(trimmed);
                    }
                    if in_main && skip_depth == 0 {
                        bw += trimmed.split_whitespace().count();
                        bs += count_sentence_terminators(trimmed, code_depth > 0, false);
                    }
                }
            }
            HtmlEvent::Tag { tag_lower, is_close, self_closing, .. } => {
                let adj = |d: usize| if is_close { d.saturating_sub(1) } else { d + usize::from(!self_closing) };
                if has_main && tag_lower == "main" {
                    if !is_close && !self_closing && !seen_main_open {
                        (seen_main_open, in_main, skip_depth, code_depth, pre_depth) = (true, true, 0, 0, 0);
                    } else if is_close && in_main {
                        flush(&mut words, &mut sents, &mut bw, &mut bs);
                        (in_main, skip_depth, code_depth, pre_depth) = (false, 0, 0, 0);
                    }
                } else {
                    if tag_lower == "pre" {
                        pre_depth = adj(pre_depth);
                    }
                    if in_main {
                        let is_skipped = matches!(tag_lower, "pre" | "nav" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
                        if is_skipped
                            || matches!(tag_lower, "p" | "li" | "div" | "section" | "aside" | "article" | "ul" | "ol" | "figure" | "figcaption")
                        {
                            flush(&mut words, &mut sents, &mut bw, &mut bs);
                        }
                        if is_skipped {
                            skip_depth = adj(skip_depth);
                        } else if tag_lower == "code" {
                            code_spans += usize::from(!is_close && !self_closing && skip_depth == 0);
                            code_depth = adj(code_depth);
                        }
                    }
                }
            }
            HtmlEvent::RawText { .. } | HtmlEvent::Comment { .. } | HtmlEvent::Cdata { .. } => {}
        }
        Ok(std::ops::ControlFlow::Continue(()))
    });
    flush(&mut words, &mut sents, &mut bw, &mut bs);
    let eff = sents.max(usize::from(words > 0));
    HtmlReadabilityStats {
        words,
        avg_sentence: if eff == 0 { 0.0 } else { words as f64 / eff as f64 },
        code_per_100w: if words == 0 { 0.0 } else { code_spans as f64 * 100.0 / words as f64 },
        rs_refs,
        forbidden_id,
        repo_internal_path,
    }
}

fn is_word_boundary_byte(b: Option<u8>) -> bool {
    !b.is_some_and(crate::rust_lex::is_ident_byte)
}

fn find_repo_internal_path(text: &str) -> Option<&'static str> {
    let bytes = text.as_bytes();
    ["crates/", "apps/", "xtask/"].into_iter().find(|&p| {
        text.match_indices(p)
            .any(|(pos, _)| pos.checked_sub(1).and_then(|i| bytes.get(i)).is_none_or(|b| !b.is_ascii_alphanumeric() && !matches!(b, b'_' | b'-')))
    })
}

pub(super) fn find_forbidden_guide_id(line: &str) -> Option<&str> {
    let b = line.as_bytes();
    let digits = |from: usize| b.get(from..).map_or(0, |s| s.iter().take_while(|c| c.is_ascii_digit()).count());
    for (i, &ch) in b.iter().enumerate() {
        if !is_word_boundary_byte(i.checked_sub(1).and_then(|p| b.get(p).copied())) {
            continue;
        }
        let end = if ch == b'R' {
            let d1 = digits(i + 1);
            let d2 = if d1 > 0 && b.get(i + 1 + d1) == Some(&b'.') { digits(i + 2 + d1) } else { 0 };
            (d2 > 0).then_some(i + 2 + d1 + d2)
        } else if line.get(i..).is_some_and(|s| s.starts_with("QOL-")) {
            let d = digits(i + 4);
            (d > 0).then_some(i + 4 + d)
        } else {
            None
        };
        if let Some(end) = end.filter(|&e| is_word_boundary_byte(b.get(e).copied())) {
            return line.get(i..end);
        }
    }
    None
}

pub(super) fn compute_guide_readability_stats(raw: &str) -> (f64, f64, usize) {
    let (mut words, mut sents, mut code_spans, mut rs_refs) = (0usize, 0usize, 0usize, 0usize);
    for_each_fenced_line(raw, |raw_line, in_fence| {
        if in_fence {
            return;
        }
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let t = line.trim();
        rs_refs += count_rs_refs(line);
        code_spans += line.bytes().filter(|&b| b == b'`').count() / 2;
        if t.is_empty()
            || t.starts_with(['|', '#'])
            || matches!(t, "---" | "***" | "___" | "$$")
            || t.starts_with("![")
            || t.starts_with("> [!")
            || (t.starts_with("<!--") && t.ends_with("-->"))
        {
            return;
        }
        let cleaned = t.trim_start_matches('>').trim();
        let w = cleaned.split_whitespace().count();
        if w > 0 {
            words += w;
            sents += count_sentence_terminators(cleaned, false, true);
        }
    });
    let eff = sents.max(usize::from(words > 0));
    (if eff == 0 { 0.0 } else { words as f64 / eff as f64 }, if words == 0 { 0.0 } else { code_spans as f64 * 100.0 / words as f64 }, rs_refs)
}
