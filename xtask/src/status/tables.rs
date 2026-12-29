//! Markdown table key uniqueness and live `STATUS.md` / doc count parity checks.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::{EvidenceViolation, STATUS_REL, push_ev};
use crate::rust_lex::{blank_comments_and_literals_both, find_matching_delim, is_word_at};
use crate::scan_util::{is_md_table_row, is_md_table_separator, parse_md_first_cell, parse_md_tables};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateKey {
    pub path: String,
    pub line: usize,
    pub key: String,
}

impl std::fmt::Display for DuplicateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: duplicate column-1 table key `{}`", self.path, self.line, self.key)
    }
}

#[must_use]
pub fn check_markdown_tables(path: &str, md: &str) -> (usize, Vec<DuplicateKey>) {
    let tables = parse_md_tables(md);
    let mut dups = Vec::new();
    for table in &tables {
        let mut seen = BTreeSet::new();
        for row in &table.rows {
            if let Some(col1) = parse_md_first_cell(row.raw) {
                let norm = normalize_key(&col1);
                if !norm.is_empty() && !seen.insert(norm) {
                    dups.push(DuplicateKey { path: path.to_owned(), line: row.line, key: col1 });
                }
            }
        }
    }
    (tables.len(), dups)
}

fn normalize_key(raw: &str) -> String {
    let mut s = raw.trim();
    loop {
        let next = s
            .strip_prefix("**")
            .and_then(|v| v.strip_suffix("**"))
            .or_else(|| s.strip_prefix("__").and_then(|v| v.strip_suffix("__")))
            .or_else(|| s.strip_prefix('`').and_then(|v| v.strip_suffix('`')))
            .map_or(s, str::trim);
        if next == s {
            break;
        }
        s = next;
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
}

#[must_use]
pub fn check_live_status_metrics(root: &Path, status_md: &str) -> Vec<EvidenceViolation> {
    let (mut violations, in_ci) = (Vec::new(), crate::workflows::is_ci_env());
    #[cfg(feature = "docs-site")]
    let live_engine = Some(curvebook_engine::cmd::registry().len());
    #[cfg(not(feature = "docs-site"))]
    let live_engine: Option<usize> = {
        if in_ci {
            push_ev(
                &mut violations,
                STATUS_REL,
                1,
                "xtask built without `--features docs-site` under CI; cannot verify live engine command count parity",
            );
        } else if !cfg!(test) {
            eprintln!("status: warning: xtask built without `--features docs-site`; skipping live engine command count parity checks");
        }
        None
    };
    let _ = in_ci;
    let ui_rel = "crates/ui-egui/src/menus/ui_commands.rs";
    let ui_ext_rel = "crates/ui-egui/src/menus/ui_commands_extended.rs";
    let live_ui = match fs::read_to_string(root.join(ui_rel)).map_err(|e| format!("cannot read `{ui_rel}`: {e}")).and_then(|s| {
        let ext = if root.join(ui_ext_rel).is_file() {
            Some(fs::read_to_string(root.join(ui_ext_rel)).map_err(|e| format!("cannot read `{ui_ext_rel}`: {e}"))?)
        } else {
            None
        };
        count_ui_command_specs_in_sources(&s, ext.as_deref()).ok_or_else(|| format!("cannot parse `UI_COMMANDS` in `{ui_rel}`"))
    }) {
        Ok(n) => Some(n),
        Err(err) => {
            push_ev(&mut violations, ui_rel, 1, err);
            None
        }
    };
    let live_pkgs = crate::layers::TABLE.len();
    for h in ["## Verified Capabilities & Headline Numbers", "## Known Limits"] {
        if !status_md.lines().any(|l| l.trim() == h) {
            push_ev(&mut violations, STATUS_REL, 1, format!("missing required section heading `{h}`"));
        }
    }
    let (mut saw_engine, mut saw_ui, mut saw_plat) = (false, false, false);
    for (idx, raw) in status_md.lines().enumerate() {
        let t = raw.trim();
        if !is_md_table_row(t) || is_md_table_separator(t) {
            continue;
        }
        let Some(col1) = parse_md_first_cell(t) else { continue };
        let norm = normalize_key(&col1).replace('`', "");
        if norm == "engine command registry" {
            saw_engine = true;
            if let Some(n) = live_engine
                && !cell_contains_number(t, &n.to_string())
            {
                push_ev(&mut violations, STATUS_REL, idx + 1, format!("Engine command registry row does not report live count `{n}`"));
            }
        } else if norm == "ui command catalog" {
            saw_ui = true;
            if let Some(n) = live_ui
                && !cell_contains_number(t, &n.to_string())
            {
                push_ev(&mut violations, STATUS_REL, idx + 1, format!("UI command catalog row does not report live count `{n}`"));
            }
        } else if norm.starts_with("platform, r0 alignment") {
            saw_plat = true;
            if !t.contains(&format!("{live_pkgs}` packages")) && !t.contains(&format!("{live_pkgs} packages")) {
                push_ev(&mut violations, STATUS_REL, idx + 1, format!("Platform/R0 row does not report live `{live_pkgs}` workspace packages"));
            }
        }
    }
    for (ok, label) in
        [(saw_engine, "Engine command registry"), (saw_ui, "UI command catalog"), (saw_plat, "Platform, `R0` alignment & Zero Telemetry")]
    {
        if !ok {
            push_ev(&mut violations, STATUS_REL, 1, format!("missing `{label}` row in Verified Capabilities table"));
        }
    }
    check_doc_count_parity(root, live_engine, live_ui, &mut violations);
    violations
}

fn count_specs_in_const(src: &str, marker: &str) -> Option<usize> {
    let (code_only, _) = blank_comments_and_literals_both(src, false);
    let after = code_only.split_once(marker)?.1.split_once('=')?.1;
    let slice = after.get(after.find('[')?..)?;
    let body = slice.get(..find_matching_delim(slice.as_bytes(), 0, b'[', b']')?)?;
    Some(
        body.match_indices("UiCommandSpec")
            .filter(|&(p, _)| is_word_at(body.as_bytes(), p, b"UiCommandSpec") && body.get(p + 13..).is_some_and(|r| r.trim_start().starts_with('{')))
            .count(),
    )
}

#[cfg(test)]
pub(super) fn count_ui_command_specs_in_source(src: &str) -> Option<usize> {
    count_ui_command_specs_in_sources(src, None)
}

pub(super) fn count_ui_command_specs_in_sources(primary: &str, extended: Option<&str>) -> Option<usize> {
    if let Some(ext) = extended {
        let a = count_specs_in_const(primary, "const UI_COMMANDS_PRIMARY:")?;
        let b = count_specs_in_const(ext, "const UI_COMMANDS_EXTENDED:")?;
        return Some(a + b);
    }
    count_specs_in_const(primary, "pub const UI_COMMANDS:")
}

fn cell_contains_number(row: &str, needle: &str) -> bool {
    let cell = row.split('|').nth(2).unwrap_or(row);
    let bytes = cell.as_bytes();
    cell.match_indices(needle).any(|(p, _)| {
        p.checked_sub(1).and_then(|k| bytes.get(k)).is_none_or(|b| !b.is_ascii_digit())
            && bytes.get(p + needle.len()).is_none_or(|b| !b.is_ascii_digit())
    })
}

fn read_doc(root: &Path, rel: &str, violations: &mut Vec<EvidenceViolation>) -> Option<String> {
    fs::read_to_string(root.join(rel)).map_err(|e| push_ev(violations, rel, 1, format!("cannot read `{rel}`: {e}"))).ok()
}

pub(super) fn has_hardcoded_backtick_count(doc: &str, suffix: &str) -> bool {
    doc.match_indices(suffix).any(|(pos, _)| {
        doc.get(..pos)
            .and_then(|before| before.strip_suffix('`'))
            .and_then(|before| before.rsplit_once('`'))
            .is_some_and(|(_, num)| !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn check_doc_count_parity(root: &Path, live_engine: Option<usize>, live_ui: Option<usize>, violations: &mut Vec<EvidenceViolation>) {
    if let Some(doc) = read_doc(root, "docs/commands.md", violations)
        && let Some(n) = live_engine
        && !doc.contains(&format!("Registered commands: {n}"))
    {
        push_ev(violations, "docs/commands.md", 1, format!("expected `Registered commands: {n}` matching live registry"));
    }
    if let Some(doc) = read_doc(root, "AGENTS.md", violations) {
        if has_hardcoded_backtick_count(&doc, " commands") {
            push_ev(violations, "AGENTS.md", 1, "do not hardcode mutable engine command count in `AGENTS.md` (Pitfall #2)");
        }
        if has_hardcoded_backtick_count(&doc, " entries") {
            push_ev(violations, "AGENTS.md", 1, "do not hardcode mutable `UI_COMMANDS` count in `AGENTS.md` (Pitfall #2)");
        }
    }
    if let Some(doc) = read_doc(root, "docs/control-protocol.md", violations)
        && let Some(n) = live_ui
    {
        let exact = format!("`{n}` synced `UI_COMMANDS`");
        if doc.contains("`32` synced `UI_COMMANDS`") || (!doc.contains("all synced `UI_COMMANDS`") && !doc.contains(&exact)) {
            push_ev(violations, "docs/control-protocol.md", 1, format!("expected `all synced `UI_COMMANDS`` or `{exact}`"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cell_contains_number, check_doc_count_parity, check_live_status_metrics};
    use crate::scan_util::test_support::TestDir;

    #[test]
    fn cell_contains_number_enforces_column_two_and_digit_boundaries() {
        assert!(cell_contains_number("| UI command catalog | `42` entries |", "42"));
        assert!(cell_contains_number("| UI command catalog | 42 |", "42"));
        assert!(!cell_contains_number("| UI command catalog | `142` entries |", "42"));
        assert!(!cell_contains_number("| UI command catalog | `420` entries |", "42"));
        assert!(!cell_contains_number("| 42 | no number here |", "42"));
    }

    #[test]
    fn check_doc_count_parity_flags_mismatches_and_accepts_synced_docs() {
        let dir = TestDir::new("status-doc-parity");
        dir.write("docs/commands.md", "Registered commands: 10\n");
        dir.write("AGENTS.md", "Engine has `128` commands and `50` entries.\n");
        dir.write("docs/control-protocol.md", "Supports `32` synced `UI_COMMANDS`.\n");

        let mut violations = Vec::new();
        check_doc_count_parity(dir.path(), Some(20), Some(40), &mut violations);
        assert!(violations.iter().any(|v| v.path == "docs/commands.md" && v.reason.contains("Registered commands: 20")), "{violations:?}");
        assert!(violations.iter().any(|v| v.path == "AGENTS.md" && v.reason.contains("engine command count")), "{violations:?}");
        assert!(violations.iter().any(|v| v.path == "AGENTS.md" && v.reason.contains("UI_COMMANDS")), "{violations:?}");
        assert!(violations.iter().any(|v| v.path == "docs/control-protocol.md" && v.reason.contains("`40` synced `UI_COMMANDS`")), "{violations:?}");

        dir.write("docs/commands.md", "Registered commands: 20\n");
        dir.write("AGENTS.md", "Engine commands and UI entries stay synced.\n");
        dir.write("docs/control-protocol.md", "Supports `40` synced `UI_COMMANDS`.\n");
        let mut clean = Vec::new();
        check_doc_count_parity(dir.path(), Some(20), Some(40), &mut clean);
        assert!(clean.is_empty(), "{clean:?}");
    }

    #[test]
    fn check_live_status_metrics_detects_missing_sections_and_count_drift() {
        let dir = TestDir::new("status-live-metrics");
        dir.write(
            "crates/ui-egui/src/menus/ui_commands.rs",
            "pub const UI_COMMANDS: &[UiCommandSpec] = &[UiCommandSpec { id: \"a\" }, UiCommandSpec { id: \"b\" }];\n",
        );
        dir.write("docs/commands.md", "Registered commands: 0\n");
        dir.write("AGENTS.md", "No hardcoded counts here.\n");
        dir.write("docs/control-protocol.md", "Supports all synced `UI_COMMANDS`.\n");

        let bad_status = concat!(
            "## Verified Capabilities & Headline Numbers\n",
            "| Capability | Details |\n|---|---|\n",
            "| Engine command registry | `0` commands |\n",
            "| UI command catalog | `99` entries |\n",
            "| Platform, `R0` alignment & Zero Telemetry | `1` packages |\n",
        );
        let violations = check_live_status_metrics(dir.path(), bad_status);
        assert!(violations.iter().any(|v| v.reason.contains("## Known Limits")), "{violations:?}");
        assert!(violations.iter().any(|v| v.reason.contains("UI command catalog row does not report live count `2`")), "{violations:?}");
        assert!(violations.iter().any(|v| v.reason.contains("Platform/R0 row does not report live")), "{violations:?}");

        let empty_violations = check_live_status_metrics(dir.path(), "");
        assert!(empty_violations.iter().any(|v| v.reason.contains("missing `Engine command registry` row")), "{empty_violations:?}");
        assert!(empty_violations.iter().any(|v| v.reason.contains("missing `UI command catalog` row")), "{empty_violations:?}");
    }
}
