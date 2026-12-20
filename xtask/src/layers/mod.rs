//! Dependency layering, source hygiene, lint policy, and integration-test-binary rules
//! (`docs/architecture.md` › Layers).

mod deps;
mod file_size;
mod hygiene;
mod lint_policy;
mod test_hygiene;

use std::collections::HashMap;
use std::path::Path;

use crate::rust_lex::{CfgTestSubmoduleCache, blank_comments_and_literals, strip_cfg_test_items, strip_non_prod_rust_both};
use crate::scan_util::{has_ext_ci, read_dir_paths_sorted, rel_slash};

#[cfg(test)]
pub use deps::{ALLOWED_RAW_PROCESS_BASELINE, ALLOWED_UI_IO_BASELINE, Class, Dep, DepKind, Violation, scan_patch_sections};
pub use deps::{Crate, TABLE, check, check_manifest_patches, classify, describe, from_metadata};
pub use file_size::FileSizeViolation;
#[cfg(test)]
pub use file_size::{SRC_MAX_LINES, TEST_MAX_LINES};
#[cfg(test)]
pub use hygiene::check_source_hygiene;
pub(crate) use hygiene::{collapse_colon_whitespace, collect_use_statements, expand_use_tree_items};
#[cfg(test)]
pub use lint_policy::{check_integration_test_binaries, check_lint_policy};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HygieneViolation {
    pub path: String,
    pub line: usize,
    pub rule: &'static str,
    pub pattern: &'static str,
}

impl std::fmt::Display for HygieneViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let verb = if self.rule == "stale-baseline" {
            "stale"
        } else if self.rule == "lint-policy" && !self.pattern.starts_with("allow(") {
            "missing required"
        } else {
            "forbidden"
        };
        write!(f, "{}:{}: [{}] {verb} `{}`", self.path, self.line, self.rule, self.pattern)
    }
}

pub(super) fn push_hyg(out: &mut Vec<HygieneViolation>, path: impl Into<String>, line: usize, rule: &'static str, pattern: &'static str) {
    out.push(HygieneViolation { path: path.into(), line, rule, pattern });
}

pub(super) fn sort_dedup_hygiene(violations: &mut Vec<HygieneViolation>) {
    violations.sort_by(|a, b| {
        a.path.cmp(&b.path).then_with(|| a.line.cmp(&b.line)).then_with(|| a.rule.cmp(b.rule)).then_with(|| a.pattern.cmp(b.pattern))
    });
    violations.dedup();
}

pub(super) struct CachedRsFile {
    pub(super) src: String,
    blanked: Option<String>,
    prod: Option<String>,
    prod_with_literals: Option<String>,
}

impl CachedRsFile {
    pub(super) fn blanked(&mut self) -> &str {
        self.blanked.get_or_insert_with(|| blank_comments_and_literals(&self.src))
    }

    pub(super) fn prod(&mut self) -> &str {
        if self.prod.is_none() {
            let blanked = self.blanked().to_owned();
            self.prod = Some(strip_cfg_test_items(&blanked));
        }
        self.prod.as_deref().unwrap_or("")
    }

    pub(super) fn prod_with_literals(&mut self) -> &str {
        if self.prod_with_literals.is_none() {
            let stripped = strip_non_prod_rust_both(&self.src);
            if self.prod.is_none() {
                self.prod = Some(stripped.prod_code);
            }
            self.prod_with_literals = Some(stripped.no_comments_code);
        }
        self.prod_with_literals.as_deref().unwrap_or("")
    }
}

pub(super) struct WorkspaceRsCache {
    pub(super) files: Vec<String>,
    pub(super) walk_violations: Vec<HygieneViolation>,
    loaded: HashMap<String, Result<CachedRsFile, ()>>,
}

impl WorkspaceRsCache {
    pub(super) fn collect(root: &Path) -> Self {
        let mut files = Vec::new();
        let mut walk_violations = Vec::new();
        walk_rs_fail_closed(root, root, &mut files, &mut walk_violations);
        files.sort();
        Self { files, walk_violations, loaded: HashMap::new() }
    }

    pub(super) fn get_mut(&mut self, root: &Path, rel: &str) -> Option<&mut CachedRsFile> {
        if !self.loaded.contains_key(rel) {
            let entry = std::fs::read_to_string(root.join(rel))
                .map(|src| CachedRsFile { src, blanked: None, prod: None, prod_with_literals: None })
                .map_err(|_| ());
            self.loaded.insert(rel.to_owned(), entry);
        }
        self.loaded.get_mut(rel).and_then(|res| res.as_mut().ok())
    }
}

fn walk_rs_fail_closed(root: &Path, dir: &Path, out: &mut Vec<String>, violations: &mut Vec<HygieneViolation>) {
    let Ok(entries) = read_dir_paths_sorted(dir) else {
        return push_hyg(violations, rel_slash(root, dir).unwrap_or_else(|_| dir.display().to_string()), 1, "io-error", "unreadable directory");
    };
    for path in entries {
        if crate::scan_util::skip_workspace_dir(root, &path) {
            continue;
        }
        let rel = rel_slash(root, &path).unwrap_or_else(|_| path.display().to_string());
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            push_hyg(violations, rel, 1, "io-error", "unreadable path");
            continue;
        };
        if meta.file_type().is_symlink() {
            if has_ext_ci(&path, &["rs"])
                || matches!(rel.as_str(), "crates" | "apps" | "tools" | "xtask")
                || rel.starts_with("crates/")
                || rel.starts_with("apps/")
                || rel.starts_with("tools/")
                || rel.starts_with("xtask/")
            {
                push_hyg(violations, rel, 1, "io-error", "symlinked source path");
            }
        } else if meta.is_dir() {
            walk_rs_fail_closed(root, &path, out, violations);
        } else if meta.is_file() && has_ext_ci(&path, &["rs"]) {
            out.push(rel);
        }
    }
}

/// Run source hygiene, lint policy, integration-test-binary, and file-size ratchet checks sharing
/// a single workspace walk and per-file source/lex cache (`CB-575`).
#[must_use]
pub fn check_all_hygiene_and_sizes(root: &Path) -> (Vec<HygieneViolation>, Vec<FileSizeViolation>) {
    let mut cache = WorkspaceRsCache::collect(root);
    let mut cfg_test_cache = CfgTestSubmoduleCache::default();
    let mut violations = cache.walk_violations.clone();
    hygiene::check_source_hygiene_cached(root, &mut cache, &mut cfg_test_cache, &mut violations);
    lint_policy::check_lint_policy_cached(root, &mut cache, &mut cfg_test_cache, &mut violations);
    lint_policy::check_integration_test_binaries_cached(root, &mut cache, &mut violations);
    test_hygiene::check_test_hygiene_cached(root, &mut cache, &mut cfg_test_cache, &mut violations);
    sort_dedup_hygiene(&mut violations);
    let baseline = file_size::parse_baseline_tsv(file_size::BASELINE_TSV);
    let sizes = file_size::check_file_sizes_cached(root, &mut cache, &baseline);
    (violations, sizes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan_util::test_support::TestDir;

    fn c(name: &str, deps: &[(&str, DepKind, bool)]) -> Crate {
        Crate { name: name.into(), deps: deps.iter().map(|(n, k, w)| Dep { name: (*n).into(), kind: *k, workspace: *w }).collect() }
    }

    #[test]
    fn source_walk_skips_only_root_output_dirs_and_cargo_target_dirs() {
        // CB-1133: only the workspace-root `target`/`dist`/`corpus` and `CACHEDIR.TAG` target dirs are skipped.
        let walk = TestDir::new("layers-dist-walk");
        let raw = "pub fn f() { let _ = std::process::Command::new(\"sh\"); }\n";
        for rel in ["crates/x/src/dist/bad.rs", "crates/x/src/corpus/bad.rs", "dist/gen.rs", "target/debug/gen.rs", "fuzz/target/debug/gen.rs"] {
            walk.write(rel, raw);
        }
        walk.write("fuzz/target/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
        let walk_paths: Vec<String> = check_source_hygiene(walk.path()).into_iter().map(|h| h.path).collect();
        assert_eq!(walk_paths, ["crates/x/src/corpus/bad.rs", "crates/x/src/dist/bad.rs"]);
    }

    #[test]
    fn layering_metadata_patch_hygiene_lint_and_test_binary_rules() {
        assert_eq!((TABLE.len(), classify("curvebook-platform")), (44, Some(Class::Layer(0))));
        assert!(ALLOWED_RAW_PROCESS_BASELINE.is_empty() && ALLOWED_UI_IO_BASELINE.is_empty());
        let clean = [
            c("curvebook-math", &[]),
            c("curvebook-doc", &[("curvebook-math", DepKind::Normal, true)]),
            c("curvebook-chart", &[("curvebook-stats", DepKind::Normal, true)]),
            c("curvebook-engine", &[("curvebook-chart", DepKind::Normal, true), ("curvebook-testkit", DepKind::Dev, true)]),
            c("curvebook-ui-egui", &[("curvebook-engine", DepKind::Normal, true), ("egui", DepKind::Normal, false)]),
        ];
        assert!(check(&clean).is_empty());
        assert!(matches!(
            check(&[c("curvebook-doc", &[("curvebook-engine", DepKind::Normal, true)])])[..],
            [Violation::Upward { from: 1, to: 5, .. }]
        ));
        assert!(matches!(
            check(&[c("curvebook-stats", &[("curvebook-testkit", DepKind::Normal, true)])])[..],
            [Violation::TestkitAsNormalDep { .. }]
        ));
        assert!(matches!(check(&[c("curvebook-ui-egui", &[("craft-ui", DepKind::Normal, false)])])[..], [Violation::SuiteCrate { .. }]));
        assert!(matches!(check(&[c("curvebook-engine", &[("winit", DepKind::Build, true)])])[..], [Violation::UiBelowL6 { layer: 5, .. }]));

        let meta: serde_json::Value = serde_json::from_str(r#"{"packages":[{"name":"curvebook-stats","id":"s","dependencies":[]},{"name":"helper","id":"h","dependencies":[]},{"name":"winit","id":"w","dependencies":[]}],"workspace_members":["s"],"resolve":{"nodes":[{"id":"s","deps":[{"pkg":"h","dep_kinds":[{"kind":null}]}]},{"id":"h","deps":[{"pkg":"w","dep_kinds":[{"kind":null}]}]},{"id":"w","deps":[]}]}}"#).unwrap();
        assert!(matches!(check(&from_metadata(&meta).unwrap())[..], [Violation::UiBelowL6 { layer: 2, .. }]));
        assert_eq!(
            scan_patch_sections("[patch.crates-io]\ncraft-core = { path = \"x\" }\n[replace]\n\"craft_ui:0.1\" = { path = \"y\" }\n").len(),
            2
        );

        let dir = TestDir::new("layers-hyg");
        dir.write("Cargo.toml", "[workspace.lints.clippy]\nunwrap_used = \"deny\"\n");
        dir.write("crates/engine/src/bad.rs", "pub fn f() { let _ = std::process::Command::new(\"sh\"); }\n");
        dir.write("crates/engine/src/ok.rs", "#[cfg(test)] mod t { fn x() { let _ = std::process::Command::new(\"sh\"); } }\n");
        dir.write("crates/ui-egui/src/bad_io.rs", "pub fn w() { let _ = std::fs::write(\"a\", b\"b\"); }\n");
        // CB-511: `std::fs::File::options` / `File::options` must also be flagged in ui-raw-io.
        dir.write("crates/ui-egui/src/bad_opts.rs", "pub fn o() { let _ = std::fs::File::options().write(true).open(\"a\"); }\n");
        dir.write("crates/format/src/lib.rs", "#![allow(clippy::string_slice)]\npub fn f() {}\n");
        dir.write("crates/engine/tests/suite/main.rs", "fn main() {}\n");
        dir.write("crates/engine/tests/suite/behavior_domain.rs", "#[test] fn ok() {}\n");
        dir.write("crates/engine/tests/suite/r99_new.rs", "#[test] fn bad_sub() {}\n");
        dir.write("crates/engine/tests/suite/audit_new.rs", "#[test] fn bad_audit() {}\n");
        dir.write("crates/engine/tests/suite/gap_new.rs", "#[test] fn bad_gap() {}\n");
        dir.write("crates/engine/tests/suite/gap.rs", "#[test] fn bad_gap_bare() {}\n");
        dir.write("crates/engine/tests/r22_extra.rs", "#[test] fn t() {}\n");
        dir.write("crates/chart/src/multivariate_layout/diagnostics/mod.rs", "mod gap_statistic;\n");
        dir.write("crates/chart/src/multivariate_layout/diagnostics/gap_statistic.rs", "pub fn gap_stat() {}\n");
        dir.write("crates/doc/src/analysis.rs", "#[cfg(test)] mod r18_5_linear_spec_tests { #[test] fn ok() {} }\n");
        dir.write("crates/engine/src/audit_new_src.rs", "pub fn x() {}\n");
        dir.write("crates/engine/src/lib.rs", "pub mod wave_helper { #[test] fn t() {} }\n");
        let hyg = check_source_hygiene(dir.path());
        assert!(
            hyg.iter().any(|h| h.path == "crates/engine/src/bad.rs")
                && !hyg.iter().any(|h| h.path == "crates/engine/src/ok.rs")
                && hyg.iter().any(|h| h.path == "crates/ui-egui/src/bad_io.rs")
                && hyg.iter().any(|h| h.path == "crates/ui-egui/src/bad_opts.rs" && h.pattern == "std::fs::File::options")
        );
        let lint = check_lint_policy(dir.path());
        assert!(lint.iter().any(|h| h.path == "Cargo.toml") && lint.iter().any(|h| h.path == "crates/format/src/lib.rs"));
        let bin_viol = check_integration_test_binaries(dir.path());
        assert_eq!(bin_viol.len(), 9, "{bin_viol:?}");
        assert!(bin_viol.iter().any(|v| v.rule == "test-binary-sprawl" && v.path == "crates/engine/tests/r22_extra.rs"));
        assert!(bin_viol.iter().any(|v| v.rule == "banned-test-filename" && v.path == "crates/engine/tests/suite/r99_new.rs"));
        assert!(bin_viol.iter().any(|v| v.rule == "banned-test-filename" && v.path == "crates/engine/tests/suite/audit_new.rs"));
        assert!(bin_viol.iter().any(|v| v.rule == "banned-test-filename" && v.path == "crates/engine/tests/suite/gap_new.rs"));
        assert!(bin_viol.iter().any(|v| v.rule == "banned-test-filename" && v.path == "crates/engine/tests/suite/gap.rs"));
        assert!(bin_viol.iter().any(|v| v.rule == "banned-src-module" && v.path == "crates/doc/src/analysis.rs"));
        assert!(bin_viol.iter().any(|v| v.rule == "banned-src-module" && v.path == "crates/engine/src/audit_new_src.rs"));
        assert!(bin_viol.iter().any(|v| v.rule == "banned-src-module" && v.path == "crates/engine/src/lib.rs"));
        assert!(
            !bin_viol
                .iter()
                .any(|v| v.path.ends_with("behavior_domain.rs") || v.path.ends_with("gap_statistic.rs") || v.path.ends_with("diagnostics/mod.rs"))
        );

        // CB-540: multi-byte UTF-8 identifiers in `use` statements must not be corrupted.
        let uses = collect_use_statements("use crate::α::β;\n");
        assert_eq!(uses, vec![(1, String::from("crate::α::β"))]);

        // Verify linear-time whitespace preservation and accurate line mapping across large blanked spans.
        let padded = format!("let x = 1;\n{}\nstd\n  ::  net::TcpStream\n{}", " ".repeat(64_000), " \n".repeat(4_000));
        let (collapsed, line_map) = collapse_colon_whitespace(&padded);
        let hit = collapsed.find("std::net::TcpStream").expect("collapsed path");
        assert_eq!(line_map.get(hit).copied(), Some(3));
        assert_eq!(collapsed.len(), line_map.len());
    }
    /// `unsafe_code = "forbid"` binds only while the workspace declares it and every member inherits it.
    #[test]
    fn lint_policy_requires_forbid_unsafe_and_workspace_lint_inheritance() {
        let dir = TestDir::new("layers-lints-bad");
        dir.write("Cargo.toml", "[workspace.lints.clippy]\nunwrap_used = \"deny\"\n");
        dir.write("crates/engine/Cargo.toml", "[package]\nname = \"e\"\n\n[lints]\nworkspace = true\n");
        dir.write("crates/format/Cargo.toml", "[package]\nname = \"f\"\n");
        dir.write("xtask/Cargo.toml", "[package]\nname = \"x\"\n\n[lints]\nworkspace = false\n");
        let lint = check_lint_policy(dir.path());
        let cargo_patterns: Vec<_> = lint.iter().map(|h| (h.path.as_str(), h.pattern)).collect();
        assert_eq!(
            cargo_patterns,
            [
                ("Cargo.toml", "string_slice = \"deny\""),
                ("Cargo.toml", "unsafe_code = \"forbid\""),
                ("crates/format/Cargo.toml", "[lints] workspace = true"),
                ("xtask/Cargo.toml", "[lints] workspace = true"),
            ]
        );
        assert!(lint.iter().all(|h| h.to_string().contains("missing required")), "{lint:?}");
        let good = TestDir::new("layers-lints-ok");
        good.write("Cargo.toml", "[workspace.lints.rust]\nunsafe_code = \"forbid\"\n\n[workspace.lints.clippy]\nstring_slice = \"deny\"\n");
        good.write("apps/cli/Cargo.toml", "[package]\nname = \"c\"\n\n[lints]\nworkspace = true\n");
        assert!(check_lint_policy(good.path()).iter().all(|h| !h.path.ends_with("Cargo.toml")));
    }

    #[test]
    fn file_size_ratchet_enforces_ceilings_baseline_and_generated_exemption() {
        let dir = TestDir::new("layers-file-size");
        let lines = |n: usize| "let _ = 1;\n".repeat(n);
        dir.write("crates/engine/src/ok.rs", &lines(SRC_MAX_LINES));
        dir.write("crates/engine/src/too_big.rs", &lines(SRC_MAX_LINES + 1));
        dir.write("crates/engine/src/grandfathered_ok.rs", &lines(1_400));
        dir.write("crates/engine/src/grandfathered_grew.rs", &lines(1_401));
        dir.write("crates/engine/tests/core_suite/big_test_ok.rs", &lines(TEST_MAX_LINES));
        dir.write("crates/engine/tests/core_suite/big_test_bad.rs", &lines(TEST_MAX_LINES + 1));
        dir.write("crates/mcp/src/ui_catalog.rs", &format!("//! Do not edit by hand; re-run xtask.\n{}", lines(SRC_MAX_LINES + 50)));
        // HV-633: unlisted files cannot opt out of file-size caps by adding `@generated` or `Do not edit by hand`.
        dir.write("crates/mcp/src/generated.rs", &format!("//! Do not edit by hand; re-run xtask.\n{}", lines(SRC_MAX_LINES + 50)));
        let baseline = "# comment\ncrates/engine/src/grandfathered_ok.rs\t1400\ncrates/engine/src/grandfathered_grew.rs\t1400\n";
        let viols = file_size::check_file_sizes_with_baseline(dir.path(), baseline);
        let summary: Vec<(&str, usize, usize, bool)> = viols.iter().map(|v| (v.path.as_str(), v.lines, v.cap, v.grandfathered)).collect();
        assert_eq!(
            summary,
            [
                ("crates/engine/src/grandfathered_grew.rs", 1_401, 1_400, true),
                ("crates/engine/src/too_big.rs", SRC_MAX_LINES + 1, SRC_MAX_LINES, false),
                ("crates/engine/tests/core_suite/big_test_bad.rs", TEST_MAX_LINES + 1, TEST_MAX_LINES, false),
                ("crates/mcp/src/generated.rs", SRC_MAX_LINES + 51, SRC_MAX_LINES, false),
            ]
        );
    }

    #[test]
    fn cb1293_shared_cfg_test_submodule_cache_avoids_rereading_parent_modules() {
        let dir = TestDir::new("layers-cb1293");
        dir.write("crates/a/src/lib.rs", "#[cfg(test)]\nmod test_sub;\n");
        dir.write("crates/a/src/test_sub.rs", "pub fn bad_fmt(p: &std::path::Path) -> String { format!(\"{}/x\", p.display()) }\n");

        let mut cache = WorkspaceRsCache::collect(dir.path());
        let mut cfg_test_cache = CfgTestSubmoduleCache::default();
        let mut violations = Vec::new();
        assert!(cache.get_mut(dir.path(), "crates/a/src/lib.rs").is_some());

        hygiene::check_source_hygiene_cached(dir.path(), &mut cache, &mut cfg_test_cache, &mut violations);
        let count_after_hygiene = cfg_test_cache.cached_parent_count();
        assert!(count_after_hygiene >= 1, "expected parent lib.rs to be cached during hygiene pass");

        // Remove lib.rs on disk; subsequent passes sharing cfg_test_cache must not re-read it.
        std::fs::remove_file(dir.join("crates/a/src/lib.rs")).unwrap();
        lint_policy::check_lint_policy_cached(dir.path(), &mut cache, &mut cfg_test_cache, &mut violations);
        test_hygiene::check_test_hygiene_cached(dir.path(), &mut cache, &mut cfg_test_cache, &mut violations);

        assert_eq!(cfg_test_cache.cached_parent_count(), count_after_hygiene);
        assert!(
            violations.iter().any(|v| v.rule == "path-format" && v.path == "crates/a/src/test_sub.rs"),
            "test_hygiene must reuse cached #[cfg(test)] mod status without re-reading lib.rs: {violations:?}"
        );
    }
}
