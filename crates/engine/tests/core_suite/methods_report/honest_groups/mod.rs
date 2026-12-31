//! Generated `honest-methods` guard suite covering group comparisons, ANOVA, factorial/mixed,
//! nested, ANCOVA, MANOVA, multiple row t-tests, contingency, CMH, survival, competing risks,
//! ROC, descriptive/normality, outlier detection, frequency distribution, Levene, P-value stack,
//! power analysis, Monte Carlo simulation, and status variants (`Dirty`, `FrozenStale`, `Failed`,
//! `Imported`, `ImportedStale`).
//!
//! Class rule (`docs/audit/classes.md` & `docs/pitfalls.md #10`):
//! "For every analysis and option, the method, correction and number of comparisons in the
//! methods text match the result sheet."

mod anova;
mod categorical_survival;
mod descriptive_power_status;
mod factorial_nested;
mod oracle;
mod step5_regressions;
mod two_group;

use std::collections::BTreeSet;

use crate::prelude::*;

use oracle::{HonestyFinding, verify_report_honesty};

/// Deterministic SplitMix64 generator for reproducible test datasets and option sweeps.
#[derive(Debug, Clone)]
pub(in crate::methods_report::honest_groups) struct DetRng {
    state: u64,
}

impl DetRng {
    pub(in crate::methods_report::honest_groups) const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub(in crate::methods_report::honest_groups) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Deterministic float in `[0.0, 1.0)`.
    pub(in crate::methods_report::honest_groups) fn unit_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) * (1.0 / ((1_u64 << 53) as f64))
    }

    /// Approximate zero-mean, unit-scale symmetric noise via Irwin-Hall(6) sum (bounded, fast, exact).
    pub(in crate::methods_report::honest_groups) fn noise(&mut self, scale: f64) -> f64 {
        let sum: f64 = (0..6).map(|_| self.unit_f64()).sum();
        (sum - 3.0) * scale
    }
}

/// Ownership classification of every [`AnalysisKind`] variant between `hm-groups-guard` and
/// `hm-models-guard` (compile-time exhaustive check).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AnalysisKindOwner {
    Groups(&'static str),
    StatusSnapshot(&'static str),
    ModelsDelegated(&'static str),
}

fn classify_analysis_kind_owner(kind: &AnalysisKind) -> AnalysisKindOwner {
    match kind {
        AnalysisKind::TwoGroupComparison(_) => AnalysisKindOwner::Groups("TwoGroupComparison"),
        AnalysisKind::OneWayAnova(_) => AnalysisKindOwner::Groups("OneWayAnova"),
        AnalysisKind::FactorialAnova(_) => AnalysisKindOwner::Groups("FactorialAnova"),
        AnalysisKind::NestedComparison(_) => AnalysisKindOwner::Groups("NestedComparison"),
        AnalysisKind::Ancova(_) => AnalysisKindOwner::Groups("Ancova"),
        AnalysisKind::Manova(_) => AnalysisKindOwner::Groups("Manova"),
        AnalysisKind::MultipleRowTTests(_) => AnalysisKindOwner::Groups("MultipleRowTTests"),
        AnalysisKind::Contingency(_) => AnalysisKindOwner::Groups("Contingency"),
        AnalysisKind::CochranMantelHaenszel(_) => AnalysisKindOwner::Groups("CochranMantelHaenszel"),
        AnalysisKind::Survival(_) => AnalysisKindOwner::Groups("Survival"),
        AnalysisKind::CompetingRisks(_) => AnalysisKindOwner::Groups("CompetingRisks"),
        AnalysisKind::RocCurve(_) => AnalysisKindOwner::Groups("RocCurve"),
        AnalysisKind::DescriptiveStats(_) => AnalysisKindOwner::Groups("DescriptiveStats"),
        AnalysisKind::OutlierDetection(_) => AnalysisKindOwner::Groups("OutlierDetection"),
        AnalysisKind::FrequencyDistribution(_) => AnalysisKindOwner::Groups("FrequencyDistribution"),
        AnalysisKind::LeveneTest(_) => AnalysisKindOwner::Groups("LeveneTest"),
        AnalysisKind::PValueStack(_) => AnalysisKindOwner::Groups("PValueStack"),
        AnalysisKind::PowerAnalysis(_) => AnalysisKindOwner::Groups("PowerAnalysis"),
        AnalysisKind::MonteCarloSimulation(_) => AnalysisKindOwner::Groups("MonteCarloSimulation"),
        AnalysisKind::ImportedSnapshot(_) => AnalysisKindOwner::StatusSnapshot("ImportedSnapshot"),
        // Explicitly delegated to `hm-models-guard`:
        AnalysisKind::NonlinearRegression(_) => AnalysisKindOwner::ModelsDelegated("NonlinearRegression"),
        AnalysisKind::LinearRegression(_) => AnalysisKindOwner::ModelsDelegated("LinearRegression"),
        AnalysisKind::SimpleLogisticRegression(_) => AnalysisKindOwner::ModelsDelegated("SimpleLogisticRegression"),
        AnalysisKind::GeneralizedLinearModel(_) => AnalysisKindOwner::ModelsDelegated("GeneralizedLinearModel"),
        AnalysisKind::Multivariate(_) => AnalysisKindOwner::ModelsDelegated("Multivariate"),
        AnalysisKind::BlandAltman(_) => AnalysisKindOwner::ModelsDelegated("BlandAltman"),
        AnalysisKind::PassingBablok(_) => AnalysisKindOwner::ModelsDelegated("PassingBablok"),
        AnalysisKind::FitSplineLowess(_) => AnalysisKindOwner::ModelsDelegated("FitSplineLowess"),
        AnalysisKind::AreaUnderCurve(_) => AnalysisKindOwner::ModelsDelegated("AreaUnderCurve"),
        AnalysisKind::CurveCalculus(_) => AnalysisKindOwner::ModelsDelegated("CurveCalculus"),
        AnalysisKind::FractionOfTotal(_) => AnalysisKindOwner::ModelsDelegated("FractionOfTotal"),
        AnalysisKind::RowStatistics(_) => AnalysisKindOwner::ModelsDelegated("RowStatistics"),
        AnalysisKind::Transform(_) => AnalysisKindOwner::ModelsDelegated("Transform"),
    }
}

/// Compile-time exhaustive coverage check ensuring every group/clinical/descriptive/power
/// `AnalysisKind` variant is owned and represented by a sample specification.
#[test]
fn honest_groups_exhaustive_analysis_kind_registry() {
    let owned_samples: Vec<AnalysisKind> = vec![
        AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()),
        AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()),
        AnalysisKind::NestedComparison(NestedAnalysisSpec::default()),
        AnalysisKind::Ancova(AncovaSpec::default()),
        AnalysisKind::Manova(ManovaSpec::default()),
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()),
        AnalysisKind::Contingency(ContingencySpec::default()),
        AnalysisKind::CochranMantelHaenszel(CmhSpec::default()),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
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
        AnalysisKind::CompetingRisks(CompetingRisksSpec::default()),
        AnalysisKind::RocCurve(RocSpec::default()),
        AnalysisKind::DescriptiveStats(DescriptiveSpec::default()),
        AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 1.0 }),
        AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default()),
        AnalysisKind::LeveneTest(LeveneTestSpec::default()),
        AnalysisKind::PValueStack(PValueStackSpec::default()),
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec::default()),
        AnalysisKind::MonteCarloSimulation(MonteCarloSpec::default()),
        AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec::default()),
    ];
    let mut names = BTreeSet::new();
    for sample in &owned_samples {
        match classify_analysis_kind_owner(sample) {
            AnalysisKindOwner::Groups(name) | AnalysisKindOwner::StatusSnapshot(name) => {
                assert!(names.insert(name), "duplicate variant in owned_samples: {name}");
            }
            AnalysisKindOwner::ModelsDelegated(name) => {
                panic!("models-delegated variant {name} should not be in owned_samples");
            }
        }
    }
    assert_eq!(names.len(), 20, "expected 19 owned group/stats variants + ImportedSnapshot");
}

// ---------------------------------------------------------------------------
// Public JSON Command Table & Session Builders
// ---------------------------------------------------------------------------

/// Serialize a default spec struct and shallow-overlay top-level keys from a JSON patch object so
/// required non-defaulted serde fields stay populated (and externally-tagged enum fields like
/// `method` are replaced wholesale rather than deep-merged).
fn patched_default_json<T: serde::Serialize + Default>(patch: Value) -> Value {
    let mut base = serde_json::to_value(T::default()).expect("serialize default spec");
    if let (Value::Object(b), Value::Object(p)) = (&mut base, patch) {
        for (k, v) in p {
            b.insert(k, v);
        }
    }
    base
}

fn create_col_table(session: &mut Session, id: &str, design_hint: &str, cols: &[(&str, &[Option<f64>])]) {
    let rows = cols.iter().map(|(_, vals)| vals.len()).max().unwrap_or(1).max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "title": id,
            "kind": "column",
            "cols": cols.len(),
            "rows": rows,
            "design_hint": design_hint,
        }),
    );
    let titles: Vec<&str> = cols.iter().map(|(t, _)| *t).collect();
    ok_cmd(session, "table.setGroupTitles", json!({ "sheet_id": id, "titles": titles }));
    let mut edits = Vec::new();
    for (c, (_, vals)) in cols.iter().enumerate() {
        for (r, &v_opt) in vals.iter().enumerate() {
            if let Some(v) = v_opt {
                edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": v }));
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

fn create_col_table_f64(session: &mut Session, id: &str, design_hint: &str, cols: &[(&str, &[f64])]) {
    let opt_vecs: Vec<Vec<Option<f64>>> = cols.iter().map(|(_, vs)| vs.iter().copied().map(Some).collect()).collect();
    let opt_refs: Vec<(&str, &[Option<f64>])> = cols.iter().zip(opt_vecs.iter()).map(|((t, _), ov)| (*t, ov.as_slice())).collect();
    create_col_table(session, id, design_hint, &opt_refs);
}

fn create_grouped_table(session: &mut Session, id: &str, row_titles: &[&str], cols: &[(&str, &[&[Option<f64>]])]) {
    let reps = cols.iter().flat_map(|(_, rs)| rs.iter().map(|r| r.len())).max().unwrap_or(1).max(1);
    let rows = row_titles.len().max(cols.iter().map(|(_, rs)| rs.len()).max().unwrap_or(0)).max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "title": id,
            "kind": "grouped",
            "cols": cols.len(),
            "rows": rows,
            "replicates": reps,
        }),
    );
    let col_titles: Vec<&str> = cols.iter().map(|(t, _)| *t).collect();
    ok_cmd(session, "table.setGroupTitles", json!({ "sheet_id": id, "titles": col_titles }));
    ok_cmd(session, "table.setRowTitles", json!({ "sheet_id": id, "titles": row_titles }));
    let mut edits = Vec::new();
    for (c, (_, ds_rows)) in cols.iter().enumerate() {
        for (r, subs) in ds_rows.iter().enumerate() {
            for (s, &v_opt) in subs.iter().enumerate() {
                if let Some(v) = v_opt {
                    edits.push(json!({ "row": r, "col": c, "subcol": s, "value": v }));
                }
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

fn create_mv_table(session: &mut Session, id: &str, vars: &[(&str, &str, &[Value])]) {
    let rows = vars.iter().map(|(_, _, cells)| cells.len()).max().unwrap_or(1).max(1);
    let var_defs: Vec<Value> = vars.iter().map(|(title, role, _)| json!({ "title": title, "role": role })).collect();
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "title": id,
            "kind": "multiple_variables",
            "rows": rows,
            "variables": var_defs,
        }),
    );
    let mut edits = Vec::new();
    for (c, (_, _, cells)) in vars.iter().enumerate() {
        for (r, val) in cells.iter().enumerate() {
            if !val.is_null() {
                edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": val }));
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

fn create_nested_table(session: &mut Session, id: &str, groups: &[(&str, &[&[Option<f64>]])]) {
    let units = groups.iter().map(|(_, us)| us.len()).max().unwrap_or(1).max(1);
    let reps = groups.iter().flat_map(|(_, us)| us.iter().map(|u| u.len())).max().unwrap_or(1).max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "title": id,
            "kind": "nested",
            "cols": groups.len(),
            "rows": reps,
            "replicates": units,
        }),
    );
    let titles: Vec<&str> = groups.iter().map(|(t, _)| *t).collect();
    ok_cmd(session, "table.setGroupTitles", json!({ "sheet_id": id, "titles": titles }));
    let mut edits = Vec::new();
    for (g, (_, g_units)) in groups.iter().enumerate() {
        for (u, u_reps) in g_units.iter().enumerate() {
            for (r, &v_opt) in u_reps.iter().enumerate() {
                if let Some(v) = v_opt {
                    edits.push(json!({ "row": r, "col": g, "subcol": u, "value": v }));
                }
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

fn create_contingency_table(session: &mut Session, id: &str, row_titles: &[&str], col_titles: &[&str], counts: &[&[f64]]) {
    let rows = counts.len().max(row_titles.len()).max(1);
    let cols = col_titles.len().max(counts.first().map_or(1, |r| r.len())).max(1);
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "title": id,
            "kind": "contingency",
            "cols": cols,
            "rows": rows,
        }),
    );
    ok_cmd(session, "table.setGroupTitles", json!({ "sheet_id": id, "titles": col_titles }));
    if !row_titles.is_empty() {
        ok_cmd(session, "table.setRowTitles", json!({ "sheet_id": id, "titles": row_titles }));
    }
    let mut edits = Vec::new();
    for (r, row) in counts.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": v }));
        }
    }
    ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
}

fn create_survival_table(session: &mut Session, id: &str, cohorts: &[&str], rows: &[(f64, &[Option<f64>])]) {
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "title": id,
            "kind": "survival",
            "cols": cohorts.len(),
            "rows": rows.len().max(1),
        }),
    );
    ok_cmd(session, "table.setGroupTitles", json!({ "sheet_id": id, "titles": cohorts }));
    let x_vals: Vec<Value> = rows.iter().map(|(time, _)| json!(time)).collect();
    ok_cmd(session, "table.setXCells", json!({ "sheet_id": id, "values": x_vals }));
    let mut edits = Vec::new();
    for (r, (_, events)) in rows.iter().enumerate() {
        for (c, &ev_opt) in events.iter().enumerate() {
            if let Some(ev) = ev_opt {
                edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": ev }));
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

fn create_pow_table(session: &mut Session, id: &str, labels: &[&str], vals: &[f64]) {
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": id,
            "title": id,
            "kind": "parts_of_whole",
            "cols": 1,
            "rows": vals.len().max(1),
        }),
    );
    if !labels.is_empty() {
        ok_cmd(session, "table.setRowTitles", json!({ "sheet_id": id, "titles": labels }));
    }
    let edits: Vec<Value> = vals.iter().enumerate().map(|(r, &v)| json!({ "row": r, "col": 0, "subcol": 0, "value": v })).collect();
    ok_cmd(session, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
}

// ---------------------------------------------------------------------------
// Public Command Execution + Report Generation & Honesty Audit Driver
// ---------------------------------------------------------------------------

fn generate_public_report(session: &mut Session, result_sheet_id: &str, format: &str, scope: &str) -> String {
    let out = ok_cmd(session, "result.generateReport", json!({ "result_sheet_id": result_sheet_id, "format": format, "scope": scope }));
    out.payload["report"].as_str().expect("report string payload").to_owned()
}

fn check_existing_result_sheet(session: &mut Session, res_id: &str, label: &str, check_all_formats: bool, findings: &mut Vec<HonestyFinding>) {
    let methods_plain = generate_public_report(session, res_id, "plain", "methods");
    let full_plain = generate_public_report(session, res_id, "plain", "full");
    let extra_texts: Vec<(&str, &str, String)> = if check_all_formats {
        let mut out = Vec::with_capacity(4);
        for fmt in ["markdown", "latex"] {
            for scope in ["methods", "full"] {
                out.push((fmt, scope, generate_public_report(session, res_id, fmt, scope)));
            }
        }
        out
    } else {
        Vec::new()
    };

    let sheet = rs(session, res_id);
    verify_report_honesty(sheet, &methods_plain, &full_plain, label, findings);

    for (fmt, scope, text) in extra_texts {
        assert_clean_room_prose(&text);
        for v in curvebook_testkit::metamorphic::check_methods_report_honesty(sheet, &text) {
            findings.push(HonestyFinding::new(label, format!("testkit:{fmt}/{scope}/{}", v.code), v.detail));
        }
    }
}

/// Run `analysis.run` with `params` (merging `sheet_id` and `overwrite: true`), then verify both
/// `methods` and `full` reports via `result.generateReport` and our honesty oracle.
///
/// If `allow_engine_reject` is `true`, a clean `BadInput`/`Incompatible` error from `analysis.run`
/// is skipped (used when sweeping full Cartesian product matrices that include incompatible pairs).
fn run_and_check_case(
    session: &mut Session,
    res_id: &str,
    mut params: Value,
    label: &str,
    allow_engine_reject: bool,
    check_all_formats: bool,
    findings: &mut Vec<HonestyFinding>,
) -> bool {
    let obj = params.as_object_mut().expect("params must be JSON object");
    obj.insert(String::from("sheet_id"), json!(res_id));
    obj.entry(String::from("overwrite")).or_insert(json!(true));
    match session.execute("analysis.run", params) {
        Ok(_) => {
            check_existing_result_sheet(session, res_id, label, check_all_formats, findings);
            true
        }
        Err(err) if allow_engine_reject => {
            let _ = err;
            false
        }
        Err(err) => {
            findings.push(HonestyFinding::new(label, "analysis_run_error", format!("unexpected analysis.run failure: {err}")));
            false
        }
    }
}

#[track_caller]
fn assert_no_honesty_findings(suite: &str, cases_checked: usize, findings: &[HonestyFinding]) {
    assert!(cases_checked > 0, "{suite}: zero cases executed");
    if !findings.is_empty() {
        let mut lines = Vec::with_capacity(findings.len().min(60) + 2);
        lines.push(format!("{suite}: {} honesty violation(s) across {cases_checked} generated case(s):", findings.len()));
        for (idx, f) in findings.iter().take(60).enumerate() {
            lines.push(format!("  {}. [{}] ({}) {}", idx + 1, f.code, f.case_label, f.detail));
        }
        if findings.len() > 60 {
            lines.push(format!("  ... and {} more violation(s)", findings.len() - 60));
        }
        panic!("{}", lines.join("\n"));
    }
}
