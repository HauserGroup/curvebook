#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Guard suite for the `untouched-dialogs` bug class (curve-fitting & transform dialogs).
//!
//! Class rule (`docs/audit/classes.md`, `docs/pitfalls.md` #36):
//! "For a saved analysis, transform or layout with settings other than the defaults, open the
//! dialog, visit every tab, and confirm. The saved settings are identical."
//!
//! Opening, visiting every tab, or confirming an edit-parameters dialog without an edit must
//! succeed (never block confirmation) and leave every field of the saved `AnalysisSpec` identical.

mod adversarial;
mod curve_analyses;
mod follow_up;
mod nonlinear_fit;
mod transforms;

use crate::prelude::*;
use curvebook_doc::{InfoConstant, StudyIntent};
use curvebook_math::PValueFormat;

pub(super) const SHEET_XY_DOSE_ZERO: &str = "xy-dose-zero";
pub(super) const SHEET_XY_SINGLE_ZERO: &str = "xy-single-zero";
pub(super) const SHEET_XY_LOG_4PL: &str = "xy-log-4pl";
pub(super) const SHEET_XY_LINEAR_CONC: &str = "xy-linear-conc";
pub(super) const SHEET_XY_PROP: &str = "xy-prop";
pub(super) const SHEET_XY_COUNTS: &str = "xy-counts";
pub(super) const SHEET_XY_SUMMARY: &str = "xy-summary";
pub(super) const SHEET_XY_DUP_XY: &str = "xy-dup-xy";
pub(super) const SHEET_XY_BINARY: &str = "xy-binary";
pub(super) const SHEET_COL_4: &str = "col-4";
pub(super) const SHEET_GRP_3X4: &str = "grp-3x4";
pub(super) const SHEET_MV_LONG: &str = "mv-long";
pub(super) const SHEET_INFO_CONSTANTS: &str = "info-const";
pub(super) const SHEET_RES_UPSTREAM: &str = "res-upstream";

/// Deterministic SplitMix64 generator for seeded non-default spec sweeps.
#[derive(Debug, Clone)]
pub(super) struct SeededRng {
    state: u64,
}

impl SeededRng {
    pub(super) const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub(super) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub(super) fn next_usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % bound
    }

    pub(super) fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    pub(super) fn choose<'a, T>(&mut self, slice: &'a [T]) -> &'a T {
        let idx = self.next_usize(slice.len());
        &slice[idx]
    }
}

/// Top-level `AnalysisSpec` metadata overrides applied through `analysis.run`.
#[derive(Debug, Clone, Default)]
pub(super) struct SpecMetaOverrides {
    pub custom_title: Option<String>,
    pub confidence_percent: Option<f64>,
    pub selected_data_sets: Vec<usize>,
    pub p_value_format: Option<PValueFormat>,
    pub show_significance_stars: Option<bool>,
    pub experimental_unit: Option<String>,
    pub target_estimand: Option<String>,
    pub study_intent: Option<StudyIntent>,
}

/// One saved analysis/transform test case to round-trip through its edit-parameters dialog.
#[derive(Debug, Clone)]
pub(super) struct SavedDialogCase {
    pub label: String,
    pub source_sheet_id: String,
    pub kind: AnalysisKind,
    pub meta: SpecMetaOverrides,
    pub min_expected_tabs: usize,
    pub allow_failed_run: bool,
}

impl SavedDialogCase {
    pub(super) fn new(label: impl Into<String>, source_sheet_id: impl Into<String>, kind: AnalysisKind) -> Self {
        Self {
            label: label.into(),
            source_sheet_id: source_sheet_id.into(),
            kind,
            meta: SpecMetaOverrides::default(),
            min_expected_tabs: 0,
            allow_failed_run: false,
        }
    }

    pub(super) fn with_min_tabs(mut self, min_tabs: usize) -> Self {
        self.min_expected_tabs = min_tabs;
        self
    }

    pub(super) fn with_meta(mut self, meta: SpecMetaOverrides) -> Self {
        self.meta = meta;
        self
    }

    pub(super) fn with_allow_failed(mut self, allow: bool) -> Self {
        self.allow_failed_run = allow;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogExitAction {
    ConfirmOk,
    Cancel,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RoundTripOptions {
    pub action: DialogExitAction,
    pub focus_blur_inputs: bool,
    pub click_apply_first: bool,
    pub stay_on_last_visited_tab: bool,
}

impl RoundTripOptions {
    pub(super) const fn standard(action: DialogExitAction) -> Self {
        Self { action, focus_blur_inputs: false, click_apply_first: false, stay_on_last_visited_tab: false }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct RoundTripStats {
    pub focused_inputs: usize,
    pub applied: bool,
}

/// Build a shared rich document containing XY, Column, Grouped, MultipleVariables, Info, and an
/// upstream ResultSheet so every curve-fit, transform, and curve-ops dialog has valid source data.
pub(super) fn build_fit_transform_fixture_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Untouched Dialogs Fit & Transform Fixture").expect("new doc");

    // 1. XY dose-response with X=0 and positive concentrations across 3 datasets (named numerically).
    let mut xy_dose = XyTable::new(SubcolumnMode::Single, 3, 8).expect("xy_dose");
    xy_dose.x_title = String::from("Conc (uM)");
    let dose_xs = [0.0, 1e-4, 1e-3, 1e-2, 0.1, 1.0, 10.0, 100.0];
    for (c, title) in ["0.5", "2.0", "10.0"].into_iter().enumerate() {
        xy_dose.data_sets[c].title = String::from(title);
    }
    for (r, &x) in dose_xs.iter().enumerate() {
        xy_dose.x_cells[r][0] = Cell::number(x);
        for (c, ds) in xy_dose.data_sets.iter_mut().enumerate() {
            let ec50 = 0.05 * (c as f64 + 1.0);
            let y = 5.0 + 90.0 * (x / (ec50 + x)) + (c as f64) * 1.5;
            ds.cells[r][0] = Cell::number(y);
        }
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_DOSE_ZERO, "XY Dose Zero", TableArchetype::Xy(xy_dose)).expect("ds")).expect("add");

    // 2. Single-Y XY table with X=0 for Interchange X/Y and single-series transforms.
    let mut xy_single = XyTable::new(SubcolumnMode::Single, 1, 8).expect("xy_single");
    xy_single.x_title = String::from("Conc");
    xy_single.data_sets[0].title = String::from("Signal");
    for (r, &x) in dose_xs.iter().enumerate() {
        xy_single.x_cells[r][0] = Cell::number(x);
        xy_single.data_sets[0].cells[r][0] = Cell::number(4.0 + 92.0 * (x / (0.2 + x)));
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_SINGLE_ZERO, "XY Single Zero", TableArchetype::Xy(xy_single)).expect("ds")).expect("add");

    // 3. Log-X XY 4PL dose-response table with 3 datasets x 2 replicates (numeric column titles for ColumnTitleConstant).
    let mut xy_log = XyTable::new(SubcolumnMode::RawReplicates(2), 3, 9).expect("xy_log");
    xy_log.x_title = String::from("Log[Agonist]");
    let log_xs = [-11.0, -10.0, -9.0, -8.5, -8.0, -7.5, -7.0, -6.0, -5.0];
    let log_ec50s = [-8.2, -7.6, -7.0];
    for (c, title) in ["0.1", "1.0", "10.0"].into_iter().enumerate() {
        xy_log.data_sets[c].title = String::from(title);
    }
    for (r, &x) in log_xs.iter().enumerate() {
        xy_log.x_cells[r][0] = Cell::number(x);
        for (c, &ec50) in log_ec50s.iter().enumerate() {
            let base = 4.0 + 94.0 / (1.0 + 10.0_f64.powf((ec50 - x) * 1.1));
            xy_log.data_sets[c].cells[r][0] = Cell::number(base - 0.6 + ((r + c) % 2) as f64 * 0.4);
            xy_log.data_sets[c].cells[r][1] = Cell::number(base + 0.6 - ((r + c) % 2) as f64 * 0.3);
        }
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_LOG_4PL, "XY Log 4PL", TableArchetype::Xy(xy_log)).expect("ds")).expect("add");

    // 4. Positive-X XY table with 3 datasets x 2 replicates for Michaelis-Menten / decay / binding / spline / AUC.
    let mut xy_lin = XyTable::new(SubcolumnMode::RawReplicates(2), 3, 9).expect("xy_lin");
    xy_lin.x_title = String::from("Substrate");
    let lin_xs = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
    for (c, title) in ["1", "5", "25"].into_iter().enumerate() {
        xy_lin.data_sets[c].title = String::from(title);
    }
    for (r, &x) in lin_xs.iter().enumerate() {
        xy_lin.x_cells[r][0] = Cell::number(x);
        for (c, ds) in xy_lin.data_sets.iter_mut().enumerate() {
            let vmax = 100.0 + (c as f64) * 20.0;
            let km = 4.0 + (c as f64) * 2.0;
            let y = vmax * x / (km + x);
            ds.cells[r][0] = Cell::number(y * 0.98 + 0.5);
            ds.cells[r][1] = Cell::number(y * 1.02 - 0.3);
        }
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_LINEAR_CONC, "XY Linear Conc", TableArchetype::Xy(xy_lin)).expect("ds")).expect("add");

    // 5. Unit-proportion XY table (values strictly in (0, 1)) for Logit / Probit / ArcsinSqrt transforms.
    let mut xy_prop = XyTable::new(SubcolumnMode::Single, 2, 6).expect("xy_prop");
    xy_prop.x_title = String::from("FracX");
    xy_prop.data_sets[0].title = String::from("PropA");
    xy_prop.data_sets[1].title = String::from("PropB");
    for (r, &v) in [0.1, 0.25, 0.4, 0.6, 0.75, 0.9].iter().enumerate() {
        xy_prop.x_cells[r][0] = Cell::number(v);
        xy_prop.data_sets[0].cells[r][0] = Cell::number((v * 0.8 + 0.1).min(0.95));
        xy_prop.data_sets[1].cells[r][0] = Cell::number((0.95 - v * 0.7).max(0.05));
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_PROP, "XY Proportions", TableArchetype::Xy(xy_prop)).expect("ds")).expect("add");

    // 6. Positive integer count XY table for Poisson deviance nonlinear fits.
    let mut xy_cnt = XyTable::new(SubcolumnMode::Single, 2, 8).expect("xy_cnt");
    xy_cnt.x_title = String::from("Time");
    xy_cnt.data_sets[0].title = String::from("CountsA");
    xy_cnt.data_sets[1].title = String::from("CountsB");
    for (r, (x, c0, c1)) in [
        (0.5, 92.0, 110.0),
        (1.0, 74.0, 89.0),
        (2.0, 52.0, 64.0),
        (3.0, 38.0, 46.0),
        (5.0, 22.0, 28.0),
        (7.0, 14.0, 19.0),
        (10.0, 9.0, 12.0),
        (15.0, 6.0, 8.0),
    ]
    .into_iter()
    .enumerate()
    {
        xy_cnt.x_cells[r][0] = Cell::number(x);
        xy_cnt.data_sets[0].cells[r][0] = Cell::number(c0);
        xy_cnt.data_sets[1].cells[r][0] = Cell::number(c1);
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_COUNTS, "XY Counts", TableArchetype::Xy(xy_cnt)).expect("ds")).expect("add");

    // 7. Pre-summarized XY table (Mean + SD + N) for ErrorPropagationMode & ObservedSd weighting.
    let mut xy_sum = XyTable::new(SubcolumnMode::MeanSdN, 2, 6).expect("xy_sum");
    xy_sum.x_title = String::from("Conc");
    xy_sum.data_sets[0].title = String::from("DrugA");
    xy_sum.data_sets[1].title = String::from("DrugB");
    for (r, &x) in [0.5, 1.0, 2.0, 5.0, 10.0, 25.0].iter().enumerate() {
        xy_sum.x_cells[r][0] = Cell::number(x);
        for (c, ds) in xy_sum.data_sets.iter_mut().enumerate() {
            let mean = (80.0 + c as f64 * 15.0) * x / (3.0 + x);
            ds.cells[r][0] = Cell::number(mean);
            ds.cells[r][1] = Cell::number(1.5 + 0.05 * mean);
            ds.cells[r][2] = Cell::number(4.0);
        }
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_SUMMARY, "XY Summary", TableArchetype::Xy(xy_sum)).expect("ds")).expect("add");

    // 7b. Duplicate X and duplicate Y table (RawReplicates(2) on both X and Y) for Deming repeatability SD.
    let mut xy_dup =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) }, SubcolumnMode::RawReplicates(2), 1, 8)
            .expect("xy_dup");
    xy_dup.x_title = String::from("MethodX");
    xy_dup.data_sets[0].title = String::from("MethodY");
    for r in 0..8 {
        let base = (r as f64 + 1.0) * 10.0;
        xy_dup.x_cells[r][0] = Cell::number(base - 0.3);
        xy_dup.x_cells[r][1] = Cell::number(base + 0.3);
        xy_dup.data_sets[0].cells[r][0] = Cell::number(1.2 * base + 2.0 - 0.4);
        xy_dup.data_sets[0].cells[r][1] = Cell::number(1.2 * base + 2.0 + 0.4);
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_DUP_XY, "XY Dup Pairs", TableArchetype::Xy(xy_dup)).expect("ds")).expect("add");

    // 8. Binary XY table for SimpleLogisticRegression.
    let mut xy_bin = XyTable::new(SubcolumnMode::Single, 1, 10).expect("xy_bin");
    xy_bin.x_title = String::from("Predictor");
    xy_bin.data_sets[0].title = String::from("Outcome");
    for (r, (x, y)) in [(1.0, 0.0), (2.0, 0.0), (3.0, 0.0), (4.0, 1.0), (5.0, 0.0), (6.0, 1.0), (7.0, 1.0), (8.0, 1.0), (9.0, 1.0), (10.0, 1.0)]
        .into_iter()
        .enumerate()
    {
        xy_bin.x_cells[r][0] = Cell::number(x);
        xy_bin.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new(SHEET_XY_BINARY, "XY Binary", TableArchetype::Xy(xy_bin)).expect("ds")).expect("add");

    // 9. 4-column table (even columns, positive integer counts) for Normalize / RemoveBaseline / FractionOfTotal / Transpose / Prune.
    let mut col4 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 6).expect("col4");
    for (c, title) in ["Blank", "MaxCtrl", "DrugA", "DrugB"].into_iter().enumerate() {
        col4.data_sets[c].title = String::from(title);
    }
    for r in 0..6 {
        col4.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        col4.data_sets[1].cells[r][0] = Cell::number(110.0 + r as f64 * 2.0);
        col4.data_sets[2].cells[r][0] = Cell::number(35.0 + r as f64 * 8.0);
        col4.data_sets[3].cells[r][0] = Cell::number(50.0 + r as f64 * 6.0);
    }
    doc.add_data_sheet(DataSheet::new(SHEET_COL_4, "Column 4x6", TableArchetype::Column(col4)).expect("ds")).expect("add");

    // 10. Grouped table (4 rows x 4 groups x 3 replicates) for RowStatistics & FractionOfTotal.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 4).expect("grp");
    for (r, lbl) in ["T0", "T1", "T2", "T3"].into_iter().enumerate() {
        grp.row_titles[r] = String::from(lbl);
    }
    for (c, title) in ["Ctrl", "Low", "Mid", "High"].into_iter().enumerate() {
        grp.data_sets[c].title = String::from(title);
        for r in 0..4 {
            for (s, cell) in grp.data_sets[c].cells[r].iter_mut().enumerate() {
                *cell = Cell::number(12.0 + (c * 10 + r * 4 + s * 2) as f64);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new(SHEET_GRP_3X4, "Grouped 4x4x3", TableArchetype::Grouped(grp)).expect("ds")).expect("add");

    // 11. MultipleVariables table (7 cols x 12 rows) for SelectAndTransform (MV Filter + Extract), RandomSample, MV NonlinearFit.
    let mut mv = MultipleVariablesTable::new(7, 12).expect("mv");
    let mv_defs = [
        ("Group", VariableRole::Categorical),
        ("Batch", VariableRole::Categorical),
        ("Dose", VariableRole::Continuous),
        ("Response", VariableRole::Continuous),
        ("Response2", VariableRole::Continuous),
        ("Subject", VariableRole::Categorical),
        ("Count", VariableRole::Continuous),
    ];
    for (c, (title, role)) in mv_defs.into_iter().enumerate() {
        mv.variables[c].title = String::from(title);
        mv.variables[c].role = role;
    }
    let doses = [0.5, 1.0, 2.0, 5.0, 10.0, 25.0];
    for r in 0..12 {
        let g = if r < 6 { "Ctrl" } else { "Tx" };
        let b = if r % 2 == 0 { "B1" } else { "B2" };
        let d = doses[r % 6];
        let resp = if r < 6 { 100.0 * d / (3.0 + d) } else { 130.0 * d / (6.0 + d) };
        mv.variables[0].cells[r] = Cell::text(g);
        mv.variables[1].cells[r] = Cell::text(b);
        mv.variables[2].cells[r] = Cell::number(d);
        mv.variables[3].cells[r] = Cell::number(resp + (r % 3) as f64 * 0.5);
        mv.variables[4].cells[r] = Cell::number(resp * 0.8 + 4.0);
        mv.variables[5].cells[r] = Cell::text(format!("S{}", (r % 6) + 1));
        mv.variables[6].cells[r] = Cell::number((10 + r * 3) as f64);
    }
    doc.add_data_sheet(DataSheet::new(SHEET_MV_LONG, "MV Long Table", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");

    // 12. InfoSheet with numeric constants for HookSource::InfoConstant.
    let mut info = InfoSheet::new_preseeded(SHEET_INFO_CONSTANTS, "Assay Constants").expect("info");
    info.constants.push(InfoConstant::new("MinPlate", ConstantValue::Number(2.5), None).expect("c1"));
    info.constants.push(InfoConstant::new("MaxPlate", ConstantValue::Number(105.0), None).expect("c2"));
    info.constants.push(InfoConstant::new("FixedKd", ConstantValue::Number(1e-6), None).expect("c3"));
    doc.info_sheets.push(info);

    doc.active_sheet_id = Some(SheetId::new(SHEET_XY_DOSE_ZERO));
    doc
}

/// Create a `UiApp` backed by the shared fixture document plus an upstream `ResultSheet` for hook tests.
pub(super) fn build_fixture_app(locale: &str) -> UiApp {
    let doc = build_fit_transform_fixture_doc();
    let mut app = UiApp::from_session(Session::from_document(doc));
    exec(
        &mut app,
        "analysis.run",
        json!({
            "sheet_id": SHEET_RES_UPSTREAM,
            "source_sheet_id": SHEET_XY_LINEAR_CONC,
            "kind": AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("michaelis_menten"))),
        }),
    )
    .expect("seed upstream result sheet");
    if locale != "en" {
        ui_cmd(&mut app, "ui.locale.set", json!({ "locale": locale })).expect("set locale");
    }
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.sync_views();
    app
}

/// Save an analysis or transform case onto `app` via the public `analysis.run` JSON command.
pub(super) fn save_case_via_command(app: &mut UiApp, res_id: &str, case: &SavedDialogCase) -> Result<SheetId, String> {
    let mut params = json!({
        "sheet_id": res_id,
        "source_sheet_id": case.source_sheet_id,
        "kind": case.kind,
    });
    let obj = params.as_object_mut().ok_or_else(|| String::from("params must be object"))?;
    if case.allow_failed_run {
        obj.insert(String::from("allow_failed"), json!(true));
    }
    if let Some(ref title) = case.meta.custom_title {
        obj.insert(String::from("title"), json!(title));
    }
    if let Some(conf) = case.meta.confidence_percent {
        obj.insert(String::from("confidence_percent"), json!(conf));
    }
    if !case.meta.selected_data_sets.is_empty() {
        obj.insert(String::from("selected_data_sets"), json!(case.meta.selected_data_sets));
    }
    if let Some(fmt) = case.meta.p_value_format {
        obj.insert(String::from("p_value_format"), json!(fmt));
    }
    if let Some(stars) = case.meta.show_significance_stars {
        obj.insert(String::from("show_significance_stars"), json!(stars));
    }
    if let Some(ref unit) = case.meta.experimental_unit {
        obj.insert(String::from("experimental_unit"), json!(unit));
    }
    if let Some(ref est) = case.meta.target_estimand {
        obj.insert(String::from("target_estimand"), json!(est));
    }
    if let Some(intent) = case.meta.study_intent {
        obj.insert(String::from("study_intent"), json!(intent));
    }
    exec(app, "analysis.run", params).map_err(|e| format!("[{}] analysis.run failed: {e}", case.label))?;
    let sid = SheetId::try_new(res_id).map_err(|e| e.to_string())?;
    let rs = app.document().result_sheet(&sid).ok_or_else(|| format!("[{}] missing saved ResultSheet `{res_id}`", case.label))?;
    if !case.allow_failed_run
        && let ResultStatus::Failed { ref code, ref message } = rs.status
    {
        return Err(format!("[{}] analysis.run produced Failed ResultSheet ({code:?}): {message}", case.label));
    }
    Ok(sid)
}

/// Produce human-readable recursive JSON diffs with JSON-pointer-style paths.
pub(super) fn collect_json_diffs(path: &str, before: &Value, after: &Value, out: &mut Vec<String>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(b), Value::Object(a)) => {
            let mut keys: BTreeSet<&str> = BTreeSet::new();
            for k in b.keys() {
                keys.insert(k.as_str());
            }
            for k in a.keys() {
                keys.insert(k.as_str());
            }
            for k in keys {
                let child = format!("{path}.{k}");
                match (b.get(k), a.get(k)) {
                    (Some(bv), Some(av)) => collect_json_diffs(&child, bv, av, out),
                    (Some(bv), None) => out.push(format!("{child}: removed (was {bv})")),
                    (None, Some(av)) => out.push(format!("{child}: added ({av})")),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(b), Value::Array(a)) => {
            if b.len() != a.len() {
                out.push(format!("{path}: array length {} -> {} (before={before}, after={after})", b.len(), a.len()));
                return;
            }
            for (i, (bv, av)) in b.iter().zip(a.iter()).enumerate() {
                collect_json_diffs(&format!("{path}[{i}]"), bv, av, out);
            }
        }
        _ => out.push(format!("{path}: {before} -> {after}")),
    }
}

fn force_reset_open_modals(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) {
    let st = driver.state_mut();
    st.last_intent_error = None;
    st.intents.clear();
    st.app.canvas_dialogs.close_dialog();
    st.app.egui_views.transform_modals.open_kind = None;
    st.app.egui_views.transform_modals.synced_edit_sheet_id = None;
    st.app.egui_views.fit_modal.open_session_sheet_id = None;
    st.app.egui_views.stats_modals.open_session_sheet_id = None;
    sync_app_to_driver(driver);
}

fn collect_modal_tabs(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> Vec<(String, bool)> {
    let mut seen = BTreeSet::new();
    let mut tabs = Vec::new();
    for entry in &driver.frame_meta().entries {
        if entry.z_layer == ZLayer::ModalDialog && entry.role == "tab" && seen.insert(entry.widget_id.clone()) {
            let selected = entry.value.as_ref().and_then(Value::as_bool).unwrap_or(false);
            if entry.enabled {
                tabs.push((entry.widget_id.clone(), selected));
            }
        }
    }
    tabs
}

fn expand_known_collapsed_disclosures(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, active_tab_wid: Option<&str>) {
    let target_wids: &[&str] = match active_tab_wid {
        Some("fit.tab.weight") => &["fit.weight.advanced_toggle"],
        Some("fit.tab.output") => &["fit.output.advanced_toggle"],
        Some("edit.transform.mode.standard") | Some("edit.transform.mode.pharmacology") => &["edit.transform.y_more_toggle"],
        _ => return,
    };
    for &wid in target_wids {
        scroll_modal_until_visible(driver, wid);
        let is_collapsed =
            driver.frame_meta().find_by_widget_id(wid).is_some_and(|e| e.enabled && e.value.as_ref().and_then(Value::as_bool) == Some(false));
        if is_collapsed {
            let _ = driver.click_widget_id(wid);
            driver.run_settled();
        }
    }
}

fn expand_collapsed_disclosures_in_view(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) {
    let wids: Vec<String> = driver
        .frame_meta()
        .entries
        .iter()
        .filter(|e| {
            e.z_layer == ZLayer::ModalDialog
                && e.enabled
                && e.value.as_ref().and_then(Value::as_bool) == Some(false)
                && (e.role == "disclosure" || (e.role == "button" && e.widget_id.ends_with("_toggle")))
        })
        .map(|e| e.widget_id.clone())
        .collect();
    for wid in wids {
        if driver.frame_meta().find_by_widget_id(&wid).is_some_and(|e| e.enabled && e.value.as_ref().and_then(Value::as_bool) == Some(false)) {
            let _ = driver.click_widget_id(&wid);
            driver.run_settled();
        }
    }
}

fn focus_and_blur_visible_inputs_pass(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, visited: &mut BTreeSet<String>) -> Result<(), String> {
    expand_collapsed_disclosures_in_view(driver);
    let targets: Vec<String> = driver
        .frame_meta()
        .entries
        .iter()
        .filter(|e| {
            e.z_layer == ZLayer::ModalDialog
                && e.enabled
                && matches!(e.role.as_str(), "textbox" | "spinbutton")
                && e.clipped_rect.width() >= 4.0
                && e.clipped_rect.height() >= 4.0
                && !visited.contains(&e.widget_id)
        })
        .map(|e| e.widget_id.clone())
        .collect();
    for wid in targets {
        if !visited.insert(wid.clone()) {
            continue;
        }
        if driver.frame_meta().find_by_widget_id(&wid).is_none_or(|e| !e.enabled) {
            continue;
        }
        driver.click_widget_id(&wid).map_err(|e| format!("focus click `{wid}` failed: {e}"))?;
        driver.run_settled();
        if let Some(err) = driver.state().last_intent_error.clone() {
            return Err(format!("intent error while focusing `{wid}`: {err}"));
        }
        // Blur without typing: click a neutral non-interactive spot on the modal header/border
        // (avoids injecting literal `\t` into multiline code editors such as `fit.eq.custom_dsl`),
        // falling back to `Tab` only on single-line inputs if no neutral spot is free.
        let mut blurred_by_click = false;
        if let Some(rect) = driver.state().dialog_rect_pt {
            let candidates = [
                egui::pos2(rect.left() + 8.0, rect.top() + 8.0),
                egui::pos2(rect.center().x, rect.top() + 10.0),
                egui::pos2(rect.left() + 8.0, rect.bottom() - 8.0),
            ];
            for neutral in candidates {
                let hits_interactive = driver.frame_meta().entries.iter().any(|e| {
                    e.z_layer == ZLayer::ModalDialog
                        && e.clipped_rect.contains(neutral)
                        && !matches!(e.role.as_str(), "label" | "status" | "heading" | "dialog" | "note")
                });
                if !hits_interactive {
                    let _ = driver.click_at(neutral);
                    driver.run_settled();
                    blurred_by_click = true;
                    break;
                }
            }
        }
        if !blurred_by_click && wid != "fit.eq.custom_dsl" {
            driver.press_egui_key(egui::Key::Tab, egui::Modifiers::NONE);
            driver.run_settled();
        }
        if let Some(err) = driver.state().last_intent_error.clone() {
            return Err(format!("intent error while blurring `{wid}`: {err}"));
        }
    }
    Ok(())
}

/// Scroll through the active modal body, expanding any collapsed disclosures and focusing + blurring
/// every enabled `textbox` and `spinbutton` without typing/editing.
fn focus_and_blur_modal_inputs_with_scroll(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) -> Result<usize, String> {
    let mut visited = BTreeSet::new();
    focus_and_blur_visible_inputs_pass(driver, &mut visited)?;

    if let Some(rect) = driver.state().dialog_rect_pt {
        let snapshot_layout = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Vec<(String, i32)> {
            d.frame_meta()
                .entries
                .iter()
                .filter(|e| e.z_layer == ZLayer::ModalDialog)
                .map(|e| (e.widget_id.clone(), e.clipped_rect.top().round() as i32))
                .collect()
        };
        let mut prev_layout = snapshot_layout(driver);
        let mut scrolled_steps = 0usize;
        for _ in 0..8 {
            let _ = driver.wheel_at(rect.center(), egui::Vec2::new(0.0, -220.0));
            driver.run_settled();
            let cur_layout = snapshot_layout(driver);
            if cur_layout == prev_layout {
                break;
            }
            scrolled_steps += 1;
            prev_layout = cur_layout;
            focus_and_blur_visible_inputs_pass(driver, &mut visited)?;
        }
        for _ in 0..scrolled_steps {
            let _ = driver.wheel_at(rect.center(), egui::Vec2::new(0.0, 220.0));
        }
        if scrolled_steps > 0 {
            driver.run_settled();
        }
    }

    Ok(visited.len())
}

fn assert_saved_spec_identical(
    driver: &EguiHumanPathDriver<'_, ShellTestState>,
    res_id: &SheetId,
    before_spec: &AnalysisSpec,
    before_json: &Value,
    tag: &str,
    stage: &str,
) -> Result<(), String> {
    let after_spec = driver
        .state()
        .app
        .document()
        .result_sheet(res_id)
        .ok_or_else(|| format!("{tag} missing ResultSheet `{}` after {stage}", res_id.as_str()))?
        .analysis
        .clone();
    let after_json = serde_json::to_value(&after_spec).map_err(|e| format!("{tag} serialize after {stage}: {e}"))?;

    let mut diffs = Vec::new();
    collect_json_diffs("$", before_json, &after_json, &mut diffs);
    if !diffs.is_empty() || *before_spec != after_spec {
        if diffs.is_empty() {
            diffs.push(format!("PartialEq mismatch despite equal JSON: before={before_spec:?}, after={after_spec:?}"));
        }
        return Err(format!("{tag} saved spec mutated without edit after {stage}:\n  {}", diffs.join("\n  ")));
    }
    Ok(())
}

/// Open the real edit-parameters dialog for `res_id`, visit every enabled tab, optionally
/// focus+blur every scrollable input and test `Apply`, perform `options.action` (`ConfirmOk` or
/// `Cancel`), and assert the saved `AnalysisSpec` is bit-for-bit JSON-identical.
pub(super) fn run_untouched_round_trip_with_options(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    res_id: &SheetId,
    case: &SavedDialogCase,
    locale: &str,
    options: RoundTripOptions,
) -> Result<RoundTripStats, String> {
    let tag = format!(
        "[{} | locale={locale} | action={:?} | focus_blur={} | apply={}]",
        case.label, options.action, options.focus_blur_inputs, options.click_apply_first
    );
    let mut stats = RoundTripStats::default();

    let before_spec = driver
        .state()
        .app
        .document()
        .result_sheet(res_id)
        .ok_or_else(|| format!("{tag} missing ResultSheet `{}` before open", res_id.as_str()))?
        .analysis
        .clone();
    let before_json = serde_json::to_value(&before_spec).map_err(|e| format!("{tag} serialize before: {e}"))?;

    // Open real edit-parameters dialog via UI command.
    driver.state_mut().last_intent_error = None;
    select_sheet_app_synced(&mut driver.state_mut().app, res_id.as_str()).map_err(|e| format!("{tag} select sheet: {e}"))?;
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": res_id.as_str() }))
        .map_err(|e| format!("{tag} ui.editParams.open failed: {e}"))?;
    sync_app_to_driver(driver);

    if !matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }) {
        let active = format!("{:?}", driver.state().app.canvas_dialogs.active_dialog);
        force_reset_open_modals(driver);
        return Err(format!("{tag} dialog did not open EditAnalysisParameters (got {active})"));
    }

    // Discover and visit EVERY enabled tab rendered in the modal, settling frames on each.
    let initial_tabs = collect_modal_tabs(driver);
    if initial_tabs.len() < case.min_expected_tabs {
        let found: Vec<&str> = initial_tabs.iter().map(|(id, _)| id.as_str()).collect();
        force_reset_open_modals(driver);
        return Err(format!("{tag} expected at least {} modal tabs, found {} ({found:?})", case.min_expected_tabs, found.len()));
    }

    let initial_active = initial_tabs.iter().find(|(_, sel)| *sel).map(|(id, _)| id.clone());
    expand_known_collapsed_disclosures(driver, initial_active.as_deref());
    if options.focus_blur_inputs {
        match focus_and_blur_modal_inputs_with_scroll(driver) {
            Ok(n) => stats.focused_inputs += n,
            Err(err) => {
                force_reset_open_modals(driver);
                return Err(format!("{tag} focus+blur on initial tab: {err}"));
            }
        }
    }

    let mut visited_order: Vec<String> = initial_tabs.iter().filter(|(_, sel)| !*sel).map(|(id, _)| id.clone()).collect();
    if !options.stay_on_last_visited_tab
        && let Some(orig) = initial_active
    {
        visited_order.push(orig);
    }

    for tab_wid in visited_order {
        if driver.frame_meta().find_by_widget_id(&tab_wid).is_some_and(|e| e.enabled) {
            if let Err(err) = driver.click_widget_id(&tab_wid) {
                force_reset_open_modals(driver);
                return Err(format!("{tag} clicking tab `{tab_wid}` failed: {err}"));
            }
            driver.run_settled();
            if let Some(err) = driver.state().last_intent_error.clone() {
                force_reset_open_modals(driver);
                return Err(format!("{tag} intent error after visiting tab `{tab_wid}`: {err}"));
            }
            expand_known_collapsed_disclosures(driver, Some(&tab_wid));
            if options.focus_blur_inputs {
                match focus_and_blur_modal_inputs_with_scroll(driver) {
                    Ok(n) => stats.focused_inputs += n,
                    Err(err) => {
                        force_reset_open_modals(driver);
                        return Err(format!("{tag} focus+blur on tab `{tab_wid}`: {err}"));
                    }
                }
            }
        }
    }

    // Optional Apply step: verify Apply is enabled, succeeds, keeps dialog open, and preserves spec identically.
    if options.click_apply_first
        && let Some(apply_entry) = driver.frame_meta().find_by_widget_id("modal.apply").cloned()
    {
        if !apply_entry.enabled {
            let reason = apply_entry.disabled_reason.unwrap_or_else(|| String::from("<none>"));
            force_reset_open_modals(driver);
            return Err(format!("{tag} button `modal.apply` is DISABLED (reason: {reason})"));
        }
        if let Err(err) = driver.click_widget_id("modal.apply") {
            force_reset_open_modals(driver);
            return Err(format!("{tag} clicking `modal.apply` failed: {err}"));
        }
        driver.run_settled();
        if let Some(err) = driver.state().last_intent_error.clone() {
            force_reset_open_modals(driver);
            return Err(format!("{tag} intent error on `modal.apply`: {err}"));
        }
        if !matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }) {
            let active = format!("{:?}", driver.state().app.canvas_dialogs.active_dialog);
            force_reset_open_modals(driver);
            return Err(format!("{tag} dialog unexpectedly closed after `modal.apply` (active={active})"));
        }
        if let Err(err) = assert_saved_spec_identical(driver, res_id, &before_spec, &before_json, &tag, "`modal.apply`") {
            force_reset_open_modals(driver);
            return Err(err);
        }
        stats.applied = true;
    }

    // Confirm or Cancel via the real modal footer button.
    let btn_wid = match options.action {
        DialogExitAction::ConfirmOk => "modal.ok",
        DialogExitAction::Cancel => "modal.cancel",
    };
    let Some(btn_entry) = driver.frame_meta().find_by_widget_id(btn_wid).cloned() else {
        force_reset_open_modals(driver);
        return Err(format!("{tag} missing footer button `{btn_wid}`"));
    };
    if !btn_entry.enabled {
        let alerts: Vec<String> = driver
            .frame_meta()
            .entries
            .iter()
            .filter(|e| e.z_layer == ZLayer::ModalDialog && e.role == "alert")
            .map(|e| format!("{}={}", e.widget_id, e.label))
            .collect();
        let reason = btn_entry.disabled_reason.unwrap_or_else(|| String::from("<none>"));
        force_reset_open_modals(driver);
        return Err(format!("{tag} button `{btn_wid}` is DISABLED (reason: {reason}; alerts: {alerts:?})"));
    }

    if let Err(err) = driver.click_widget_id(btn_wid) {
        force_reset_open_modals(driver);
        return Err(format!("{tag} clicking `{btn_wid}` failed: {err}"));
    }
    driver.run_settled();

    if let Some(err) = driver.state().last_intent_error.clone() {
        force_reset_open_modals(driver);
        return Err(format!("{tag} intent error on `{btn_wid}`: {err}"));
    }

    if driver.state().app.canvas_dialogs.active_dialog != ActiveDialog::None || driver.state().app.egui_views.transform_modals.open_kind.is_some() {
        let alerts: Vec<String> = driver
            .frame_meta()
            .entries
            .iter()
            .filter(|e| e.z_layer == ZLayer::ModalDialog && e.role == "alert")
            .map(|e| format!("{}={}", e.widget_id, e.label))
            .collect();
        let val_err = driver.state().app.egui_views.transform_modals.validation_error.clone();
        force_reset_open_modals(driver);
        return Err(format!("{tag} dialog remained open after clicking `{btn_wid}` (validation_error={val_err:?}, alerts={alerts:?})"));
    }

    assert_saved_spec_identical(driver, res_id, &before_spec, &before_json, &tag, &format!("`{btn_wid}`"))?;
    Ok(stats)
}

/// Open the real edit-parameters dialog for `res_id`, visit every enabled tab, perform `action`
/// (`ConfirmOk` or `Cancel`), and assert the saved `AnalysisSpec` is bit-for-bit JSON-identical.
pub(super) fn run_untouched_round_trip(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    res_id: &SheetId,
    case: &SavedDialogCase,
    locale: &str,
    action: DialogExitAction,
) -> Result<(), String> {
    run_untouched_round_trip_with_options(driver, res_id, case, locale, RoundTripOptions::standard(action)).map(|_| ())
}

/// Run a batch of saved cases on a single fixture `UiApp` + `EguiHumanPathDriver` for `locale`,
/// collecting every failure so a single run reports all violations rather than halting on the first.
pub(super) fn run_case_batch(suite_name: &str, cases: &[SavedDialogCase], locale: &str, also_test_cancel: bool) {
    let mut app = build_fixture_app(locale);
    let mut saved: Vec<(SheetId, &SavedDialogCase)> = Vec::with_capacity(cases.len());
    let mut failures = Vec::new();

    for (idx, case) in cases.iter().enumerate() {
        let res_id = format!("res-{suite_name}-{locale}-{idx}");
        match save_case_via_command(&mut app, &res_id, case) {
            Ok(sid) => saved.push((sid, case)),
            Err(err) => failures.push(err),
        }
    }

    let mut driver = make_commit_driver(app);
    for (sid, case) in &saved {
        if let Err(err) = run_untouched_round_trip(&mut driver, sid, case, locale, DialogExitAction::ConfirmOk) {
            failures.push(err);
        }
        if also_test_cancel && let Err(err) = run_untouched_round_trip(&mut driver, sid, case, locale, DialogExitAction::Cancel) {
            failures.push(err);
        }
    }

    assert!(
        failures.is_empty(),
        "{suite_name} (locale={locale}): {} failure(s) out of {} case(s):\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
}
