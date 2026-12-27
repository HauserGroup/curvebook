//! Human-path UI parity evidence checks (`docs/evidence/user-interface.md` and `docs/gui-workflows.md` §6.2).

use std::collections::BTreeSet;

use super::{EvidenceViolation, TOTAL_WORKFLOWS, TOTAL_WORKFLOWS_U8, WorkspaceTests, push_ev};
use crate::rust_lex::is_ident_byte;
use crate::scan_util::{MarkdownFence, is_md_table_row, is_md_table_separator, iter_markdown_lines_outside_fences, split_md_table_cells};

const AGENT_HARNESS_TAG: &str = "*(agent harness)*";
const HUMAN_DRIVER_TOKENS: &[&str] = &["humanpathdriver", "eguihumanpathdriver", "egui_kittest"];
const AGENT_HARNESS_MARKERS: &[&str] = &[
    "--control",
    "--event-script",
    "--gui-only",
    "dispatch_gui_action",
    "dispatch_control_line",
    "run_event_script_jsonl",
    "ui.invoke_menu",
    "ui.answer_dialog",
    "ui.set_field",
    "ui.click",
    "ui.press_key",
    "ui.inspect",
    "ui.screenshot",
    "ui.pointer_gesture",
    "ui.type_text",
    "ui.switch_tab",
    "ui_inspect",
    "ui_screenshot",
    "ui_pointer_gesture",
    "ui_type_text",
    "ui_press_key",
    "ui_invoke_menu",
    "ui_switch_tab",
    "ui_answer_dialog",
    "gui_only_workflows",
    "gui_w22b_qol_and_r9",
    "gui_only_surface",
    "mcp_gui_only_parity",
    "gui_only_wiring",
    "jsonl_script_playback",
    "control_loopback",
    "control_auth_and_panic",
];

#[must_use]
pub fn check_ui_parity_evidence(path: &str, md: &str, known_tests: Option<&WorkspaceTests>) -> Vec<EvidenceViolation> {
    let mut violations = Vec::new();
    for (line_no, line) in iter_markdown_lines_outside_fences(md) {
        let t = line.trim();
        if is_checked_markdown_item(t)
            && !line.to_ascii_lowercase().contains(AGENT_HARNESS_TAG)
            && let Some(v) = validate_human_evidence(path, line_no, line, known_tests)
        {
            violations.push(v);
        }
    }
    violations
}

#[must_use]
pub fn check_gui_workflows_human_path_with_completion(
    path: &str,
    md: &str,
    known_tests: Option<&WorkspaceTests>,
    complete_wfs: Option<&BTreeSet<u8>>,
) -> Vec<EvidenceViolation> {
    let (mut violations, mut fence, mut in_sec, mut human_col, mut saw_sep, mut verified) =
        (Vec::new(), MarkdownFence::default(), false, None::<usize>, false, false);
    for (idx, line) in md.lines().enumerate() {
        let trimmed = line.trim();
        if fence.update(trimmed) || fence.is_open() {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with("### 6.2") {
            (in_sec, human_col, saw_sep) = (true, None, false);
            continue;
        }
        if in_sec && (trimmed.starts_with("## ") || trimmed.starts_with("### ")) {
            (in_sec, human_col, saw_sep) = (false, None, false);
            continue;
        }
        if !in_sec || !is_md_table_row(trimmed) {
            if human_col.is_some() && !trimmed.is_empty() {
                (human_col, saw_sep) = (None, false);
            }
            continue;
        }
        let cells = split_md_table_cells(trimmed);
        let Some(col) = human_col else {
            human_col = cells.iter().position(|c| c.trim().trim_matches(['*', '_', '`', ' ']).eq_ignore_ascii_case("human path"));
            (saw_sep, verified) = (false, verified | human_col.is_some());
            continue;
        };
        if !saw_sep && is_md_table_separator(trimmed) {
            saw_sep = true;
            continue;
        }
        if let Some(cell) = cells.get(col) {
            if human_path_requires_evidence(cell)
                && let Some(v) = validate_human_evidence(path, idx + 1, cell, known_tests)
            {
                violations.push(v);
            }
            if let Some(complete_set) = complete_wfs {
                validate_section62_completion_counts(path, idx + 1, cells.first().copied().unwrap_or(""), cell, complete_set, &mut violations);
            }
        }
    }
    if !verified {
        push_ev(&mut violations, path, 1, "missing §6.2 table with 'Human path' column");
    }
    violations
}

fn is_checked_markdown_item(trimmed: &str) -> bool {
    let is_box = |s: &str| matches!(s, "[x]" | "[X]") || s.starts_with("[x] ") || s.starts_with("[X] ");
    if is_md_table_row(trimmed) {
        return split_md_table_cells(trimmed).into_iter().any(|c| is_box(c.trim()));
    }
    ["- ", "* ", "+ "]
        .iter()
        .find_map(|p| trimmed.strip_prefix(p).map(str::trim_start))
        .or_else(|| {
            let (p, r) = trimmed.split_once(['.', ')'])?;
            (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())).then(|| r.strip_prefix(' ').map(str::trim_start)).flatten()
        })
        .is_some_and(is_box)
}

fn human_path_requires_evidence(cell: &str) -> bool {
    let lower = cell.trim().trim_matches(|c: char| matches!(c, '`' | '*' | '_') || c.is_whitespace()).to_ascii_lowercase();
    if matches!(lower.as_str(), "" | "—" | "-" | "–" | "n/a" | "no" | "none" | "todo" | "pending" | "untested" | "[ ]" | "0" | "0%") {
        return false;
    }
    let fracs = parse_workflow_fractions(&lower);
    fracs.iter().any(|&(n, d, b)| b.is_some() && (d == 0 || n > d)) || fracs.is_empty() || !fracs.iter().all(|&(n, d, _)| n == 0 && d > 0)
}

fn parse_workflow_fractions(text: &str) -> Vec<(usize, usize, Option<&str>)> {
    let (bytes, mut out) = (text.as_bytes(), Vec::new());
    for (slash, _) in bytes.iter().enumerate().filter(|&(_, &b)| b == b'/') {
        let le = bytes.get(..slash).and_then(|s| s.iter().rposition(|b| !b.is_ascii_whitespace())).map_or(0, |p| p + 1);
        let ls = bytes.get(..le).and_then(|s| s.iter().rposition(|b| !b.is_ascii_digit())).map_or(0, |p| p + 1);
        let rs = bytes.get(slash + 1..).and_then(|s| s.iter().position(|b| !b.is_ascii_whitespace())).map_or(bytes.len(), |p| slash + 1 + p);
        let re = bytes.get(rs..).and_then(|s| s.iter().position(|b| !b.is_ascii_digit())).map_or(bytes.len(), |p| rs + p);
        if ls == le
            || rs == re
            || ls.checked_sub(1).and_then(|k| bytes.get(k)).is_some_and(u8::is_ascii_alphanumeric)
            || bytes.get(re).is_some_and(u8::is_ascii_alphanumeric)
        {
            continue;
        }
        if let (Some(num), Some(den)) = (text.get(ls..le).and_then(|s| s.parse().ok()), text.get(rs..re).and_then(|s| s.parse().ok())) {
            let trail = text.get(re..).unwrap_or("").trim_start().split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
            let backend = if trail.eq_ignore_ascii_case("egui") {
                Some("egui")
            } else if trail.eq_ignore_ascii_case("legacy") {
                Some("legacy")
            } else {
                None
            };
            out.push((num, den, backend));
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BackendWorkflowTelemetry {
    pub egui_claimed: usize,
    pub egui_backed: usize,
}

#[must_use]
pub fn count_backed_backend_workflows(known_tests: &WorkspaceTests) -> usize {
    let egui_ids: BTreeSet<u8> = known_tests
        .qualified
        .iter()
        .filter(|q| !q.split("::").next().unwrap_or("").starts_with("gui_wf_"))
        .filter_map(|q| {
            let rest = q.rsplit("::").next().unwrap_or(q).strip_prefix("wf")?;
            let suffix = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            let idx = rest.strip_suffix(suffix)?.parse::<u8>().ok().filter(|i| (1..=TOTAL_WORKFLOWS_U8).contains(i))?;
            (matches!(suffix, "_human" | "_egui_human") || suffix.starts_with("_human_") || suffix.starts_with("_egui_human_")).then_some(idx)
        })
        .collect();
    egui_ids.len()
}

#[must_use]
pub fn check_backend_workflow_telemetry(path: &str, ui_md: &str, known_tests: &WorkspaceTests) -> (BackendWorkflowTelemetry, Vec<EvidenceViolation>) {
    let egui_backed = count_backed_backend_workflows(known_tests);
    let (mut violations, mut egui_claims) = (Vec::new(), Vec::new());
    for (line_no, line) in iter_markdown_lines_outside_fences(ui_md) {
        let t = line.trim();
        if !(t.starts_with("- [x]") || t.starts_with("- [X]") || t.starts_with("- [ ]")) || t.to_ascii_lowercase().contains(AGENT_HARNESS_TAG) {
            continue;
        }
        for (num, den, backend) in parse_workflow_fractions(&t.to_ascii_lowercase()) {
            if den == TOTAL_WORKFLOWS {
                match backend {
                    Some("legacy") if num > 0 => {
                        push_ev(
                            &mut violations,
                            path,
                            line_no,
                            format!("claims `{num}/{TOTAL_WORKFLOWS} legacy` workflows, but the legacy backend has been retired"),
                        );
                    }
                    Some("egui") => egui_claims.push((line_no, num)),
                    _ => {}
                }
            }
        }
    }
    let egui_claimed = summarize_backend_claims(path, "egui", &egui_claims, egui_backed, &mut violations);
    (BackendWorkflowTelemetry { egui_claimed, egui_backed }, violations)
}

fn summarize_backend_claims(path: &str, backend: &str, claims: &[(usize, usize)], backed: usize, violations: &mut Vec<EvidenceViolation>) -> usize {
    let Some(&(first_line, first_num)) = claims.first() else {
        push_ev(violations, path, 1, format!("missing `N/{TOTAL_WORKFLOWS} {backend}` workflow checklist count"));
        return 0;
    };
    for &(line, num) in claims {
        if num != first_num {
            push_ev(
                violations,
                path,
                line,
                format!(
                    "conflicting `{num}/{TOTAL_WORKFLOWS} {backend}` count (line {first_line} reports `{first_num}/{TOTAL_WORKFLOWS} {backend}`)"
                ),
            );
        }
        if num > TOTAL_WORKFLOWS || num > backed {
            push_ev(
                violations,
                path,
                line,
                format!(
                    "claims `{num}/{TOTAL_WORKFLOWS} {backend}` human-path workflows, but only `{backed}/{TOTAL_WORKFLOWS}` backed non-ignored tests exist"
                ),
            );
        }
    }
    first_num
}

fn validate_human_evidence(path: &str, line: usize, text: &str, known_tests: Option<&WorkspaceTests>) -> Option<EvidenceViolation> {
    if parse_workflow_fractions(&text.to_ascii_lowercase()).iter().any(|&(n, d, b)| b.is_some() && (d == 0 || n > d)) {
        return Some(EvidenceViolation { path: path.to_owned(), line, reason: String::from("contains invalid per-backend workflow count fraction") });
    }
    let (mut seen, mut tokens) = (BTreeSet::new(), Vec::new());
    let mut push_toks = |frag: &str| {
        for raw in frag.split(|c: char| c.is_whitespace() || c == ',') {
            let c = raw.trim_matches(['`', '*', '(', ')', '[', ']', ';', '.', ':', '"', '\'']);
            if !c.is_empty() && seen.insert(c.to_owned()) {
                tokens.push(c.to_owned());
            }
        }
    };
    let mut rest = text;
    while let Some((_, after)) = rest.split_once('`') {
        let Some((code, tail)) = after.split_once('`') else { break };
        push_toks(code);
        rest = tail;
    }
    push_toks(text);

    let (mut harness_hits, mut valid_tests, mut unknown_tests) = (Vec::new(), Vec::new(), Vec::new());
    for tok in tokens {
        let lower = tok.trim().to_ascii_lowercase();
        if HUMAN_DRIVER_TOKENS.iter().any(|&m| lower == m || lower.strip_suffix(m).is_some_and(|p| p.ends_with("::"))) {
            continue;
        }
        if is_agent_harness_token(&lower) {
            harness_hits.push(tok);
        } else if is_test_identifier(&tok) {
            (if known_tests.is_none_or(|s| s.contains_test(&tok)) { &mut valid_tests } else { &mut unknown_tests }).push(tok);
        }
    }
    if !harness_hits.is_empty() {
        return Some(EvidenceViolation {
            path: path.to_owned(),
            line,
            reason: format!("cites agent-harness evidence ({}) which never proves human GUI parity", harness_hits.join(", ")),
        });
    }
    if valid_tests.is_empty() && !has_recorded_manual_run(text) {
        let reason = if unknown_tests.is_empty() {
            String::from("missing passing human-path test name or recorded computer-use/manual run")
        } else {
            format!(
                "missing passing human-path test or recorded computer-use/manual run (unmatched test identifier(s): {})",
                unknown_tests.join(", ")
            )
        };
        return Some(EvidenceViolation { path: path.to_owned(), line, reason });
    }
    None
}

fn is_agent_harness_token(lower: &str) -> bool {
    if lower.starts_with("gui_wf_")
        || lower.contains("::gui_wf_")
        || lower.contains("gui_only")
        || matches!(lower, "gui_actions" | "control_io")
        || lower.starts_with("gui_actions::")
        || lower.starts_with("control_io::")
    {
        return true;
    }
    let last = lower.rsplit("::").next().unwrap_or(lower);
    let is_wf_harness = last.strip_prefix("wf").is_some_and(|rest| {
        let suf = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        suf.len() < rest.len()
            && suf.starts_with('_')
            && !matches!(suf, "_human" | "_egui_human")
            && !suf.starts_with("_human_")
            && !suf.starts_with("_egui_human_")
    });
    is_wf_harness || AGENT_HARNESS_MARKERS.iter().any(|&m| lower.contains(m))
}

fn is_test_identifier(tok: &str) -> bool {
    if tok.starts_with(['.', '-']) || tok.contains(['/', '\\', '+', '=', '>', '<', '?']) {
        return false;
    }
    if tok.contains("::") {
        let parts: Vec<&str> = tok.split("::").collect();
        return parts.len() >= 2
            && parts.iter().all(|s| s.starts_with(|c: char| c.is_ascii_lowercase()) && s.bytes().all(is_ident_byte))
            && parts.last().is_some_and(|l| l.contains('_') && l.len() >= 4);
    }
    tok.len() >= 6 && tok.contains('_') && tok.starts_with(|c: char| c.is_ascii_lowercase()) && tok.bytes().all(is_ident_byte)
}

fn has_recorded_manual_run(text: &str) -> bool {
    const COLON: &str = "manual:|manual run:|manual walkthrough:|manual-verified:|recorded manual:|manual qa:|computer-use:|computer-use run:|computer-use walkthrough:|computer-use qa:|recorded computer-use:|computer use:|computer use walkthrough:|computer use qa:";
    const PAREN: &str = "manual (|manual run (|manual walkthrough (|computer-use (|computer-use run (|computer-use walkthrough (|computer-use qa (|computer use (|computer use walkthrough (";
    // CB-1147: both marker forms need a `20YY-MM-DD` date (shape only); a bare `manual: ok` records nothing.
    let has_date = |s: &str| {
        s.as_bytes()
            .windows(10)
            .any(|w| w.starts_with(b"20") && w.iter().enumerate().all(|(i, b)| if i == 4 || i == 7 { *b == b'-' } else { b.is_ascii_digit() }))
    };
    let lower = text.to_ascii_lowercase();
    let not_neg = |before: &str| !matches!(before.split_whitespace().next_back().unwrap_or(""), "no" | "without");
    COLON.split('|').any(|pfx| {
        lower.split_once(pfx).is_some_and(|(b, a)| {
            let a = a.split(['\n', '|']).next().unwrap_or("");
            let first = a
                .trim()
                .split(|c: char| c.is_whitespace() || matches!(c, ')' | ',' | ';'))
                .next()
                .unwrap_or("")
                .trim_matches(['`', '*', '_', '.', ':', ';', ',', '!', '?']);
            not_neg(b)
                && has_date(a)
                && !matches!(first, "none" | "no" | "todo" | "n/a" | "pending" | "tbd" | "planned" | "missing" | "needed" | "untested")
        })
    }) || PAREN.split('|').any(|m| {
        lower.split_once(m).is_some_and(|(b, a)| {
            not_neg(b)
                && a.split_once(')')
                    .is_some_and(|(in_, _)| has_date(in_) && !["todo", "pending", "no ", "none"].iter().any(|k| in_.trim().contains(k)))
        })
    })
}

fn parse_shard_wf_range(shard_cell: &str) -> Option<(u8, u8)> {
    const SHARDS: &[(&str, u8, u8)] = &[
        ("shard 1", 1, 6),
        ("shard 2", 7, 15),
        ("shard 3", 16, 23),
        ("shard 4", 24, 28),
        ("shard 5", 29, 36),
        ("shard 6", 37, 43),
        ("shard 7", 44, 49),
        ("shard 8", 51, 58),
        ("shard 9", 59, 65),
        ("baseline", 1, 50),
        ("extended", 51, 65),
    ];
    let lower = shard_cell.to_ascii_lowercase();
    let nums: Vec<u8> = lower
        .match_indices("wf-")
        .filter_map(|(i, _)| {
            lower.get(i + 3..)?.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u8>().ok().filter(|v| (1..=TOTAL_WORKFLOWS_U8).contains(v))
        })
        .collect();
    match nums.as_slice() {
        [a, b, ..] if a <= b => Some((*a, *b)),
        [a] => Some((*a, *a)),
        _ => SHARDS.iter().find_map(|&(pat, s, e)| lower.contains(pat).then_some((s, e))),
    }
}

fn parse_labeled_fraction(text: &str, label: &str) -> Vec<(usize, usize)> {
    let (lower, mut out) = (text.to_ascii_lowercase(), Vec::new());
    let bytes = lower.as_bytes();
    for (pos, _) in lower.match_indices(label) {
        if pos.checked_sub(1).and_then(|k| bytes.get(k)).is_some_and(u8::is_ascii_alphanumeric) {
            continue;
        }
        let rest =
            lower.get(pos + label.len()..).unwrap_or("").trim_start_matches(|c: char| c.is_ascii_whitespace() || matches!(c, '`' | '*' | '_' | ':'));
        if let Some((n_s, after)) = rest.split_once('/')
            && let (Ok(n), Ok(d)) = (n_s.trim().parse(), after.trim_start().split(|c: char| !c.is_ascii_digit()).next().unwrap_or("").parse())
        {
            out.push((n, d));
        }
    }
    out
}

fn validate_section62_completion_counts(
    path: &str,
    line: usize,
    shard_cell: &str,
    human_cell: &str,
    complete_wfs: &BTreeSet<u8>,
    violations: &mut Vec<EvidenceViolation>,
) {
    let (c_claims, fs_claims) = (parse_labeled_fraction(human_cell, "complete"), parse_labeled_fraction(human_cell, "five-stage"));
    if c_claims.is_empty() && fs_claims.is_empty() {
        return;
    }
    let Some((start, end)) = parse_shard_wf_range(shard_cell) else {
        return push_ev(violations, path, line, format!("cannot resolve `WF` shard range for §6.2 row `{}`", shard_cell.trim()));
    };
    let (expected_m, actual) = (usize::from(end - start + 1), (start..=end).filter(|i| complete_wfs.contains(i)).count());
    for (label, claims) in [("complete", c_claims), ("five-stage", fs_claims)] {
        for (n, m) in claims.into_iter().filter(|&(n, m)| m != expected_m || n != actual) {
            push_ev(
                violations,
                path,
                line,
                format!(
                    "§6.2 row claims `{label} {n} / {m}` for `WF-{start:02}`..`WF-{end:02}`, but statically counted `{actual} / {expected_m}` five-stage complete tests"
                ),
            );
        }
    }
}

#[must_use]
pub fn check_ui_parity_five_stage_claims(path: &str, ui_md: &str, complete_wfs: &BTreeSet<u8>) -> Vec<EvidenceViolation> {
    let mut violations = Vec::new();
    for (line_no, line) in iter_markdown_lines_outside_fences(ui_md) {
        let (t, lower) = (line.trim(), line.trim().to_ascii_lowercase());
        if !is_checked_markdown_item(t) || lower.contains(AGENT_HARNESS_TAG) {
            continue;
        }
        let (cf, fsf) = (parse_labeled_fraction(&lower, "complete"), parse_labeled_fraction(&lower, "five-stage"));
        if !(lower.contains("five-stage") || lower.contains("five stage") || !cf.is_empty()) {
            continue;
        }
        let (start, end) = if lower.contains("wf-01") && lower.contains("wf-50") {
            (1, 50)
        } else if lower.contains("wf-51") && lower.contains("wf-65") {
            (51, 65)
        } else {
            (1, TOTAL_WORKFLOWS_U8)
        };
        let (expected_m, actual) = (usize::from(end - start + 1), (start..=end).filter(|i| complete_wfs.contains(i)).count());
        let mut claims: Vec<usize> = cf.into_iter().chain(fsf).map(|(n, _)| n).collect();
        claims.extend(parse_workflow_fractions(&lower).into_iter().filter(|&(_, d, _)| d == expected_m || d == TOTAL_WORKFLOWS).map(|(n, _, _)| n));
        if if claims.is_empty() { actual < expected_m } else { claims.iter().any(|&n| n > actual) } {
            push_ev(
                &mut violations,
                path,
                line_no,
                format!(
                    "checked `[x]` item claims five-stage completion beyond counted `WorkflowRun` tests (`{actual}/{expected_m}` complete in `WF-{start:02}`..`WF-{end:02}`)"
                ),
            );
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{human_path_requires_evidence, is_checked_markdown_item, parse_labeled_fraction, validate_section62_completion_counts};

    #[test]
    fn is_checked_markdown_item_handles_lists_numbered_items_and_tables() {
        for checked in ["- [x] done", "* [X] done", "+ [x] done", "1. [x] done", "12) [X] done", "| row | [x] |", "| row | [X] ok |"] {
            assert!(is_checked_markdown_item(checked), "expected checked: `{checked}`");
        }
        for unchecked in ["- [ ] todo", "- [x]nospace", "plain text", "| row | [ ] |", "1. plain"] {
            assert!(!is_checked_markdown_item(unchecked), "expected unchecked: `{unchecked}`");
        }
    }

    #[test]
    fn human_path_requires_evidence_skips_placeholders_and_zero_fractions() {
        for exempt in ["", "—", "-", "N/A", "none", "todo", "pending", "[ ]", "0%", "`0/6 egui`"] {
            assert!(!human_path_requires_evidence(exempt), "expected exempt: `{exempt}`");
        }
        for required in ["1/6 egui", "complete `1 / 6`", "7/6 egui", "0/0 egui", "verified"] {
            assert!(human_path_requires_evidence(required), "expected evidence required: `{required}`");
        }
    }

    #[test]
    fn parse_labeled_fraction_and_section62_completion_counts() {
        assert_eq!(parse_labeled_fraction("complete `1 / 6`", "complete"), vec![(1, 6)]);
        assert_eq!(parse_labeled_fraction("five-stage: 12/15 (ok)", "five-stage"), vec![(12, 15)]);
        assert_eq!(parse_labeled_fraction("incomplete 1/6", "complete"), Vec::<(usize, usize)>::new());
        assert_eq!(parse_labeled_fraction("complete soon", "complete"), Vec::<(usize, usize)>::new());

        let complete_wfs = BTreeSet::from([1u8, 2u8]);
        let mut ok_v = Vec::new();
        validate_section62_completion_counts(
            "wf.md",
            10,
            "Shard 1 (`WF-01`–`WF-06`)",
            "complete `2 / 6`, five-stage `2 / 6`",
            &complete_wfs,
            &mut ok_v,
        );
        assert!(ok_v.is_empty(), "{ok_v:?}");

        let mut bad_num = Vec::new();
        validate_section62_completion_counts("wf.md", 11, "Shard 1 (`WF-01`–`WF-06`)", "complete `3 / 6`", &complete_wfs, &mut bad_num);
        assert_eq!(bad_num.len(), 1);
        assert!(bad_num[0].reason.contains("2 / 6"), "{bad_num:?}");

        let mut bad_den = Vec::new();
        validate_section62_completion_counts("wf.md", 12, "Shard 1 (`WF-01`–`WF-06`)", "five-stage `2 / 5`", &complete_wfs, &mut bad_den);
        assert_eq!(bad_den.len(), 1);
        assert!(bad_den[0].reason.contains("2 / 6"), "{bad_den:?}");

        let mut bad_shard = Vec::new();
        validate_section62_completion_counts("wf.md", 13, "Unknown", "complete `1 / 1`", &complete_wfs, &mut bad_shard);
        assert_eq!(bad_shard.len(), 1);
        assert!(bad_shard[0].reason.contains("cannot resolve"), "{bad_shard:?}");
    }
}
