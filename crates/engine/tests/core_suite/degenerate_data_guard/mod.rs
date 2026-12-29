#![forbid(unsafe_code)]
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Generator-driven `degenerate-data` class guard across all CurveBook analysis, curve-fitting,
//! transform, and chart/SVG surfaces.
//!
//! Drives CurveBook strictly through public `Session::execute` JSON commands (`sheet.createData`,
//! `table.setSubcolumnMode`, `table.setCells`, `table.setXCells`, `table.excludeCells`,
//! `stats.run`, `fit.run`, `transform.run`, `analysis.run`, `analysis.exportJson`, `graph.create`,
//! `graph.setSeries`, `graph.setAxes`, `graph.exportSvg`, `graph.preflightCheck`) and validates
//! every `ResultSheet` with `curvebook_testkit::metamorphic::check_result_sheet_coherence` plus
//! degenerate-data invariants.
//!
//! Portability: avoids post-`bb86c83f5` Rust APIs and post-`c77d6cf1f` commands, and passes
//! explicit method strings, MV column roles, and `"allow_failed": true` so this directory copies
//! verbatim into historical proof worktrees (`bb86c83f5`, `c77d6cf1f`).

mod constant_response;
mod diagnostics_and_edge_cases;
mod distant_x_and_scales;
mod empty_sparse_and_error_bars;
mod extreme_scales_and_charts;

use std::collections::BTreeMap;

use curvebook_testkit::metamorphic::check_result_sheet_coherence;

use crate::prelude::*;

/// Structured violation category so Step 3 (`prover`) and Step 4 triage see every class of bug
/// cleanly separated without stopping at the first failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ViolationKind {
    InternalErrorOrPanic,
    UnexpectedCommandError,
    CoherenceViolation,
    FalseSignificance,
    FalsePerfectFit,
    ZeroSeInfiniteStatOrZeroP,
    InferentialZeroWidthCi,
    DescriptiveOrAgreementZeroWidthCi,
    FakeFiniteLikelihoodOnZeroVariance,
    DistantXEarlyStopOrBadScore,
    SeparatedDataFakeWaldInference,
    ScaleEquivarianceFailure,
    ImpossibleTransformErrorBar,
    ImpossibleChartErrorBar,
    DegenerateSparseOrRankFailure,
}

impl ViolationKind {
    pub const fn tag(self) -> &'static str {
        match self {
            Self::InternalErrorOrPanic => "INTERNAL_ERROR_OR_PANIC",
            Self::UnexpectedCommandError => "UNEXPECTED_COMMAND_ERROR",
            Self::CoherenceViolation => "COHERENCE_VIOLATION",
            Self::FalseSignificance => "FALSE_SIGNIFICANCE",
            Self::FalsePerfectFit => "FALSE_PERFECT_FIT",
            Self::ZeroSeInfiniteStatOrZeroP => "ZERO_SE_INF_STAT_OR_ZERO_P",
            Self::InferentialZeroWidthCi => "INFERENTIAL_ZERO_WIDTH_CI",
            Self::DescriptiveOrAgreementZeroWidthCi => "DESCRIPTIVE_OR_AGREEMENT_ZERO_WIDTH_CI",
            Self::FakeFiniteLikelihoodOnZeroVariance => "FAKE_FINITE_LIKELIHOOD_ZERO_VAR",
            Self::DistantXEarlyStopOrBadScore => "DISTANT_X_EARLY_STOP_OR_BAD_SCORE",
            Self::SeparatedDataFakeWaldInference => "SEPARATED_DATA_FAKE_WALD",
            Self::ScaleEquivarianceFailure => "SCALE_EQUIVARIANCE_FAILURE",
            Self::ImpossibleTransformErrorBar => "IMPOSSIBLE_TRANSFORM_ERROR_BAR",
            Self::ImpossibleChartErrorBar => "IMPOSSIBLE_CHART_ERROR_BAR",
            Self::DegenerateSparseOrRankFailure => "DEGENERATE_SPARSE_OR_RANK_FAILURE",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Violation {
    pub kind: ViolationKind,
    pub case: String,
    pub detail: String,
}

/// Strictly tracked deferred finding whose fix conflicts with a pinned legacy test
/// (per `GOAL.md`: never weaken existing tests without explicit user sign-off).
///
/// `Report::finish_with_expected` enforces strict 1-to-1 accounting:
/// - Any unexpected violation fails the test immediately.
/// - Any expected entry whose observed count differs from `expected_count` (including 0 when
///   fixed!) fails the test immediately so carve-outs can never silently rot.
#[derive(Debug, Clone, Copy)]
pub struct ExpectedFinding {
    pub id: &'static str,
    pub kind: ViolationKind,
    pub case: &'static str,
    pub expected_count: usize,
    pub pinned_by: &'static str,
}

#[derive(Debug, Default)]
pub struct Report {
    pub violations: Vec<Violation>,
}

impl Report {
    pub fn push(&mut self, kind: ViolationKind, case: impl Into<String>, detail: impl Into<String>) {
        self.violations.push(Violation { kind, case: case.into(), detail: detail.into() });
    }

    pub fn format_summary(&self, suite_name: &str) -> String {
        format_violation_list(suite_name, &self.violations)
    }

    #[track_caller]
    pub fn finish(self, suite_name: &str) {
        self.finish_with_expected(suite_name, &[]);
    }

    #[track_caller]
    pub fn finish_with_expected(self, suite_name: &str, expected: &[ExpectedFinding]) {
        let mut matched_counts = vec![0usize; expected.len()];
        let mut unexpected: Vec<Violation> = Vec::new();
        for v in self.violations {
            if let Some(idx) = expected.iter().position(|e| e.kind == v.kind && e.case == v.case) {
                matched_counts[idx] += 1;
            } else {
                unexpected.push(v);
            }
        }

        let mut mismatches: Vec<String> = Vec::new();
        for (e, &seen) in expected.iter().zip(&matched_counts) {
            if seen != e.expected_count {
                mismatches.push(format!(
                    "  - [{}] {} :: {} — expected {} occurrence(s), observed {} (pinned by: {})",
                    e.id,
                    e.kind.tag(),
                    e.case,
                    e.expected_count,
                    seen,
                    e.pinned_by
                ));
            }
        }

        if !unexpected.is_empty() || !mismatches.is_empty() {
            let mut msg = String::new();
            if !unexpected.is_empty() {
                msg.push_str(&format_violation_list(suite_name, &unexpected));
            }
            if !mismatches.is_empty() {
                msg.push_str(&format!(
                    "\n=== degenerate_data_guard::{suite_name}: {} stale/mismatched ExpectedFinding(s) ===\n{}\n",
                    mismatches.len(),
                    mismatches.join("\n")
                ));
            }
            eprintln!("{msg}");
            panic!("{msg}");
        }

        if !expected.is_empty() {
            let total: usize = matched_counts.iter().sum();
            eprintln!(
                "[degenerate_data_guard::{suite_name}] PASS (strict expected findings verified: {total} occurrence(s) across {} entry/entries)",
                expected.len()
            );
        }
    }
}

fn format_violation_list(suite_name: &str, violations: &[Violation]) -> String {
    let mut by_kind: BTreeMap<ViolationKind, Vec<&Violation>> = BTreeMap::new();
    for v in violations {
        by_kind.entry(v.kind).or_default().push(v);
    }
    let mut out =
        format!("\n=== degenerate_data_guard::{suite_name}: {} violation(s) across {} category(ies) ===\n", violations.len(), by_kind.len());
    for (kind, items) in by_kind {
        out.push_str(&format!("\n[{}] ({} occurrence(s)):\n", kind.tag(), items.len()));
        for item in items {
            out.push_str(&format!("  - {} :: {}\n", item.case, item.detail));
        }
    }
    out
}

/// Options controlling which degenerate-data invariants apply to a particular `ResultSheet`.
#[derive(Debug, Clone, Copy)]
pub struct AuditOpts {
    /// True when the null hypothesis holds (constant or 1-ULP constant response): flags any
    /// non-intercept `P < 0.5`, significance stars, outliers, or bias claims.
    pub check_no_false_sig: bool,
    /// True for unconstrained constant response: flags `R^2`, `eta^2`, `omega^2`, `|r|`, `|rho|`,
    /// `|tau_b|` > 0.5 (or == 1.0) and `ROC AUC` outside `[0.45, 0.55]`.
    pub check_no_perfect_fit: bool,
    /// True for zero-variance continuous models where a finite REML/Gaussian log-likelihood or
    /// AIC/BIC indicates a `1e-30`/`1e-300` variance floor.
    pub check_no_fake_likelihood: bool,
    /// Routes zero-width finite CIs to `DescriptiveOrAgreementZeroWidthCi` instead of
    /// `InferentialZeroWidthCi` for DescriptiveStats / Bland-Altman / Kappa.
    pub is_descriptive_or_agreement: bool,
    /// True for `AreaUnderCurve` curve integration (whose scalar `"AUC"` is not ROC AUC).
    pub is_curve_auc: bool,
}

impl AuditOpts {
    pub const fn constant_null() -> Self {
        Self {
            check_no_false_sig: true,
            check_no_perfect_fit: true,
            check_no_fake_likelihood: false,
            is_descriptive_or_agreement: false,
            is_curve_auc: false,
        }
    }

    pub const fn constant_null_continuous_model() -> Self {
        Self {
            check_no_false_sig: true,
            check_no_perfect_fit: true,
            check_no_fake_likelihood: true,
            is_descriptive_or_agreement: false,
            is_curve_auc: false,
        }
    }

    pub const fn constant_distinct_groups() -> Self {
        Self {
            check_no_false_sig: false,
            check_no_perfect_fit: false,
            check_no_fake_likelihood: false,
            is_descriptive_or_agreement: false,
            is_curve_auc: false,
        }
    }

    pub const fn descriptive_or_agreement() -> Self {
        Self {
            check_no_false_sig: true,
            check_no_perfect_fit: false,
            check_no_fake_likelihood: false,
            is_descriptive_or_agreement: true,
            is_curve_auc: false,
        }
    }

    /// Perfect inter-rater agreement (e.g. Kappa = 1.0) legitimately rejects `H0: kappa = 0`,
    /// so we do not flag its P-value as false significance, only zero-width CIs / hygiene.
    pub const fn agreement_perfect() -> Self {
        Self {
            check_no_false_sig: false,
            check_no_perfect_fit: false,
            check_no_fake_likelihood: false,
            is_descriptive_or_agreement: true,
            is_curve_auc: false,
        }
    }

    pub const fn basic_hygiene() -> Self {
        Self {
            check_no_false_sig: false,
            check_no_perfect_fit: false,
            check_no_fake_likelihood: false,
            is_descriptive_or_agreement: false,
            is_curve_auc: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Portable JSON Table & Command Drivers (Session::execute only)
// ---------------------------------------------------------------------------

pub fn new_session() -> Session {
    Session::new()
}

fn opt_num_json(v: Option<f64>) -> Value {
    match v {
        Some(x) => json!(x),
        None => Value::Null,
    }
}

pub fn create_column_sheet(session: &mut Session, id: &str, design_hint: &str, cols: &[&[Option<f64>]]) {
    let rows = cols.iter().map(|c| c.len()).max().unwrap_or(1).max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "kind": "column",
            "cols": cols.len().max(1),
            "rows": rows,
            "design_hint": design_hint,
        }),
    );
    let mut edits = Vec::new();
    for (c, col) in cols.iter().enumerate() {
        for (r, &v) in col.iter().enumerate() {
            if v.is_some() {
                edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": opt_num_json(v) }));
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub fn create_column_nums(session: &mut Session, id: &str, design_hint: &str, cols: &[&[f64]]) {
    let opts: Vec<Vec<Option<f64>>> = cols.iter().map(|c| c.iter().copied().map(Some).collect()).collect();
    let slices: Vec<&[Option<f64>]> = opts.iter().map(Vec::as_slice).collect();
    create_column_sheet(session, id, design_hint, &slices);
}

pub fn create_xy_single(session: &mut Session, id: &str, xs: &[f64], ys: &[&[f64]]) {
    let rows = xs.len().max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "kind": "xy",
            "cols": ys.len().max(1),
            "rows": rows,
            "subcolumn_mode": "single",
        }),
    );
    if !xs.is_empty() {
        ok_cmd(session, "table.setXCells", json!({ "sheet_id": id, "values": xs }));
    }
    let mut edits = Vec::new();
    for (c, col) in ys.iter().enumerate() {
        for (r, &v) in col.iter().enumerate() {
            edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": v }));
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub fn create_xy_subcols(session: &mut Session, id: &str, subcolumn_mode: &str, replicates: Option<usize>, xs: &[f64], cols: &[&[&[Option<f64>]]]) {
    let rows = xs.len().max(1);
    let mut params = json!({
        "sheet_id": id,
        "kind": "xy",
        "cols": cols.len().max(1),
        "rows": rows,
        "subcolumn_mode": subcolumn_mode,
    });
    if let Some(rep) = replicates {
        params["replicates"] = json!(rep);
    }
    ok_cmd(session, "sheet.createData", params);
    if !xs.is_empty() {
        ok_cmd(session, "table.setXCells", json!({ "sheet_id": id, "values": xs }));
    }
    let mut edits = Vec::new();
    for (c, col) in cols.iter().enumerate() {
        for (r, row) in col.iter().enumerate() {
            for (s, &v) in row.iter().enumerate() {
                if v.is_some() {
                    edits.push(json!({ "row": r, "col": c, "subcol": s, "value": opt_num_json(v) }));
                }
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub fn create_grouped_replicates(session: &mut Session, id: &str, reps: usize, cols: &[&[&[Option<f64>]]]) {
    let rows = cols.iter().map(|c| c.len()).max().unwrap_or(1).max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "kind": "grouped",
            "cols": cols.len().max(1),
            "rows": rows,
            "replicates": reps.max(1),
        }),
    );
    let mut edits = Vec::new();
    for (c, col) in cols.iter().enumerate() {
        for (r, row) in col.iter().enumerate() {
            for (s, &v) in row.iter().enumerate() {
                if v.is_some() {
                    edits.push(json!({ "row": r, "col": c, "subcol": s, "value": opt_num_json(v) }));
                }
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub fn create_three_way_grouped_session(id: &str, value: impl Fn(usize, usize, usize) -> f64) -> Session {
    let mut table = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 3).unwrap();
    table.row_factor_title = String::from("Time");
    table.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("Vehicle"), String::from("Compound")],
        factor_2_name: String::from("Dose"),
        factor_2_levels: [String::from("Low"), String::from("High")],
    });
    for (c, ds_col) in table.data_sets.iter_mut().enumerate() {
        for (r, row) in ds_col.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(value(c, r, s));
            }
        }
    }
    session_with("ThreeWay", vec![DataSheet::new(SheetId::new(id), "ThreeWay", TableArchetype::Grouped(table)).unwrap()])
}

pub fn create_nested_sheet(session: &mut Session, id: &str, units: usize, cols: &[&[&[Option<f64>]]]) {
    let rows = cols.iter().map(|c| c.len()).max().unwrap_or(1).max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "kind": "nested",
            "cols": cols.len().max(1),
            "rows": rows,
            "replicates": units.max(1),
        }),
    );
    let mut edits = Vec::new();
    for (c, col) in cols.iter().enumerate() {
        for (r, row) in col.iter().enumerate() {
            for (s, &v) in row.iter().enumerate() {
                if v.is_some() {
                    edits.push(json!({ "row": r, "col": c, "subcol": s, "value": opt_num_json(v) }));
                }
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub fn create_survival_sheet(session: &mut Session, id: &str, times: &[f64], cohorts: &[&[Option<f64>]]) {
    let rows = times.len().max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "kind": "survival",
            "cols": cohorts.len().max(1),
            "rows": rows,
        }),
    );
    ok_cmd(session, "table.setXCells", json!({ "sheet_id": id, "values": times }));
    let mut edits = Vec::new();
    for (c, col) in cohorts.iter().enumerate() {
        for (r, &v) in col.iter().enumerate() {
            if v.is_some() {
                edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": opt_num_json(v) }));
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub fn create_contingency_sheet(session: &mut Session, id: &str, rows: &[&[f64]]) {
    let nrows = rows.len().max(1);
    let ncols = rows.first().map_or(1, |r| r.len()).max(1);
    ok_cmd(session, "sheet.createData", json!({ "sheet_id": id, "kind": "contingency", "cols": ncols, "rows": nrows }));
    let mut edits = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": v }));
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub fn create_pow_sheet(session: &mut Session, id: &str, vals: &[f64]) {
    ok_cmd(session, "sheet.createData", json!({ "sheet_id": id, "kind": "parts_of_whole", "cols": 1, "rows": vals.len().max(1) }));
    let edits: Vec<Value> = vals.iter().enumerate().map(|(r, &v)| json!({ "row": r, "col": 0, "subcol": 0, "value": v })).collect();
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub enum MvCol<'a> {
    Num(&'a str, &'a [Option<f64>]),
    Cat(&'a str, &'a [&'a str]),
}

pub fn create_mv_sheet(session: &mut Session, id: &str, cols: &[MvCol<'_>]) {
    let rows = cols
        .iter()
        .map(|c| match c {
            MvCol::Num(_, v) => v.len(),
            MvCol::Cat(_, v) => v.len(),
        })
        .max()
        .unwrap_or(1)
        .max(1);
    let variables: Vec<Value> = cols
        .iter()
        .map(|c| match c {
            MvCol::Num(name, _) => json!({ "title": name, "role": "continuous" }),
            MvCol::Cat(name, _) => json!({ "title": name, "role": "categorical" }),
        })
        .collect();
    ok_cmd(session, "sheet.createData", json!({ "sheet_id": id, "kind": "multiple_variables", "rows": rows, "variables": variables }));
    let mut edits = Vec::new();
    for (c, col) in cols.iter().enumerate() {
        match col {
            MvCol::Num(_, vals) => {
                for (r, &v) in vals.iter().enumerate() {
                    if v.is_some() {
                        edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": opt_num_json(v) }));
                    }
                }
            }
            MvCol::Cat(_, vals) => {
                for (r, &s) in vals.iter().enumerate() {
                    if !s.is_empty() {
                        edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": s }));
                    }
                }
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

/// Run an analysis/stats/fit/transform command with `"allow_failed": true` and `"overwrite": true`,
/// verify `analysis.exportJson` round-trips finite JSON, and return the resulting `ResultSheet`.
pub fn run_allow_failed(session: &mut Session, cmd: &str, mut params: Value, case: &str, report: &mut Report) -> Option<ResultSheet> {
    if let Some(obj) = params.as_object_mut() {
        obj.entry("allow_failed").or_insert_with(|| Value::Bool(true));
        obj.entry("overwrite").or_insert_with(|| Value::Bool(true));
    }
    match session.execute(cmd, params) {
        Ok(outcome) => {
            let Some(sheet_id) = outcome.payload.get("sheet_id").and_then(Value::as_str).map(str::to_owned) else {
                report.push(ViolationKind::UnexpectedCommandError, case, format!("`{cmd}` returned no sheet_id"));
                return None;
            };
            if let Err(err) = session.execute("analysis.exportJson", json!({ "sheet_id": &sheet_id, "pretty": false })) {
                report.push(
                    ViolationKind::CoherenceViolation,
                    case,
                    format!("`analysis.exportJson` rejected `{sheet_id}` ({:?}): {}", err.code, err.message()),
                );
            }
            Some(rs(session, &sheet_id).clone())
        }
        Err(err) => {
            let msg_l = err.message().to_ascii_lowercase();
            let is_spec_bug = msg_l.contains("unrecognized")
                || msg_l.contains("unknown analysis kind")
                || msg_l.contains("unknown field")
                || msg_l.contains("invalid `")
                || msg_l.contains("invalid command parameters")
                || msg_l.contains("missing required parameter");
            if matches!(err.code, ErrorCode::InternalError | ErrorCode::InternalPanic) {
                report.push(ViolationKind::InternalErrorOrPanic, case, format!("`{cmd}` returned {:?}: {}", err.code, err.message()));
            } else if is_spec_bug {
                report.push(ViolationKind::UnexpectedCommandError, case, format!("`{cmd}` spec error ({:?}): {}", err.code, err.message()));
            }
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Universal ResultSheet Degenerate-Data Auditor
// ---------------------------------------------------------------------------

fn is_intercept_label(label: &str) -> bool {
    let l = label.trim().to_ascii_lowercase();
    l == "intercept"
        || l == "(intercept)"
        || l == "y-intercept"
        || l == "y-intercept (when x=0)"
        || l == "y_intercept"
        || l == "yintercept"
        || l == "constant"
        || l == "b0"
        || l == "beta0"
        || l.starts_with("intercept ")
        || l.starts_with("(intercept)")
}

fn is_se_header(header: &str) -> bool {
    let l = header.trim().to_ascii_lowercase();
    l == "se"
        || l == "sem"
        || l == "std. error"
        || l == "std error"
        || l == "standard error"
        || l.starts_with("se ")
        || l.starts_with("se(")
        || l.ends_with(" se")
        || l.ends_with(" std. error")
        || l.contains("se of ")
        || l.contains("bootstrap se")
}

fn is_stat_header(header: &str) -> bool {
    let l = header.trim().to_ascii_lowercase();
    matches!(l.as_str(), "f" | "t" | "z" | "q" | "w" | "h" | "u" | "chi-square" | "chi2" | "wald z" | "wald" | "statistic" | "test statistic")
        || l.starts_with("f (")
        || l.starts_with("t (")
        || l.starts_with("z ")
        || l.starts_with("wald ")
}

fn is_explained_variance_key(key: &str) -> bool {
    let l = key.trim().to_ascii_lowercase();
    matches!(
        l.as_str(),
        "r2" | "r squared"
            | "r-squared"
            | "r²"
            | "weightedr2"
            | "weighted r2"
            | "weighted r squared"
            | "weighted r²"
            | "poissonpseudor2"
            | "poisson pseudo-r²"
            | "poisson pseudo r squared"
            | "adjr2"
            | "adjusted r2"
            | "adjusted r squared"
            | "adjusted r²"
            | "mcfadden r squared"
            | "nagelkerke r squared"
            | "cox-snell r squared"
            | "tjur r squared"
            | "tjur_r2"
            | "coxsnell_r2"
            | "nagelkerke_r2"
            | "lineweaver-burk r squared"
            | "eta squared"
            | "eta-squared"
            | "eta²"
            | "partial eta squared"
            | "partial eta²"
            | "omega squared"
            | "omega²"
            | "partial omega squared"
            | "epsilon squared"
            | "kendall's w"
    ) || l.ends_with(": r squared")
        || l.ends_with(": eta squared")
        || l.ends_with(": partial eta squared")
        || l.ends_with(": omega squared")
}

fn is_effect_p_scalar_key(key: &str) -> bool {
    let l = key.trim().to_ascii_lowercase();
    if l.contains("intercept") && !l.contains("intercepts") {
        return false;
    }
    matches!(
        l.as_str(),
        "pvalue"
            | "p_value"
            | "p value"
            | "p"
            | "welch p value"
            | "brown-forsythe p value"
            | "log-rank p value"
            | "gehan-breslow-wilcoxon p value"
            | "rmst difference p value"
            | "rmst ratio p value"
            | "lr p value"
            | "lr_p"
            | "wald_p"
            | "pillai p"
            | "wilks p"
            | "hotelling-lawley p"
            | "roy p"
            | "gray p"
            | "cmh p"
            | "chi-square p value"
            | "fisher's exact p"
            | "barnard's exact p"
            | "mcnemar exact p"
            | "slope p value"
            | "slopes p"
            | "intercepts p"
            | "lack of fit p"
            | "homoscedasticity p"
            | "runs test p"
            | "comparison p"
            | "cusum p value"
            | "bartlett p"
            | "levene p"
    ) || l.ends_with(" p value")
        || l.ends_with(": p value")
        || l.ends_with(": p")
}

fn is_fake_likelihood_scalar(key: &str) -> bool {
    let l = key.trim().to_ascii_lowercase();
    matches!(
        l.as_str(),
        "reml log-likelihood" | "reml log-likelihood (full)" | "reml aic" | "reml bic" | "log-likelihood (model)" | "aic" | "aicc" | "bic"
    )
}

fn text_has_non_finite_token(s: &str) -> bool {
    let t = s.trim();
    t == "∞"
        || t == "+∞"
        || t == "-∞"
        || t.eq_ignore_ascii_case("inf")
        || t.eq_ignore_ascii_case("+inf")
        || t.eq_ignore_ascii_case("-inf")
        || t.eq_ignore_ascii_case("infinity")
        || t.eq_ignore_ascii_case("nan")
}

pub fn audit_result_sheet(sheet: &ResultSheet, case: &str, opts: AuditOpts, report: &mut Report) {
    match &sheet.status {
        ResultStatus::Failed { code, message } => {
            if matches!(code, ErrorCode::InternalError | ErrorCode::InternalPanic) || message.trim().is_empty() {
                report.push(ViolationKind::InternalErrorOrPanic, case, format!("bad Failed status ({code:?}): {message:?}"));
            }
            return;
        }
        ResultStatus::UpToDate => {}
        other => {
            report.push(ViolationKind::CoherenceViolation, case, format!("unexpected status {other:?}"));
            return;
        }
    }

    for v in check_result_sheet_coherence(sheet) {
        report.push(ViolationKind::CoherenceViolation, case, format!("[{}] {}", v.code, v.detail));
    }

    audit_scalars(sheet, case, opts, report);
    audit_pairwise(sheet, case, opts, report);
    audit_tabs(sheet, case, opts, report);
}

fn audit_scalars(sheet: &ResultSheet, case: &str, opts: AuditOpts, report: &mut Report) {
    if opts.check_no_false_sig && !sheet.eliminated_outliers.is_empty() {
        report.push(
            ViolationKind::FalseSignificance,
            case,
            format!("eliminated {} outlier(s) on constant/null data", sheet.eliminated_outliers.len()),
        );
    }

    for s in &sheet.scalars {
        let kl = s.key.trim().to_ascii_lowercase();
        if !s.value.is_finite() {
            report.push(ViolationKind::CoherenceViolation, case, format!("non-finite scalar `{}`={}", s.key, s.value));
            continue;
        }
        if opts.check_no_false_sig {
            if is_effect_p_scalar_key(&s.key) && s.value < 0.5 {
                report.push(ViolationKind::FalseSignificance, case, format!("scalar `{}`={} (< 0.5) on constant/null data", s.key, s.value));
            }
            if (kl.contains("outliers found") || kl.contains("outliers detected") || kl == "outlier count") && s.value > 0.0 {
                report.push(ViolationKind::FalseSignificance, case, format!("scalar `{}`={} on constant/null data", s.key, s.value));
            }
        }
        if opts.check_no_perfect_fit {
            if is_explained_variance_key(&s.key) && s.value > 0.5 {
                report.push(ViolationKind::FalsePerfectFit, case, format!("scalar `{}`={} (> 0.5) on constant response", s.key, s.value));
            }
            if !opts.is_curve_auc && (kl == "roc auc" || kl == "roc_auc" || kl == "auc") && (s.value > 0.55 || s.value < 0.45) {
                report.push(ViolationKind::FalsePerfectFit, case, format!("ROC scalar `{}`={} on constant/null data", s.key, s.value));
            }
        }
        if opts.check_no_fake_likelihood && is_fake_likelihood_scalar(&s.key) {
            report.push(
                ViolationKind::FakeFiniteLikelihoodOnZeroVariance,
                case,
                format!("finite likelihood/IC scalar `{}`={} emitted on zero-variance model", s.key, s.value),
            );
        }
    }

    // Check paired CI scalars (e.g. Passing-Bablok `Slope CI lower`/`Slope CI upper`).
    for (lo_k, hi_k) in [("Slope CI lower", "Slope CI upper"), ("Intercept CI lower", "Intercept CI upper")] {
        if let (Some(lo), Some(hi)) = (sheet.lookup_scalar(lo_k, None), sheet.lookup_scalar(hi_k, None))
            && is_zero_width_ci(lo, hi)
        {
            report.push(ViolationKind::InferentialZeroWidthCi, case, format!("zero-width scalar CI `{lo_k}`..`{hi_k}` = [{lo}, {hi}]"));
        }
    }
}

/// Look up a cell in `tab_id` matching `row_substr` and `col_substr` (case-insensitive).
pub fn find_tab_cell<'a>(sheet: &'a ResultSheet, tab_id: &str, row_substr: &str, col_substr: &str) -> Option<&'a ResultCell> {
    let tab = sheet.tabs.iter().find(|t| t.id == tab_id)?;
    let r_idx = tab.row_labels.iter().position(|r| r.to_ascii_lowercase().contains(&row_substr.to_ascii_lowercase()))?;
    let c_idx = tab.column_headers.iter().position(|c| c.to_ascii_lowercase().contains(&col_substr.to_ascii_lowercase()))?;
    tab.rows.get(r_idx)?.get(c_idx)
}

/// Like [`find_tab_cell`], but pushes a `CoherenceViolation` if the sheet is `UpToDate` yet
/// the expected tab/row/column is absent (preventing silent no-op assertions).
pub fn require_tab_cell<'a>(
    sheet: &'a ResultSheet,
    tab_id: &str,
    row_substr: &str,
    col_substr: &str,
    case: &str,
    report: &mut Report,
) -> Option<&'a ResultCell> {
    let cell = find_tab_cell(sheet, tab_id, row_substr, col_substr);
    if cell.is_none() && sheet.is_computed_up_to_date() {
        let tab_ids: Vec<&str> = sheet.tabs.iter().map(|t| t.id.as_str()).collect();
        report.push(
            ViolationKind::CoherenceViolation,
            case,
            format!("missing expected cell tab=`{tab_id}` row~`{row_substr}` col~`{col_substr}` (tabs={tab_ids:?})"),
        );
    }
    cell
}

/// True when `[lo, hi]` has exact zero width (`lo == hi`) or rounding-dust relative width
/// (`<= 64 * EPS * max(|lo|, |hi|)`), catching collapsed/1-ULP CIs while preserving genuinely
/// wide tiny-scale CIs (`[-4e-100, -2e-100]`) and genuine `1e-13`-wide Cox HR CIs.
pub fn is_zero_width_ci(lo: f64, hi: f64) -> bool {
    let scale = lo.abs().max(hi.abs());
    lo == hi || (scale > 0.0 && (hi - lo).abs() <= 64.0 * f64::EPSILON * scale)
}

/// Verify that scaling a well-conditioned dataset did not silently wipe finite numeric/PValue/CI
/// tab cells to `Empty` via float sanitization while still reporting `ResultStatus::UpToDate`.
pub fn check_no_silent_cell_drop(base: &ResultSheet, scaled: &ResultSheet, case: &str, report: &mut Report) {
    if !base.is_computed_up_to_date() || !scaled.is_computed_up_to_date() {
        return;
    }
    for b_tab in &base.tabs {
        let Some(s_tab) = scaled.tabs.iter().find(|t| t.id == b_tab.id) else {
            continue;
        };
        for (r_idx, b_row) in b_tab.rows.iter().enumerate() {
            let Some(s_row) = s_tab.rows.get(r_idx) else {
                continue;
            };
            for (c_idx, b_cell) in b_row.iter().enumerate() {
                let b_has_num = matches!(
                    b_cell,
                    ResultCell::Number { .. }
                        | ResultCell::PValue { .. }
                        | ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }
                );
                if b_has_num && matches!(s_row.get(c_idx), Some(ResultCell::Empty)) {
                    let r_lbl = b_tab.row_labels.get(r_idx).map_or("", String::as_str);
                    let c_hdr = b_tab.column_headers.get(c_idx).map_or("", String::as_str);
                    report.push(
                        ViolationKind::ScaleEquivarianceFailure,
                        case,
                        format!("tab `{}` row `{r_lbl}` col `{c_hdr}` silently collapsed to Empty under UpToDate", b_tab.id),
                    );
                    return;
                }
            }
        }
    }
}

fn audit_pairwise(sheet: &ResultSheet, case: &str, opts: AuditOpts, report: &mut Report) {
    if !opts.check_no_false_sig {
        return;
    }
    for pw in &sheet.pairwise_comparisons {
        if pw.significant || pw.raw_p_or_q < 0.5 {
            report.push(
                ViolationKind::FalseSignificance,
                case,
                format!("pairwise `{}` vs `{}`: significant={}, p/q={}", pw.label_a, pw.label_b, pw.significant, pw.raw_p_or_q),
            );
        }
    }
}

fn audit_tabs(sheet: &ResultSheet, case: &str, opts: AuditOpts, report: &mut Report) {
    let ci_kind =
        if opts.is_descriptive_or_agreement { ViolationKind::DescriptiveOrAgreementZeroWidthCi } else { ViolationKind::InferentialZeroWidthCi };

    for tab in &sheet.tabs {
        // Special check for correlation matrices (off-diagonal r/rho/tau_b).
        if opts.check_no_perfect_fit && tab.id == "corr-matrix-r" {
            for (r_idx, row) in tab.rows.iter().enumerate() {
                for (c_idx, cell) in row.iter().enumerate() {
                    if r_idx != c_idx
                        && let Some(val) = cell.as_f64()
                        && val.abs() > 0.5
                    {
                        report.push(
                            ViolationKind::FalsePerfectFit,
                            case,
                            format!("tab `{}`[{r_idx},{c_idx}] off-diagonal corr={val} on constant/1-ULP data", tab.id),
                        );
                    }
                }
            }
        }

        let lo_ci_cols: Vec<usize> =
            tab.column_headers.iter().enumerate().filter(|(_, h)| h.trim().eq_ignore_ascii_case("lower ci")).map(|(i, _)| i).collect();
        let hi_ci_cols: Vec<usize> =
            tab.column_headers.iter().enumerate().filter(|(_, h)| h.trim().eq_ignore_ascii_case("upper ci")).map(|(i, _)| i).collect();

        for (r_idx, row) in tab.rows.iter().enumerate() {
            let row_lbl = tab.row_labels.get(r_idx).map_or("", String::as_str);
            for (&lc, &hc) in lo_ci_cols.iter().zip(hi_ci_cols.iter()) {
                if let (Some(lo), Some(hi)) = (row.get(lc).and_then(ResultCell::as_f64), row.get(hc).and_then(ResultCell::as_f64))
                    && is_zero_width_ci(lo, hi)
                {
                    report.push(ci_kind, case, format!("tab `{}` row `{row_lbl}` paired Lower/Upper CI zero-width [{lo}, {hi}]", tab.id));
                }
            }
            let row_is_intercept = is_intercept_label(row_lbl);
            let mut row_has_zero_se = false;
            let mut row_has_zero_p = false;
            let mut row_has_inf_stat = false;

            for (c_idx, cell) in row.iter().enumerate() {
                let col_hdr = tab.column_headers.get(c_idx).map_or("", String::as_str);
                let col_l = col_hdr.trim().to_ascii_lowercase();
                let row_l = row_lbl.trim().to_ascii_lowercase();

                if is_se_header(col_hdr) && cell.as_f64() == Some(0.0) {
                    row_has_zero_se = true;
                }
                if is_se_header(row_lbl) && cell.as_f64() == Some(0.0) {
                    row_has_zero_se = true;
                }

                match cell {
                    ResultCell::Text(s) => {
                        if text_has_non_finite_token(s) {
                            if is_stat_header(col_hdr) || is_stat_header(row_lbl) {
                                row_has_inf_stat = true;
                            }
                            report.push(
                                ViolationKind::ZeroSeInfiniteStatOrZeroP,
                                case,
                                format!("tab `{}` row `{row_lbl}` col `{col_hdr}` has non-finite text `{s}`", tab.id),
                            );
                        }
                        if opts.check_no_false_sig
                            && (col_l.contains("bias")
                                || col_l.contains("identity")
                                || row_l.contains("proportional")
                                || row_l.contains("systematic"))
                            && (s.to_ascii_lowercase().contains("excludes") || s.to_ascii_lowercase().contains("bias detected"))
                        {
                            report.push(
                                ViolationKind::FalseSignificance,
                                case,
                                format!("tab `{}` row `{row_lbl}` col `{col_hdr}` reports `{s}` on constant/null data", tab.id),
                            );
                        }
                    }
                    ResultCell::PValue { raw, stars, .. } => {
                        if *raw <= 1e-12 {
                            row_has_zero_p = true;
                        }
                        if opts.check_no_false_sig && !row_is_intercept && (*raw < 0.5 || (!stars.is_empty() && stars != "ns")) {
                            report.push(
                                ViolationKind::FalseSignificance,
                                case,
                                format!("tab `{}` row `{row_lbl}` col `{col_hdr}` PValue raw={raw}, stars=`{stars}`", tab.id),
                            );
                        }
                    }
                    ResultCell::Boolean(b) => {
                        if opts.check_no_false_sig && !row_is_intercept {
                            let flags_true = col_l.contains("significant")
                                || col_l.contains("excludes zero")
                                || col_l.contains("outlier")
                                || col_l.contains("preferred complex")
                                || row_l.contains("significant")
                                || row_l.contains("outlier");
                            let flags_false = col_l.contains("homoscedastic") || row_l.contains("homoscedastic");
                            if (*b && flags_true) || (!*b && flags_false) {
                                report.push(
                                    ViolationKind::FalseSignificance,
                                    case,
                                    format!("tab `{}` row `{row_lbl}` col `{col_hdr}` boolean={b} on constant/null data", tab.id),
                                );
                            }
                        }
                    }
                    ResultCell::Number { value, .. } => {
                        if (is_stat_header(col_hdr) || is_stat_header(row_lbl)) && value.abs() > 1e12 {
                            row_has_inf_stat = true;
                        }
                        if opts.check_no_perfect_fit && (is_explained_variance_key(row_lbl) || is_explained_variance_key(col_hdr)) && *value > 0.5 {
                            report.push(
                                ViolationKind::FalsePerfectFit,
                                case,
                                format!("tab `{}` row `{row_lbl}` col `{col_hdr}`={value} (> 0.5) on constant response", tab.id),
                            );
                        }
                        if opts.check_no_fake_likelihood && (is_fake_likelihood_scalar(row_lbl) || is_fake_likelihood_scalar(col_hdr)) {
                            report.push(
                                ViolationKind::FakeFiniteLikelihoodOnZeroVariance,
                                case,
                                format!("tab `{}` row `{row_lbl}` col `{col_hdr}`={value} emitted on zero-variance model", tab.id),
                            );
                        }
                    }
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => {
                        if is_zero_width_ci(*lo, *hi) {
                            report.push(ci_kind, case, format!("tab `{}` row `{row_lbl}` col `{col_hdr}` zero-width CI [{lo}, {hi}]", tab.id));
                        }
                    }
                    ResultCell::Empty | ResultCell::Integer(_) | ResultCell::ConfidenceInterval { .. } => {}
                }
            }

            if row_has_zero_se && (row_has_zero_p || row_has_inf_stat) {
                report.push(
                    ViolationKind::ZeroSeInfiniteStatOrZeroP,
                    case,
                    format!("tab `{}` row `{row_lbl}` pairs SE=0 with P=0 or extreme/infinite statistic", tab.id),
                );
            }
        }
    }
}
