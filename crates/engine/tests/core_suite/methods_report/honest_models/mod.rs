//! Generated `honest-methods` guard suite for regression, curve-fitting, GLM, multivariate,
//! curve/transform analyses, status variants, and graph/CLD/nested/dispersion captions
//! (`docs/audit/classes.md`, `docs/pitfalls.md #10`).
//!
//! Every analysis case executes through public `Session::execute` JSON commands
//! (`analysis.run`, `result.generateReport`, `graph.create`, `graph.setSeries`,
//! `graph.setCompactLetterDisplay`, `graph.addComparisonBrackets`) and verifies:
//! 1. `curvebook_testkit::metamorphic::check_methods_report_honesty` on both `FullReport`
//!    and `Methods` scopes.
//! 2. Universal status/staleness, confidence-level/alpha, clean-room, and no-debug-leak checks.
//! 3. Domain-specific executed-behavior vs. methods-prose and drawn-mark vs. graph-caption checks.

use curvebook_chart::{ChartScene, ScenePrimitive, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, GroupedTable, MultipleVariablesTable, NestedTable,
    ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, SheetId, SubcolumnMode, TableArchetype, VariableRole, XyTable,
};
use curvebook_engine::Session;
use curvebook_testkit::metamorphic::check_methods_report_honesty;
use serde_json::json;

use crate::common::{ok_cmd, session_with};

mod captions;
mod multivariate_curves;
mod nonlinear;
mod regression_glm;

// ---------------------------------------------------------------------------
// Compile-time exhaustive AnalysisKind ownership manifest
// ---------------------------------------------------------------------------

/// Ownership partition of every [`AnalysisKind`] variant between `hm-models-guard` and
/// `hm-groups-guard`. Adding a new [`AnalysisKind`] variant forces a compile error here so
/// the guard never silently skips new analyses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GuardOwner {
    ModelsGuard,
    GroupsGuard,
    SharedStatusSnapshot,
}

#[allow(dead_code)]
pub(super) const fn analysis_kind_owner(kind: &AnalysisKind) -> GuardOwner {
    match kind {
        AnalysisKind::NonlinearRegression(_)
        | AnalysisKind::LinearRegression(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::BlandAltman(_)
        | AnalysisKind::PassingBablok(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::Transform(_) => GuardOwner::ModelsGuard,
        AnalysisKind::ImportedSnapshot(_) => GuardOwner::SharedStatusSnapshot,
        AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::Survival(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::PValueStack(_)
        | AnalysisKind::PowerAnalysis(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::MonteCarloSimulation(_)
        | AnalysisKind::FrequencyDistribution(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::Manova(_)
        | AnalysisKind::CompetingRisks(_)
        | AnalysisKind::CochranMantelHaenszel(_) => GuardOwner::GroupsGuard,
    }
}

// ---------------------------------------------------------------------------
// Deterministic SplitMix64 generator (zero external dependencies)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct SeededGen {
    state: u64,
}

impl SeededGen {
    pub(super) const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub(super) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn next_unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
    }

    pub(super) fn jitter(&mut self, half_width: f64) -> f64 {
        (2.0 * self.next_unit() - 1.0) * half_width
    }

    pub(super) fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        let idx = (self.next_u64() as usize) % items.len();
        &items[idx]
    }
}

// ---------------------------------------------------------------------------
// Public Session::execute JSON wrappers
// ---------------------------------------------------------------------------

pub(super) fn exec_spec(session: &mut Session, spec: &AnalysisSpec) -> ResultSheet {
    let id = spec.id.clone();
    ok_cmd(session, "analysis.run", json!({ "spec": spec, "overwrite": true }));
    session.document().result_sheet(&id).unwrap_or_else(|| panic!("missing result sheet `{id}`")).clone()
}

/// Verify that `analysis.run` refuses an inapplicable option combination (`same-everywhere`), then
/// execute the same spec as a pre-existing saved legacy `ResultSheet` via `project.recalculate`
/// so `honest-methods` still guards methods-report honesty on legacy `.curvebook` files.
pub(super) fn exec_legacy_saved_spec(session: &mut Session, spec: &AnalysisSpec) -> (Session, ResultSheet) {
    let id = spec.id.clone();
    let err = session
        .execute("analysis.run", json!({ "spec": spec, "overwrite": true }))
        .expect_err(&format!("expected `analysis.run` to refuse legacy inapplicable spec `{id}`"));
    assert_eq!(err.code, curvebook_doc::ErrorCode::BadInput, "expected BadInput for `{id}`, got: {err:?}");
    let mut doc = session.document().clone();
    let rs = ResultSheet::new(spec.clone()).unwrap_or_else(|e| panic!("build legacy ResultSheet `{id}`: {e}"));
    doc.add_result_sheet(rs).unwrap_or_else(|e| panic!("add legacy ResultSheet `{id}`: {e}"));
    let mut legacy_session = Session::from_document(doc);
    ok_cmd(&mut legacy_session, "project.recalculate", json!({}));
    let sheet = legacy_session.document().result_sheet(&id).unwrap_or_else(|| panic!("missing recalculated result sheet `{id}`")).clone();
    (legacy_session, sheet)
}

pub(super) fn exec_spec_allow_failed(session: &mut Session, spec: &AnalysisSpec) -> ResultSheet {
    let id = spec.id.clone();
    ok_cmd(session, "analysis.run", json!({ "spec": spec, "overwrite": true, "allow_failed": true }));
    session.document().result_sheet(&id).unwrap_or_else(|| panic!("missing result sheet `{id}`")).clone()
}

pub(super) fn exec_report(session: &mut Session, result_sheet_id: &str, format: &str, scope: &str) -> String {
    let out = ok_cmd(session, "result.generateReport", json!({ "result_sheet_id": result_sheet_id, "format": format, "scope": scope }));
    out.payload["report"].as_str().unwrap_or_else(|| panic!("missing `report` string for `{result_sheet_id}` ({format}/{scope})")).to_owned()
}

pub(super) struct RenderedReports {
    pub(super) full_plain: String,
    pub(super) methods_plain: String,
}

pub(super) fn fetch_plain_reports(session: &mut Session, result_sheet_id: &str) -> RenderedReports {
    RenderedReports {
        full_plain: exec_report(session, result_sheet_id, "plain", "full"),
        methods_plain: exec_report(session, result_sheet_id, "plain", "methods"),
    }
}

/// Extract only the `"Statistical and Mathematical Methods"` prose from a `FullReport` so checks
/// on methods prose never accidentally match sheet IDs in the provenance header or echoed result
/// tables in `"Stored Results Summary"`.
pub(super) fn methods_prose_only(full_plain: &str) -> &str {
    let before_results = full_plain.split("Stored Results Summary").next().unwrap_or(full_plain);
    match before_results.split_once("Statistical and Mathematical Methods") {
        Some((_, after_heading)) => after_heading,
        None => before_results,
    }
}

// ---------------------------------------------------------------------------
// Universal honesty checks applied to EVERY generated case
// ---------------------------------------------------------------------------

pub(super) fn check_universal_honesty(case_label: &str, sheet: &ResultSheet, reports: &RenderedReports, violations: &mut Vec<String>) {
    // 1. Canonical testkit metamorphic oracle on BOTH FullReport and Methods scopes.
    for (scope_name, text) in [("full", &reports.full_plain), ("methods", &reports.methods_plain)] {
        for v in check_methods_report_honesty(sheet, text) {
            violations.push(format!("[{case_label}][{scope_name}][oracle:{}] {}", v.code, v.detail));
        }

        // Clean-room brand hygiene (uses shared common helper so no brand literals live here).
        crate::common::assert_clean_room_prose(text);

        // Never leak Rust Debug formatting of internal enums/types into user-facing prose.
        for leak in ["SheetId(", "InfoConstant {", "ResultScalar {", "ColumnTitleValue {", "WeightingScheme::", "Some("] {
            if text.contains(leak) {
                violations.push(format!("[{case_label}][{scope_name}][debug_leak] leaked `{leak}` in prose"));
            }
        }

        // Non-empty output.
        if text.trim().is_empty() {
            violations.push(format!("[{case_label}][{scope_name}][empty_report] generated empty methods report"));
        }
    }

    // 2. Status & staleness honesty across both scopes.
    match &sheet.status {
        ResultStatus::Failed { .. } => {
            for (scope_name, text) in [("full", &reports.full_plain), ("methods", &reports.methods_plain)] {
                let lower = text.to_ascii_lowercase();
                if !(lower.contains("failed") || lower.contains("did not complete") || lower.contains("could not")) {
                    violations.push(format!("[{case_label}][{scope_name}][status_failed] Failed result did not disclose failure"));
                }
            }
            let methods_lower = reports.methods_plain.to_ascii_lowercase();
            if methods_lower.contains("was performed") || methods_lower.contains("were performed") || methods_lower.contains("were computed") {
                violations.push(format!(
                    "[{case_label}][methods][status_failed] Failed methods report falsely claims analysis was performed/computed:\n{}",
                    reports.methods_plain
                ));
            }
        }
        ResultStatus::Dirty => {
            for (scope_name, text) in [("full", &reports.full_plain), ("methods", &reports.methods_plain)] {
                let lower = text.to_ascii_lowercase();
                let discloses_stale = lower.contains("dirty")
                    || lower.contains("pending recalculation")
                    || lower.contains("out of date")
                    || lower.contains("outdated")
                    || lower.contains("stale");
                if !discloses_stale {
                    violations.push(format!(
                        "[{case_label}][{scope_name}][status_dirty] Dirty result sheet failed to disclose out-of-date/pending recalculation status"
                    ));
                }
            }
        }
        ResultStatus::Imported => {
            for (scope_name, text) in [("full", &reports.full_plain), ("methods", &reports.methods_plain)] {
                let lower = text.to_ascii_lowercase();
                if !(lower.contains("imported") || lower.contains("snapshot")) {
                    violations.push(format!("[{case_label}][{scope_name}][status_imported] Imported sheet did not disclose imported provenance"));
                }
            }
        }
        ResultStatus::ImportedStale => {
            for (scope_name, text) in [("full", &reports.full_plain), ("methods", &reports.methods_plain)] {
                let lower = text.to_ascii_lowercase();
                if !lower.contains("stale") {
                    violations.push(format!("[{case_label}][{scope_name}][status_imported_stale] ImportedStale sheet did not disclose staleness"));
                }
            }
        }
        ResultStatus::FrozenStale => {
            let lower = reports.full_plain.to_ascii_lowercase();
            if !(lower.contains("frozen") && (lower.contains("changed") || lower.contains("stale"))) {
                violations.push(format!("[{case_label}][full][status_frozen_stale] FrozenStale sheet did not disclose staleness"));
            }
        }
        ResultStatus::UpToDate => {}
    }

    // 3. Confidence-level / alpha honesty for UpToDate sheets with non-default confidence level.
    if sheet.status == ResultStatus::UpToDate {
        let pct = sheet.analysis.confidence_level.percent();
        let is_non_default = (pct - 95.0).abs() > 1e-6;
        let omits_ci_in_lead = matches!(&sheet.analysis.kind, AnalysisKind::Transform(_))
            || matches!(
                &sheet.analysis.kind,
                AnalysisKind::NonlinearRegression(nl)
                    if nl.method == curvebook_doc::FitMethod::RobustCauchy || nl.plot_function_only || nl.plot_distribution.is_some()
            );
        if is_non_default && !omits_ci_in_lead {
            let pct_s = format!("{}%", curvebook_math::format_exact_float(pct));
            for (scope_name, text) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
                if !text.contains(&pct_s) {
                    violations
                        .push(format!("[{case_label}][{scope_name}][confidence_level] configured {pct_s} CI not stated in methods prose:\n{text}"));
                }
                if text.contains("95% confidence") || text.contains("95% limits") {
                    violations
                        .push(format!("[{case_label}][{scope_name}][confidence_level] falsely states 95% when configured for {pct_s}:\n{text}"));
                }
            }
        }
    }
}

pub(super) fn push_if_missing(violations: &mut Vec<String>, case_label: &str, scope: &str, text: &str, needle: &str, reason: &str) {
    if !text.contains(needle) {
        violations.push(format!("[{case_label}][{scope}] {reason}: expected `{needle}` in:\n{text}"));
    }
}

pub(super) fn push_if_present(violations: &mut Vec<String>, case_label: &str, scope: &str, text: &str, forbidden: &str, reason: &str) {
    if text.contains(forbidden) {
        violations.push(format!("[{case_label}][{scope}] {reason}: unexpected `{forbidden}` in:\n{text}"));
    }
}

pub(super) fn tab_by_id<'a>(sheet: &'a ResultSheet, id: &str) -> Option<&'a ResultTab> {
    sheet.tabs.iter().find(|t| t.id == id)
}

pub(super) fn tab_has_text_cell(tab: &ResultTab, needle: &str) -> bool {
    tab.rows.iter().any(|row| row.iter().any(|c| matches!(c, ResultCell::Text(t) if t.contains(needle))))
}

pub(super) fn tab_has_any_ci_cell(tab: &ResultTab) -> bool {
    tab.rows.iter().any(|row| row.iter().any(|c| matches!(c, ResultCell::ConfidenceInterval { .. })))
}

pub(super) fn tab_has_footnote_containing(tab: &ResultTab, needle: &str) -> bool {
    tab.footnotes.iter().any(|f| f.to_ascii_lowercase().contains(&needle.to_ascii_lowercase()))
}

pub(super) fn tab_col_texts<'a>(tab: &'a ResultTab, header: &str) -> Vec<&'a str> {
    let Some(idx) = tab.column_headers.iter().position(|h| h == header) else {
        return Vec::new();
    };
    tab.rows
        .iter()
        .filter_map(|row| match row.get(idx) {
            Some(ResultCell::Text(s)) => Some(s.trim()),
            _ => None,
        })
        .collect()
}

pub(super) fn scene_text_strings(scene: &ChartScene) -> Vec<String> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect()
}

pub(super) fn scene_has_error_bars(scene: &ChartScene) -> bool {
    scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars"))
}

pub(super) fn compile_session_graph(session: &Session, graph_id: &str) -> (GraphSheet, ChartScene) {
    let doc = session.document();
    let gs = doc.graph_sheet(&SheetId::new(graph_id)).unwrap_or_else(|| panic!("missing graph `{graph_id}`")).clone();
    let scene = compile_graph(&gs, doc).unwrap_or_else(|e| panic!("compile_graph(`{graph_id}`) failed: {e}"));
    (gs, scene)
}

pub(super) fn assert_no_violations(suite: &str, violations: &[String]) {
    if !violations.is_empty() {
        panic!("{suite}: found {} honest-methods violation(s):\n\n{}", violations.len(), violations.join("\n---\n"));
    }
}

// ---------------------------------------------------------------------------
// Shared synthetic DataSheet builders (deterministic, realistic, fast)
// ---------------------------------------------------------------------------

pub(super) fn build_nested_sheet(id: &str, title: &str, unit_prefix: &str, rep_prefix: &str, group_units: &[(&str, &[&[f64]])]) -> DataSheet {
    let n_groups = group_units.len().max(1);
    let max_units = group_units.iter().map(|(_, us)| us.len()).max().unwrap_or(1).max(1);
    let max_reps = group_units.iter().flat_map(|(_, us)| us.iter().map(|r| r.len())).max().unwrap_or(1).max(1);
    let mut table = NestedTable::new(n_groups, max_units, max_reps).expect("nested table");
    for (r, title) in table.row_titles.iter_mut().enumerate() {
        *title = format!("{rep_prefix} {}", r + 1);
    }
    for (group, (g_title, units)) in table.groups.iter_mut().zip(group_units.iter()) {
        group.title = (*g_title).to_owned();
        for (u, sub_title) in group.subcolumn_titles.iter_mut().enumerate() {
            *sub_title = format!("{unit_prefix} {}", u + 1);
        }
        for (u_idx, reps) in units.iter().enumerate() {
            for (r_idx, &val) in reps.iter().enumerate() {
                group.cells[r_idx][u_idx] = Cell::number(val);
            }
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Nested(table)).expect("nested sheet")
}

pub(super) fn build_mv_sheet(id: &str, title: &str, cols: &[(&str, Option<VariableRole>, Vec<Cell>)]) -> DataSheet {
    let nrows = cols.iter().map(|(_, _, c)| c.len()).max().unwrap_or(1).max(1);
    let mut table = MultipleVariablesTable::new(cols.len().max(1), nrows).expect("mv table");
    for (r, rt) in table.row_titles.iter_mut().enumerate() {
        *rt = format!("Obs_{}", r + 1);
    }
    for (var, (name, role, cells)) in table.variables.iter_mut().zip(cols.iter()) {
        var.title = (*name).to_owned();
        if let Some(r) = role {
            var.lock_role(*r);
        }
        for (r, cell) in cells.iter().enumerate() {
            var.cells[r] = cell.clone();
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::MultipleVariables(table)).expect("mv sheet")
}

pub(super) fn build_presummarized_xy(id: &str, title: &str, mode: SubcolumnMode, xs: &[f64], rows: &[Vec<f64>]) -> DataSheet {
    let mut xy = XyTable::new(mode, 1, xs.len().max(1)).expect("xy presummarized");
    xy.x_title = String::from("Dose");
    xy.data_sets[0].title = String::from("Response");
    for (r, &x) in xs.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        if let Some(vals) = rows.get(r) {
            for (s, &v) in vals.iter().enumerate() {
                if s < xy.data_sets[0].cells[r].len() {
                    xy.data_sets[0].cells[r][s] = Cell::number(v);
                }
            }
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Xy(xy)).expect("xy presummarized sheet")
}

pub(super) fn build_presummarized_col(id: &str, title: &str, mode: SubcolumnMode, cols: &[(&str, &[f64])]) -> DataSheet {
    let mut tbl = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, mode, cols.len().max(1), 1).expect("col presummarized");
    for (c, (name, vals)) in cols.iter().enumerate() {
        tbl.data_sets[c].title = (*name).to_owned();
        for (s, &v) in vals.iter().enumerate() {
            if s < tbl.data_sets[c].cells[0].len() {
                tbl.data_sets[c].cells[0][s] = Cell::number(v);
            }
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Column(tbl)).expect("col presummarized sheet")
}

pub(super) fn build_grouped_sheet_simple(id: &str, title: &str, row_titles: &[&str], cols: &[(&str, &[&[f64]])]) -> DataSheet {
    let max_reps = cols.iter().flat_map(|(_, rs)| rs.iter().map(|r| r.len())).max().unwrap_or(1).max(1);
    let nrows = row_titles.len().max(1);
    let mut tbl = GroupedTable::new(SubcolumnMode::RawReplicates(max_reps), cols.len().max(1), nrows).expect("grouped table");
    for (r, &rt) in row_titles.iter().enumerate() {
        tbl.row_titles[r] = rt.to_owned();
    }
    for (c, (ct, rows)) in cols.iter().enumerate() {
        tbl.data_sets[c].title = (*ct).to_owned();
        for (r, vals) in rows.iter().enumerate() {
            for (s, &v) in vals.iter().enumerate() {
                tbl.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Grouped(tbl)).expect("grouped sheet")
}

pub(super) fn doc_session(title: &str, sheets: Vec<DataSheet>) -> Session {
    session_with(title, sheets)
}

pub(super) fn make_imported_snapshot_doc(stale: bool) -> (ProjectDocument, SheetId) {
    let mut doc = ProjectDocument::new("Imported Snapshot Guard").expect("doc");
    let ds = build_mv_sheet(
        "mv-imp",
        "Imported Source",
        &[
            ("X", None, vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)]),
            ("Y", None, vec![Cell::number(2.0), Cell::number(4.0), Cell::number(6.0)]),
        ],
    );
    doc.add_data_sheet(ds).expect("add ds");
    let spec = AnalysisSpec::new_imported_snapshot("res-imp", Some(SheetId::new("mv-imp")), "Nonlinear fit (4PL)").expect("spec");
    let mut rs = ResultSheet::new_imported(spec, "pzfx", "Nonlinear fit (4PL)", "Preserved external analysis sheet").expect("rs");
    if stale {
        rs.status = ResultStatus::ImportedStale;
    }
    let sid = rs.id.clone();
    doc.add_result_sheet(rs).expect("add rs");
    (doc, sid)
}

#[test]
fn honest_models_analysis_kind_ownership_manifest_is_exhaustive() {
    // Spot-check that our exhaustive compile-time partition classifies owned variants cleanly.
    let owned_samples: [AnalysisKind; 13] = [
        AnalysisKind::NonlinearRegression(Box::new(curvebook_doc::NonlinearFitSpec::new("straight_line"))),
        AnalysisKind::LinearRegression(curvebook_doc::LinearRegressionSpec::default()),
        AnalysisKind::SimpleLogisticRegression(curvebook_doc::SimpleLogisticSpec::default()),
        AnalysisKind::BlandAltman(curvebook_doc::BlandAltmanSpec::default()),
        AnalysisKind::PassingBablok(curvebook_doc::PassingBablokSpec::default()),
        AnalysisKind::FitSplineLowess(curvebook_doc::SplineLowessSpec::default()),
        AnalysisKind::GeneralizedLinearModel(curvebook_doc::GlmSpec::default()),
        AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }),
        AnalysisKind::AreaUnderCurve(curvebook_doc::AreaUnderCurveSpec::default()),
        AnalysisKind::CurveCalculus(curvebook_doc::CurveCalculusSpec::default()),
        AnalysisKind::FractionOfTotal(curvebook_doc::FractionOfTotalSpec::default()),
        AnalysisKind::RowStatistics(curvebook_doc::RowStatisticsSpec::default()),
        AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::Transpose { swap_row_and_column_titles: true }),
    ];
    for sample in &owned_samples {
        assert_eq!(analysis_kind_owner(sample), GuardOwner::ModelsGuard);
    }
    assert_eq!(
        analysis_kind_owner(&AnalysisKind::ImportedSnapshot(curvebook_doc::ImportedSnapshotSpec::default())),
        GuardOwner::SharedStatusSnapshot
    );
}

#[test]
fn honest_models_seeded_multiformat_randomized_sweep() {
    use curvebook_doc::{
        AreaUnderCurveSpec, BlandAltmanSpec, ConfidenceLevel, CorrelationMethod, CurveCalculusOp, CurveCalculusSpec, FractionDenominator,
        FractionOfTotalSpec, GlmFamily, GlmSpec, LinearRegressionSpec, MultivariateSpec, PassingBablokSpec, ProportionCiMethod, RowStatisticsSpec,
        RowSummaryKind, SplineLowessMethod, SplineLowessSpec, TransformAnalysisSpec,
    };

    let mut rng = SeededGen::new(0x5345_4544);
    let xs: Vec<f64> = (1..=12).map(|i| i as f64).collect();
    let y1: Vec<f64> = xs.iter().map(|&x| 4.0 + 1.8 * x + rng.jitter(0.4)).collect();
    let y2: Vec<f64> = xs.iter().map(|&x| 3.5 + 1.9 * x + rng.jitter(0.4)).collect();
    let ds_xy = crate::common::xy_sheet("xy-rand", "Seeded XY", "X", &xs, &[("M1", &y1), ("M2", &y2)]);
    let ds_grp = build_grouped_sheet_simple(
        "grp-rand",
        "Seeded Grouped",
        &["R1", "R2", "R3"],
        &[("G1", &[&[10.0, 11.2, 12.4], &[20.1, 21.3, 22.0], &[30.2, 31.1, 32.5]])],
    );
    let ds_mv = build_mv_sheet(
        "mv-rand",
        "Seeded MV",
        &[
            ("Y", None, y1.iter().map(|&v| Cell::number(v)).collect()),
            ("X1", None, xs.iter().map(|&v| Cell::number(v)).collect()),
            ("X2", None, y2.iter().map(|&v| Cell::number(v * 0.3 + rng.jitter(0.8))).collect()),
        ],
    );
    let mut session = doc_session("Seeded Sweep", vec![ds_xy, ds_grp, ds_mv]);
    let mut violations = Vec::new();

    let confs = [90.0_f64, 95.0, 99.0];
    let formats = ["plain", "markdown", "latex"];
    let scopes = ["full", "methods"];

    let pool: Vec<(&str, &str, AnalysisKind)> = vec![
        ("rand-lin", "xy-rand", AnalysisKind::LinearRegression(LinearRegressionSpec::default())),
        ("rand-dem", "xy-rand", AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii: true, ..Default::default() })),
        (
            "rand-ba",
            "xy-rand",
            AnalysisKind::BlandAltman(BlandAltmanSpec {
                column_a: 0,
                column_b: 1,
                percent_difference: true,
                xy_compare_x_vs_y: Some(false),
                ..Default::default()
            }),
        ),
        ("rand-pb", "xy-rand", AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })),
        ("rand-sp", "xy-rand", AnalysisKind::FitSplineLowess(SplineLowessSpec { method: SplineLowessMethod::AkimaSubspline, ..Default::default() })),
        (
            "rand-glm",
            "mv-rand",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1, 2],
                ..Default::default()
            }),
        ),
        (
            "rand-corr",
            "mv-rand",
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::KendallTauB) }),
        ),
        ("rand-auc", "xy-rand", AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default())),
        ("rand-cc", "xy-rand", AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::FirstDerivative })),
        (
            "rand-fot",
            "xy-rand",
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec {
                denominator: FractionDenominator::ColumnTotal,
                output_percent: true,
                ci_method: ProportionCiMethod::None,
            }),
        ),
        ("rand-rs", "grp-rand", AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MeanCi, upper_percentile: None })),
        ("rand-tr", "xy-rand", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false })),
    ];

    for (idx, (base_id, src, kind)) in pool.into_iter().enumerate() {
        let conf = *rng.pick(&confs);
        let stars = (rng.next_u64() & 1) == 1;
        let id = format!("{base_id}-{idx}");
        let mut spec = AnalysisSpec::new(&id, src, kind).expect("rand spec");
        spec.confidence_level = ConfidenceLevel::from_percent(conf).expect("conf");
        spec.show_significance_stars = stars;
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, &id);
        check_universal_honesty(&id, &sheet, &reports, &mut violations);

        let fmt = *rng.pick(&formats);
        let scope = *rng.pick(&scopes);
        let rendered = exec_report(&mut session, &id, fmt, scope);
        for v in check_methods_report_honesty(&sheet, &rendered) {
            violations.push(format!("[{id}][{fmt}/{scope}][oracle:{}] {}", v.code, v.detail));
        }
    }

    assert_no_violations("honest_models_seeded_multiformat_sweep", &violations);
}

#[test]
fn honest_models_round2_power_categorical_freq_survival_cmh() {
    use curvebook_doc::{
        CmhSpec, ContingencyMethod, ContingencySpec, ContingencyTable, CoxTieMethod, FormulaTerm, FrequencyBinningRule, FrequencyDistributionSpec,
        ModelFormulaSpec, MultiplicityMethod, MultiplicitySpec, PowerAnalysisSpec, PowerEffectSpec, PowerOneSidedDirection, PowerSolveTarget,
        PowerTailMode, PowerTestFamily, RegressionCiMethod, SurvivalAnalysisSpec, SurvivalTable, TwoProportionsMethod,
    };

    // 1. Contingency tables: (a) 3x2 with empty row -> reduces to 2x2; (b) 2x2 McNemar with zero row margin; (c) 3x2 R x 2 Cochran-Armitage; (d) Fleiss 3x3.
    let mut ct_empty_row = ContingencyTable::new(2, 3).expect("ct 3x2");
    ct_empty_row.data_sets[0].cells[0][0] = Cell::number(18.0);
    ct_empty_row.data_sets[1].cells[0][0] = Cell::number(6.0);
    ct_empty_row.data_sets[0].cells[1][0] = Cell::number(7.0);
    ct_empty_row.data_sets[1].cells[1][0] = Cell::number(19.0);
    ct_empty_row.data_sets[0].cells[2][0] = Cell::number(0.0);
    ct_empty_row.data_sets[1].cells[2][0] = Cell::number(0.0);
    let ds_ct_empty = DataSheet::new("ct-r2-empty-row", "CT Empty Row", TableArchetype::Contingency(ct_empty_row)).expect("ds");

    let mut ct_mcnemar_z = ContingencyTable::new(2, 2).expect("ct 2x2");
    ct_mcnemar_z.data_sets[0].cells[0][0] = Cell::number(0.0);
    ct_mcnemar_z.data_sets[1].cells[0][0] = Cell::number(0.0);
    ct_mcnemar_z.data_sets[0].cells[1][0] = Cell::number(6.0);
    ct_mcnemar_z.data_sets[1].cells[1][0] = Cell::number(14.0);
    let ds_ct_mcn_z = DataSheet::new("ct-r2-mcn-z", "CT McNemar Zero", TableArchetype::Contingency(ct_mcnemar_z)).expect("ds");

    let mut ct_ca_r2 = ContingencyTable::new(2, 3).expect("ct 3x2");
    for (r, (a, b)) in [(2.0, 18.0), (8.0, 12.0), (15.0, 5.0)].into_iter().enumerate() {
        ct_ca_r2.data_sets[0].cells[r][0] = Cell::number(a);
        ct_ca_r2.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds_ct_ca_r2 = DataSheet::new("ct-r2-ca", "CT CA Rx2", TableArchetype::Contingency(ct_ca_r2)).expect("ds");

    let mut ct_fleiss = ContingencyTable::new(3, 4).expect("ct fleiss");
    for (r, row) in [[5.0, 0.0, 0.0], [0.0, 4.0, 1.0], [0.0, 0.0, 5.0], [4.0, 1.0, 0.0]].into_iter().enumerate() {
        for (c, v) in row.into_iter().enumerate() {
            ct_fleiss.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds_ct_fleiss = DataSheet::new("ct-r2-fleiss", "CT Fleiss", TableArchetype::Contingency(ct_fleiss)).expect("ds");

    // 2. Column tables: constant data for FrequencyDistribution + large magnitude close values for fp-precision bin reduction.
    let ds_col_const = crate::common::col_sheet("col-r2-const", "Const", &[("A", &[5.0, 5.0, 5.0, 5.0, 5.0])]);
    let base = 1.0e16_f64;
    let ds_col_fp = crate::common::col_sheet(
        "col-r2-fp",
        "FP Prec",
        &[("Huge", &[base, base, base, base + 2.0, base + 2.0, base + 2.0, base + 2.0, base + 2.0, base + 4.0, base + 4.0, base + 4.0, base + 4.0])],
    );

    // 3. Survival 3-cohort table (for KM omnibus-off + pairwise) and MV tables (paired multi-status KM, Cox formula & <3 events, 1-stratum CMH).
    let mut surv3 = SurvivalTable::new(3, 6).expect("surv3");
    for (c, cohort) in surv3.cohorts.iter_mut().enumerate() {
        cohort.title = format!("Arm{}", c + 1);
    }
    for (r, time_cell) in surv3.times.iter_mut().enumerate() {
        *time_cell = Cell::number((r + 1) as f64);
        for (c, cohort) in surv3.cohorts.iter_mut().enumerate() {
            cohort.cells[r][0] = Cell::number(if (r + c) % 2 == 0 { 1.0 } else { 0.0 });
        }
    }
    let ds_surv3 = DataSheet::new("surv-r2-3", "Surv 3", TableArchetype::Survival(surv3)).expect("ds");

    let ds_mv_cox = build_mv_sheet(
        "mv-r2-cox",
        "MV Cox",
        &[
            ("Time", Some(VariableRole::Continuous), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].into_iter().map(Cell::number).collect()),
            ("EventFew", Some(VariableRole::Continuous), [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0].into_iter().map(Cell::number).collect()),
            ("EventAll", Some(VariableRole::Continuous), [1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0].into_iter().map(Cell::number).collect()),
            ("Dose", Some(VariableRole::Continuous), [0.1, 0.4, 0.2, 0.8, 0.5, 1.1, 0.9, 1.5].into_iter().map(Cell::number).collect()),
            ("Age", Some(VariableRole::Continuous), [40.0, 55.0, 48.0, 62.0, 50.0, 68.0, 58.0, 72.0].into_iter().map(Cell::number).collect()),
            ("EventSep", Some(VariableRole::Continuous), [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0].into_iter().map(Cell::number).collect()),
            ("SepPred", Some(VariableRole::Continuous), [10.0, 10.0, 10.0, 10.0, 0.0, 0.0, 0.0, 0.0].into_iter().map(Cell::number).collect()),
        ],
    );

    let ds_mv_cmh1 = build_mv_sheet(
        "mv-r2-cmh1",
        "MV CMH 1 Stratum",
        &[
            ("Exp", Some(VariableRole::Categorical), ["Yes", "Yes", "No", "No"].into_iter().map(|s| Cell::text(s.to_owned())).collect()),
            ("Out", Some(VariableRole::Categorical), ["Pos", "Neg", "Pos", "Neg"].into_iter().map(|s| Cell::text(s.to_owned())).collect()),
            ("Stratum", Some(VariableRole::Categorical), ["S1", "S1", "S1", "S1"].into_iter().map(|s| Cell::text(s.to_owned())).collect()),
            ("Count", Some(VariableRole::Continuous), [0.0, 12.0, 8.0, 10.0].into_iter().map(Cell::number).collect()),
        ],
    );

    let ds_mv_cox_2ev = build_mv_sheet(
        "mv-r4-cox-2ev",
        "MV Cox Converged 2 Events",
        &[
            ("Time", Some(VariableRole::Continuous), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0].into_iter().map(Cell::number).collect()),
            ("Event", Some(VariableRole::Continuous), [0.0, 1.0, 0.0, 1.0, 0.0, 0.0].into_iter().map(Cell::number).collect()),
            ("X", Some(VariableRole::Continuous), [0.0, 1.0, 2.0, 1.0, 0.0, 2.0].into_iter().map(Cell::number).collect()),
        ],
    );

    let mut session = doc_session(
        "Round2 Core Guards",
        vec![ds_ct_empty, ds_ct_mcn_z, ds_ct_ca_r2, ds_ct_fleiss, ds_col_const, ds_col_fp, ds_surv3, ds_mv_cox, ds_mv_cox_2ev, ds_mv_cmh1],
    );
    let mut violations = Vec::new();

    // F64b: Power TwoProportions CohensH+CC, Standardized+PooledNull, OneWayAnova inferred k, OneSided Gelman-Carlin two-sided disclosure.
    let pw_h_cc = AnalysisSpec::new(
        "pw-r2-h-cc",
        "col-r2-const",
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
            family: PowerTestFamily::TwoProportions,
            solve_target: PowerSolveTarget::Power,
            two_proportions_mode: TwoProportionsMethod::CohensH,
            continuity_correction: true,
            sample_size: Some(40.0),
            effect: PowerEffectSpec::Standardized(0.4),
            ..Default::default()
        }),
    )
    .expect("pw_h_cc");
    let s1 = exec_spec(&mut session, &pw_h_cc);
    let r1 = fetch_plain_reports(&mut session, "pw-r2-h-cc");
    check_universal_honesty("pw-r2-h-cc", &s1, &r1, &mut violations);
    push_if_present(
        &mut violations,
        "pw-r2-h-cc",
        "methods",
        &r1.methods_plain,
        "continuity correction",
        "F64b CohensH must not claim continuity correction",
    );
    push_if_missing(&mut violations, "pw-r2-h-cc", "methods", &r1.methods_plain, "uncorrected arcsine Cohen's h", "F64b CohensH wording");

    let pw_std_pool = AnalysisSpec::new(
        "pw-r2-std-pool",
        "col-r2-const",
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
            family: PowerTestFamily::TwoProportions,
            solve_target: PowerSolveTarget::Power,
            two_proportions_mode: TwoProportionsMethod::PooledNullUnpooledAlt,
            continuity_correction: true,
            sample_size: Some(40.0),
            effect: PowerEffectSpec::Standardized(0.4),
            ..Default::default()
        }),
    )
    .expect("pw_std_pool");
    let s2 = exec_spec(&mut session, &pw_std_pool);
    let r2 = fetch_plain_reports(&mut session, "pw-r2-std-pool");
    check_universal_honesty("pw-r2-std-pool", &s2, &r2, &mut violations);
    push_if_present(
        &mut violations,
        "pw-r2-std-pool",
        "methods",
        &r2.methods_plain,
        "pooled null",
        "F64b Standardized(h) runs CohensH, not pooled null",
    );
    push_if_present(
        &mut violations,
        "pw-r2-std-pool",
        "methods",
        &r2.methods_plain,
        "continuity correction",
        "F64b Standardized(h) runs uncorrected CohensH",
    );

    let pw_anova_k = AnalysisSpec::new(
        "pw-r2-anova-k",
        "col-r2-const",
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
            family: PowerTestFamily::OneWayAnova,
            solve_target: PowerSolveTarget::Power,
            num_groups: None,
            sample_size: Some(15.0),
            effect: PowerEffectSpec::GroupMeansAndSd { means: vec![10.0, 12.0, 15.0, 18.0], within_sd: 4.0 },
            ..Default::default()
        }),
    )
    .expect("pw_anova_k");
    let s3 = exec_spec(&mut session, &pw_anova_k);
    let r3 = fetch_plain_reports(&mut session, "pw-r2-anova-k");
    check_universal_honesty("pw-r2-anova-k", &s3, &r3, &mut violations);
    push_if_missing(&mut violations, "pw-r2-anova-k", "methods", &r3.methods_plain, "k = 4 groups", "F64b ANOVA must infer k=4 from means");
    push_if_present(&mut violations, "pw-r2-anova-k", "methods", &r3.methods_plain, "k = unspecified", "F64b ANOVA must not say k = unspecified");

    let pw_1s_da = AnalysisSpec::new(
        "pw-r2-1s-da",
        "col-r2-const",
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::Power,
            tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
            sample_size: Some(30.0),
            effect: PowerEffectSpec::Standardized(0.5),
            assumed_true_effect: Some(0.5),
            assumed_true_effect_range: Some([0.3, 0.7]),
            ..Default::default()
        }),
    )
    .expect("pw_1s_da");
    let s4 = exec_spec(&mut session, &pw_1s_da);
    let r4 = fetch_plain_reports(&mut session, "pw-r2-1s-da");
    check_universal_honesty("pw-r2-1s-da", &s4, &r4, &mut violations);
    push_if_missing(
        &mut violations,
        "pw-r2-1s-da",
        "methods",
        &r4.methods_plain,
        "two-sided rejection threshold",
        "F64b OneSided design analysis must disclose two-sided",
    );

    // F65: Fleiss' Kappa must NOT claim nonexistent category-wise conditional kappa estimates!
    let fleiss_spec = AnalysisSpec::new(
        "ct-r2-fleiss-res",
        "ct-r2-fleiss",
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FleissKappa, ..Default::default() }),
    )
    .expect("fleiss");
    let sf = exec_spec(&mut session, &fleiss_spec);
    let rf = fetch_plain_reports(&mut session, "ct-r2-fleiss-res");
    check_universal_honesty("ct-r2-fleiss-res", &sf, &rf, &mut violations);
    push_if_present(
        &mut violations,
        "ct-r2-fleiss-res",
        "methods",
        &rf.methods_plain,
        "conditional kappa",
        "F65 Fleiss must not claim conditional kappas",
    );

    // F75a (Trigger A): 3x2 table with empty row reduces to 2x2 -> runs Yates & emits 2x2 ratios!
    let ct_yates_spec = AnalysisSpec::new(
        "ct-r2-yates-red",
        "ct-r2-empty-row",
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::PearsonChiSquare { yates_continuity: true },
            compute_odds_and_risk_ratios: true,
            ..Default::default()
        }),
    )
    .expect("yates");
    let sy = exec_spec(&mut session, &ct_yates_spec);
    let ry = fetch_plain_reports(&mut session, "ct-r2-yates-red");
    check_universal_honesty("ct-r2-yates-red", &sy, &ry, &mut violations);
    push_if_missing(&mut violations, "ct-r2-yates-red", "methods", &ry.methods_plain, "Yates", "F75a reduced 2x2 must report Yates");
    push_if_missing(&mut violations, "ct-r2-yates-red", "methods", &ry.methods_plain, "odds ratio", "F75a reduced 2x2 must report 2x2 ratios");

    // F75a (Trigger B): McNemar with zero row margin omits ratios/diagnostic metrics and Phi!
    let mcn_spec = AnalysisSpec::new(
        "ct-r2-mcn-res",
        "ct-r2-mcn-z",
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::McNemarPaired,
            compute_odds_and_risk_ratios: true,
            compute_sensitivity_specificity: true,
            compute_phi_and_cramers_v: true,
            ..Default::default()
        }),
    )
    .expect("mcn");
    let sm = exec_spec(&mut session, &mcn_spec);
    let rm = fetch_plain_reports(&mut session, "ct-r2-mcn-res");
    check_universal_honesty("ct-r2-mcn-res", &sm, &rm, &mut violations);
    push_if_present(&mut violations, "ct-r2-mcn-res", "methods", &rm.methods_plain, "Baptista-Pike", "F75a zero-margin McNemar omits ratios");
    push_if_present(&mut violations, "ct-r2-mcn-res", "methods", &rm.methods_plain, "quantified with phi", "F75a zero-margin McNemar omits Phi");
    push_if_missing(&mut violations, "ct-r2-mcn-res", "methods", &rm.methods_plain, "omitted", "F75a zero-margin McNemar discloses omission");

    // F80d: Cochran-Armitage R x 2 reports Z-test for ordered trend across rows!
    let ca_spec = AnalysisSpec::new(
        "ct-r2-ca-res",
        "ct-r2-ca",
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::CochranArmitageTrend, ..Default::default() }),
    )
    .expect("ca");
    let sca = exec_spec(&mut session, &ca_spec);
    let rca = fetch_plain_reports(&mut session, "ct-r2-ca-res");
    check_universal_honesty("ct-r2-ca-res", &sca, &rca, &mut violations);
    push_if_missing(&mut violations, "ct-r2-ca-res", "methods", &rca.methods_plain, "Z-test for ordered trend across rows", "F80d Rx2 CA wording");

    // F76b: FrequencyDistribution constant data skips Gaussian overlay; fp-precision bin reduction disclosed!
    let fd_const = AnalysisSpec::new(
        "fd-r2-const",
        "col-r2-const",
        AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::AutoFreedmanDiaconis,
            overlay_gaussian: true,
            ..Default::default()
        }),
    )
    .expect("fd const");
    let sfd = exec_spec(&mut session, &fd_const);
    let rfd = fetch_plain_reports(&mut session, "fd-r2-const");
    check_universal_honesty("fd-r2-const", &sfd, &rfd, &mut violations);
    push_if_present(
        &mut violations,
        "fd-r2-const",
        "methods",
        &rfd.methods_plain,
        "was overlaid",
        "F76b constant data must not claim Gaussian was overlaid",
    );
    push_if_missing(
        &mut violations,
        "fd-r2-const",
        "methods",
        &rfd.methods_plain,
        "omitted because n < 2 or sample SD equaled zero",
        "F76b omitted Gaussian",
    );

    let fd_fp = AnalysisSpec::new(
        "fd-r2-fp",
        "col-r2-fp",
        AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::AutoSturges,
            overlay_gaussian: false,
            ..Default::default()
        }),
    )
    .expect("fd fp");
    let sfp = exec_spec(&mut session, &fd_fp);
    let rfp = fetch_plain_reports(&mut session, "fd-r2-fp");
    check_universal_honesty("fd-r2-fp", &sfp, &rfp, &mut violations);
    assert!(
        sfp.checklist.iter().any(|c| c.explanation.contains("Floating-point resolution")),
        "fd-r2-fp fixture must trigger floating-point bin reduction: {:?}",
        sfp.checklist
    );
    push_if_missing(&mut violations, "fd-r2-fp", "methods", &rfp.methods_plain, "floating-point precision", "F76b fp-precision bin reduction");

    // F78a (KM k>=3 with omnibus tests off): must NOT say "without inter-cohort hypothesis testing" before pairwise log-rank!
    let km_omni_off = AnalysisSpec::new(
        "km-r2-omni-off",
        "surv-r2-3",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: false,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..Default::default() },
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )
    .expect("km");
    let skm = exec_spec(&mut session, &km_omni_off);
    let rkm = fetch_plain_reports(&mut session, "km-r2-omni-off");
    check_universal_honesty("km-r2-omni-off", &skm, &rkm, &mut violations);
    push_if_present(
        &mut violations,
        "km-r2-omni-off",
        "methods",
        &rkm.methods_plain,
        "without inter-cohort hypothesis testing",
        "F78a KM self-contradiction",
    );
    push_if_missing(
        &mut violations,
        "km-r2-omni-off",
        "methods",
        &rkm.methods_plain,
        "without omnibus inter-cohort tests",
        "F78a KM omnibus-off wording",
    );

    // F71b: Dirty paired multi-status KM with Bonferroni must NOT claim pairwise log-rank comparisons ran!
    let mut dirty_doc = session.document().clone();
    let km_paired_dirty = AnalysisSpec::new(
        "km-r2-paired-dirty",
        "mv-r2-cox",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..Default::default() },
            mv_time_column: Some(0),
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: vec![1, 2],
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )
    .expect("km paired dirty");
    dirty_doc.add_result_sheet(ResultSheet::new(km_paired_dirty).expect("rs")).expect("add");
    let mut dirty_sess = Session::from_document(dirty_doc);
    let km_pd_txt = exec_report(&mut dirty_sess, "km-r2-paired-dirty", "plain", "methods");
    push_if_present(
        &mut violations,
        "km-r2-paired-dirty",
        "methods",
        &km_pd_txt,
        "Bonferroni",
        "F71b Dirty paired multi-status KM must not claim Bonferroni",
    );
    push_if_missing(&mut violations, "km-r2-paired-dirty", "methods", &km_pd_txt, "paired rather than independent cohorts", "F71b paired disclosure");

    // F78a (Cox PH): empty predictor_columns + formula resolves predictors (never `()`), and < 3 events omits Schoenfeld!
    let cox_formula_few = AnalysisSpec::new(
        "cox-r2-formula-few",
        "mv-r2-cox",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1, // only 2 events -> Schoenfeld omitted!
            predictor_columns: Vec::new(),
            reference_levels: Vec::new(),
            tie_method: CoxTieMethod::Efron,
            formula: Some(ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(3), FormulaTerm::Main(4)] }),
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
        }),
    )
    .expect("cox");
    let scox = exec_spec(&mut session, &cox_formula_few);
    let rcox = fetch_plain_reports(&mut session, "cox-r2-formula-few");
    check_universal_honesty("cox-r2-formula-few", &scox, &rcox, &mut violations);
    push_if_present(
        &mut violations,
        "cox-r2-formula-few",
        "methods",
        &rcox.methods_plain,
        "predictors ()",
        "F78a Cox formula must resolve predictor names",
    );
    push_if_missing(
        &mut violations,
        "cox-r2-formula-few",
        "methods",
        &rcox.methods_plain,
        "predictors (Dose, Age)",
        "F78a Cox formula predictor names",
    );
    push_if_missing(
        &mut violations,
        "cox-r2-formula-few",
        "methods",
        &rcox.methods_plain,
        "Schoenfeld proportional-hazards residual tests were omitted",
        "F78a Cox <3 events omits Schoenfeld",
    );

    // F78a (Cox PH Wald CI on monotone-likelihood / separated data): must disclose non-convergence / separation!
    let cox_sep_wald = AnalysisSpec::new(
        "cox-r2-sep-wald",
        "mv-r2-cox",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 5,
            predictor_columns: vec![6],
            reference_levels: Vec::new(),
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
        }),
    )
    .expect("cox sep");
    let scox_sep = exec_spec(&mut session, &cox_sep_wald);
    let rcox_sep = fetch_plain_reports(&mut session, "cox-r2-sep-wald");
    check_universal_honesty("cox-r2-sep-wald", &scox_sep, &rcox_sep, &mut violations);
    assert!(
        scox_sep.scalars.iter().any(|sc| sc.key == "Converged" && sc.value == 0.0),
        "cox-r2-sep-wald fixture must trigger Cox non-convergence/separation"
    );
    push_if_missing(
        &mut violations,
        "cox-r2-sep-wald",
        "methods",
        &rcox_sep.methods_plain,
        "did not converge",
        "F78a Wald Cox non-convergence must be disclosed",
    );
    push_if_present(
        &mut violations,
        "cox-r2-sep-wald",
        "methods",
        &rcox_sep.methods_plain,
        "hazard ratios with confidence intervals",
        "F78a non-converged Cox must not claim HR CIs were reported",
    );
    push_if_present(
        &mut violations,
        "cox-r2-sep-wald",
        "methods",
        &rcox_sep.methods_plain,
        "fewer than 3 events",
        "F82 separated Cox with 4 events must not blame fewer than 3 events for omitted Schoenfeld tests",
    );
    push_if_missing(
        &mut violations,
        "cox-r2-sep-wald",
        "methods",
        &rcox_sep.methods_plain,
        "covariance was non-estimable",
        "F82 separated Cox must attribute omitted Schoenfeld tests to non-convergence / non-estimable covariance",
    );

    // Round-4 F82 converse guard: converged 2-event Cox PH must attribute omitted Schoenfeld tests to `< 3 events`,
    // and must NOT falsely claim separation/non-convergence/non-estimable covariance!
    let cox_2ev_conv = AnalysisSpec::new(
        "cox-r4-2ev-conv",
        "mv-r4-cox-2ev",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            reference_levels: Vec::new(),
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
        }),
    )
    .expect("cox 2ev");
    let scox_2ev = exec_spec(&mut session, &cox_2ev_conv);
    let rcox_2ev = fetch_plain_reports(&mut session, "cox-r4-2ev-conv");
    check_universal_honesty("cox-r4-2ev-conv", &scox_2ev, &rcox_2ev, &mut violations);
    assert!(
        scox_2ev.scalars.iter().any(|sc| sc.key == "Converged" && sc.value == 1.0),
        "cox-r4-2ev-conv fixture must converge cleanly (Converged == 1.0)"
    );
    for (scope, txt) in [("full", methods_prose_only(&rcox_2ev.full_plain)), ("methods", rcox_2ev.methods_plain.as_str())] {
        push_if_missing(
            &mut violations,
            "cox-r4-2ev-conv",
            scope,
            txt,
            "fewer than 3 events",
            "F82 converged 2-event Cox must cite fewer than 3 events for omitted Schoenfeld tests",
        );
        push_if_present(
            &mut violations,
            "cox-r4-2ev-conv",
            scope,
            txt,
            "Separation or collinearity",
            "F82 converged 2-event Cox must not falsely claim separation/collinearity",
        );
        push_if_present(
            &mut violations,
            "cox-r4-2ev-conv",
            scope,
            txt,
            "did not converge",
            "F82 converged 2-event Cox must not falsely claim non-convergence",
        );
        push_if_present(
            &mut violations,
            "cox-r4-2ev-conv",
            scope,
            txt,
            "covariance was non-estimable",
            "F82 converged 2-event Cox must not falsely claim non-estimable covariance",
        );
    }

    // F80a: 1-stratum CMH with zero cell (common_or == 0) omits RBG CI and Breslow-Day-Tarone homogeneity test!
    let cmh1_spec = AnalysisSpec::new(
        "cmh-r2-1stratum",
        "mv-r2-cmh1",
        AnalysisKind::CochranMantelHaenszel(CmhSpec {
            continuity_correction: true,
            exposure_column: Some(0),
            outcome_column: Some(1),
            stratum_column: Some(2),
            count_column: Some(3),
        }),
    )
    .expect("cmh1");
    let scmh = exec_spec(&mut session, &cmh1_spec);
    let rcmh = fetch_plain_reports(&mut session, "cmh-r2-1stratum");
    check_universal_honesty("cmh-r2-1stratum", &scmh, &rcmh, &mut violations);
    push_if_missing(
        &mut violations,
        "cmh-r2-1stratum",
        "methods",
        &rcmh.methods_plain,
        "Breslow-Day-Tarone homogeneity test was omitted",
        "F80a 1-stratum CMH must disclose BDT omission",
    );
    push_if_missing(
        &mut violations,
        "cmh-r2-1stratum",
        "methods",
        &rcmh.methods_plain,
        "Robins-Breslow-Greenland confidence interval was omitted",
        "F80a zero-OR CMH must disclose RBG CI omission",
    );

    assert_no_violations("honest_models_round2_power_categorical_freq_survival_cmh", &violations);
}
