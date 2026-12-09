//! `cargo xtask citations`: enforce `D1` rule 1 (`AGENTS.md` › Statistical Rigor & Verified
//! Oracles) across `crates/math`, `crates/stats`, `crates/fit`, and `crates/transform` (`R0.30`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::rust_lex::{
    CfgTestSubmoduleCache, RustLexer, blank_comments_and_literals, blank_comments_and_literals_both, count_newlines, find_char_literal_span,
    find_matching_delim, find_raw_string_span, is_cfg_test_only, is_ident_byte, skip_block_comment_end, skip_line_comment_end,
    skip_quoted_string_end,
};
use crate::scan_util::{WordBoundary, contains_bounded_span, format_error_list, is_real_dir, is_regular_file, read_dir_paths_sorted, rel_slash};

pub const NUMERICAL_SRC_DIRS: &[&str] = &["crates/math/src", "crates/stats/src", "crates/fit/src", "crates/transform/src"];
const ORACLE_CRATE_DIRS: &[&str] = &["crates/math", "crates/stats", "crates/fit", "crates/transform", "crates/chart", "crates/engine"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllowlistedModule {
    pub path: &'static str,
    pub reason: &'static str,
}

const fn allow(path: &'static str, reason: &'static str) -> AllowlistedModule {
    AllowlistedModule { path, reason }
}

pub const ALLOWLIST: &[AllowlistedModule] = &[
    allow("crates/math/src/lib.rs", "Crate-root module declarations, re-exports, and elementary axis-scale bijections"),
    allow("crates/math/src/error.rs", "Structured MathError enum and Display/Error trait implementations only"),
    allow("crates/math/src/pvalue.rs", "ConfidenceLevel bounds wrapper and p-value/significance-star string formatting presets"),
    allow("crates/math/src/dist/mod.rs", "Probability-distribution submodule declarations and re-exports only"),
    allow("crates/math/src/linalg/mod.rs", "Linear-algebra submodule declarations and re-exports only"),
    allow("crates/math/src/linalg/matrix.rs", "Bounds-checked DenseMatrix storage delegating accumulation to cited sum module"),
    allow("crates/math/src/special/mod.rs", "Special-function submodule declarations and re-exports only"),
    allow("crates/stats/src/lib.rs", "Crate-root module declarations, re-exports, and AnalysisKind dispatch to cited submodules"),
    allow("crates/stats/src/error.rs", "Structured StatsError enum and Display/Error trait implementations only"),
    allow("crates/fit/src/lib.rs", "Crate-root module declarations and public re-exports only"),
    allow("crates/fit/src/error.rs", "Structured FitError, FitStatus, and ParameterStatus types without numerical routines"),
    allow("crates/fit/src/types.rs", "Regression input/output data structures, HookSource lookup, and sheet-to-series plumbing"),
    allow("crates/fit/src/tex_format.rs", "Canonical TeX-subset string formatting for equations and numeric coefficients"),
    allow("crates/transform/src/lib.rs", "Crate-root module declarations and public re-exports only"),
    allow("crates/transform/src/error.rs", "Structured TransformError enum and Display/Error trait implementations only"),
    allow("crates/transform/src/archetype_convert.rs", "Structural table-archetype conversion and cell/exclusion coordinate remapping"),
    allow("crates/transform/src/import.rs", "Four-stage delimited/linked cell import, range placement, and sheet-link cycle detection"),
    allow("crates/transform/src/plate_and_tidy.rs", "96/384-well microplate grid indexing, .cbtemplate JSON codec, and tidy pivot"),
    allow("crates/transform/src/formula/mod.rs", "Formula-engine submodule declarations and re-exports only"),
    allow("crates/transform/src/formula/parser.rs", "Formula lexer, AST types, and Pratt recursive-descent expression parser"),
    allow("crates/transform/src/formula/dag.rs", "Formula column-dependency extraction and topological DAG scheduling"),
    allow("crates/transform/src/formula/eval.rs", "Spreadsheet expression/window interpreter delegating math to cited curvebook_math"),
    allow("crates/transform/src/ops/mod.rs", "TransformContext hook lookup, ResultSheet wrapper, and TransformAnalysisSpec dispatcher"),
    allow("crates/transform/src/ops/reshape_select.rs", "Table transposition, row decimation/binning, and predicate row-selection plumbing"),
    allow("crates/transform/src/ops/normalize_baseline.rs", "Linear endpoint normalization and row/column baseline subtraction or ratio plumbing"),
    allow("crates/transform/src/ops/math.rs", "Cell-wise algebraic preset dispatch and first-order/endpoint spread propagation"),
    allow("crates/transform/src/simulate.rs", "Synthetic XY table scaffolding evaluating preset curves and DeterministicRng noise"),
];

pub const ORACLE_COVERAGE_ALLOWLIST: &[AllowlistedModule] = &[
    allow("crates/math/src/format.rs", "Decimal/significant-figure string formatting primitives verified by exact unit tests"),
    allow(
        "crates/stats/src/categorical/sheet.rs",
        "ResultSheet wrapper delegating numerical computation to oracle-verified categorical submodules via run_analysis",
    ),
    allow(
        "crates/stats/src/multivariate/sheet/mod.rs",
        "ResultSheet wrapper delegating numerical computation to oracle-verified multivariate submodules via run_analysis",
    ),
    allow(
        "crates/stats/src/two_group/sheet.rs",
        "ResultSheet wrapper delegating numerical computation to oracle-verified two_group submodules via run_analysis",
    ),
    allow("crates/fit/src/library/curves.rs", "Model-library lookup table exercised through library::resolve_model by oracle-verified fit suites"),
    allow(
        "crates/fit/src/library/nist.rs",
        "NIST StRD model-library lookup table exercised through library::resolve_model by crates/fit/tests/nist_strd.rs",
    ),
];

const GENERIC_METHOD_NAMES: &str = "new default from into len is_empty get set clear push pop iter fmt clone eq cmp hash as_slice as_str name id kind value values count size dim rows cols width height with_capacity builder build";

const NON_AUTHOR_CAPITALIZED_WORDS: &str = "Algorithm Audit Chapter Column Columns Computes Default Equation Error Example Examples Figure Item Layer Maximum Minimum Mode Model Module Note Notes Option Output Part Phase Port Returns Row Rows Rule Rules Section See Sheet Stage Step Supports Table Tables Test Tests Value Values Version Wave";
const EXPLICIT_REFERENCE_MARKERS: &str = "doi:10.|doi.org/10.|dlmf.nist.gov|nist digital library of mathematical functions|nist strd|statistical reference datasets|itl.nist.gov/div898/strd|abramowitz & stegun|abramowitz and stegun";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CitationStats {
    pub total_modules: usize,
    pub allowlisted_modules: usize,
    pub private_only_modules: usize,
    pub cited_modules: usize,
    pub verified_public_routines: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CitationViolation {
    pub path: String,
    pub line: usize,
    pub detail: String,
}

impl std::fmt::Display for CitationViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.path, self.line, self.detail)
    }
}

fn push_cit(out: &mut Vec<CitationViolation>, path: impl Into<String>, line: usize, detail: impl Into<String>) {
    out.push(CitationViolation { path: path.into(), line, detail: detail.into() });
}

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(format!("usage: cargo xtask citations (unexpected args: `{}`)", args.join(" ")));
    }
    let (stats, violations) = check_workspace_with_allowlists(root, NUMERICAL_SRC_DIRS, ALLOWLIST, ORACLE_COVERAGE_ALLOWLIST)?;
    if violations.is_empty() {
        println!(
            "citations: 0 violations ({} cited numerical module(s), {} public routine(s), {} allow-listed plumbing/error/re-export module(s), {} private-only module(s))",
            stats.cited_modules, stats.verified_public_routines, stats.allowlisted_modules, stats.private_only_modules
        );
        return Ok(());
    }
    Err(format_error_list("D1 citation violation(s) found", &violations))
}

fn validate_allowlist<'a>(
    root: &Path,
    src_dirs: &[&str],
    allowlist: &'a [AllowlistedModule],
    violations: &mut Vec<CitationViolation>,
) -> BTreeMap<&'a str, &'a str> {
    let mut allow_map = BTreeMap::new();
    for entry in allowlist {
        let path = entry.path.trim();
        if path.is_empty() {
            push_cit(violations, "<allowlist>", 1, "allow-list contains an empty module path");
            continue;
        }
        if entry.reason.trim().is_empty() {
            push_cit(violations, path, 1, "allow-listed module must provide a non-empty stated reason");
        }
        if allow_map.insert(path, entry.reason).is_some() {
            push_cit(violations, path, 1, "duplicate allow-list entry");
            continue;
        }
        let ok_dir = src_dirs.iter().any(|d| path.starts_with(d) && path.as_bytes().get(d.len()) == Some(&b'/'));
        if !ok_dir || !Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("rs")) {
            push_cit(violations, path, 1, format!("allow-listed path `{path}` is not a `.rs` module inside {src_dirs:?}"));
        } else if !is_regular_file(&root.join(path)) {
            push_cit(violations, path, 1, format!("stale or symlinked allow-list entry: `{path}` is not a regular file on disk"));
        }
    }
    allow_map
}

pub fn check_workspace_with_allowlists(
    root: &Path,
    src_dirs: &[&str],
    allowlist: &[AllowlistedModule],
    coverage_allowlist: &[AllowlistedModule],
) -> Result<(CitationStats, Vec<CitationViolation>), String> {
    let (mut stats, mut violations) = (CitationStats::default(), Vec::new());
    let allow_map = validate_allowlist(root, src_dirs, allowlist, &mut violations);
    let coverage_allow_map = validate_allowlist(root, src_dirs, coverage_allowlist, &mut violations);
    let mut d1_modules = Vec::new();
    for &src_rel in src_dirs {
        let dir = root.join(src_rel);
        if !is_real_dir(&dir) {
            push_cit(&mut violations, src_rel, 1, "numerical crate source directory does not exist");
            continue;
        }
        let mut rs_files = Vec::new();
        collect_rs_files_fail_closed(root, &dir, &mut violations, &mut rs_files)?;
        rs_files.sort();
        if rs_files.is_empty() {
            push_cit(&mut violations, src_rel, 1, "numerical crate source directory contains zero `.rs` files");
            continue;
        }
        let mut cfg_test_cache = CfgTestSubmoduleCache::default();
        for rel in rs_files.into_iter().filter(|r| !cfg_test_cache.is_cfg_test_only_submodule(root, r)) {
            stats.total_modules += 1;
            if allow_map.contains_key(rel.as_str()) {
                stats.allowlisted_modules += 1;
                continue;
            }
            let report = scan_module_source(&rel, &std::fs::read_to_string(root.join(&rel)).map_err(|e| format!("{rel}: {e}"))?);
            if report.public_routines == 0 {
                stats.private_only_modules += 1;
            } else {
                d1_modules.push((rel, report.public_routine_names));
                if report.violations.is_empty() {
                    (stats.cited_modules, stats.verified_public_routines) =
                        (stats.cited_modules + 1, stats.verified_public_routines + report.public_routines);
                } else {
                    violations.extend(report.violations);
                }
            }
        }
    }
    let oracle_kinds = check_oracle_case_files(root, &mut violations)?;
    let test_evidence = check_d1_test_oracles(root, src_dirs, &oracle_kinds, &mut violations)?;
    check_d1_oracle_coverage(&d1_modules, &coverage_allow_map, &test_evidence, &mut violations);
    violations.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.line.cmp(&b.line)).then_with(|| a.detail.cmp(&b.detail)));
    Ok((stats, violations))
}

fn collect_rs_files_fail_closed(root: &Path, dir: &Path, violations: &mut Vec<CitationViolation>, out: &mut Vec<String>) -> Result<(), String> {
    for path in read_dir_paths_sorted(dir)? {
        let (meta, rel) = (std::fs::symlink_metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?, rel_slash(root, &path)?);
        if meta.file_type().is_symlink() {
            push_cit(violations, rel, 1, "symlink is forbidden inside governed numerical crate source directory");
        } else if meta.is_dir() {
            collect_rs_files_fail_closed(root, &path, violations, out)?;
        } else if meta.is_file() && path.extension().is_some_and(|e| e == "rs") {
            out.push(rel);
        }
    }
    Ok(())
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ModuleScanReport {
    pub module_cited: bool,
    pub public_routines: usize,
    pub public_routine_names: Vec<String>,
    pub violations: Vec<CitationViolation>,
}

#[derive(Debug, Clone)]
enum Token {
    InnerDoc(String),
    OuterDoc(String),
    OuterAttr { is_cfg_test: bool },
    Ident { text: String, line: usize },
    Punct(u8),
    Other,
}

#[must_use]
pub fn scan_module_source(rel_path: &str, source: &str) -> ModuleScanReport {
    let tokens = lex_module(source);
    let module_doc: Vec<&str> = tokens.iter().map_while(|t| if let Token::InnerDoc(s) = t { Some(s.as_str()) } else { None }).collect();
    let mut report = ModuleScanReport { module_cited: cites_published_reference(&module_doc.join("\n")), ..ModuleScanReport::default() };
    parse_container_items(&tokens, 0, tokens.len(), rel_path, &mut report);
    report
}

fn parse_container_items(tokens: &[Token], mut idx: usize, end: usize, rel_path: &str, report: &mut ModuleScanReport) {
    let (mut pending_doc, mut cfg_test_item) = (String::new(), false);
    while idx < end {
        match &tokens[idx] {
            Token::InnerDoc(_) => idx += 1,
            Token::OuterDoc(doc) => {
                if !pending_doc.is_empty() {
                    pending_doc.push('\n');
                }
                pending_doc.push_str(doc);
                idx += 1;
            }
            Token::OuterAttr { is_cfg_test } => (cfg_test_item, idx) = (cfg_test_item | *is_cfg_test, idx + 1),
            Token::Punct(b';' | b'}') => (pending_doc.clear(), cfg_test_item = false, idx += 1).0,
            _ if cfg_test_item => (idx = skip_item(tokens, idx, end), pending_doc.clear(), cfg_test_item = false).1,
            _ => (idx = inspect_item(tokens, idx, end, &pending_doc, rel_path, report), pending_doc.clear()).1,
        }
    }
}

fn inspect_item(tokens: &[Token], idx: usize, end: usize, item_doc: &str, rel_path: &str, report: &mut ModuleScanReport) -> usize {
    let (is_bare_pub, kw_idx) = parse_visibility(tokens, idx, end);
    let Some(Token::Ident { text: kw, .. }) = tokens.get(kw_idx) else { return skip_item(tokens, idx, end) };
    if is_bare_pub && let Some((fn_name, fn_line, after)) = match_fn_signature(tokens, kw_idx, end) {
        report.public_routines += 1;
        report.public_routine_names.push(fn_name.clone());
        if !report.module_cited && !cites_published_reference(item_doc) {
            push_cit(
                &mut report.violations,
                rel_path,
                fn_line,
                format!("public routine `{fn_name}` lacks a published D1 literature citation in its `///` doc comment or module `//!` header"),
            );
        }
        return skip_item(tokens, after, end);
    }
    if matches!(kw.as_str(), "mod" | "impl") {
        enter_or_skip_container(tokens, kw_idx + 1, end, kw == "impl", rel_path, report)
    } else {
        skip_item(tokens, idx, end)
    }
}

fn parse_visibility(tokens: &[Token], idx: usize, end: usize) -> (bool, usize) {
    if !matches!(tokens.get(idx), Some(Token::Ident { text, .. }) if text == "pub") {
        return (false, idx);
    }
    if matches!(tokens.get(idx + 1), Some(Token::Punct(b'('))) {
        let next = ((idx + 2)..end).find(|&cur| matches!(tokens.get(cur), Some(Token::Ident { text: w, .. }) if matches!(w.as_str(), "fn" | "const" | "async" | "unsafe" | "extern" | "struct" | "enum" | "union" | "type" | "trait" | "mod" | "use" | "static")));
        return (false, next.unwrap_or(end));
    }
    (true, idx + 1)
}

fn match_fn_signature(tokens: &[Token], mut idx: usize, end: usize) -> Option<(String, usize, usize)> {
    while let Some(Token::Ident { text, .. }) = tokens.get(idx).filter(|_| idx < end) {
        match text.as_str() {
            "const" | "async" | "unsafe" => idx += 1,
            "extern" => idx += 1 + usize::from(matches!(tokens.get(idx + 1), Some(Token::Other))),
            "fn" => {
                return match tokens.get(idx + 1) {
                    Some(Token::Ident { text: name, line }) => Some((name.clone(), *line, idx + 2)),
                    _ => None,
                };
            }
            _ => return None,
        }
    }
    None
}

fn enter_or_skip_container(
    tokens: &[Token],
    mut idx: usize,
    end: usize,
    reject_trait_for: bool,
    rel_path: &str,
    report: &mut ModuleScanReport,
) -> usize {
    let (mut saw_for, mut in_where, mut p, mut b, mut a) = (false, false, 0usize, 0usize, 0usize);
    while idx < end {
        let flat = p == 0 && b == 0 && a == 0;
        match &tokens[idx] {
            Token::Punct(b';') if p == 0 && b == 0 => return idx + 1,
            Token::Punct(b'(') => p += 1,
            Token::Punct(b')') => p = p.saturating_sub(1),
            Token::Punct(b'[') => b += 1,
            Token::Punct(b']') => b = b.saturating_sub(1),
            Token::Punct(b'<') => a += 1,
            Token::Punct(b'>') => a = a.saturating_sub(1),
            Token::Ident { text, .. } if reject_trait_for && flat && text == "where" => in_where = true,
            Token::Ident { text, .. } if reject_trait_for && flat && !in_where && text == "for" => saw_for = true,
            Token::Punct(b'{') => {
                let close = find_matching_rbrace(tokens, idx, end);
                if flat {
                    if !saw_for {
                        parse_container_items(tokens, idx + 1, close, rel_path, report);
                    }
                    return (close + 1).min(end);
                }
                idx = (close + 1).min(end);
                continue;
            }
            _ => {}
        }
        idx += 1;
    }
    end
}

fn skip_item(tokens: &[Token], mut idx: usize, end: usize) -> usize {
    let (mut p, mut b) = (0usize, 0usize);
    while idx < end {
        match tokens[idx] {
            Token::Punct(b'(') => p += 1,
            Token::Punct(b')') => p = p.saturating_sub(1),
            Token::Punct(b'[') => b += 1,
            Token::Punct(b']') => b = b.saturating_sub(1),
            Token::Punct(b';') if p == 0 && b == 0 => return idx + 1,
            Token::Punct(b'{') => {
                let close = find_matching_rbrace(tokens, idx, end);
                if p == 0 && b == 0 && !matches!(tokens.get(close + 1), Some(Token::Punct(b'>'))) {
                    return (close + 1).min(end);
                }
                idx = (close + 1).min(end);
                continue;
            }
            _ => {}
        }
        idx += 1;
    }
    end
}

fn find_matching_rbrace(tokens: &[Token], open_idx: usize, end: usize) -> usize {
    let (mut depth, mut cur) = (0usize, open_idx);
    while cur < end {
        match tokens[cur] {
            Token::Punct(b'{') => depth += 1,
            Token::Punct(b'}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return cur;
                }
            }
            _ => {}
        }
        cur += 1;
    }
    end
}

#[must_use]
pub fn cites_published_reference(doc: &str) -> bool {
    if doc.trim().is_empty() {
        return false;
    }
    let lower = doc.to_ascii_lowercase();
    EXPLICIT_REFERENCE_MARKERS.split('|').any(|m| lower.contains(m))
        || lower.match_indices("isbn").any(|(pos, _)| {
            (pos == 0 || !lower.as_bytes()[pos - 1].is_ascii_alphanumeric())
                && lower.get(pos + 4..).is_some_and(|r| {
                    r.strip_prefix("-13")
                        .or_else(|| r.strip_prefix("-10"))
                        .unwrap_or(r)
                        .trim_start_matches([' ', ':', '-'])
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_digit)
                })
        })
        || contains_author_year_citation(doc)
}

fn contains_author_year_citation(doc: &str) -> bool {
    let bytes = doc.as_bytes();
    if bytes.len() < 4 {
        return false;
    }
    let disallowed: BTreeSet<&str> = NON_AUTHOR_CAPITALIZED_WORDS.split_ascii_whitespace().collect();
    for idx in 0..=bytes.len() - 4 {
        if !is_publication_year_at(bytes, idx) {
            continue;
        }
        let mut ws = idx.saturating_sub(56);
        while ws > 0 && !doc.is_char_boundary(ws) {
            ws -= 1;
        }
        let Some(mut prefix) = doc.get(ws..idx) else { continue };
        if let Some((_, after)) = prefix.rsplit_once(['<', '>', '=', '[', ']', '`', '\n']) {
            prefix = after;
        }
        let trimmed = prefix.trim_end();
        let next_after = bytes.get(idx + 4 + usize::from(bytes.get(idx + 4).is_some_and(|b| matches!(b, b'a'..=b'd')))).copied();
        if trimmed.strip_suffix('(').or_else(|| trimmed.strip_suffix(',')).is_some_and(|p| author_clause_ends_with_surname(p, &disallowed))
            || (matches!(next_after, Some(b')' | b';' | b',' | b']'))
                && trimmed.rsplit_once(['(', ';']).is_some_and(|(_, inside)| author_clause_ends_with_surname(inside, &disallowed)))
            || (matches!(next_after, None | Some(b')' | b';' | b',' | b'.' | b':' | b']' | b'\n' | b'\r'))
                && (trimmed.ends_with("et al.") || trimmed.ends_with("et al") || trimmed.contains('&'))
                && author_clause_ends_with_surname(trimmed, &disallowed))
        {
            return true;
        }
    }
    false
}

fn author_clause_ends_with_surname(clause: &str, disallowed: &BTreeSet<&str>) -> bool {
    const CONN: &str = "and et al de van von di la le del der den ed eds";
    let tail = clause.rsplit_once(['.', '!', '?', ':']).map_or(clause, |(h, a)| {
        if a.trim().is_empty() || h.trim_end().ends_with("al") || h.trim_end().chars().last().is_some_and(char::is_uppercase) { clause } else { a }
    });
    for w in tail.split(|c: char| !(c.is_alphabetic() || matches!(c, '\'' | '\u{2019}' | '-' | '&'))).filter(|w| !w.is_empty()).rev() {
        let wl = w.to_ascii_lowercase();
        if w == "&" || CONN.split_ascii_whitespace().any(|c| c == wl) {
            continue;
        }
        let t = w.trim_matches(['\'', '\u{2019}', '-']);
        if t.len() == 1 && t.chars().all(char::is_uppercase) {
            continue;
        }
        let mut chars = t.chars();
        return chars.next().is_some_and(char::is_uppercase) && chars.any(char::is_lowercase) && !disallowed.contains(t);
    }
    false
}

fn is_publication_year_at(bytes: &[u8], idx: usize) -> bool {
    let Some(s) = bytes.get(idx..idx + 4).filter(|s| s.iter().all(u8::is_ascii_digit)) else { return false };
    let year = usize::from(s[0] - b'0') * 1000 + usize::from(s[1] - b'0') * 100 + usize::from(s[2] - b'0') * 10 + usize::from(s[3] - b'0');
    if !(1700..=2035).contains(&year)
        || (idx > 0
            && (bytes[idx - 1].is_ascii_alphanumeric() || matches!(bytes[idx - 1], b'<' | b'>' | b'=' | b'+' | b'-' | b'*' | b'/' | b'.' | b'_')))
    {
        return false;
    }
    bytes.get(idx + 4).is_none_or(|&next| {
        !(next.is_ascii_digit()
            || matches!(next, b'.' | b'_')
            || (next.is_ascii_alphabetic() && !(matches!(next, b'a'..=b'd') && !bytes.get(idx + 5).is_some_and(u8::is_ascii_alphanumeric)))
            || (next == b'-'
                && bytes.get(idx + 5).is_some_and(u8::is_ascii_digit)
                && bytes.get(idx + 6).is_some_and(u8::is_ascii_digit)
                && !bytes.get(idx + 7).is_some_and(u8::is_ascii_digit)))
    })
}

fn skip_string_or_char(source: &str, bytes: &[u8], i: usize, line: &mut usize) -> Option<usize> {
    if let Some((_, n, _)) = find_raw_string_span(bytes, i) {
        *line += count_newlines(&bytes[i..n]);
        Some(n)
    } else if bytes[i] == b'"' {
        let n = skip_quoted_string_end(bytes, i);
        *line += count_newlines(&bytes[i..n]);
        Some(n)
    } else if bytes[i] == b'\'' {
        Some(find_char_literal_span(source, i).map_or(i + 1, |(_, eq)| eq + 1))
    } else {
        None
    }
}

fn lex_module(source: &str) -> Vec<Token> {
    let (bytes, mut tokens, mut i, mut line) = (source.as_bytes(), Vec::new(), 0usize, 1usize);
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            (line, i) = (line + usize::from(b == b'\n'), i + 1);
        } else if bytes.get(i..i + 2) == Some(b"//") {
            let end = skip_line_comment_end(bytes, i);
            let slice = source.get(i..end).unwrap_or("");
            if let Some(inner) = slice.strip_prefix("//!") {
                tokens.push(Token::InnerDoc(inner.trim().to_owned()));
            } else if let Some(outer) = slice.strip_prefix("///").filter(|s| !s.starts_with('/')) {
                tokens.push(Token::OuterDoc(outer.trim().to_owned()));
            }
            i = end;
        } else if bytes.get(i..i + 2) == Some(b"/*") {
            let (is_inner, is_outer) =
                (bytes.get(i + 2) == Some(&b'!'), bytes.get(i + 2) == Some(&b'*') && !matches!(bytes.get(i + 3), Some(b'*' | b'/')));
            let end = skip_block_comment_end(bytes, i);
            line += count_newlines(&bytes[i..end]);
            if (is_inner || is_outer)
                && let Some(body) = source.get(i + 3..end.saturating_sub(2))
            {
                tokens.push(if is_inner { Token::InnerDoc(body.trim().to_owned()) } else { Token::OuterDoc(body.trim().to_owned()) });
            }
            i = end;
        } else if b == b'#' && (bytes.get(i + 1) == Some(&b'[') || bytes.get(i + 1..i + 3) == Some(b"![")) {
            i = lex_attribute(source, i, &mut line, &mut tokens);
        } else if let Some(n) = skip_string_or_char(source, bytes, i, &mut line) {
            if b != b'\'' {
                tokens.push(Token::Other);
            }
            i = n;
        } else if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            tokens.push(Token::Ident { text: source.get(start..i).unwrap_or("").to_owned(), line });
        } else if matches!((b, bytes.get(i + 1).copied()), (b'-' | b'=', Some(b'>')) | (b'<' | b'>', Some(b'='))) {
            tokens.push(Token::Other);
            i += 2;
        } else {
            if matches!(b, b'(' | b')' | b'[' | b']' | b'<' | b'>' | b'{' | b'}' | b';') {
                tokens.push(Token::Punct(b));
            }
            i += source.get(i..).and_then(|s| s.chars().next()).map_or(1, char::len_utf8);
        }
    }
    tokens
}

fn lex_attribute(source: &str, start: usize, line: &mut usize, tokens: &mut Vec<Token>) -> usize {
    let bytes = source.as_bytes();
    let is_inner = bytes.get(start + 1) == Some(&b'!');
    let open = start + 1 + usize::from(is_inner);
    let (mut depth, mut i) = (0usize, open);
    while i < bytes.len() {
        let b = bytes[i];
        if bytes.get(i..i + 2) == Some(b"//") {
            i = skip_line_comment_end(bytes, i);
        } else if bytes.get(i..i + 2) == Some(b"/*") {
            let n = skip_block_comment_end(bytes, i);
            (*line, i) = (*line + count_newlines(&bytes[i..n]), n);
        } else if let Some(n) = skip_string_or_char(source, bytes, i, line) {
            i = n;
        } else {
            (*line, i) = (*line + usize::from(b == b'\n'), i + 1);
            if b == b'[' {
                depth += 1;
            } else if b == b']' {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
        }
    }
    let inside = source.get(open + 1..i.saturating_sub(1)).unwrap_or_default().trim();
    if let Some(doc_val) = inside.strip_prefix("doc").and_then(|r| r.trim_start().strip_prefix('=')).and_then(parse_rust_string_lit) {
        tokens.push(if is_inner { Token::InnerDoc(doc_val) } else { Token::OuterDoc(doc_val) });
    } else if !is_inner {
        let compact: String = inside.chars().filter(|c| !c.is_whitespace()).collect();
        tokens.push(Token::OuterAttr { is_cfg_test: is_cfg_test_only(&compact) });
    }
    i
}

struct FileOracleEvidence {
    rel: String,
    has_non_reg: bool,
    has_reg: bool,
    idents: BTreeSet<String>,
}

fn collect_idents(blanked: &str) -> BTreeSet<String> {
    let (bytes, mut out, mut i) = (blanked.as_bytes(), BTreeSet::new(), 0usize);
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let s = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            if let Some(id) = blanked.get(s..i) {
                out.insert(id.to_owned());
            }
        } else {
            i += 1;
        }
    }
    out
}

fn oracle_comment_tail(comment_body: &str) -> Option<&str> {
    let t = comment_body.trim_start_matches(['/', '!', '*', ' ', '\t']);
    t.get(..7).filter(|p| p.eq_ignore_ascii_case("oracle:")).and_then(|_| t.get(7..))
}

fn oracle_comment_has_valid_source(tail: &str) -> bool {
    let low = tail.to_ascii_lowercase();
    cites_published_reference(tail)
        || low.contains("tests/oracles/")
        || low.contains(".json")
        || low.contains("closed-form")
        || low.contains("closed form")
        || low.contains("by definition")
        || [
            "nist",
            "strd",
            "dlmf",
            "iso",
            "iec",
            "textbook",
            "analytical",
            "analytic",
            "derivation",
            "derived",
            "exact",
            "identity",
            "formula",
            "algebraic",
        ]
        .iter()
        .any(|w| contains_bounded_span(&low, w, WordBoundary::NonIdent, WordBoundary::NonIdent))
}

fn check_oracle_comments_in_ranges(rel: &str, raw: &str, ranges: &[(usize, usize)], violations: &mut Vec<CitationViolation>) -> bool {
    let (mut has_valid, bytes) = (false, raw.as_bytes());
    for &(start, end) in ranges {
        let base_line = count_newlines(&bytes[..start]);
        let Some(slice) = raw.get(start..end) else { continue };
        let mut lex = RustLexer::new(slice);
        while !lex.is_eof() {
            if let Some((rel_line, body)) = lex.try_read_comment() {
                for (off, sub) in body.lines().enumerate() {
                    if let Some(tail) = oracle_comment_tail(sub) {
                        if oracle_comment_has_valid_source(tail) {
                            has_valid = true;
                        } else {
                            push_cit(
                                violations,
                                rel,
                                base_line + rel_line + off,
                                "oracle comment must name a case file (`tests/oracles/*.json`), NIST StRD dataset, published citation, or derivation note (`analytical`/`derivation`/`exact`/`closed-form`/`identity`/`formula`)",
                            );
                        }
                    }
                }
            } else if lex.try_skip_char_literal() || lex.try_read_raw_string().is_some() || lex.try_read_quoted_string().is_some() {
            } else {
                lex.advance_one();
            }
        }
    }
    has_valid
}

fn check_d1_test_oracles(
    root: &Path,
    src_dirs: &[&str],
    oracle_kinds: &BTreeMap<String, BTreeSet<String>>,
    violations: &mut Vec<CitationViolation>,
) -> Result<Vec<FileOracleEvidence>, String> {
    let d1_crates: BTreeSet<&str> = src_dirs.iter().filter_map(|d| d.strip_suffix("/src")).collect();
    let mut crate_dirs: BTreeSet<&str> = d1_crates.clone();
    crate_dirs.extend(ORACLE_CRATE_DIRS.iter().copied().filter(|c| is_real_dir(&root.join(c))));
    let mut cfg_test_cache = CfgTestSubmoduleCache::default();
    let mut test_files = Vec::new();
    for crate_rel in crate_dirs {
        let is_d1 = d1_crates.contains(crate_rel);
        let src_dir = root.join(crate_rel).join("src");
        if is_real_dir(&src_dir) {
            let mut src_rs = Vec::new();
            collect_rs_files_fail_closed(root, &src_dir, violations, &mut src_rs)?;
            for rel in src_rs {
                let whole_file = cfg_test_cache.is_cfg_test_only_submodule(root, &rel);
                test_files.push((rel, whole_file, is_d1));
            }
        }
        let tests_dir = root.join(crate_rel).join("tests");
        if is_real_dir(&tests_dir) {
            let mut t_rs = Vec::new();
            collect_rs_files_fail_closed(root, &tests_dir, violations, &mut t_rs)?;
            test_files.extend(t_rs.into_iter().map(|r| (r, true, is_d1)));
        }
    }
    test_files.sort();
    test_files.dedup();
    let mut evidence = Vec::new();
    for (rel, whole_file, is_d1) in test_files {
        let raw = std::fs::read_to_string(root.join(&rel)).map_err(|e| format!("{rel}: {e}"))?;
        let blanked = blank_comments_and_literals(&raw);
        let ranges = test_code_ranges(&blanked, whole_file);
        let has_valid_comment = check_oracle_comments_in_ranges(&rel, &raw, &ranges, violations);
        if is_d1 && !file_loads_reference_oracles(&raw) {
            for (ln, lit) in find_unannotated_d1_oracle_assertions(&raw, &blanked, &ranges) {
                push_cit(
                    violations,
                    &rel,
                    ln,
                    format!(
                        "D1 test assertion compares against non-trivial numeric literal `{lit}` without `tests/reference/` / `nist_strd` loader or `// oracle: <source>` within 3 lines"
                    ),
                );
            }
        }
        if is_d1 {
            let (mut has_non_reg, mut has_reg) = (
                has_valid_comment
                    || raw.contains("nist_strd")
                    || raw.contains("nist/GEAR.DAT")
                    || raw.contains("curvebook_testkit::relations")
                    || rel.ends_with("/relations.rs"),
                false,
            );
            for inc in extract_include_str_paths(&raw) {
                if let Some(resolved) = resolve_repo_rel_path(&rel, &inc)
                    && let Some(kinds) = oracle_kinds.get(&resolved)
                {
                    has_non_reg |= kinds.iter().any(|k| matches!(k.as_str(), "certified" | "published" | "tool" | "exact"));
                    has_reg |= kinds.contains("regression");
                }
            }
            if has_non_reg || has_reg {
                evidence.push(FileOracleEvidence { rel, has_non_reg, has_reg, idents: collect_idents(&blanked) });
            }
        }
    }
    Ok(evidence)
}

fn check_d1_oracle_coverage(
    d1_modules: &[(String, Vec<String>)],
    coverage_allow_map: &BTreeMap<&str, &str>,
    evidence: &[FileOracleEvidence],
    violations: &mut Vec<CitationViolation>,
) {
    let generic: BTreeSet<&str> = GENERIC_METHOD_NAMES.split_ascii_whitespace().collect();
    for (mod_rel, pub_fns) in d1_modules {
        if coverage_allow_map.contains_key(mod_rel.as_str()) {
            continue;
        }
        let crate_tests_prefix = mod_rel.split_once("/src/").map_or("", |(c, _)| c);
        let tests_prefix = format!("{crate_tests_prefix}/tests/");
        let mut targets: Vec<&str> = pub_fns.iter().map(String::as_str).filter(|n| !generic.contains(n)).collect();
        if targets.is_empty() {
            let p = Path::new(mod_rel);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let fallback = if stem == "mod" { p.parent().and_then(|d| d.file_name()).and_then(|s| s.to_str()).unwrap_or("") } else { stem };
            if !fallback.is_empty() {
                targets.push(fallback);
            }
        }
        let (mut has_non_reg, mut has_reg) = (false, false);
        for ev in evidence {
            if ev.rel == *mod_rel || (ev.rel.starts_with(&tests_prefix) && targets.iter().any(|t| ev.idents.contains(*t))) {
                has_non_reg |= ev.has_non_reg;
                has_reg |= ev.has_reg;
            }
        }
        if !has_non_reg {
            let status = if has_reg { "only `regression` oracle evidence" } else { "zero oracle evidence" };
            push_cit(
                violations,
                mod_rel,
                1,
                format!(
                    "D1 module has {status}; add non-`regression` oracle evidence (`tool`/`certified`/`published`/`exact`/`R28.10` relation) or an explicit `ORACLE_COVERAGE_ALLOWLIST` entry"
                ),
            );
        }
    }
}

fn file_loads_reference_oracles(raw: &str) -> bool {
    ["tests/reference", "tests/oracles", "nist_strd", "load_reference", "read_to_string", "oracle_dataset", "reference_dir", "load_oracle"]
        .iter()
        .any(|m| raw.contains(m))
        || extract_include_str_paths(raw).iter().any(|p| p.contains("oracles/") || p.contains("reference/") || p.contains("nist"))
}

fn has_oracle_comment_near(raw_lines: &[&str], stmt_line: usize, lit_line: usize) -> bool {
    let start = stmt_line.saturating_sub(4);
    let end = lit_line.min(raw_lines.len());
    raw_lines[start..end]
        .iter()
        .any(|line| line.find("//").and_then(|c| line.get(c + 2..)).and_then(oracle_comment_tail).is_some_and(oracle_comment_has_valid_source))
}

fn test_code_ranges(blanked: &str, whole_file: bool) -> Vec<(usize, usize)> {
    if whole_file {
        return vec![(0, blanked.len())];
    }
    let bytes = blanked.as_bytes();
    let (mut ranges, mut i) = (Vec::new(), 0usize);
    while i < bytes.len() {
        if bytes[i] == b'#'
            && bytes.get(i + 1) == Some(&b'[')
            && let Some(attr_end) = find_matching_delim(bytes, i + 1, b'[', b']')
        {
            let compact: String = blanked.get(i + 2..attr_end).unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
            if is_cfg_test_only(&compact)
                && let Some((brace_open, brace_close)) = next_item_brace_span(blanked, attr_end + 1)
            {
                ranges.push((brace_open, brace_close + 1));
                i = brace_close + 1;
                continue;
            }
            i = attr_end + 1;
            continue;
        }
        i += 1;
    }
    ranges
}

fn next_item_brace_span(blanked: &str, from: usize) -> Option<(usize, usize)> {
    let bytes = blanked.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'#' if bytes.get(i + 1) == Some(&b'[') => {
                i = find_matching_delim(bytes, i + 1, b'[', b']')? + 1;
            }
            b'{' => return Some((i, find_matching_delim(bytes, i, b'{', b'}')?)),
            b';' => return None,
            _ => i += 1,
        }
    }
    None
}

fn find_unannotated_d1_oracle_assertions(raw: &str, blanked: &str, ranges: &[(usize, usize)]) -> Vec<(usize, String)> {
    const ASSERT_FNS: &[&str] = &[
        "assert_eq",
        "assert_ne",
        "assert_approx_eq",
        "assert_rel_close",
        "assert_close",
        "assert_num_cell_approx",
        "assert_approx",
        "assert_same_f32",
        "assert_same_f64",
        "assert",
    ];
    let raw_lines: Vec<&str> = raw.lines().collect();
    let bytes = blanked.as_bytes();
    let mut out = Vec::new();
    for &(range_start, range_end) in ranges {
        let mut i = range_start;
        while i < range_end {
            let b = bytes[i];
            if !(b.is_ascii_alphabetic() || b == b'_') {
                i += 1;
                continue;
            }
            let ident_start = i;
            while i < range_end && is_ident_byte(bytes[i]) {
                i += 1;
            }
            let ident = blanked.get(ident_start..i).unwrap_or("");
            let prev_ok = ident_start == 0 || (!is_ident_byte(bytes[ident_start - 1]) && bytes[ident_start - 1] != b'.');
            if !prev_ok || !ASSERT_FNS.contains(&ident) {
                continue;
            }
            let mut p = i;
            let is_macro = matches!(ident, "assert_eq" | "assert_ne" | "assert");
            if is_macro {
                while p < range_end && bytes[p].is_ascii_whitespace() {
                    p += 1;
                }
                if bytes.get(p) != Some(&b'!') {
                    continue;
                }
                p += 1;
            }
            while p < range_end && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
            let Some((open_b, close_b)) = bytes.get(p).and_then(|&c| match c {
                b'(' => Some((b'(', b')')),
                b'[' if is_macro => Some((b'[', b']')),
                b'{' if is_macro => Some((b'{', b'}')),
                _ => None,
            }) else {
                continue;
            };
            let Some(close_pos) = find_matching_delim(bytes, p, open_b, close_b) else {
                continue;
            };
            let inner = blanked.get(p + 1..close_pos).unwrap_or("");
            let stmt_line = count_newlines(&bytes[..ident_start]) + 1;
            let args = split_top_level_comma_args(inner);
            let mut candidates = Vec::new();
            match ident {
                "assert_eq" | "assert_ne" if args.len() >= 2 => {
                    candidates.push(args[0]);
                    candidates.push(args[1]);
                }
                "assert" if !args.is_empty() => collect_assert_cond_expected_slices(args[0], &mut candidates),
                _ if args.len() >= 2 => candidates.push(args[1]),
                _ => {}
            }
            let mut first_hit: Option<(usize, String)> = None;
            for cand in candidates {
                let stripped = strip_call_input_args(cand);
                if let Some((rel_off, lit)) = find_first_nontrivial_float_literal(&stripped) {
                    let lit_line =
                        count_newlines(&bytes[..ident_start]) + count_newlines(cand.get(..rel_off.min(cand.len())).unwrap_or("").as_bytes()) + 1;
                    let check_line = stmt_line.max(lit_line);
                    if !has_oracle_comment_near(&raw_lines, stmt_line, check_line) {
                        first_hit = Some((stmt_line, lit));
                        break;
                    }
                }
            }
            if let Some(hit) = first_hit {
                out.push(hit);
                i = close_pos + 1;
            } else {
                i = p + 1;
            }
        }
    }
    out
}

fn split_top_level_comma_args(s: &str) -> Vec<&str> {
    let (mut out, mut start, mut paren, mut bracket, mut brace) = (Vec::new(), 0usize, 0usize, 0usize, 0usize);
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b'{' => brace += 1,
            b'}' => brace = brace.saturating_sub(1),
            b',' if paren == 0 && bracket == 0 && brace == 0 => {
                out.push(s.get(start..i).unwrap_or("").trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = s.get(start..).unwrap_or("").trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn find_matching_paren_backwards(bytes: &[u8], close_pos: usize) -> Option<usize> {
    let (mut depth, mut i) = (0usize, close_pos + 1);
    while i > 0 {
        i -= 1;
        match bytes[i] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_assert_cond_expected_slices<'a>(cond: &'a str, out: &mut Vec<&'a str>) {
    let bytes = cond.as_bytes();
    let mut scan_from = 0usize;
    while let Some(rel) = cond.get(scan_from..).and_then(|s| s.find(".abs()")) {
        let abs_pos = scan_from + rel;
        let mut recv_end = abs_pos;
        while recv_end > 0 && bytes[recv_end - 1].is_ascii_whitespace() {
            recv_end -= 1;
        }
        if recv_end > 0
            && bytes[recv_end - 1] == b')'
            && let Some(open) = find_matching_paren_backwards(bytes, recv_end - 1)
            && let Some(inner) = cond.get(open + 1..recv_end - 1)
        {
            out.push(inner);
        }
        scan_from = abs_pos + ".abs()".len();
    }
    let (mut i, mut seg_start, mut has_eq) = (0usize, 0usize, false);
    while i < bytes.len() {
        if bytes.get(i..i + 2) == Some(b"==") || (bytes.get(i..i + 2) == Some(b"!=") && bytes.get(i.saturating_sub(1)) != Some(&b'!')) {
            out.push(cond.get(seg_start..i).unwrap_or(""));
            has_eq = true;
            i += 2;
            seg_start = i;
            continue;
        }
        if matches!(bytes[i], b'&' | b'|') && bytes.get(i + 1) == Some(&bytes[i]) {
            if has_eq {
                out.push(cond.get(seg_start..i).unwrap_or(""));
                has_eq = false;
            }
            i += 2;
            seg_start = i;
            continue;
        }
        i += 1;
    }
    if has_eq {
        out.push(cond.get(seg_start..).unwrap_or(""));
    }
}

fn strip_call_input_args(expr: &str) -> String {
    let bytes = expr.as_bytes();
    let (mut out, mut i) = (String::with_capacity(expr.len()), 0usize);
    while i < bytes.len() {
        if bytes[i] == b'(' {
            let mut k = i;
            while k > 0 && bytes[k - 1].is_ascii_whitespace() {
                k -= 1;
            }
            let mut j = k;
            while j > 0 && (is_ident_byte(bytes[j - 1]) || bytes[j - 1] == b'!') {
                j -= 1;
            }
            let fn_name = expr.get(j..k).unwrap_or("");
            if !fn_name.is_empty()
                && !matches!(fn_name, "Some" | "Ok" | "Err" | "Finite")
                && let Some(close) = find_matching_delim(bytes, i, b'(', b')')
            {
                out.push_str("()");
                for _ in 0..count_newlines(&bytes[i..=close]) {
                    out.push('\n');
                }
                i = close + 1;
                continue;
            }
        }
        out.push(char::from(bytes[i]));
        i += 1;
    }
    out
}

fn find_first_nontrivial_float_literal(expr: &str) -> Option<(usize, String)> {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || (!is_ident_byte(bytes[i - 1]) && bytes[i - 1] != b'.')) {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
            if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                }
                if matches!(bytes.get(i), Some(b'e' | b'E')) {
                    let mut ep = i + 1;
                    if matches!(bytes.get(ep), Some(b'+' | b'-')) {
                        ep += 1;
                    }
                    if bytes.get(ep).is_some_and(u8::is_ascii_digit) {
                        i = ep;
                        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                            i += 1;
                        }
                    }
                }
                let raw_lit = expr.get(start..i).unwrap_or("");
                if !is_trivial_expected_float(raw_lit) {
                    return Some((start, raw_lit.to_owned()));
                }
                continue;
            }
            continue;
        }
        i += 1;
    }
    None
}

fn is_trivial_expected_float(raw: &str) -> bool {
    let clean = raw.replace('_', "");
    let low = clean.to_ascii_lowercase();
    let Ok(val) = clean.parse::<f64>() else { return true };
    let v = val.abs();
    if let Some((mant_s, _)) = low.split_once('e') {
        if v <= 1e-3 {
            return true;
        }
        if let Ok(m) = mant_s.parse::<f64>() {
            let ma = m.abs();
            if ma == 1.0 || ma == 2.0 || ma == 5.0 || (ma * 4.0).fract() == 0.0 {
                return true;
            }
        }
    }
    if [0.0, 1.0, 2.0, 0.5, 0.25, 0.75, 0.1, 0.2, 0.05, 0.01, 0.025, 0.02, 0.9, 0.95, 0.99, 10.0, 100.0].iter().any(|&t| (v - t).abs() == 0.0)
        || v.fract() == 0.0
        || (v <= 1000.0 && (v * 8.0).fract() == 0.0)
    {
        return true;
    }
    if !low.contains('e')
        && let Some((_, frac)) = clean.split_once('.')
        && frac.trim_end_matches('0').len() <= 1
    {
        return true;
    }
    clean.strip_prefix("0.").is_some_and(|rest| rest.strip_suffix('1').is_some_and(|zeros| zeros.bytes().all(|b| b == b'0')))
}

fn parse_rust_string_lit(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.starts_with('"') && skip_quoted_string_end(s.as_bytes(), 0) == s.len() {
        return s.strip_prefix('"').and_then(|t| t.strip_suffix('"')).map(str::to_owned);
    }
    let (cs, end_idx, h) = find_raw_string_span(s.as_bytes(), 0)?;
    (end_idx == s.len()).then(|| s.get(cs..end_idx.saturating_sub(1 + h)).map(str::to_owned)).flatten()
}

fn check_oracle_case_files(root: &Path, violations: &mut Vec<CitationViolation>) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let (mut oracle_kinds, mut referenced_generators) = (BTreeMap::new(), BTreeSet::new());
    for &crate_rel in ORACLE_CRATE_DIRS {
        let oracles_dir = root.join(crate_rel).join("tests/oracles");
        if !is_real_dir(&oracles_dir) {
            continue;
        }
        let json_paths: Vec<std::path::PathBuf> =
            read_dir_paths_sorted(&oracles_dir)?.into_iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))).collect();
        if json_paths.is_empty() {
            continue;
        }
        let included = collect_crate_included_paths(root, crate_rel, violations)?;
        for path in json_paths {
            let rel = rel_slash(root, &path)?;
            if !is_regular_file(&path) {
                push_cit(violations, &rel, 1, "oracle case file must be a regular file (symlinks are forbidden)");
                continue;
            }
            if !included.contains(&rel) {
                push_cit(violations, &rel, 1, format!("orphan oracle case file: no `include_str!` in `{crate_rel}` resolves to `{rel}`"));
            }
            let kinds = check_oracle_case_file_tools(root, &path, &rel, &mut referenced_generators, violations)?;
            oracle_kinds.insert(rel, kinds);
        }
    }
    for &crate_rel in ORACLE_CRATE_DIRS {
        let ref_dir = root.join(crate_rel).join("tests/reference");
        if !is_real_dir(&ref_dir) {
            continue;
        }
        for path in read_dir_paths_sorted(&ref_dir)? {
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("r") || e.eq_ignore_ascii_case("py")) {
                continue;
            }
            let rel = rel_slash(root, &path)?;
            if !referenced_generators.contains(&rel) {
                push_cit(
                    violations,
                    &rel,
                    1,
                    format!("unreferenced oracle generator script `{rel}`: no `tests/oracles/*.json` declares it as `generator`"),
                );
            }
        }
    }
    Ok(oracle_kinds)
}

fn collect_crate_included_paths(root: &Path, crate_rel: &str, violations: &mut Vec<CitationViolation>) -> Result<BTreeSet<String>, String> {
    let mut rs_files = Vec::new();
    for sub in ["src", "tests"] {
        let dir = root.join(crate_rel).join(sub);
        if is_real_dir(&dir) {
            collect_rs_files_fail_closed(root, &dir, violations, &mut rs_files)?;
        }
    }
    let mut out = BTreeSet::new();
    for rs_rel in rs_files {
        let raw = std::fs::read_to_string(root.join(&rs_rel)).map_err(|e| format!("{rs_rel}: {e}"))?;
        for inc in extract_include_str_paths(&raw) {
            if let Some(resolved) = resolve_repo_rel_path(&rs_rel, &inc) {
                out.insert(resolved);
            }
        }
    }
    Ok(out)
}

fn extract_include_str_paths(raw: &str) -> Vec<String> {
    let (blanked, no_comments) = blank_comments_and_literals_both(raw, true);
    let (bytes, mut out, mut i) = (blanked.as_bytes(), Vec::new(), 0usize);
    while let Some(rel) = blanked.get(i..).and_then(|s| s.find("include_str")) {
        let pos = i + rel;
        let after = pos + "include_str".len();
        i = after;
        if (pos > 0 && is_ident_byte(bytes[pos - 1])) || bytes.get(after).is_some_and(|&b| is_ident_byte(b)) {
            continue;
        }
        let mut p = after;
        while bytes.get(p).is_some_and(u8::is_ascii_whitespace) {
            p += 1;
        }
        if bytes.get(p) != Some(&b'!') {
            continue;
        }
        p += 1;
        while bytes.get(p).is_some_and(u8::is_ascii_whitespace) {
            p += 1;
        }
        let Some((open_b, close_b)) = bytes.get(p).and_then(|&c| match c {
            b'(' => Some((b'(', b')')),
            b'[' => Some((b'[', b']')),
            b'{' => Some((b'{', b'}')),
            _ => None,
        }) else {
            continue;
        };
        let Some(close_pos) = find_matching_delim(bytes, p, open_b, close_b) else {
            continue;
        };
        let inner = no_comments.get(p + 1..close_pos).unwrap_or("").trim().trim_end_matches(',').trim();
        if let Some(path) = parse_rust_string_lit(inner) {
            out.push(path);
        }
        i = close_pos + 1;
    }
    out
}

fn resolve_repo_rel_path(rs_rel: &str, inc_path: &str) -> Option<String> {
    let norm = inc_path.replace('\\', "/");
    if norm.is_empty() || norm.starts_with('/') || norm.as_bytes().get(1) == Some(&b':') {
        return None;
    }
    let mut parts: Vec<&str> = rs_rel.rsplit_once('/').map_or("", |(dir, _)| dir).split('/').filter(|s| !s.is_empty()).collect();
    for seg in norm.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn is_repo_regular_file(root: &Path, rel_path: &str) -> bool {
    let p = Path::new(rel_path);
    !rel_path.is_empty()
        && p.is_relative()
        && !p.components().any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)))
        && is_regular_file(&root.join(p))
}

fn source_script_path(source: &str) -> Option<&str> {
    let head = source.split('§').next()?.trim();
    (!head.is_empty() && !head.contains(char::is_whitespace) && (head.starts_with("crates/") || head.starts_with("scripts/"))).then_some(head)
}

fn check_oracle_case_file_tools(
    root: &Path,
    path: &Path,
    rel: &str,
    referenced_generators: &mut BTreeSet<String>,
    violations: &mut Vec<CitationViolation>,
) -> Result<BTreeSet<String>, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{rel}: {e}"))?;
    let val: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            push_cit(violations, rel, 1, format!("invalid oracle case-file JSON: {e}"));
            return Ok(BTreeSet::new());
        }
    };
    let Some(cases) = val.get("cases").and_then(serde_json::Value::as_array) else {
        return Ok(BTreeSet::new());
    };
    let kinds: BTreeSet<String> = cases.iter().filter_map(|c| c.get("kind").and_then(serde_json::Value::as_str).map(str::to_owned)).collect();
    let tool_cases: Vec<&serde_json::Value> = cases.iter().filter(|c| c.get("kind").and_then(serde_json::Value::as_str) == Some("tool")).collect();
    match val.get("generator").and_then(serde_json::Value::as_str) {
        Some(gen_s) => {
            let gp = gen_s.trim();
            if gp.is_empty() || !is_repo_regular_file(root, gp) {
                push_cit(violations, rel, 1, format!("oracle case-file `generator` script `{gp}` does not exist as a regular file"));
            } else {
                referenced_generators.insert(gp.to_owned());
            }
        }
        None if !tool_cases.is_empty() => {
            push_cit(violations, rel, 1, "oracle case file with `kind: \"tool\"` cases must declare an existing `generator` script path");
        }
        None => {}
    }
    if tool_cases.is_empty() {
        return Ok(kinds);
    }
    let mut checked = BTreeSet::new();
    for case in tool_cases {
        if let Some(src) = case.get("source").and_then(serde_json::Value::as_str)
            && let Some(script) = source_script_path(src)
            && checked.insert(script)
            && !is_repo_regular_file(root, script)
        {
            push_cit(violations, rel, 1, format!("`tool` case `source` script `{script}` does not exist as a regular file"));
        }
    }
    Ok(kinds)
}

#[cfg(test)]
mod tests {
    use super::{
        ALLOWLIST, AllowlistedModule, NUMERICAL_SRC_DIRS, ORACLE_COVERAGE_ALLOWLIST, check_workspace_with_allowlists, cites_published_reference,
        scan_module_source,
    };
    use crate::scan_util::test_support::TestDir;

    fn seed_d1_workspace(name: &str) -> TestDir {
        let ws = TestDir::new(name);
        for d in NUMERICAL_SRC_DIRS {
            std::fs::create_dir_all(ws.join(d)).unwrap();
        }
        for (p, b) in [
            ("crates/math/src/lib.rs", "//! Abramowitz & Stegun\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/stats/src/lib.rs", "//! Zar (2010).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/fit/src/lib.rs", "//! Marquardt (1963).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/transform/src/lib.rs", "//! Savitzky & Golay (1964).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
        ] {
            ws.write(p, b);
        }
        ws
    }

    #[test]
    fn citation_detector_and_module_scanner_rules() {
        for ok in [
            "Student (1908).",
            "Motulsky & Brown 2006).",
            "doi:10.1080/00031305.1996.10473566",
            "NIST Digital Library of Mathematical Functions",
            "Abramowitz & Stegun",
            "ISBN 978-0-521-88068-8",
        ] {
            assert!(cites_published_reference(ok), "{ok}");
        }
        for bad in ["", "Audit 2026-11-18: n <= 2000.", "Table (2000) rows", "Gaussian window of 2000 samples.", "CurveBook 2026 notes."] {
            assert!(!cites_published_reference(bad), "{bad}");
        }
        let cited_mod = scan_module_source("crates/math/src/r.rs", "//! Brent, R. P. (1973).\npub fn root() -> f64 { 0.0 }\n");
        assert!(cited_mod.module_cited && cited_mod.public_routines == 1 && cited_mod.violations.is_empty());

        let mixed = scan_module_source(
            "crates/stats/src/x.rs",
            "/// Zar (2010).\npub fn ok() {}\npub unsafe fn bad() {}\n#[cfg(test)] mod tests { //! Brent (1973).\n pub fn t() {} }\nimpl<T> E<T> where for<'a> &'a T: Clone { pub fn hrtb() {} }\nimpl Solver<[f64; { 4 }]> { pub fn cg() {} }\n#[doc = r#\"[0,1)\"#] pub fn raw_bad() {}\n#[doc = r#\"Brent (1973)\"#] pub fn raw_ok() {}\n",
        );
        assert!(!mixed.module_cited && mixed.public_routines == 6 && mixed.violations.len() == 4, "{mixed:?}");

        let ws = seed_d1_workspace("citations-allow");
        ws.write("crates/math/src/lib.rs", "pub fn a() {}\n");
        assert!(
            check_workspace_with_allowlists(
                ws.path(),
                NUMERICAL_SRC_DIRS,
                &[AllowlistedModule { path: "crates/math/src/lib.rs", reason: "plumbing" }],
                &[],
            )
            .unwrap()
            .1
            .is_empty()
        );
        assert!(
            !check_workspace_with_allowlists(
                ws.path(),
                NUMERICAL_SRC_DIRS,
                &[AllowlistedModule { path: "crates/math/src/ghost.rs", reason: "stale" }],
                &[],
            )
            .unwrap()
            .1
            .is_empty()
        );

        let (stats, violations) =
            check_workspace_with_allowlists(&crate::workspace_root().unwrap(), NUMERICAL_SRC_DIRS, ALLOWLIST, ORACLE_COVERAGE_ALLOWLIST).unwrap();
        assert!(violations.is_empty() && stats.cited_modules >= 40, "{stats:?} {violations:?}");
    }

    #[test]
    fn d1_test_oracle_guard_enforces_oracle_comments_and_allows_trivial_and_ref_loaders() {
        let ws = seed_d1_workspace("citations-d1-oracles");
        // Near-misses and valid Stage 2 oracle comments that must PASS cleanly:
        ws.write(
            "crates/math/tests/near_miss.rs",
            concat!(
                "#[test]\nfn trivial_and_annotated() {\n",
                "  let got = 1.0_f64;\n",
                "  assert!((got - 1.0).abs() < 1e-12);\n",
                "  assert!((got - 0.0).abs() < 1e-12);\n",
                "  assert!((got - (-1.0)).abs() < 1e-12);\n",
                "  assert_eq!(got, 2.0);\n",
                "  assert_approx_eq(got, 0.5, 1e-9, 1e-9, \"half\");\n",
                "  assert_eq!(count_rows(), 42);\n",
                "  assert!(p > 0.0 && dep > 0.9999 && fit_ms < 50.0);\n",
                "  assert_eq!(format_p(0.0369), \"*\");\n",
                "  // oracle: analytical (closed-form identity)\n",
                "  let _pad = 1;\n",
                "  assert!((t_val - 2.228_138_851_964_938).abs() < 1e-12);\n",
                "  // oracle: tests/oracles/core_distributions.json (qt_975)\n",
                "  assert!((t_val - 2.228_138_851_964_938).abs() < 1e-12);\n",
                "  // oracle: Wolfinger (1993) / NIST StRD Norris\n",
                "  assert!((t_val - 2.228_138_851_964_938).abs() < 1e-12);\n",
                "}\n",
            ),
        );
        ws.write(
            "crates/stats/tests/ref_loader.rs",
            "const DATA: &str = include_str!(\"../reference/foo.json\");\n#[test] fn t() { assert!((x - 1.7272).abs() < 1e-6); }\n",
        );
        ws.write("crates/fit/tests/nist_loader.rs", "use curvebook_testkit::nist_strd;\n#[test] fn t() { assert_eq!(got, 13.0577); }\n");

        let ok_hits = check_workspace_with_allowlists(ws.path(), NUMERICAL_SRC_DIRS, &[], &[]).unwrap().1;
        assert!(ok_hits.is_empty(), "expected clean near-misses/ref-loaders to pass, got: {ok_hits:?}");

        // Negative cases: missing/bare oracle comments (including inside include_str! files and chart/engine), comment > 3 lines away, and #[cfg(test)] in src/.
        ws.write(
            "crates/stats/tests/unannotated.rs",
            concat!(
                "#[test]\nfn bad_cases() {\n",
                "  assert!((a - 1.7272).abs() < 5e-4);\n",
                "  // oracle:   \n",
                "  assert_approx_eq(b, 0.049_867, 1e-6, 1e-6, \"p\");\n",
                "  // oracle: R 4.5.2 stats::qt(0.975, df = 10)\n",
                "  assert!((t_val - 2.228_138_851_964_938).abs() < 1e-12);\n",
                "  // oracle: analytical too far above\n",
                "  let l1 = 1;\n",
                "  let l2 = 2;\n",
                "  let l3 = 3;\n",
                "  let l4 = 4;\n",
                "  assert_eq!(c, 13.0577);\n",
                "}\n",
            ),
        );
        ws.write(
            "crates/chart/tests/bare_in_migrated.rs",
            "const DATA: &str = include_str!(\"../oracles/foo.json\");\n#[test] fn t() {\n  // oracle: computed by hand\n  assert!(true);\n}\n",
        );
        ws.write(
            "crates/math/src/lib.rs",
            "//! Abramowitz & Stegun\npub fn f() {}\n#[cfg(test)]\nmod tests {\n  #[test]\n  fn bad_src() { assert_close(got, 3.876_776_7, 1e-6, \"q\"); }\n}\n",
        );
        ws.write(
            "crates/math/src/roots.rs",
            "//! Brent (1973).\npub fn r() {}\n#[cfg(test)]\nmod tests {\n  #[test] fn a() { assert!((x - 0.739_085).abs() < 1e-6); }\n  #[test] fn b() { assert!((y - 1.234_567).abs() < 1e-6); }\n}\n",
        );

        let bad_hits = check_workspace_with_allowlists(ws.path(), NUMERICAL_SRC_DIRS, &[], &[]).unwrap().1;
        assert!(bad_hits.iter().any(|h| h.path == "crates/stats/tests/unannotated.rs" && h.detail.contains("1.7272")), "{bad_hits:?}");
        assert!(bad_hits.iter().any(|h| h.path == "crates/stats/tests/unannotated.rs" && h.detail.contains("0.049_867")), "{bad_hits:?}");
        assert!(bad_hits.iter().any(|h| h.path == "crates/stats/tests/unannotated.rs" && h.detail.contains("2.228_138_851_964_938")), "{bad_hits:?}");
        assert!(bad_hits.iter().any(|h| h.path == "crates/stats/tests/unannotated.rs" && h.detail.contains("13.0577")), "{bad_hits:?}");
        assert!(bad_hits.iter().any(|h| h.path == "crates/chart/tests/bare_in_migrated.rs" && h.detail.contains("oracle comment")), "{bad_hits:?}");
        assert!(bad_hits.iter().any(|h| h.path == "crates/math/src/lib.rs" && h.detail.contains("3.876_776_7")), "{bad_hits:?}");
        assert!(bad_hits.iter().any(|h| h.path == "crates/math/src/roots.rs" && h.detail.contains("0.739_085")), "{bad_hits:?}");
        assert!(bad_hits.iter().any(|h| h.path == "crates/math/src/roots.rs" && h.detail.contains("1.234_567")), "{bad_hits:?}");
    }

    #[test]
    fn oracle_case_file_guard_rejects_null_generator_and_checks_d1_coverage_gaps() {
        let ws = seed_d1_workspace("citations-oracle-casefiles");

        // Valid tool file with existing generator + source script and valid non-tool file.
        ws.write("crates/stats/tests/reference/gen.R", "# R script\n");
        ws.write("crates/stats/tests/reference/aux.py", "# py script\n");
        ws.write(
            "crates/stats/tests/oracles/ok.json",
            r#"{"generator":"crates/stats/tests/reference/gen.R","cases":[{"id":"c1","kind":"tool","source":"crates/stats/tests/reference/aux.py §1","expected":1.0,"comparator":{"kind":"abs","tol":1e-6}}]}"#,
        );
        ws.write(
            "crates/stats/tests/oracles/exact.json",
            r#"{"generator":"crates/stats/tests/reference/aux.py","cases":[{"id":"c1","kind":"exact","source":"closed form","expected":1.0,"comparator":{"kind":"abs","tol":1e-12}}]}"#,
        );
        ws.write(
            "crates/stats/tests/core_suite/loader.rs",
            concat!(
                "const A: &str = include_str!(\"../oracles/ok.json\");\n",
                "const C: &str = include_str!(\"../oracles/exact.json\");\n",
                "#[test] fn uses_tool() { let _ = covered_fn(); }\n",
            ),
        );
        ws.write("crates/stats/src/covered.rs", "//! Zar (2010).\npub fn covered_fn() {}\n");
        ws.write("crates/stats/src/allowed_gap.rs", "//! Zar (2010).\npub fn allowed_fn() {}\n");
        let cov_allow = [AllowlistedModule { path: "crates/stats/src/allowed_gap.rs", reason: "backed by relation tests" }];
        let ok = check_workspace_with_allowlists(ws.path(), NUMERICAL_SRC_DIRS, &[], &cov_allow).unwrap().1;
        assert!(ok.is_empty(), "expected valid oracle case files & covered/allowlisted D1 modules to pass, got: {ok:?}");

        // 1. Stage 2: generator: null is NOW rejected even with legacy R 4.5.2 notes.
        ws.write(
            "crates/stats/tests/oracles/legacy.json",
            r#"{"generator":null,"notes":"Legacy unscripted R 4.5.2 provenance","cases":[{"id":"c1","kind":"tool","source":"R 4.5.2 stats::qt","expected":2.0,"comparator":{"kind":"rel","tol":1e-6}}]}"#,
        );
        // 2. Regression-only case file backing a D1 module -> must fail D1 coverage-gap guard.
        ws.write(
            "crates/stats/tests/oracles/reg_only.json",
            r#"{"cases":[{"id":"c1","kind":"regression","source":"pinned","expected":1.0,"comparator":{"kind":"exact"}}]}"#,
        );
        ws.write("crates/stats/src/reg_only_mod.rs", "//! Zar (2010).\npub fn reg_only_fn() {}\n");
        ws.write("crates/stats/src/zero_ev_mod.rs", "//! Zar (2010).\npub fn zero_ev_fn() {}\n");
        ws.write("crates/stats/tests/core_suite/legacy_loader.rs", "const L: &str = include_str!(\"../oracles/legacy.json\");\n");
        ws.write(
            "crates/stats/tests/core_suite/reg_loader.rs",
            "const R: &str = include_str!(\"../oracles/reg_only.json\");\n#[test] fn uses_reg() { let _ = reg_only_fn(); }\n",
        );
        // 3. Cross-crate orphan & missing generator/source scripts.
        ws.write(
            "crates/math/tests/oracles/ok.json",
            r#"{"cases":[{"id":"c1","kind":"exact","source":"closed form","expected":1.0,"comparator":{"kind":"exact"}}]}"#,
        );
        ws.write(
            "crates/fit/tests/oracles/bad_scripts.json",
            r#"{"generator":"crates/fit/tests/reference/missing_gen.R","cases":[{"id":"c1","kind":"tool","source":"crates/fit/tests/reference/missing_src.py §2","expected":1.0,"comparator":{"kind":"exact"}}]}"#,
        );
        ws.write("crates/fit/tests/core_suite/loader.rs", "const B: &str = include_str!(\"../oracles/bad_scripts.json\");\n");
        ws.write("crates/fit/tests/reference/unreferenced_gen.R", "# unused script\n");

        let hits = check_workspace_with_allowlists(ws.path(), NUMERICAL_SRC_DIRS, &[], &cov_allow).unwrap().1;
        assert!(hits.iter().any(|h| h.path == "crates/stats/tests/oracles/legacy.json" && h.detail.contains("generator")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/stats/src/reg_only_mod.rs" && h.detail.contains("only `regression`")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/stats/src/zero_ev_mod.rs" && h.detail.contains("zero oracle evidence")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/math/tests/oracles/ok.json" && h.detail.contains("orphan")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/fit/tests/oracles/bad_scripts.json" && h.detail.contains("missing_gen.R")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/fit/tests/oracles/bad_scripts.json" && h.detail.contains("missing_src.py")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/fit/tests/reference/unreferenced_gen.R" && h.detail.contains("unreferenced")), "{hits:?}");
    }
}
