//! D1 test-oracle comment/assertion checks, `tests/oracles/*.json` provenance, and coverage-gap checks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::doc_parse::cites_published_reference;
use super::{CachedCitFile, CitationViolation, CitationWorkspaceCache, ORACLE_CRATE_DIRS, push_cit};
use crate::rust_lex::{
    RustLexer, count_newlines, find_fn_body_braces, find_matching_delim, is_cfg_test_only, is_ident_byte, is_word_at, parse_string_literal, skip_ws,
    split_top_level_delim,
};
use crate::scan_util::{WordBoundary, contains_bounded_span, is_real_dir, is_regular_file, line_of, read_dir_paths_sorted, rel_slash};

const GENERIC_METHOD_NAMES: &str = "new default from into len is_empty get set clear push pop iter fmt clone eq cmp hash as_slice as_str name id kind value values count size dim rows cols width height with_capacity builder build";
const ORACLE_BODY_MARKERS: &[&str] =
    &["CaseFile", "assert_case", "assert_single", "assert_assertion", "assert_named", "load_oracle", "load_reference"];

pub(super) struct FileOracleEvidence {
    rel: String,
    is_test_only: bool,
    has_non_reg: bool,
    has_reg: bool,
    non_reg_idents: BTreeSet<String>,
    reg_idents: BTreeSet<String>,
}

struct ParsedTestFn {
    name: String,
    body_start: usize,
    body_end: usize,
    idents: BTreeSet<String>,
}

fn collect_idents(blanked: &str) -> BTreeSet<String> {
    let (mut lex, mut out) = (RustLexer::new(blanked), BTreeSet::new());
    while !lex.is_eof() {
        if let Some((_, id)) = lex.try_read_identifier() {
            out.insert(id.to_owned());
        } else {
            lex.advance_one();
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
        let base_line = count_newlines(bytes.get(..start).unwrap_or(&[]));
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

pub(super) fn check_d1_test_oracles(
    root: &Path,
    src_dirs: &[&str],
    oracle_kinds: &BTreeMap<String, BTreeSet<String>>,
    cache: &mut CitationWorkspaceCache,
    violations: &mut Vec<CitationViolation>,
) -> Result<Vec<FileOracleEvidence>, String> {
    let d1_crates: BTreeSet<&str> = src_dirs.iter().filter_map(|d| d.strip_suffix("/src")).collect();
    let mut crate_dirs: BTreeSet<&str> = d1_crates.clone();
    crate_dirs.extend(ORACLE_CRATE_DIRS.iter().copied().filter(|c| is_real_dir(&root.join(c))));
    let mut test_files = Vec::new();
    for crate_rel in crate_dirs {
        let is_d1 = d1_crates.contains(crate_rel);
        let src_rel = format!("{crate_rel}/src");
        for rel in cache.rs_files_in_dir(root, &src_rel, violations)? {
            let whole_file = cache.cfg_test_cache.is_cfg_test_only_submodule(root, &rel);
            test_files.push((rel, whole_file, is_d1));
        }
        let tests_rel = format!("{crate_rel}/tests");
        for rel in cache.rs_files_in_dir(root, &tests_rel, violations)? {
            test_files.push((rel, true, is_d1));
        }
    }
    test_files.sort();
    test_files.dedup();
    let mut evidence = Vec::new();
    for (rel, whole_file, is_d1) in test_files {
        let file = cache.get_file_mut(root, &rel)?;
        file.ensure_blanked_and_includes();
        let raw = &file.raw;
        let blanked = file.blanked_ref();
        let no_comments = file.no_comments_ref();
        let include_strs = file.include_strs_ref();
        let ranges = test_code_ranges(blanked, whole_file);
        let has_valid_comment = check_oracle_comments_in_ranges(&rel, raw, &ranges, violations);
        if is_d1 && !file_loads_reference_oracles(no_comments, include_strs) {
            for (ln, lit) in find_unannotated_d1_oracle_assertions(raw, blanked, &ranges) {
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
        if is_d1 && let Some(ev) = build_file_oracle_evidence(rel, whole_file, file, &ranges, has_valid_comment, oracle_kinds) {
            evidence.push(ev);
        }
    }
    Ok(evidence)
}

fn classify_oracle_json_path(rel: &str, inc: &str, oracle_kinds: &BTreeMap<String, BTreeSet<String>>) -> (bool, bool) {
    if let Some(resolved) = resolve_repo_rel_path(rel, inc)
        && let Some(kinds) = oracle_kinds.get(&resolved)
    {
        return (kinds.iter().any(|k| matches!(k.as_str(), "certified" | "published" | "tool" | "exact")), kinds.contains("regression"));
    }
    (false, false)
}

fn classify_inline_include_strs(rel: &str, blanked: &str, no_comments: &str, oracle_kinds: &BTreeMap<String, BTreeSet<String>>) -> (bool, bool) {
    let (mut non_reg, mut reg) = (false, false);
    for inc in extract_include_str_paths_from_blanked(blanked, no_comments) {
        let (nr, r) = classify_oracle_json_path(rel, &inc, oracle_kinds);
        (non_reg, reg) = (non_reg | nr, reg | r);
    }
    (non_reg, reg)
}

fn read_ident_at(blanked: &str, mut p: usize, limit: usize) -> Option<(&str, usize)> {
    let bytes = blanked.as_bytes();
    if bytes.get(p..p + 2) == Some(b"r#") {
        p += 2;
    }
    if p >= limit || !bytes.get(p).is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_') {
        return None;
    }
    let start = p;
    while p < limit && bytes.get(p).is_some_and(|&b| is_ident_byte(b)) {
        p += 1;
    }
    Some((blanked.get(start..p).unwrap_or(""), p))
}

fn find_const_init_span(bytes: &[u8], after_colon: usize) -> Option<(usize, usize)> {
    let (mut q, mut angle, mut eq_pos) = (after_colon, 0usize, None);
    while let Some(&b) = bytes.get(q) {
        match b {
            b'(' | b'[' | b'{' => {
                let close_b = if b == b'(' {
                    b')'
                } else if b == b'[' {
                    b']'
                } else {
                    b'}'
                };
                q = find_matching_delim(bytes, q, b, close_b)? + 1;
                continue;
            }
            b'<' if eq_pos.is_none() => angle += 1,
            b'>' if eq_pos.is_none() && q.checked_sub(1).and_then(|k| bytes.get(k)) != Some(&b'-') => {
                if angle > 0 {
                    angle -= 1;
                } else {
                    return None;
                }
            }
            b'=' if eq_pos.is_none()
                && angle == 0
                && !matches!(q.checked_sub(1).and_then(|k| bytes.get(k)), Some(b'=' | b'!' | b'<' | b'>'))
                && bytes.get(q + 1) != Some(&b'=') =>
            {
                eq_pos = Some(q);
            }
            b';' => return eq_pos.map(|eq| (eq, q)),
            b',' | b')' | b']' | b'}' if eq_pos.is_none() && angle == 0 => return None,
            _ => {}
        }
        q += 1;
    }
    None
}

fn collect_const_oracle_bindings(
    rel: &str,
    blanked: &str,
    no_comments: &str,
    oracle_kinds: &BTreeMap<String, BTreeSet<String>>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let bytes = blanked.as_bytes();
    let (mut non_reg, mut reg, mut i) = (BTreeSet::new(), BTreeSet::new(), 0usize);
    while i < bytes.len() {
        if is_word_at(bytes, i, b"fn") && !(i >= 2 && bytes.get(i - 2..i) == Some(b"r#")) {
            if let Some((_, name_end)) = read_ident_at(blanked, skip_ws(bytes, i + 2), bytes.len())
                && let Some((_, body_close)) = find_fn_body_braces(bytes, name_end)
            {
                i = body_close + 1;
                continue;
            }
            i += 2;
            continue;
        }
        let kw_len = if is_word_at(bytes, i, b"const") {
            5
        } else if is_word_at(bytes, i, b"static") && i.checked_sub(1).and_then(|k| bytes.get(k)) != Some(&b'\'') {
            6
        } else {
            i += 1;
            continue;
        };
        let mut p = skip_ws(bytes, i + kw_len);
        if kw_len == 5 && (is_word_at(bytes, p, b"fn") || is_word_at(bytes, p, b"unsafe") || is_word_at(bytes, p, b"extern")) {
            i += kw_len;
            continue;
        }
        if kw_len == 6 && is_word_at(bytes, p, b"mut") {
            p = skip_ws(bytes, p + 3);
        }
        let Some((name, name_end)) = read_ident_at(blanked, p, bytes.len()) else {
            i += kw_len;
            continue;
        };
        let after_name = skip_ws(bytes, name_end);
        if name == "_" || bytes.get(after_name) != Some(&b':') {
            i = name_end;
            continue;
        }
        if let Some((eq, semi)) = find_const_init_span(bytes, after_name + 1) {
            let (init_b, init_nc) = (blanked.get(eq + 1..semi).unwrap_or(""), no_comments.get(eq + 1..semi).unwrap_or(""));
            for inc in extract_include_str_paths_from_blanked(init_b, init_nc) {
                let (nr, r) = classify_oracle_json_path(rel, &inc, oracle_kinds);
                if nr || inc.contains("nist/GEAR.DAT") {
                    non_reg.insert(name.to_owned());
                }
                if r {
                    reg.insert(name.to_owned());
                }
            }
            i = semi + 1;
        } else {
            i = after_name + 1;
        }
    }
    (non_reg, reg)
}

fn collect_test_fns(blanked: &str, ranges: &[(usize, usize)]) -> Vec<ParsedTestFn> {
    let bytes = blanked.as_bytes();
    let mut out = Vec::new();
    for &(range_start, range_end) in ranges {
        let mut i = range_start;
        while i < range_end {
            if !is_word_at(bytes, i, b"fn") || (i >= 2 && bytes.get(i - 2..i) == Some(b"r#")) {
                i += 1;
                continue;
            }
            let Some((name, name_end)) = read_ident_at(blanked, skip_ws(bytes, i + 2), range_end) else {
                i += 2;
                continue;
            };
            if let Some((body_open, body_close)) = find_fn_body_braces(bytes, name_end)
                && body_close < range_end
            {
                let body_end = body_close + 1;
                let idents = collect_idents(blanked.get(body_open..body_end).unwrap_or(""));
                out.push(ParsedTestFn { name: name.to_owned(), body_start: body_open, body_end, idents });
                i = body_end;
                continue;
            }
            i = name_end;
        }
    }
    out
}

fn build_fn_callees(fns: &[ParsedTestFn]) -> Vec<Vec<usize>> {
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (idx, f) in fns.iter().enumerate() {
        by_name.entry(f.name.as_str()).or_default().push(idx);
    }
    fns.iter()
        .enumerate()
        .map(|(caller_idx, f)| {
            f.idents.iter().filter_map(|id| by_name.get(id.as_str())).flatten().copied().filter(|&callee_idx| callee_idx != caller_idx).collect()
        })
        .collect()
}

/// Phase 1 (upward): callers of oracle-backed helpers become oracle-backed.
/// Phase 2 (downward): helpers called by oracle-backed tests contribute their D1 target identifiers.
fn propagate_oracle_reachability(callees: &[Vec<usize>], backed: &mut [bool]) -> Vec<bool> {
    loop {
        let mut changed = false;
        for (caller_idx, edges) in callees.iter().enumerate() {
            if !backed.get(caller_idx).copied().unwrap_or(false)
                && edges.iter().any(|&c| backed.get(c).copied().unwrap_or(false))
                && let Some(slot) = backed.get_mut(caller_idx)
            {
                *slot = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut contrib = backed.to_vec();
    loop {
        let mut changed = false;
        for (caller_idx, edges) in callees.iter().enumerate() {
            if !contrib.get(caller_idx).copied().unwrap_or(false) {
                continue;
            }
            for &callee_idx in edges {
                if let Some(slot) = contrib.get_mut(callee_idx)
                    && !*slot
                {
                    *slot = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    contrib
}

fn build_range_fallback_evidence(
    rel: String,
    whole_file: bool,
    file: &CachedCitFile,
    ranges: &[(usize, usize)],
    has_valid_comment: bool,
    oracle_kinds: &BTreeMap<String, BTreeSet<String>>,
) -> Option<FileOracleEvidence> {
    let (blanked, no_comments) = (file.blanked_ref(), file.no_comments_ref());
    let (mut has_non_reg, mut has_reg) = (has_valid_comment || rel.ends_with("/relations.rs"), false);
    let mut range_idents = BTreeSet::new();
    for &(s, e) in ranges {
        let (b_slice, nc_slice) = (blanked.get(s..e).unwrap_or(""), no_comments.get(s..e).unwrap_or(""));
        has_non_reg |= nc_slice.contains("nist_strd") || nc_slice.contains("nist/GEAR.DAT") || nc_slice.contains("curvebook_testkit::relations");
        let (nr, r) = classify_inline_include_strs(&rel, b_slice, nc_slice, oracle_kinds);
        (has_non_reg, has_reg) = (has_non_reg | nr, has_reg | r);
        range_idents.extend(collect_idents(b_slice));
    }
    if !has_non_reg && !has_reg {
        return None;
    }
    let non_reg_idents = if has_non_reg { range_idents.clone() } else { BTreeSet::new() };
    let reg_idents = if has_reg { range_idents } else { BTreeSet::new() };
    Some(FileOracleEvidence { rel, is_test_only: whole_file, has_non_reg, has_reg, non_reg_idents, reg_idents })
}

fn build_file_oracle_evidence(
    rel: String,
    whole_file: bool,
    file: &CachedCitFile,
    ranges: &[(usize, usize)],
    has_valid_comment: bool,
    oracle_kinds: &BTreeMap<String, BTreeSet<String>>,
) -> Option<FileOracleEvidence> {
    if ranges.is_empty() {
        return None;
    }
    let (raw, blanked, no_comments) = (&file.raw, file.blanked_ref(), file.no_comments_ref());
    let fns = collect_test_fns(blanked, ranges);
    if fns.is_empty() {
        return build_range_fallback_evidence(rel, whole_file, file, ranges, has_valid_comment, oracle_kinds);
    }
    let (mut file_has_non_reg_json, mut file_has_reg_json) = (false, false);
    for inc in file.include_strs_ref() {
        let (nr, r) = classify_oracle_json_path(&rel, inc, oracle_kinds);
        (file_has_non_reg_json, file_has_reg_json) = (file_has_non_reg_json | nr, file_has_reg_json | r);
    }
    let is_relations_file = rel.ends_with("/relations.rs");
    let (non_reg_consts, reg_consts) = collect_const_oracle_bindings(&rel, blanked, no_comments, oracle_kinds);
    let (mut non_reg_backed, mut reg_backed) = (Vec::with_capacity(fns.len()), Vec::with_capacity(fns.len()));
    for f in &fns {
        let (body_raw, body_b, body_nc) = (
            raw.get(f.body_start..f.body_end).unwrap_or(""),
            blanked.get(f.body_start..f.body_end).unwrap_or(""),
            no_comments.get(f.body_start..f.body_end).unwrap_or(""),
        );
        let (inline_nr, inline_r) = classify_inline_include_strs(&rel, body_b, body_nc, oracle_kinds);
        let has_marker = ORACLE_BODY_MARKERS.iter().any(|m| f.idents.contains(*m));
        non_reg_backed.push(
            is_relations_file
                || slice_has_valid_oracle_comment(body_raw)
                || body_nc.contains("nist_strd")
                || body_nc.contains("nist/GEAR.DAT")
                || body_nc.contains("curvebook_testkit::relations")
                || non_reg_consts.iter().any(|c| f.idents.contains(c))
                || inline_nr
                || (file_has_non_reg_json && has_marker),
        );
        reg_backed.push(reg_consts.iter().any(|c| f.idents.contains(c)) || inline_r || (file_has_reg_json && has_marker));
    }

    let callees = build_fn_callees(&fns);
    let non_reg_contrib = propagate_oracle_reachability(&callees, &mut non_reg_backed);
    let reg_contrib = propagate_oracle_reachability(&callees, &mut reg_backed);
    let (has_non_reg, has_reg) = (non_reg_backed.iter().any(|&b| b), reg_backed.iter().any(|&b| b));
    if !has_non_reg && !has_reg {
        return None;
    }
    let (mut non_reg_idents, mut reg_idents) = (BTreeSet::new(), BTreeSet::new());
    for (idx, f) in fns.iter().enumerate() {
        if non_reg_contrib.get(idx).copied().unwrap_or(false) {
            non_reg_idents.extend(f.idents.iter().cloned());
        }
        if reg_contrib.get(idx).copied().unwrap_or(false) {
            reg_idents.extend(f.idents.iter().cloned());
        }
    }
    Some(FileOracleEvidence { rel, is_test_only: whole_file, has_non_reg, has_reg, non_reg_idents, reg_idents })
}

pub(super) fn check_d1_oracle_coverage(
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
        let crate_dir = mod_rel.split_once("/src/").map_or("", |(c, _)| c);
        let crate_prefix = format!("{crate_dir}/");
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
            if ev.rel == *mod_rel {
                has_non_reg |= ev.has_non_reg;
                has_reg |= ev.has_reg;
            } else if !crate_dir.is_empty() && ev.is_test_only && ev.rel.starts_with(&crate_prefix) {
                if targets.iter().any(|t| ev.non_reg_idents.contains(*t)) {
                    has_non_reg = true;
                }
                if targets.iter().any(|t| ev.reg_idents.contains(*t)) {
                    has_reg = true;
                }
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

fn file_loads_reference_oracles(no_comments: &str, include_strs: &[String]) -> bool {
    ["tests/reference", "tests/oracles", "nist_strd", "load_reference", "oracle_dataset", "reference_dir", "load_oracle"]
        .iter()
        .any(|m| no_comments.contains(m))
        || include_strs.iter().any(|p| p.contains("oracles/") || p.contains("reference/") || p.contains("nist"))
}

fn slice_has_valid_oracle_comment(slice: &str) -> bool {
    if !slice.contains("//") && !slice.contains("/*") {
        return false;
    }
    let mut lex = RustLexer::new(slice);
    while !lex.is_eof() {
        if let Some((_, body)) = lex.try_read_comment() {
            if body.lines().any(|sub| oracle_comment_tail(sub).is_some_and(oracle_comment_has_valid_source)) {
                return true;
            }
        } else if lex.try_skip_char_literal() || lex.try_read_raw_string().is_some() || lex.try_read_quoted_string().is_some() {
        } else {
            lex.advance_one();
        }
    }
    false
}

fn has_oracle_comment_near(raw_lines: &[&str], stmt_line: usize, lit_line: usize) -> bool {
    let start = stmt_line.saturating_sub(4);
    let end = lit_line.min(raw_lines.len());
    raw_lines.get(start..end).is_some_and(|s| s.iter().any(|line| slice_has_valid_oracle_comment(line)))
}

fn test_code_ranges(blanked: &str, whole_file: bool) -> Vec<(usize, usize)> {
    if whole_file {
        return vec![(0, blanked.len())];
    }
    let bytes = blanked.as_bytes();
    let (mut ranges, mut i) = (Vec::new(), 0usize);
    while let Some(&b) = bytes.get(i) {
        if b == b'#'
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
    while let Some(&b) = bytes.get(i) {
        match b {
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
    let line_starts: Vec<usize> =
        std::iter::once(0).chain(bytes.iter().enumerate().filter_map(|(idx, &b)| (b == b'\n').then_some(idx + 1))).collect();
    let blanked_base = blanked.as_ptr() as usize;
    let mut out = Vec::new();
    for &(range_start, range_end) in ranges {
        let mut i = range_start;
        while i < range_end {
            let Some(&b) = bytes.get(i) else { break };
            if !(b.is_ascii_alphabetic() || b == b'_') {
                i += 1;
                continue;
            }
            let ident_start = i;
            while i < range_end && bytes.get(i).is_some_and(|&c| is_ident_byte(c)) {
                i += 1;
            }
            let ident = blanked.get(ident_start..i).unwrap_or("");
            let prev_ok = ident_start.checked_sub(1).and_then(|k| bytes.get(k)).is_none_or(|&c| !is_ident_byte(c) && c != b'.');
            if !prev_ok || !ASSERT_FNS.contains(&ident) {
                continue;
            }
            let mut p = i;
            let is_macro = matches!(ident, "assert_eq" | "assert_ne" | "assert");
            if is_macro {
                p = skip_ws(bytes, p).min(range_end);
                if bytes.get(p) != Some(&b'!') {
                    continue;
                }
                p += 1;
            }
            p = skip_ws(bytes, p).min(range_end);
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
            let stmt_line = line_of(&line_starts, ident_start);
            let args = split_top_level_delim(inner, b',');
            let mut candidates = Vec::new();
            match (ident, args.as_slice()) {
                ("assert_eq" | "assert_ne", [a0, a1, ..]) => {
                    candidates.push(*a0);
                    candidates.push(*a1);
                }
                ("assert", [a0, ..]) => collect_assert_cond_expected_slices(a0, &mut candidates),
                (_, [_, a1, ..]) => candidates.push(*a1),
                _ => {}
            }
            let mut first_hit: Option<(usize, String)> = None;
            for cand in candidates {
                let stripped = strip_call_input_args(cand);
                if let Some((rel_off, lit)) = find_first_nontrivial_float_literal(&stripped) {
                    let cand_off = (cand.as_ptr() as usize).saturating_sub(blanked_base);
                    let cand_line = line_of(&line_starts, cand_off);
                    let lit_line = cand_line + count_newlines(stripped.get(..rel_off.min(stripped.len())).unwrap_or("").as_bytes());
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

fn find_matching_paren_backwards(bytes: &[u8], close_pos: usize) -> Option<usize> {
    let (mut depth, mut i) = (0usize, close_pos + 1);
    while i > 0 {
        i -= 1;
        match *bytes.get(i)? {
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
        while recv_end.checked_sub(1).and_then(|k| bytes.get(k)).is_some_and(u8::is_ascii_whitespace) {
            recv_end -= 1;
        }
        if recv_end.checked_sub(1).and_then(|k| bytes.get(k)) == Some(&b')')
            && let Some(open) = find_matching_paren_backwards(bytes, recv_end - 1)
            && let Some(inner) = cond.get(open + 1..recv_end - 1)
        {
            out.push(inner);
        }
        scan_from = abs_pos + ".abs()".len();
    }
    let (mut i, mut seg_start, mut has_eq) = (0usize, 0usize, false);
    while let Some(&b) = bytes.get(i) {
        if bytes.get(i..i + 2) == Some(b"==") || (bytes.get(i..i + 2) == Some(b"!=") && bytes.get(i.saturating_sub(1)) != Some(&b'!')) {
            out.push(cond.get(seg_start..i).unwrap_or(""));
            has_eq = true;
            i += 2;
            seg_start = i;
            continue;
        }
        if matches!(b, b'&' | b'|') && bytes.get(i + 1) == Some(&b) {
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
    while let Some(&b) = bytes.get(i) {
        if b == b'(' {
            let mut k = i;
            while k.checked_sub(1).and_then(|p| bytes.get(p)).is_some_and(u8::is_ascii_whitespace) {
                k -= 1;
            }
            let mut j = k;
            while j.checked_sub(1).and_then(|p| bytes.get(p)).is_some_and(|&c| is_ident_byte(c) || c == b'!') {
                j -= 1;
            }
            let fn_name = expr.get(j..k).unwrap_or("");
            if !fn_name.is_empty()
                && !matches!(fn_name, "Some" | "Ok" | "Err" | "Finite")
                && let Some(close) = find_matching_delim(bytes, i, b'(', b')')
            {
                out.push_str("()");
                for _ in 0..count_newlines(bytes.get(i..=close).unwrap_or(&[])) {
                    out.push('\n');
                }
                i = close + 1;
                continue;
            }
        }
        let ch = expr.get(i..).and_then(|s| s.chars().next()).unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn find_first_nontrivial_float_literal(expr: &str) -> Option<(usize, String)> {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if b.is_ascii_digit() && i.checked_sub(1).and_then(|k| bytes.get(k)).is_none_or(|&p| !is_ident_byte(p) && p != b'.') {
            let start = i;
            while bytes.get(i).is_some_and(|&c| c.is_ascii_digit() || c == b'_') {
                i += 1;
            }
            if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                i += 1;
                while bytes.get(i).is_some_and(|&c| c.is_ascii_digit() || c == b'_') {
                    i += 1;
                }
                if matches!(bytes.get(i), Some(b'e' | b'E')) {
                    let mut ep = i + 1;
                    if matches!(bytes.get(ep), Some(b'+' | b'-')) {
                        ep += 1;
                    }
                    if bytes.get(ep).is_some_and(u8::is_ascii_digit) {
                        i = ep;
                        while bytes.get(i).is_some_and(|&c| c.is_ascii_digit() || c == b'_') {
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

pub(super) fn check_oracle_case_files(
    root: &Path,
    cache: &mut CitationWorkspaceCache,
    violations: &mut Vec<CitationViolation>,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let (mut oracle_kinds, mut referenced_generators, mut all_included) = (BTreeMap::new(), BTreeSet::new(), BTreeSet::new());
    for &crate_rel in ORACLE_CRATE_DIRS {
        if is_real_dir(&root.join(crate_rel)) {
            all_included.extend(collect_crate_included_paths(root, crate_rel, cache, violations)?);
        }
    }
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
        for path in json_paths {
            let rel = rel_slash(root, &path)?;
            if !is_regular_file(&path) {
                push_cit(violations, &rel, 1, "oracle case file must be a regular file (symlinks are forbidden)");
                continue;
            }
            if !all_included.contains(&rel) {
                push_cit(violations, &rel, 1, format!("orphan oracle case file: no `include_str!` in governed crates resolves to `{rel}`"));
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

fn collect_crate_included_paths(
    root: &Path,
    crate_rel: &str,
    cache: &mut CitationWorkspaceCache,
    violations: &mut Vec<CitationViolation>,
) -> Result<BTreeSet<String>, String> {
    let mut rs_files = Vec::new();
    for sub in ["src", "tests"] {
        let dir_rel = format!("{crate_rel}/{sub}");
        rs_files.extend(cache.rs_files_in_dir(root, &dir_rel, violations)?);
    }
    let mut out = BTreeSet::new();
    for rs_rel in rs_files {
        let file = cache.get_file_mut(root, &rs_rel)?;
        file.ensure_blanked_and_includes();
        let incs = file.include_strs_ref().to_vec();
        for inc in incs {
            if let Some(resolved) = resolve_repo_rel_path(&rs_rel, &inc) {
                out.insert(resolved);
            }
        }
    }
    Ok(out)
}

pub(super) fn extract_include_str_paths_from_blanked(blanked: &str, no_comments: &str) -> Vec<String> {
    let (bytes, mut out, mut i) = (blanked.as_bytes(), Vec::new(), 0usize);
    while let Some(rel) = blanked.get(i..).and_then(|s| s.find("include_str")) {
        let pos = i + rel;
        let after = pos + "include_str".len();
        i = after;
        if !is_word_at(bytes, pos, b"include_str") {
            continue;
        }
        let mut p = skip_ws(bytes, after);
        if bytes.get(p) != Some(&b'!') {
            continue;
        }
        p = skip_ws(bytes, p + 1);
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
        if let Some(path) = parse_string_literal(inner) {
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
