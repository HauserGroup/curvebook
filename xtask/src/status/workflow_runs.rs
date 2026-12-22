//! Workspace test discovery and `WorkflowRun` five-stage static analysis.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::{EvidenceViolation, TOTAL_WORKFLOWS_U8, push_ev};
use crate::rust_lex::{
    blank_comments_and_literals_both, count_newlines, find_fn_body_braces, find_matching_delim, is_ident_byte, is_word_at, skip_ws,
};
use crate::scan_util::{has_ext_ci, is_real_dir, rel_slash_lossy, walk_file_paths};

#[derive(Debug, Default, Clone)]
pub struct WorkspaceTests {
    pub unqualified: BTreeSet<String>,
    pub qualified: BTreeSet<String>,
}

impl WorkspaceTests {
    #[must_use]
    pub fn contains_test(&self, token: &str) -> bool {
        if token.contains("::") { self.qualified.contains(token) } else { self.unqualified.contains(token) }
    }
}

fn is_human_wf_suite_rel(rel: &str) -> bool {
    let Some(rest) = rel.strip_prefix("crates/ui-egui/tests/") else { return false };
    let first = rest.split('/').next().unwrap_or("");
    first.starts_with("human_wf_") && first != "human_wf_common"
}

/// Walk workspace `.rs` files once, collecting both `WorkspaceTests` and `human_wf_*`
/// five-stage completion/lint results without reading or lexing `human_wf_suite/*.rs` twice (`CB-578`).
pub(super) fn collect_workspace_tests_and_wf(root: &Path) -> Result<(WorkspaceTests, BTreeSet<u8>, Vec<EvidenceViolation>), String> {
    let (mut tests, mut paths) = (WorkspaceTests::default(), Vec::new());
    for dir in ["crates", "apps"] {
        let base = root.join(dir);
        if is_real_dir(&base) {
            walk_file_paths(
                &base,
                &|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == "target" || n.starts_with('.')),
                &|p| has_ext_ci(p, &["rs"]),
                &mut paths,
            )?;
        }
    }
    paths.sort();
    let (mut complete, mut wf_violations) = (BTreeSet::new(), Vec::new());
    for path in paths {
        let rel = rel_slash_lossy(root, &path);
        let src = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let parent = matches!(stem, "mod" | "lib" | "main").then(|| path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str())).flatten();
        let (code_only, with_strings) = blank_comments_and_literals_both(&src, false);
        let fns = scan_rust_fn_spans(&code_only, &with_strings);
        record_tests_from_fns(stem, parent, &fns, &mut tests);
        if is_human_wf_suite_rel(&rel) {
            analyze_human_wf_fns(&rel, &fns, &mut complete, &mut wf_violations);
        }
    }
    Ok((tests, complete, wf_violations))
}

#[cfg(test)]
pub(super) fn scan_tests_in_rust_source(stem: &str, parent_mod: Option<&str>, src: &str, out: &mut WorkspaceTests) {
    let (code_only, with_strings) = blank_comments_and_literals_both(src, false);
    let fns = scan_rust_fn_spans(&code_only, &with_strings);
    record_tests_from_fns(stem, parent_mod, &fns, out);
}

fn record_tests_from_fns(stem: &str, parent_mod: Option<&str>, fns: &[ScannedRustFn<'_>], out: &mut WorkspaceTests) {
    for f in fns.iter().filter(|f| f.is_test && !f.is_ignored) {
        out.unqualified.insert(f.name.to_owned());
        if !stem.is_empty() {
            out.qualified.insert(format!("{stem}::{}", f.name));
        }
        if let Some(p) = parent_mod.filter(|p| !p.is_empty()) {
            out.qualified.insert(format!("{p}::{}", f.name));
        }
    }
}

struct ScannedRustFn<'a> {
    is_test: bool,
    is_ignored: bool,
    name: &'a str,
    line: usize,
    header_and_body_code: &'a str,
    body_with_strings: &'a str,
    body_code_only: &'a str,
}

fn scan_rust_fn_spans<'a>(code_only: &'a str, with_strings: &'a str) -> Vec<ScannedRustFn<'a>> {
    let (bytes, mut out, mut i, mut line_no, mut p_test, mut p_ign) = (code_only.as_bytes(), Vec::new(), 0usize, 1usize, false, false);
    while let Some(&b) = bytes.get(i) {
        if bytes.get(i..i + 2) == Some(b"#[")
            && let Some(close) = find_matching_delim(bytes, i + 1, b'[', b']')
        {
            let attr = code_only.get(i..=close).unwrap_or("");
            p_test |= attr.starts_with("#[test]") || attr.contains("::test]") || attr.contains("::test(");
            p_ign |= attr.starts_with("#[ignore");
            (line_no, i) = (line_no + count_newlines(bytes.get(i..=close).unwrap_or(&[])), close + 1);
            continue;
        }
        if is_word_at(bytes, i, b"fn") && can_start_item_before(code_only.get(..i).unwrap_or("")) {
            let mut p = skip_ws(bytes, i + 2);
            let ns = p;
            while bytes.get(p).is_some_and(|b| is_ident_byte(*b)) {
                p += 1;
            }
            let name = code_only.get(ns..p).unwrap_or("");
            if !name.is_empty()
                && let Some((open, close)) = find_fn_body_braces(bytes, p)
            {
                out.push(ScannedRustFn {
                    is_test: p_test,
                    is_ignored: p_ign,
                    name,
                    line: line_no,
                    header_and_body_code: code_only.get(i..=close).unwrap_or(""),
                    body_with_strings: with_strings.get(open..=close).unwrap_or(""),
                    body_code_only: code_only.get(open..=close).unwrap_or(""),
                });
                (line_no, i, p_test, p_ign) = (line_no + count_newlines(bytes.get(i..=close).unwrap_or(&[])), close + 1, false, false);
                continue;
            }
        }
        if matches!(b, b';' | b'{' | b'}') {
            (p_test, p_ign) = (false, false);
        }
        (line_no, i) = (line_no + usize::from(b == b'\n'), i + 1);
    }
    out
}

fn can_start_item_before(prefix: &str) -> bool {
    let t = prefix.trim_end();
    t.is_empty()
        || t.bytes().last().is_some_and(|b| matches!(b, b';' | b'{' | b'}' | b']' | b')' | b'"'))
        || matches!(t.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or(""), "pub" | "async" | "const" | "unsafe")
}

#[cfg(test)]
#[must_use]
pub fn analyze_human_wf_sources(sources: &[(&str, &str)]) -> (BTreeSet<u8>, Vec<EvidenceViolation>) {
    let (mut complete, mut violations) = (BTreeSet::new(), Vec::new());
    for &(path, src) in sources {
        let (code_only, with_strings) = blank_comments_and_literals_both(src, false);
        let fns = scan_rust_fn_spans(&code_only, &with_strings);
        analyze_human_wf_fns(path, &fns, &mut complete, &mut violations);
    }
    (complete, violations)
}

fn analyze_human_wf_fns(path: &str, fns: &[ScannedRustFn<'_>], complete: &mut BTreeSet<u8>, violations: &mut Vec<EvidenceViolation>) {
    for f in fns {
        let wf_idx = parse_wf_fn_prefix(f.name);
        let needs_lint = !f.is_test || wf_idx.is_some() || f.header_and_body_code.contains("WorkflowRun");
        let needs_finish = f.is_test && !f.is_ignored && wf_idx.is_some();
        let compact_code: Option<String> =
            (needs_lint || needs_finish).then(|| f.body_code_only.chars().filter(|c| !c.is_ascii_whitespace()).collect());
        if needs_lint && let Some(compact) = compact_code.as_deref() {
            check_workflow_run_lint(path, f, compact, violations);
        }
        if let Some(idx) = wf_idx
            && f.is_test
            && !f.is_ignored
            && let Some(compact) = compact_code.as_deref()
            && has_wf_start(f.body_with_strings, idx)
            && has_finish(f.body_code_only, compact)
        {
            complete.insert(idx);
        }
    }
}

fn parse_wf_fn_prefix(fn_name: &str) -> Option<u8> {
    let rest = fn_name.strip_prefix("wf")?;
    let suffix = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = rest.strip_suffix(suffix)?;
    (!digits.is_empty() && suffix.starts_with('_')).then(|| digits.parse::<u8>().ok()).flatten().filter(|i| (1..=TOTAL_WORKFLOWS_U8).contains(i))
}

fn has_wf_start(body: &str, idx: u8) -> bool {
    if !body.contains("WorkflowRun") {
        return false;
    }
    let c: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    c.contains(&format!("WorkflowRun::start(\"WF-{idx:02}\"")) || c.contains(&format!("WorkflowRun::start_with_clipboard(\"WF-{idx:02}\""))
}

fn has_finish(body: &str, compact: &str) -> bool {
    if let Some(var) = find_workflow_run_binding(body) {
        return compact.contains(&format!("{var}.finish()")) || compact.contains(&format!("WorkflowRun::finish({var})"));
    }
    compact.match_indices("WorkflowRun::start").any(|(pos, _)| {
        compact
            .get(pos..)
            .and_then(|s| s.find('('))
            .and_then(|o| find_matching_delim(compact.as_bytes(), pos + o, b'(', b')'))
            .and_then(|c| compact.get(c + 1..))
            .is_some_and(|a| a.starts_with(".finish()") || a.starts_with("?.finish()"))
    })
}

fn starts_with_ignoring_ws(haystack: &str, needle: &str) -> bool {
    let mut chars = haystack.chars().filter(|c| !c.is_ascii_whitespace());
    needle.chars().all(|expected| chars.next() == Some(expected))
}

fn find_workflow_run_binding(code: &str) -> Option<&str> {
    for (i, _) in code.match_indices("let").filter(|&(i, _)| is_word_at(code.as_bytes(), i, b"let")) {
        let rest = code.get(i + 3..)?.trim_start();
        let after_mut = rest.strip_prefix("mut").filter(|r| r.starts_with(char::is_whitespace)).map_or(rest, str::trim_start);
        let ident = after_mut.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
        if let Some((lhs, rhs)) = after_mut.split_once('=')
            && !ident.is_empty()
            && !lhs.contains(';')
            && starts_with_ignoring_ws(rhs, "WorkflowRun::start")
        {
            return Some(ident);
        }
    }
    None
}

fn has_guarded_find_by_widget_id(code: &str) -> bool {
    if !code.contains("find_by_widget_id(") {
        return false;
    }
    let bytes = code.as_bytes();
    for (kw, allow_let) in [("if", true), ("while", true), ("match", false)] {
        for (i, _) in code.match_indices(kw).filter(|&(i, _)| is_word_at(bytes, i, kw.as_bytes())) {
            let trimmed = code.get(i + kw.len()..).unwrap_or("").trim_start();
            let start = code.len() - trimmed.len();
            let (mut past_eq, mut p, mut b, mut pb) = (!(allow_let && is_word_at(bytes, start, b"let")), 0usize, 0usize, 0usize);
            for (rel, ch) in trimmed.char_indices() {
                if trimmed.get(rel..).is_some_and(|s| s.starts_with("find_by_widget_id(")) {
                    return true;
                }
                let j = start + rel;
                match ch {
                    '(' => p += 1,
                    ')' => p = p.saturating_sub(1),
                    '[' => b += 1,
                    ']' => b = b.saturating_sub(1),
                    ';' if p == 0 && b == 0 => break,
                    '=' if !past_eq
                        && p == 0
                        && b == 0
                        && pb == 0
                        && !matches!(j.checked_sub(1).and_then(|k| bytes.get(k)), Some(b'!' | b'<' | b'>' | b'='))
                        && !matches!(bytes.get(j + 1), Some(b'=' | b'>')) =>
                    {
                        past_eq = true
                    }
                    '{' if !past_eq => pb += 1,
                    '}' if !past_eq => pb = pb.saturating_sub(1),
                    '{' if past_eq && p == 0 && b == 0 => break,
                    _ => {}
                }
            }
        }
    }
    false
}

fn check_workflow_run_lint(path: &str, f: &ScannedRustFn<'_>, compact_code: &str, violations: &mut Vec<EvidenceViolation>) {
    for tok in ["execute_command", "app_mut", "state_mut", "dispatch_gui_action"] {
        if f.body_code_only.match_indices(tok).any(|(pos, _)| is_word_at(f.body_code_only.as_bytes(), pos, tok.as_bytes())) {
            push_ev(violations, path, f.line, format!("`WorkflowRun` test `{}` contains forbidden bypass `{tok}`", f.name));
        }
    }
    if compact_code.contains("Session::from_document") {
        push_ev(violations, path, f.line, format!("`WorkflowRun` test `{}` contains forbidden seeded bypass `Session::from_document`", f.name));
    }
    if has_guarded_find_by_widget_id(f.body_code_only) {
        push_ev(violations, path, f.line, format!("`WorkflowRun` test `{}` guards a UI step on `if`/`if let` `find_by_widget_id(`", f.name));
    }
}

#[cfg(test)]
mod tests {
    use super::{can_start_item_before, has_guarded_find_by_widget_id};

    #[test]
    fn can_start_item_before_accepts_item_boundaries_and_rejects_expr_prefixes() {
        for ok in ["", "   ", "struct Foo;", "mod m {", "fn a() {}", "#[test]", "pub", "pub async", "const", "unsafe"] {
            assert!(can_start_item_before(ok), "expected item boundary for `{ok}`");
        }
        for bad in ["let x = f", "foo::", "x + y", "my_pub"] {
            assert!(!can_start_item_before(bad), "expected non-boundary for `{bad}`");
        }
    }

    #[test]
    fn has_guarded_find_by_widget_id_flags_conditions_and_allows_bodies() {
        for guarded in [
            "if r.frame_meta().find_by_widget_id(\"a\").is_some() {}",
            "if let Some(w) = r.find_by_widget_id(\"a\") {}",
            "while let Some(w) = r.find_by_widget_id(\"a\") {}",
            "match r.find_by_widget_id(\"a\") { Some(_) => {}, None => {} }",
        ] {
            assert!(has_guarded_find_by_widget_id(guarded), "expected guarded: `{guarded}`");
        }
        for unguarded in ["let w = r.find_by_widget_id(\"a\").unwrap();", "if ok { let w = r.find_by_widget_id(\"a\"); }", "let x = 1;"] {
            assert!(!has_guarded_find_by_widget_id(unguarded), "expected unguarded: `{unguarded}`");
        }
    }
}
