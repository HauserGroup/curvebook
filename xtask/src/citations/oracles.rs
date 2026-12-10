//! D1 test-oracle comment/assertion checks, `tests/oracles/*.json` provenance, and coverage-gap checks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::doc_parse::cites_published_reference;
use super::{CitationViolation, CitationWorkspaceCache, ORACLE_CRATE_DIRS, push_cit};
use crate::rust_lex::{RustLexer, count_newlines, find_matching_delim, is_cfg_test_only, is_ident_byte, is_word_at, parse_string_literal, skip_ws};
use crate::scan_util::{WordBoundary, contains_bounded_span, is_real_dir, is_regular_file, line_of, read_dir_paths_sorted, rel_slash};

const GENERIC_METHOD_NAMES: &str = "new default from into len is_empty get set clear push pop iter fmt clone eq cmp hash as_slice as_str name id kind value values count size dim rows cols width height with_capacity builder build";

pub(super) struct FileOracleEvidence {
    rel: String,
    has_non_reg: bool,
    has_reg: bool,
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
        let include_strs = file.include_strs_ref();
        let ranges = test_code_ranges(blanked, whole_file);
        let has_valid_comment = check_oracle_comments_in_ranges(&rel, raw, &ranges, violations);
        if is_d1 && !file_loads_reference_oracles(raw, include_strs) {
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
        if is_d1 {
            let (mut has_non_reg, mut has_reg) = (
                has_valid_comment
                    || raw.contains("nist_strd")
                    || raw.contains("nist/GEAR.DAT")
                    || raw.contains("curvebook_testkit::relations")
                    || rel.ends_with("/relations.rs"),
                false,
            );
            for inc in include_strs {
                if let Some(resolved) = resolve_repo_rel_path(&rel, inc)
                    && let Some(kinds) = oracle_kinds.get(&resolved)
                {
                    has_non_reg |= kinds.iter().any(|k| matches!(k.as_str(), "certified" | "published" | "tool" | "exact"));
                    has_reg |= kinds.contains("regression");
                }
            }
            if has_non_reg || has_reg {
                evidence.push(FileOracleEvidence { rel, has_non_reg, has_reg, idents: collect_idents(blanked) });
            }
        }
    }
    Ok(evidence)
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

fn file_loads_reference_oracles(raw: &str, include_strs: &[String]) -> bool {
    ["tests/reference", "tests/oracles", "nist_strd", "load_reference", "read_to_string", "oracle_dataset", "reference_dir", "load_oracle"]
        .iter()
        .any(|m| raw.contains(m))
        || include_strs.iter().any(|p| p.contains("oracles/") || p.contains("reference/") || p.contains("nist"))
}

fn line_has_valid_oracle_comment(line: &str) -> bool {
    if !line.contains("//") && !line.contains("/*") {
        return false;
    }
    let mut lex = RustLexer::new(line);
    while !lex.is_eof() {
        if let Some((_, body)) = lex.try_read_comment() {
            if oracle_comment_tail(body).is_some_and(oracle_comment_has_valid_source) {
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
    raw_lines[start..end].iter().any(|line| line_has_valid_oracle_comment(line))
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
    let line_starts: Vec<usize> =
        std::iter::once(0).chain(bytes.iter().enumerate().filter_map(|(idx, &b)| (b == b'\n').then_some(idx + 1))).collect();
    let blanked_base = blanked.as_ptr() as usize;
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
        let ch = expr.get(i..).and_then(|s| s.chars().next()).unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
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

pub(super) fn check_oracle_case_files(
    root: &Path,
    cache: &mut CitationWorkspaceCache,
    violations: &mut Vec<CitationViolation>,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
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
        let included = collect_crate_included_paths(root, crate_rel, cache, violations)?;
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
