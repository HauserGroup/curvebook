//! `cargo xtask status`: verify unique first-column keys in `docs/STATUS.md` and `docs/ROADMAP.md`,
//! live metric parity, and human-path test-evidence gates across `docs/evidence/user-interface.md`
//! and `docs/gui-workflows.md` §6.2.

mod tables;
mod ui_evidence;
mod workflow_runs;

use std::fs;
use std::path::Path;

use crate::scan_util::format_error_list;

#[cfg(test)]
pub use tables::DuplicateKey;
pub use tables::{check_live_status_metrics, check_markdown_tables};
pub use ui_evidence::{
    check_backend_workflow_telemetry, check_gui_workflows_human_path_with_completion, check_ui_parity_evidence, check_ui_parity_five_stage_claims,
};
pub use workflow_runs::WorkspaceTests;
#[cfg(test)]
pub use workflow_runs::analyze_human_wf_sources;

pub(super) const STATUS_REL: &str = "docs/STATUS.md";
pub(super) const ROADMAP_REL: &str = "docs/ROADMAP.md";
pub(super) const UI_EVIDENCE_REL: &str = "docs/evidence/user-interface.md";
pub(super) const GUI_WORKFLOWS_REL: &str = "docs/gui-workflows.md";
pub(super) const TOTAL_WORKFLOWS: usize = 65;
pub(super) const TOTAL_WORKFLOWS_U8: u8 = 65;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceViolation {
    pub path: String,
    pub line: usize,
    pub reason: String,
}

impl std::fmt::Display for EvidenceViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.path, self.line, self.reason)
    }
}

pub(super) fn push_ev(out: &mut Vec<EvidenceViolation>, path: &str, line: usize, reason: impl Into<String>) {
    out.push(EvidenceViolation { path: path.to_owned(), line, reason: reason.into() });
}

pub fn run(root: &Path) -> Result<(), String> {
    let (mut total_tables, mut duplicates) = (0usize, Vec::new());
    let status_text = fs::read_to_string(root.join(STATUS_REL)).map_err(|e| format!("{STATUS_REL}: {e}"))?;
    let roadmap_text = fs::read_to_string(root.join(ROADMAP_REL)).map_err(|e| format!("{ROADMAP_REL}: {e}"))?;
    for (rel, text) in [(STATUS_REL, &status_text), (ROADMAP_REL, &roadmap_text)] {
        let (tables, mut dups) = check_markdown_tables(rel, text);
        if tables == 0 {
            return Err(format!("{rel}: expected at least one Markdown table"));
        }
        total_tables += tables;
        duplicates.append(&mut dups);
    }
    let mut violations = check_live_status_metrics(root, &status_text);
    let (workspace_tests, complete_wfs, mut wf_violations) = workflow_runs::collect_workspace_tests_and_wf(root)?;

    let ui_text = fs::read_to_string(root.join(UI_EVIDENCE_REL)).map_err(|e| format!("{UI_EVIDENCE_REL}: {e}"))?;
    violations.extend(check_ui_parity_evidence(UI_EVIDENCE_REL, &ui_text, Some(&workspace_tests)));
    violations.extend(check_ui_parity_five_stage_claims(UI_EVIDENCE_REL, &ui_text, &complete_wfs));
    let (telemetry, tel_v) = check_backend_workflow_telemetry(UI_EVIDENCE_REL, &ui_text, &workspace_tests);
    violations.extend(tel_v);

    let wf_text = fs::read_to_string(root.join(GUI_WORKFLOWS_REL)).map_err(|e| format!("{GUI_WORKFLOWS_REL}: {e}"))?;
    violations.extend(check_gui_workflows_human_path_with_completion(GUI_WORKFLOWS_REL, &wf_text, Some(&workspace_tests), Some(&complete_wfs)));
    violations.append(&mut wf_violations);

    if duplicates.is_empty() && violations.is_empty() {
        println!(
            "status: verified {total_tables} Markdown table(s) across {STATUS_REL} and {ROADMAP_REL}, live metrics, [x] evidence in {UI_EVIDENCE_REL}, and §6.2 Human path column in {GUI_WORKFLOWS_REL} ({}/65 egui; backed human tests: {}/65 egui; five-stage complete: {}/65)",
            telemetry.egui_claimed,
            telemetry.egui_backed,
            complete_wfs.len()
        );
        return Ok(());
    }
    let mut errors = Vec::new();
    if !duplicates.is_empty() {
        errors.push(format_error_list("duplicate table key(s) found", &duplicates));
    }
    if !violations.is_empty() {
        errors.push(format_error_list("missing/invalid [x] evidence violation(s)", &violations));
    }
    Err(errors.join("\n"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::tables::{count_ui_command_specs_in_source, has_hardcoded_backtick_count};
    use super::workflow_runs::scan_tests_in_rust_source;
    use super::*;

    fn mk_tests(names: &[&str]) -> WorkspaceTests {
        let mut t = WorkspaceTests::default();
        for &q in names {
            t.qualified.insert(q.to_owned());
            if let Some(u) = q.rsplit("::").next() {
                t.unqualified.insert(u.to_owned());
            }
        }
        t
    }

    #[test]
    fn ui_evidence_section62_telemetry_and_static_wf_rules() {
        let tests = mk_tests(&["desktop_host_loop::file_drop_human_path", "human_wf_01_06::wf01_human_xy_demo", "gui_wf_foundations::wf01_t_test"]);
        assert!(check_ui_parity_evidence(UI_EVIDENCE_REL, "- [x] Drop (`desktop_host_loop::file_drop_human_path`).\n- [x] Save — manual: 2026-11-16 macOS.\n- [x] *(agent harness)* (`--control`).\n", Some(&tests)).is_empty());
        assert_eq!(check_ui_parity_evidence(UI_EVIDENCE_REL, "- [x] No evidence.\n", None).len(), 1);
        assert!(
            check_ui_parity_evidence(UI_EVIDENCE_REL, "- [x] Bad (`gui_wf_foundations::wf01_t_test`).\n", Some(&tests))[0]
                .reason
                .contains("agent-harness")
        );
        assert_eq!(check_ui_parity_evidence(UI_EVIDENCE_REL, "- [x] Save — manual: todo.\n", None).len(), 1);
        // CB-1147: the colon form needs a date, like the parenthesised form.
        for claim in ["manual: ok", "manual: yes 2026", "computer-use: done", "manual (done)", "manual (2026)"] {
            assert_eq!(check_ui_parity_evidence(UI_EVIDENCE_REL, &format!("- [x] Save — {claim}.\n"), None).len(), 1, "{claim}");
        }
        for claim in ["manual: 2026-11-16 macOS", "manual qa: macOS, 2026-12-01", "computer-use (Linux, 2026-12-02)"] {
            assert!(check_ui_parity_evidence(UI_EVIDENCE_REL, &format!("- [x] Save — {claim}.\n"), None).is_empty(), "{claim}");
        }

        let all_65_names: Vec<String> = (1..=65).map(|i| format!("human_wf_demo::wf{i:02}_human_ex")).collect();
        let all_65 = mk_tests(&all_65_names.iter().map(String::as_str).collect::<Vec<_>>());
        let (tel, v) = check_backend_workflow_telemetry(UI_EVIDENCE_REL, "- [x] All — `65/65 egui`\n", &all_65);
        assert!(v.is_empty() && tel.egui_claimed == 65 && tel.egui_backed == 65);
        // CB-591: any non-zero legacy workflow claim must be flagged directly.
        let (_, legacy_v) = check_backend_workflow_telemetry(UI_EVIDENCE_REL, "- [x] All — `65/65 egui`, `1/65 legacy`\n", &all_65);
        assert!(legacy_v.iter().any(|e| e.reason.contains("legacy")), "{legacy_v:?}");

        let mut scanned = WorkspaceTests::default();
        scan_tests_in_rust_source("s", None, "#[test] #[ignore] fn skip() {}\n#[test] fn active_human_test() {}\n", &mut scanned);
        assert!(scanned.contains_test("s::active_human_test") && !scanned.unqualified.contains("skip"));

        let wf_src = "#[test] fn wf01_human_ok() { let mut r = WorkflowRun::start(\"WF-01\"); r.finish() }\n#[test] fn wf02_human_bad() { let mut r = WorkflowRun::start(\"WF-02\"); if r.frame_meta().find_by_widget_id(\"a\").is_some() {} let _ = r.app_mut(); }\n";
        let (comp, lints) = analyze_human_wf_sources(&[("crates/ui-egui/tests/human_wf_01_06.rs", wf_src)]);
        assert!(
            comp == BTreeSet::from([1u8])
                && lints.iter().any(|x| x.reason.contains("find_by_widget_id("))
                && lints.iter().any(|x| x.reason.contains("app_mut"))
        );

        assert!(check_gui_workflows_human_path_with_completion(GUI_WORKFLOWS_REL, "### 6.2 Status\n| Shard | Agent | Human path |\n|---|---|---|\n| Shard 1 (`WF-01`–`WF-06`) | Pass | complete `1 / 6` (`human_wf_01_06::wf01_human_xy_demo`) |\n", Some(&tests), Some(&comp)).is_empty());
        assert!(!check_ui_parity_five_stage_claims(UI_EVIDENCE_REL, "- [x] Five-stage `WF-01`–`WF-50` complete.\n", &comp).is_empty());
        assert_eq!(
            check_markdown_tables(ROADMAP_REL, "| K | V |\n|---|---|\n| `R0.3` | a |\n| `R0.3` | b |\n"),
            (1, vec![DuplicateKey { path: ROADMAP_REL.into(), line: 4, key: "`R0.3`".into() }])
        );

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let live_violations = check_live_status_metrics(root, &std::fs::read_to_string(root.join(STATUS_REL)).unwrap());
        #[cfg(not(feature = "docs-site"))]
        if crate::workflows::is_ci_env() {
            assert_eq!(live_violations.len(), 1, "expected only the CI docs-site guard violation: {live_violations:?}");
            assert!(live_violations[0].reason.contains("--features docs-site"), "{live_violations:?}");
        } else {
            assert!(live_violations.is_empty(), "{live_violations:?}");
        }
        #[cfg(feature = "docs-site")]
        assert!(live_violations.is_empty(), "{live_violations:?}");
        assert_eq!(count_ui_command_specs_in_source("pub const UI_COMMANDS: &[UiCommandSpec] = &[UiCommandSpec\n{ id: \"a\" }];\n"), Some(1));
        assert!(has_hardcoded_backtick_count("(`cmd::registry()`, `128` commands)", " commands"));
        assert!(!has_hardcoded_backtick_count("(`cmd::registry()`)", " commands"));
    }
}
