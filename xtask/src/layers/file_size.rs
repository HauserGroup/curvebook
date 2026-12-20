//! File-size ratchet for Rust source and test files (`xtask/file-size-baseline.tsv`).
//!
//! New or uncapped files must stay within [`SRC_MAX_LINES`] (`src/`) or [`TEST_MAX_LINES`]
//! (`tests/` / `benches/` / `tests.rs`). Existing files above the ceiling are grandfathered
//! in `xtask/file-size-baseline.tsv` at their current line count and may only shrink.

use std::collections::BTreeMap;
use std::path::Path;

use super::WorkspaceRsCache;

/// Default maximum line count for non-test Rust source files.
pub const SRC_MAX_LINES: usize = 1_200;
/// Default maximum line count for Rust test and benchmark files.
pub const TEST_MAX_LINES: usize = 1_500;

pub(super) const BASELINE_TSV: &str = include_str!("../../file-size-baseline.tsv");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSizeViolationKind {
    ExceedsCap,
    StaleMissing,
    StaleUnderDefaultCap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSizeViolation {
    pub path: String,
    pub lines: usize,
    pub cap: usize,
    pub grandfathered: bool,
    pub kind: FileSizeViolationKind,
}

impl std::fmt::Display for FileSizeViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind {
            FileSizeViolationKind::ExceedsCap if self.grandfathered => write!(
                f,
                "{}: [file-size] {} lines exceeds grandfathered cap {} (split into submodules or extract inline #[cfg(test)] to tests.rs)",
                self.path, self.lines, self.cap
            ),
            FileSizeViolationKind::ExceedsCap => write!(
                f,
                "{}: [file-size] {} lines exceeds limit {} (split into focused submodules or extract inline #[cfg(test)] to tests.rs)",
                self.path, self.lines, self.cap
            ),
            FileSizeViolationKind::StaleMissing => write!(
                f,
                "{}: [file-size-baseline] stale entry in xtask/file-size-baseline.tsv (cap {}): file no longer exists; remove it",
                self.path, self.cap
            ),
            FileSizeViolationKind::StaleUnderDefaultCap => write!(
                f,
                "{}: [file-size-baseline] stale entry in xtask/file-size-baseline.tsv (cap {}): file is now {} lines (<= default limit); remove it",
                self.path, self.cap, self.lines
            ),
        }
    }
}

fn is_checked_scope(rel: &str) -> bool {
    rel.starts_with("crates/") || rel.starts_with("apps/") || rel.starts_with("tools/") || rel.starts_with("xtask/")
}

fn is_test_or_bench(rel: &str) -> bool {
    rel.contains("/tests/") || rel.ends_with("/tests.rs") || rel.ends_with("tests.rs") || rel.contains("/benches/")
}

/// Canonical generated Rust paths exempt from [`SRC_MAX_LINES`] when carrying a generated header (HV-633).
const GENERATED_RUST_ALLOWLIST: &[&str] = &["crates/mcp/src/ui_catalog.rs"];

fn is_generated_rust(rel: &str, src: &str) -> bool {
    GENERATED_RUST_ALLOWLIST.contains(&rel) && src.lines().take(5).any(|line| line.contains("@generated") || line.contains("Do not edit by hand"))
}

/// Parse a `path\tmax_lines` TSV baseline table, ignoring `#` comments and blank lines.
#[must_use]
pub fn parse_baseline_tsv(tsv: &str) -> BTreeMap<String, usize> {
    let mut map = BTreeMap::new();
    for raw in tsv.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((path, cap_str)) = line.split_once('\t')
            && let Ok(cap) = cap_str.trim().parse::<usize>()
        {
            map.insert(path.trim().to_owned(), cap);
        }
    }
    map
}

pub(super) fn check_file_sizes_cached(root: &Path, cache: &mut WorkspaceRsCache, baseline: &BTreeMap<String, usize>) -> Vec<FileSizeViolation> {
    let mut violations = Vec::new();
    let mut seen_lines: BTreeMap<String, usize> = BTreeMap::new();
    let files = cache.files.clone();
    for rel in files {
        if !is_checked_scope(&rel) {
            continue;
        }
        let Some(cached) = cache.get_mut(root, &rel) else {
            continue;
        };
        if is_generated_rust(&rel, &cached.src) {
            continue;
        }
        let lines = cached.src.lines().count();
        seen_lines.insert(rel.clone(), lines);
        let default_cap = if is_test_or_bench(&rel) { TEST_MAX_LINES } else { SRC_MAX_LINES };
        let (cap, grandfathered) = match baseline.get(&rel).copied() {
            Some(c) if c > default_cap => (c, true),
            _ => (default_cap, false),
        };
        if lines > cap {
            violations.push(FileSizeViolation { path: rel, lines, cap, grandfathered, kind: FileSizeViolationKind::ExceedsCap });
        }
    }
    for (rel, &cap) in baseline {
        let default_cap = if is_test_or_bench(rel) { TEST_MAX_LINES } else { SRC_MAX_LINES };
        match seen_lines.get(rel).copied() {
            None => violations.push(FileSizeViolation {
                path: rel.clone(),
                lines: 0,
                cap,
                grandfathered: true,
                kind: FileSizeViolationKind::StaleMissing,
            }),
            Some(lines) if lines <= default_cap => violations.push(FileSizeViolation {
                path: rel.clone(),
                lines,
                cap,
                grandfathered: true,
                kind: FileSizeViolationKind::StaleUnderDefaultCap,
            }),
            Some(_) => {}
        }
    }
    violations.sort_by(|a, b| a.path.cmp(&b.path));
    violations
}

#[cfg(test)]
pub(super) fn check_file_sizes_with_baseline(root: &Path, baseline_tsv: &str) -> Vec<FileSizeViolation> {
    let mut cache = WorkspaceRsCache::collect(root);
    let baseline = parse_baseline_tsv(baseline_tsv);
    check_file_sizes_cached(root, &mut cache, &baseline)
}

#[cfg(test)]
mod tests {
    use super::{FileSizeViolationKind, SRC_MAX_LINES, TEST_MAX_LINES, check_file_sizes_with_baseline};
    use crate::scan_util::test_support::TestDir;

    #[test]
    fn stale_baseline_entries_are_flagged_for_missing_and_shrunk_files() {
        let dir = TestDir::new("file-size-stale-baseline");
        let lines = |n: usize| "let _ = 1;\n".repeat(n);
        dir.write("crates/demo/src/still_big.rs", &lines(SRC_MAX_LINES + 50));
        dir.write("crates/demo/src/shrunk_src.rs", &lines(SRC_MAX_LINES));
        dir.write("crates/demo/tests/demo_suite/shrunk_test.rs", &lines(TEST_MAX_LINES - 10));

        let baseline = "\
crates/demo/src/still_big.rs\t1300
crates/demo/src/shrunk_src.rs\t1300
crates/demo/tests/demo_suite/shrunk_test.rs\t1600
crates/demo/src/deleted.rs\t1400
";
        let viols = check_file_sizes_with_baseline(dir.path(), baseline);
        let summary: Vec<(&str, FileSizeViolationKind)> = viols.iter().map(|v| (v.path.as_str(), v.kind)).collect();
        assert_eq!(
            summary,
            [
                ("crates/demo/src/deleted.rs", FileSizeViolationKind::StaleMissing),
                ("crates/demo/src/shrunk_src.rs", FileSizeViolationKind::StaleUnderDefaultCap),
                ("crates/demo/tests/demo_suite/shrunk_test.rs", FileSizeViolationKind::StaleUnderDefaultCap),
            ]
        );
    }
}
