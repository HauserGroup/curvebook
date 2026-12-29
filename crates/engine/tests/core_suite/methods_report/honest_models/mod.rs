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
    for r in 0..max_reps {
        table.row_titles[r] = format!("{rep_prefix} {}", r + 1);
    }
    for (g_idx, (g_title, units)) in group_units.iter().enumerate() {
        table.groups[g_idx].title = (*g_title).to_owned();
        for u in 0..max_units {
            table.groups[g_idx].subcolumn_titles[u] = format!("{unit_prefix} {}", u + 1);
        }
        for (u_idx, reps) in units.iter().enumerate() {
            for (r_idx, &val) in reps.iter().enumerate() {
                table.groups[g_idx].cells[r_idx][u_idx] = Cell::number(val);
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
            AnalysisKind::BlandAltman(BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: true, xy_compare_x_vs_y: Some(false) }),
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
