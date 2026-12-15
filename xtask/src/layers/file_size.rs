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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSizeViolation {
    pub path: String,
    pub lines: usize,
    pub cap: usize,
    pub grandfathered: bool,
}

impl std::fmt::Display for FileSizeViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.grandfathered {
            write!(
                f,
                "{}: [file-size] {} lines exceeds grandfathered cap {} (split into submodules or extract inline #[cfg(test)] to tests.rs)",
                self.path, self.lines, self.cap
            )
        } else {
            write!(
                f,
                "{}: [file-size] {} lines exceeds limit {} (split into focused submodules or extract inline #[cfg(test)] to tests.rs)",
                self.path, self.lines, self.cap
            )
        }
    }
}

fn is_checked_scope(rel: &str) -> bool {
    rel.starts_with("crates/") || rel.starts_with("apps/") || rel.starts_with("tools/") || rel.starts_with("xtask/")
}

fn is_test_or_bench(rel: &str) -> bool {
    rel.contains("/tests/") || rel.ends_with("/tests.rs") || rel.ends_with("tests.rs") || rel.contains("/benches/")
}

fn is_generated_rust(src: &str) -> bool {
    src.lines().take(5).any(|line| line.contains("@generated") || line.contains("Do not edit by hand"))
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
    let files = cache.files.clone();
    for rel in files {
        if !is_checked_scope(&rel) {
            continue;
        }
        let Some(cached) = cache.get_mut(root, &rel) else {
            continue;
        };
        if is_generated_rust(&cached.src) {
            continue;
        }
        let lines = cached.src.lines().count();
        let default_cap = if is_test_or_bench(&rel) { TEST_MAX_LINES } else { SRC_MAX_LINES };
        let (cap, grandfathered) = match baseline.get(&rel).copied() {
            Some(c) if c > default_cap => (c, true),
            _ => (default_cap, false),
        };
        if lines > cap {
            violations.push(FileSizeViolation { path: rel, lines, cap, grandfathered });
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
