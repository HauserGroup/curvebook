//! `cargo xtask citations`: enforce `D1` rule 1 (`AGENTS.md` › Statistical Rigor & Verified
//! Oracles) across `crates/math`, `crates/stats*`, `crates/fit*`, `crates/monte-carlo`, and `crates/transform*` (`R0.30`, `CB-1504`).

mod doc_parse;
mod oracles;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::rust_lex::{CfgTestSubmoduleCache, blank_comments_and_literals_both};
use crate::scan_util::{format_error_list, is_real_dir, is_regular_file, read_dir_paths_sorted, rel_slash};

#[cfg(test)]
pub use doc_parse::cites_published_reference;
pub use doc_parse::scan_module_source;

pub const NUMERICAL_SRC_DIRS: &[&str] = &[
    "crates/math/src",
    "crates/stats-core/src",
    "crates/stats-anova/src",
    "crates/stats-categorical/src",
    "crates/stats-power/src",
    "crates/stats-regression/src",
    "crates/stats-multivariate/src",
    "crates/stats-survival/src",
    "crates/stats/src",
    "crates/fit-models/src",
    "crates/fit/src",
    "crates/monte-carlo/src",
    "crates/transform-core/src",
    "crates/transform-curve/src",
    "crates/transform-formula/src",
    "crates/transform/src",
];
pub(super) const ORACLE_CRATE_DIRS: &[&str] = &[
    "crates/math",
    "crates/stats-core",
    "crates/stats-anova",
    "crates/stats-categorical",
    "crates/stats-power",
    "crates/stats-regression",
    "crates/stats-multivariate",
    "crates/stats-survival",
    "crates/stats",
    "crates/fit-models",
    "crates/fit",
    "crates/monte-carlo",
    "crates/transform-core",
    "crates/transform-curve",
    "crates/transform-formula",
    "crates/transform",
    "crates/palette",
    "crates/chart-core",
    "crates/chart",
    "crates/engine",
];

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
    allow("crates/stats-core/src/lib.rs", "Crate-root module declarations and public re-exports only"),
    allow("crates/stats-core/src/error.rs", "Structured StatsError enum and Display/Error trait implementations only"),
    allow("crates/stats-core/src/primitives/mod.rs", "Primitives submodule declarations and re-exports only"),
    allow(
        "crates/stats-core/src/multiplicity/types.rs",
        "MultiplicityProcedure enum, comparison input/detail structs, and record conversion helpers without numerical routines",
    ),
    allow("crates/stats-core/src/series_extract.rs", "DataSheet series extraction plumbing for descriptive and frequency analyses"),
    allow("crates/stats-anova/src/lib.rs", "Crate-root module declarations, public re-exports, and AnalysisKind dispatch to cited submodules"),
    allow("crates/stats-categorical/src/lib.rs", "Crate-root module declarations, public re-exports, and AnalysisKind dispatch to cited submodules"),
    allow("crates/stats-power/src/lib.rs", "Crate-root module declarations, public re-exports, and AnalysisKind dispatch to cited submodules"),
    allow("crates/stats-regression/src/lib.rs", "Crate-root module declarations, public re-exports, and AnalysisKind dispatch to cited submodules"),
    allow("crates/stats-multivariate/src/lib.rs", "Crate-root module declarations, public re-exports, and AnalysisKind dispatch to cited submodules"),
    allow("crates/stats-survival/src/lib.rs", "Crate-root module declarations, public re-exports, and AnalysisKind dispatch to cited submodules"),
    allow("crates/stats/src/lib.rs", "Crate-root module declarations, re-exports, and AnalysisKind dispatch to cited submodules"),
    allow("crates/fit-models/src/lib.rs", "Crate-root module declarations and public re-exports only"),
    allow("crates/fit-models/src/error.rs", "Structured FitError, FitStatus, and ParameterStatus types without numerical routines"),
    allow("crates/fit-models/src/types.rs", "Regression input/output data structures, HookSource lookup, and sheet-to-series plumbing"),
    allow("crates/fit-models/src/tex_format.rs", "Canonical TeX-subset string formatting for equations and numeric coefficients"),
    allow("crates/fit/src/lib.rs", "Crate-root module declarations and public re-exports only"),
    allow("crates/transform-core/src/lib.rs", "Crate-root module declarations and public re-exports only"),
    allow("crates/transform-core/src/error.rs", "Structured TransformError enum and Display/Error trait implementations only"),
    allow(
        "crates/transform-core/src/sheet_helpers.rs",
        "Shared DataSheet plumbing, TransformContext hook lookup, coordinate remapping, and summary builders",
    ),
    allow("crates/transform-curve/src/lib.rs", "Crate-root module declarations and public re-exports only"),
    allow("crates/transform/src/lib.rs", "Crate-root module declarations and public re-exports only"),
    allow("crates/transform/src/archetype_convert/mod.rs", "Structural table-archetype conversion and cell/exclusion coordinate remapping"),
    allow("crates/transform/src/import.rs", "Four-stage delimited/linked cell import, range placement, and sheet-link cycle detection"),
    allow("crates/transform/src/plate.rs", "96/384-well microplate grid indexing and .cbtemplate JSON codec"),
    allow("crates/transform/src/tidy.rs", "Tidy long-format table pivoting into wide CurveBook archetypes"),
    allow("crates/transform-formula/src/lib.rs", "Formula-engine submodule declarations and re-exports only"),
    allow("crates/transform-formula/src/parser/mod.rs", "Formula parser module declarations, limits, and re-exports"),
    allow("crates/transform-formula/src/parser/parse.rs", "Pratt recursive-descent formula expression parser"),
    allow("crates/transform-formula/src/parser/rewrite.rs", "Formula AST identifier and level-literal rewriting"),
    allow("crates/transform-formula/src/dag.rs", "Formula column-dependency extraction and topological DAG scheduling"),
    allow("crates/transform-formula/src/context.rs", "Formula evaluation budget, value representation, and table context adapters"),
    allow("crates/transform-formula/src/eval.rs", "Spreadsheet expression/window interpreter delegating math to cited curvebook_math"),
    allow("crates/transform/src/ops/mod.rs", "TransformAnalysisSpec and AnalysisSpec dispatcher"),
    allow("crates/transform/src/ops/transpose.rs", "Table transposition plumbing"),
    allow("crates/transform/src/ops/prune.rs", "Row decimation, sliding-window aggregation, and min/max envelope downsampling"),
    allow("crates/transform/src/ops/select.rs", "Row/column selection, predicate filtering, and Extract & Rearrange plumbing"),
    allow("crates/transform/src/ops/normalize_baseline.rs", "Linear endpoint normalization and row/column baseline subtraction or ratio plumbing"),
];

pub const ORACLE_COVERAGE_ALLOWLIST: &[AllowlistedModule] = &[
    allow("crates/math/src/format.rs", "Decimal/significant-figure string formatting primitives verified by exact unit tests"),
    allow("crates/stats-core/src/assumptions.rs", "ResultSheet checklist plumbing for uncheckable study-design assumptions and small-sample notes"),
    allow("crates/stats-core/src/multiplicity_tab.rs", "ResultTab formatting plumbing for pairwise multiplicity tables"),
    allow(
        "crates/stats-core/src/residuals.rs",
        "Residual definition/checklist helpers verified by closed-form identity tests and delegating normality testing to oracle-verified shapiro_wilk",
    ),
    allow(
        "crates/stats-anova/src/posthoc/families.rs",
        "Non-numerical one-way multiplicity method resolution and post-hoc ResultTab formatting delegating math to oracle-verified primitives",
    ),
    allow(
        "crates/stats-anova/src/posthoc/factorial_families.rs",
        "Non-numerical factorial comparison-family support predicate and post-hoc ResultTab dispatch delegating math to oracle-verified primitives",
    ),
    allow(
        "crates/stats-anova/src/sheet/factorial/cells.rs",
        "Mixed-radix factorial design cell numbering and factor-level metadata lookup for dialog/analysis index parity",
    ),
    allow(
        "crates/stats-anova/src/sheet/factorial/mod.rs",
        "ResultSheet wrapper delegating factorial/REML computation to oracle-verified stats-anova submodules",
    ),
    allow("crates/stats-anova/src/sheet/nested.rs", "ResultSheet wrapper delegating nested ANOVA computation to oracle-verified stats-anova::nested"),
    allow(
        "crates/stats-anova/src/sheet/one_way/mod.rs",
        "ResultSheet wrapper delegating one-way ANOVA computation to oracle-verified stats-anova submodules",
    ),
    allow(
        "crates/stats-categorical/src/categorical/sheet.rs",
        "ResultSheet wrapper delegating numerical computation to oracle-verified categorical submodules via run_analysis",
    ),
    allow(
        "crates/stats-regression/src/simple_logistic/sheet.rs",
        "ResultSheet wrapper and sigmoid/ROC overlay builder delegating simple logistic computation to oracle-verified simple_logistic submodules",
    ),
    allow(
        "crates/stats-multivariate/src/multivariate/sheet/mod.rs",
        "ResultSheet wrapper delegating numerical computation to oracle-verified multivariate submodules via run_analysis",
    ),
    allow(
        "crates/stats-survival/src/survival/sheet/mod.rs",
        "ResultSheet wrapper delegating numerical computation to oracle-verified survival::{km,cox} submodules via run_analysis",
    ),
    allow(
        "crates/stats/src/column/sheet.rs",
        "DataSheet extraction and ResultSheet wrapper delegating descriptive, normality, and outlier computation to oracle-verified column submodules",
    ),
    allow(
        "crates/stats/src/two_group/sheet/bland_altman.rs",
        "ResultSheet wrapper delegating numerical computation to oracle-verified two_group::{bland_altman,parametric,nonparametric} submodules via run_analysis",
    ),
    allow(
        "crates/stats/src/two_group/sheet/mod.rs",
        "ResultSheet wrapper delegating numerical computation to oracle-verified two_group submodules via run_analysis",
    ),
    allow(
        "crates/fit-models/src/library/curves/mod.rs",
        "Model-library lookup table exercised through library::resolve_model by oracle-verified fit suites",
    ),
    allow(
        "crates/fit-models/src/library/nist.rs",
        "NIST StRD model-library lookup table exercised through library::resolve_model by crates/fit/tests/nist_strd.rs",
    ),
    allow(
        "crates/fit-models/src/dsl/compile.rs",
        "Non-numerical DSL compiler frontend and span/suggestion diagnostics; expression evaluation is exercised by dsl::eval and curve-fit oracles",
    ),
    allow(
        "crates/fit/src/diagnostics_hougaard.rs",
        "Private submodule of fit::diagnostics; Hougaard skewness is verified end-to-end against 60-digit mpmath/SciPy oracles in d1_hougaard_skewness.rs",
    ),
    allow(
        "crates/fit/src/result/scale_checks.rs",
        "Predictor scale-mismatch heuristic predicates and log10(X)/concentration equation counterpart lookup",
    ),
];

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

pub(super) fn push_cit(out: &mut Vec<CitationViolation>, path: impl Into<String>, line: usize, detail: impl Into<String>) {
    out.push(CitationViolation { path: path.into(), line, detail: detail.into() });
}

pub(super) struct CachedCitFile {
    pub(super) raw: String,
    blanked: Option<String>,
    no_comments: Option<String>,
    include_strs: Option<Vec<String>>,
}

impl CachedCitFile {
    pub(super) fn ensure_blanked_and_includes(&mut self) {
        if self.blanked.is_none() || self.no_comments.is_none() || self.include_strs.is_none() {
            let (blanked, no_comments) = blank_comments_and_literals_both(&self.raw, true);
            let incs = oracles::extract_include_str_paths_from_blanked(&blanked, &no_comments);
            self.blanked = Some(blanked);
            self.no_comments = Some(no_comments);
            self.include_strs = Some(incs);
        }
    }

    pub(super) fn blanked_ref(&self) -> &str {
        self.blanked.as_deref().unwrap_or("")
    }

    pub(super) fn no_comments_ref(&self) -> &str {
        self.no_comments.as_deref().unwrap_or("")
    }

    pub(super) fn include_strs_ref(&self) -> &[String] {
        self.include_strs.as_deref().unwrap_or(&[])
    }
}

#[derive(Default)]
pub(super) struct CitationWorkspaceCache {
    files: HashMap<String, CachedCitFile>,
    dir_rs_files: HashMap<String, Vec<String>>,
    pub(super) cfg_test_cache: CfgTestSubmoduleCache,
}

impl CitationWorkspaceCache {
    pub(super) fn rs_files_in_dir(&mut self, root: &Path, dir_rel: &str, violations: &mut Vec<CitationViolation>) -> Result<Vec<String>, String> {
        if let Some(cached) = self.dir_rs_files.get(dir_rel) {
            return Ok(cached.clone());
        }
        let dir = root.join(dir_rel);
        let mut rs_files = Vec::new();
        if is_real_dir(&dir) {
            collect_rs_files_fail_closed(root, &dir, violations, &mut rs_files)?;
            rs_files.sort();
        }
        self.dir_rs_files.insert(dir_rel.to_owned(), rs_files.clone());
        Ok(rs_files)
    }

    pub(super) fn get_file_mut(&mut self, root: &Path, rel: &str) -> Result<&mut CachedCitFile, String> {
        if !self.files.contains_key(rel) {
            let raw = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
            self.files.insert(rel.to_owned(), CachedCitFile { raw, blanked: None, no_comments: None, include_strs: None });
        }
        self.files.get_mut(rel).ok_or_else(|| format!("{rel}: missing from cache"))
    }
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
    let mut cache = CitationWorkspaceCache::default();
    let mut d1_modules = Vec::new();
    for &src_rel in src_dirs {
        let dir = root.join(src_rel);
        if !is_real_dir(&dir) {
            push_cit(&mut violations, src_rel, 1, "numerical crate source directory does not exist");
            continue;
        }
        let rs_files = cache.rs_files_in_dir(root, src_rel, &mut violations)?;
        if rs_files.is_empty() {
            push_cit(&mut violations, src_rel, 1, "numerical crate source directory contains zero `.rs` files");
            continue;
        }
        for rel in rs_files {
            if cache.cfg_test_cache.is_cfg_test_only_submodule(root, &rel) {
                continue;
            }
            stats.total_modules += 1;
            if allow_map.contains_key(rel.as_str()) {
                stats.allowlisted_modules += 1;
                continue;
            }
            let report = {
                let file = cache.get_file_mut(root, &rel)?;
                scan_module_source(&rel, &file.raw)
            };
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
    let oracle_kinds = oracles::check_oracle_case_files(root, &mut cache, &mut violations)?;
    let test_evidence = oracles::check_d1_test_oracles(root, src_dirs, &oracle_kinds, &mut cache, &mut violations)?;
    oracles::check_d1_oracle_coverage(&d1_modules, &coverage_allow_map, &test_evidence, &mut violations);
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
            ("crates/stats-core/src/lib.rs", "//! Holm (1979).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/stats-anova/src/lib.rs", "//! Zar (2010).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/stats-categorical/src/lib.rs", "//! Zar (2010).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/stats-power/src/lib.rs", "//! Zar (2010).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/stats-regression/src/lib.rs", "//! Zar (2010).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/stats-multivariate/src/lib.rs", "//! Zar (2010).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/stats-survival/src/lib.rs", "//! Zar (2010).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/stats/src/lib.rs", "//! Zar (2010).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/fit-models/src/lib.rs", "//! Marquardt (1963).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            ("crates/fit/src/lib.rs", "//! Marquardt (1963).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n"),
            (
                "crates/monte-carlo/src/lib.rs",
                "//! Efron & Tibshirani (1993).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n",
            ),
            (
                "crates/transform-core/src/lib.rs",
                "//! Savitzky & Golay (1964).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n",
            ),
            (
                "crates/transform-curve/src/lib.rs",
                "//! Savitzky & Golay (1964).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n",
            ),
            (
                "crates/transform-formula/src/lib.rs",
                "//! Savitzky & Golay (1964).\npub fn f() {}\n#[cfg(test)] mod t { // oracle: analytical identity\n}\n",
            ),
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
                "  // CB-508: multi-line assertion with inline oracle comment right above literal.\n",
                "  assert_eq!(\n",
                "    compute(\n",
                "      α,\n",
                "      β,\n",
                "    ),\n",
                "    // oracle: analytical identity\n",
                "    1.7272,\n",
                "  );\n",
                "  // CB-509: URL `//` inside string literal must not hide trailing `// oracle:` comment.\n",
                "  assert_approx_eq(got, 1.7272, 1e-6, \"https://dlmf.nist.gov\"); // oracle: DLMF\n",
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
                "static C: std::sync::LazyLock<&str> = std::sync::LazyLock::new(|| include_str!(\"../oracles/exact.json\"));\n",
                "fn load_exact() -> &'static str { &C }\n",
                "fn shared_fixture() { let _ = helper_covered_fn(); }\n",
                "#[test] fn uses_tool() { let _ = (A, covered_fn()); }\n",
                "#[test] fn uses_via_helpers() { let _ = load_exact(); shared_fixture(); }\n",
            ),
        );
        ws.write("crates/stats/src/covered.rs", "//! Zar (2010).\npub fn covered_fn() {}\n");
        ws.write("crates/stats/src/helper_covered.rs", "//! Zar (2010).\npub fn helper_covered_fn() {}\n");
        ws.write("crates/stats/src/allowed_gap.rs", "//! Zar (2010).\npub fn allowed_fn() {}\n");
        ws.write("crates/monte-carlo/src/lib.rs", "//! Efron & Tibshirani (1993).\n#[cfg(test)] mod tests;\npub fn mc_driver() {}\n");
        ws.write("crates/monte-carlo/src/tests.rs", "#[test] fn mc_oracle() { // oracle: analytical identity\n  let _ = mc_driver();\n}\n");
        let cov_allow = [AllowlistedModule { path: "crates/stats/src/allowed_gap.rs", reason: "backed by relation tests" }];
        let ok = check_workspace_with_allowlists(ws.path(), NUMERICAL_SRC_DIRS, &[], &cov_allow).unwrap().1;
        assert!(ok.is_empty(), "expected valid oracle case files & covered/allowlisted D1 modules to pass, got: {ok:?}");

        ws.write(
            "crates/stats/tests/oracles/legacy.json",
            r#"{"generator":null,"notes":"Legacy unscripted R 4.5.2 provenance","cases":[{"id":"c1","kind":"tool","source":"R 4.5.2 stats::qt","expected":2.0,"comparator":{"kind":"rel","tol":1e-6}}]}"#,
        );
        ws.write(
            "crates/stats/tests/oracles/reg_only.json",
            r#"{"cases":[{"id":"c1","kind":"regression","source":"pinned","expected":1.0,"comparator":{"kind":"exact"}}]}"#,
        );
        ws.write("crates/stats/src/reg_only_mod.rs", "//! Zar (2010).\npub fn reg_only_fn() {}\n");
        ws.write("crates/stats/src/zero_ev_mod.rs", "//! Zar (2010).\npub fn zero_ev_fn() {}\n");
        ws.write("crates/stats/src/unbacked_in_oracle_file.rs", "//! Zar (2010).\npub fn unbacked_in_oracle_fn() {}\n");
        ws.write(
            "crates/stats/tests/core_suite/loader.rs",
            concat!(
                "const A: &str = include_str!(\"../oracles/ok.json\");\n",
                "static C: std::sync::LazyLock<&str> = std::sync::LazyLock::new(|| include_str!(\"../oracles/exact.json\"));\n",
                "fn load_exact() -> &'static str { &C }\n",
                "fn shared_fixture() { let _ = helper_covered_fn(); }\n",
                "#[test] fn uses_tool() { let _ = (A, covered_fn()); }\n",
                "#[test] fn uses_via_helpers() { let _ = load_exact(); shared_fixture(); }\n",
                "#[test] fn non_oracle_in_same_file() { shared_fixture(); let _ = unbacked_in_oracle_fn(); }\n",
            ),
        );
        ws.write("crates/stats/tests/core_suite/legacy_loader.rs", "const L: &str = include_str!(\"../oracles/legacy.json\");\n");
        ws.write(
            "crates/stats/tests/core_suite/reg_loader.rs",
            "const R: &str = include_str!(\"../oracles/reg_only.json\");\n#[test] fn uses_reg() { let _ = (R, reg_only_fn()); }\n",
        );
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
        assert!(
            hits.iter().any(|h| h.path == "crates/stats/src/unbacked_in_oracle_file.rs" && h.detail.contains("zero oracle evidence")),
            "{hits:?}"
        );
        assert!(hits.iter().any(|h| h.path == "crates/math/tests/oracles/ok.json" && h.detail.contains("orphan")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/fit/tests/oracles/bad_scripts.json" && h.detail.contains("missing_gen.R")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/fit/tests/oracles/bad_scripts.json" && h.detail.contains("missing_src.py")), "{hits:?}");
        assert!(hits.iter().any(|h| h.path == "crates/fit/tests/reference/unreferenced_gen.R" && h.detail.contains("unreferenced")), "{hits:?}");
    }

    #[test]
    fn comment_and_plain_read_to_string_do_not_bypass_d1_oracle_guard() {
        let ws = seed_d1_workspace("citations-oracle");
        ws.write(
            "crates/math/src/mod_a.rs",
            "//! Zar (2010).\npub fn f_a(x: f64) -> f64 { x }\n#[cfg(test)]\nmod tests {\n    // tests/oracles/fake.json nist_strd load_oracle\n    #[test]\n    fn bad_comment_bypass() {\n        let _ = std::fs::read_to_string(\"notes.txt\");\n        assert_eq!(super::f_a(1.0), 1.23456789);\n    }\n}\n",
        );
        let hits = check_workspace_with_allowlists(ws.path(), &["crates/math/src"], &[], &[]).unwrap().1;
        assert!(
            hits.iter().any(|h| h.path == "crates/math/src/mod_a.rs" && h.detail.contains("1.23456789")),
            "commented oracle keyword and unrelated read_to_string must not bypass D1 literal guard: {hits:?}"
        );
    }
}
