//! Programmatic UI-Catalog ↔ Dialog ↔ Engine parity guard (`same-everywhere`).
//!
//! Sweeps EVERY entry in [`super::ANALYSIS_CATALOG`] across representative fixtures for all 8 table
//! archetypes (including raw vs log XY/MV, binary XY, p-value Column, unpaired vs matched Column,
//! 2-way vs 3-way Grouped, 2x2 & stratified 2x2x2 Contingency, 2-cohort vs 3-cohort Survival,
//! Nested, Parts of Whole, and numeric/mixed MultipleVariables), comparing:
//! 1. [`super::default_analysis_kind_for_sheet`]
//! 2. [`crate::dialogs_canvas::AnalyzeDialogState`] (`open_for_data_sheet` → `select_catalog_entry` → `build_analysis_kind`)
//! 3. `curvebook_engine::Session::execute` with the canonical engine shorthand
//!
//! Uses a **strict bidirectional** [`PINNED_DIVERGENCES`] allowlist: any unlisted divergence fails
//! immediately, AND any allowlisted entry that no longer diverges fails so stale exemptions cannot rot.

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    AnalysisKind, Cell, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, GroupedTable, MultipleVariablesTable, MultiplicityMethod,
    NestedTable, PairwiseDisplayMode, PartsOfWholeTable, ProjectDocument, SheetId, SubcolumnMode, SurvivalAnalysisSpec, SurvivalTable,
    TableArchetype, ThreeWayColumnGrouping, TransformAnalysisSpec, VariableRole, XyTable,
};
use curvebook_engine::Session;
use curvebook_platform::MAX_JS_SAFE_SEED;
use serde_json::{Value, json};

use super::{ANALYSIS_CATALOG, default_analysis_kind_for_sheet, default_km_multiplicity_for_sheet};
use crate::dialogs_canvas::{
    AnalyzeDialogState, ApplyPipelineState, EditAnalysisParametersState, ExportDocxState, PairwiseComparisonsState, SimulateDistributionsDialogState,
};

struct CatalogEngineMapping {
    catalog_id: &'static str,
    engine_cmd: &'static str,
    engine_shorthand: &'static str,
}

const CATALOG_ENGINE_MAP: &[CatalogEngineMapping] = &[
    CatalogEngineMapping { catalog_id: "transform.math", engine_cmd: "transform.run", engine_shorthand: "math" },
    CatalogEngineMapping { catalog_id: "transform.normalize", engine_cmd: "transform.run", engine_shorthand: "normalize" },
    CatalogEngineMapping { catalog_id: "transform.baseline", engine_cmd: "transform.run", engine_shorthand: "remove_baseline" },
    CatalogEngineMapping { catalog_id: "transform.transpose", engine_cmd: "transform.run", engine_shorthand: "transpose" },
    CatalogEngineMapping { catalog_id: "transform.prune", engine_cmd: "transform.run", engine_shorthand: "prune_rows" },
    CatalogEngineMapping { catalog_id: "transform.select", engine_cmd: "transform.run", engine_shorthand: "select_and_transform" },
    CatalogEngineMapping { catalog_id: "transform.simulate", engine_cmd: "transform.run", engine_shorthand: "simulate" },
    CatalogEngineMapping { catalog_id: "transform.random_sample", engine_cmd: "transform.run", engine_shorthand: "random_sample" },
    CatalogEngineMapping { catalog_id: "transform.auc", engine_cmd: "transform.run", engine_shorthand: "auc" },
    CatalogEngineMapping { catalog_id: "transform.curve_calculus", engine_cmd: "transform.run", engine_shorthand: "curve_calculus" },
    CatalogEngineMapping { catalog_id: "transform.row_statistics", engine_cmd: "transform.run", engine_shorthand: "row_statistics" },
    CatalogEngineMapping { catalog_id: "transform.fraction_of_total", engine_cmd: "transform.run", engine_shorthand: "fraction_of_total" },
    CatalogEngineMapping { catalog_id: "stats.descriptive", engine_cmd: "stats.run", engine_shorthand: "descriptive" },
    CatalogEngineMapping { catalog_id: "stats.outliers", engine_cmd: "stats.run", engine_shorthand: "rout" },
    CatalogEngineMapping { catalog_id: "stats.two_group", engine_cmd: "stats.run", engine_shorthand: "t_test" },
    CatalogEngineMapping { catalog_id: "stats.one_way_anova", engine_cmd: "stats.run", engine_shorthand: "one_way_anova" },
    CatalogEngineMapping { catalog_id: "stats.nested", engine_cmd: "stats.run", engine_shorthand: "nested" },
    CatalogEngineMapping { catalog_id: "stats.roc", engine_cmd: "stats.run", engine_shorthand: "roc" },
    CatalogEngineMapping { catalog_id: "stats.factorial_anova", engine_cmd: "stats.run", engine_shorthand: "two_way_anova" },
    CatalogEngineMapping { catalog_id: "fit.linear", engine_cmd: "fit.run", engine_shorthand: "linear" },
    CatalogEngineMapping { catalog_id: "stats.simple_logistic", engine_cmd: "stats.run", engine_shorthand: "simple_logistic" },
    CatalogEngineMapping { catalog_id: "fit.nonlinear", engine_cmd: "fit.run", engine_shorthand: "nonlinear" },
    CatalogEngineMapping { catalog_id: "stats.survival_km", engine_cmd: "stats.run", engine_shorthand: "kaplan_meier" },
    CatalogEngineMapping { catalog_id: "stats.survival_cox", engine_cmd: "stats.run", engine_shorthand: "cox" },
    CatalogEngineMapping { catalog_id: "stats.contingency", engine_cmd: "stats.run", engine_shorthand: "contingency" },
    CatalogEngineMapping { catalog_id: "stats.ancova", engine_cmd: "stats.run", engine_shorthand: "ancova" },
    CatalogEngineMapping { catalog_id: "stats.glm", engine_cmd: "stats.run", engine_shorthand: "glm" },
    CatalogEngineMapping { catalog_id: "stats.pca", engine_cmd: "stats.run", engine_shorthand: "pca" },
    CatalogEngineMapping { catalog_id: "stats.pcr", engine_cmd: "stats.run", engine_shorthand: "pcr" },
    CatalogEngineMapping { catalog_id: "stats.corr_matrix", engine_cmd: "stats.run", engine_shorthand: "correlation_matrix" },
    CatalogEngineMapping { catalog_id: "stats.clustering", engine_cmd: "stats.run", engine_shorthand: "clustering" },
    CatalogEngineMapping { catalog_id: "stats.multiple_row_t_tests", engine_cmd: "stats.run", engine_shorthand: "multiple_row_t_tests" },
    CatalogEngineMapping { catalog_id: "stats.bland_altman", engine_cmd: "stats.run", engine_shorthand: "bland_altman" },
    CatalogEngineMapping { catalog_id: "stats.levene", engine_cmd: "stats.run", engine_shorthand: "levene" },
    CatalogEngineMapping { catalog_id: "stats.frequency_distribution", engine_cmd: "stats.run", engine_shorthand: "frequency_distribution" },
    CatalogEngineMapping { catalog_id: "stats.passing_bablok", engine_cmd: "stats.run", engine_shorthand: "passing_bablok" },
    CatalogEngineMapping { catalog_id: "stats.multiple_imputation", engine_cmd: "stats.run", engine_shorthand: "multiple_imputation" },
    CatalogEngineMapping { catalog_id: "stats.pvalue_stack", engine_cmd: "stats.run", engine_shorthand: "pvalue_stack" },
    CatalogEngineMapping { catalog_id: "fit.spline_lowess", engine_cmd: "transform.run", engine_shorthand: "spline_lowess" },
    CatalogEngineMapping { catalog_id: "stats.manova", engine_cmd: "stats.run", engine_shorthand: "manova" },
    CatalogEngineMapping { catalog_id: "stats.competing_risks", engine_cmd: "stats.run", engine_shorthand: "competing_risks" },
    CatalogEngineMapping { catalog_id: "stats.cmh", engine_cmd: "stats.run", engine_shorthand: "cmh" },
    CatalogEngineMapping { catalog_id: "stats.normality", engine_cmd: "stats.run", engine_shorthand: "normality" },
];

/// Strict bidirectional allowlist of maintainer-decision / test-pinned divergences between
/// `default_analysis_kind_for_sheet`, `AnalyzeDialogState`, and Engine shorthands.
/// Tuple format: `(catalog_id, fixture_tag, comparison_pair, field_path)`.
const PINNED_DIVERGENCES: &[(&str, &str, &str, &str)] = &[
    // Pinned sheet-adaptive UI defaults (analyze_dialog/build_intent.rs:501-565):
    // Matched Column -> PairedT / RepeatedMeasures (TukeyHsd vs GamesHowell); Grouped 3-way -> FactorialAnova three_way + max_interaction_order=3.
    ("stats.two_group", "col_matched", "catalog_vs_engine", "TwoGroupComparison.method"),
    ("stats.two_group", "col_matched", "dialog_vs_engine", "TwoGroupComparison.method"),
    ("stats.one_way_anova", "col_matched", "catalog_vs_engine", "OneWayAnova.method"),
    ("stats.one_way_anova", "col_matched", "dialog_vs_engine", "OneWayAnova.method"),
    ("stats.one_way_anova", "col_matched", "catalog_vs_engine", "OneWayAnova.sphericity_correction"),
    ("stats.one_way_anova", "col_matched", "dialog_vs_engine", "OneWayAnova.sphericity_correction"),
    ("stats.one_way_anova", "col_matched", "catalog_vs_engine", "OneWayAnova.multiplicity.method"),
    ("stats.one_way_anova", "col_matched", "dialog_vs_engine", "OneWayAnova.multiplicity.method"),
    ("stats.factorial_anova", "grouped_3way", "catalog_vs_dialog", "FactorialAnova.three_way"),
    ("stats.factorial_anova", "grouped_3way", "dialog_vs_engine", "FactorialAnova.three_way"),
    ("stats.factorial_anova", "grouped_3way", "catalog_vs_dialog", "FactorialAnova.max_interaction_order"),
    ("stats.factorial_anova", "grouped_3way", "dialog_vs_engine", "FactorialAnova.max_interaction_order"),
];

/// Domain-specific fixture skips where the fixture's *cell values* (or an already-recorded
/// archetype-level mismatch like `one_way_anova` on `Grouped`) cannot execute the engine shorthand
/// with default parameters. Every catalog entry STILL executes on >= 1 valid fixture!
fn skip_engine_for_fixture_domain(catalog_id: &str, fixture_tag: &str) -> bool {
    if catalog_id == "stats.pvalue_stack" && fixture_tag != "col_pvalues" {
        return true;
    }
    matches!(
        (catalog_id, fixture_tag),
        // `simple_logistic` requires binary 0/1 Y values (covered on `xy_binary`).
        ("stats.simple_logistic", "xy_raw" | "xy_log")
        // `cmh` requires >= 3 contingency columns (covered on `cont_cmh`) or >= 3 categorical MV columns.
        | ("stats.cmh", "contingency" | "mv_raw" | "mv_log" | "mv_num")
        // `transform.random_sample` defaults to sample_size=10, exceeding 2-row contingency fixtures.
        | ("transform.random_sample", "contingency" | "cont_cmh")
        // `transform.normalize` requires numeric columns (covered on `mv_num` + non-MV fixtures).
        | ("transform.normalize", "mv_raw" | "mv_log")
        // Survival / Cox / CompetingRisks require non-negative times (covered on `mv_raw` + Survival fixtures).
        | ("stats.survival_km" | "stats.survival_cox" | "stats.competing_risks", "mv_log" | "mv_num")
        // `two_group` on MV requires a 2-level categorical grouping column (`mv_raw`/`mv_log` have 3-level Arm, `mv_num` has none).
        | ("stats.two_group", "mv_raw" | "mv_log" | "mv_num")
        // `roc` on MV requires 2 selected columns (covered on `col_unpaired`/`col_matched`).
        | ("stats.roc", "mv_raw" | "mv_log" | "mv_num")
        // `factorial_anova` on MV requires 2+ categorical factor columns (covered on `grouped_2way`/`grouped_3way`).
        | ("stats.factorial_anova", "mv_raw" | "mv_log" | "mv_num")
        // `one_way_anova` Engine shorthand resolves to WelchAnova (rejected on Grouped; UI switches to RepeatedMeasures, pinned by build_intent.rs:501).
        | ("stats.one_way_anova", "grouped_2way" | "grouped_3way")
        // `glm` descriptor advertises Column compatibility, while Engine rejects linear GLM on Column (covered on `mv_*`/`xy_*`).
        | ("stats.glm", "col_unpaired" | "col_matched" | "col_pvalues")
        // `ancova` and `manova` require a categorical group column (`mv_num` has only continuous columns; covered on `mv_raw`/`mv_log`).
        | ("stats.ancova" | "stats.manova", "mv_num")
    )
}

fn build_fixture_matrix() -> Vec<(&'static str, DataSheet)> {
    let mut xy_raw = XyTable::new(SubcolumnMode::Single, 2, 12).expect("xy_raw");
    for r in 0..12 {
        let x = 0.001 * 2.0_f64.powi(r as i32);
        xy_raw.x_cells[r][0] = Cell::number(x);
        xy_raw.data_sets[0].cells[r][0] = Cell::number(5.0 + 8.0 * r as f64);
        xy_raw.data_sets[1].cells[r][0] = Cell::number(8.0 + 7.5 * r as f64);
    }

    let mut xy_log = XyTable::new(SubcolumnMode::Single, 2, 12).expect("xy_log");
    for r in 0..12 {
        let x = -9.0 + 0.5 * r as f64;
        xy_log.x_cells[r][0] = Cell::number(x);
        xy_log.data_sets[0].cells[r][0] = Cell::number(5.0 + 8.5 * r as f64);
        xy_log.data_sets[1].cells[r][0] = Cell::number(6.0 + 8.0 * r as f64);
    }

    let mut xy_binary = XyTable::new(SubcolumnMode::Single, 2, 12).expect("xy_binary");
    for r in 0..12 {
        xy_binary.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_binary.data_sets[0].cells[r][0] = Cell::number(if r >= 6 { 1.0 } else { 0.0 });
        xy_binary.data_sets[1].cells[r][0] = Cell::number(if r >= 5 { 1.0 } else { 0.0 });
    }

    let mut col_unpaired = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 12).expect("col_unpaired");
    for (c, ds) in col_unpaired.data_sets.iter_mut().enumerate() {
        for r in 0..12 {
            ds.cells[r][0] = Cell::number(10.0 * (c + 1) as f64 + r as f64);
        }
    }

    let mut col_matched = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 12).expect("col_matched");
    for (c, ds) in col_matched.data_sets.iter_mut().enumerate() {
        for r in 0..12 {
            ds.cells[r][0] = Cell::number(10.0 * (c + 1) as f64 + r as f64);
        }
    }

    let mut col_pvalues = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 12).expect("col_pvalues");
    for (c, ds) in col_pvalues.data_sets.iter_mut().enumerate() {
        for r in 0..12 {
            ds.cells[r][0] = Cell::number(0.01 + 0.07 * r as f64 + 0.005 * c as f64);
        }
    }

    let mut grouped_2way = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 10).expect("grouped_2way");
    for (c, ds) in grouped_2way.data_sets.iter_mut().enumerate() {
        for r in 0..10 {
            ds.cells[r][0] = Cell::number(10.0 + (c * 5 + r) as f64);
            ds.cells[r][1] = Cell::number(11.0 + (c * 5 + r) as f64);
        }
    }

    let mut grouped_3way = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 10).expect("grouped_3way");
    grouped_3way.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("Vehicle"), String::from("Treated")],
        factor_2_name: String::from("Sex"),
        factor_2_levels: [String::from("F"), String::from("M")],
    });
    for (c, ds) in grouped_3way.data_sets.iter_mut().enumerate() {
        for r in 0..10 {
            ds.cells[r][0] = Cell::number(10.0 + (c * 4 + r) as f64);
            ds.cells[r][1] = Cell::number(11.5 + (c * 4 + r) as f64);
        }
    }

    let mut cont = ContingencyTable::new(2, 2).expect("contingency");
    cont.data_sets[0].cells[0][0] = Cell::number(10.0);
    cont.data_sets[1].cells[0][0] = Cell::number(100.0);
    cont.data_sets[0].cells[1][0] = Cell::number(100.0);
    cont.data_sets[1].cells[1][0] = Cell::number(1000.0);

    let mut cont_cmh = ContingencyTable::new(4, 2).expect("cont_cmh");
    for (c, vals) in [(0, [10.0, 100.0]), (1, [100.0, 1000.0]), (2, [10.0, 100.0]), (3, [100.0, 1000.0])] {
        cont_cmh.data_sets[c].cells[0][0] = Cell::number(vals[0]);
        cont_cmh.data_sets[c].cells[1][0] = Cell::number(vals[1]);
    }

    let mut surv2 = SurvivalTable::new(2, 12).expect("surv2");
    for r in 0..12 {
        surv2.times[r] = Cell::number((r + 1) as f64 * 3.0);
        surv2.cohorts[0].cells[r][0] = Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 });
        surv2.cohorts[1].cells[r][0] = Cell::number(1.0);
    }

    let mut surv3 = SurvivalTable::new(3, 12).expect("surv3");
    for r in 0..12 {
        surv3.times[r] = Cell::number((r + 1) as f64 * 2.0);
        for (c, cohort) in surv3.cohorts.iter_mut().enumerate() {
            cohort.cells[r][0] = Cell::number(if (r + c) % 3 == 0 { 0.0 } else { 1.0 });
        }
    }

    let mut nested = NestedTable::new(2, 2, 10).expect("nested");
    for (g, group) in nested.groups.iter_mut().enumerate() {
        for r in 0..10 {
            for (s, cell) in group.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(10.0 * (g + 1) as f64 + (r * 2 + s) as f64);
            }
        }
    }

    let mut pow = PartsOfWholeTable::new(1, 10).expect("parts_of_whole");
    for r in 0..10 {
        pow.data_sets[0].cells[r][0] = Cell::number(10.0 + 5.0 * r as f64);
    }

    let build_mv = |xs: [f64; 12]| -> MultipleVariablesTable {
        let mut mv = MultipleVariablesTable::new(5, 12).expect("mv");
        mv.variables[0].title = String::from("Time");
        mv.variables[1].title = String::from("Status");
        mv.variables[2].title = String::from("Response");
        mv.variables[3].title = String::from("Covariate");
        mv.variables[4].title = String::from("Arm");
        mv.variables[4].lock_role(VariableRole::Categorical);
        let arms = ["A", "B", "C"];
        for r in 0..12 {
            mv.variables[0].cells[r] = Cell::number(xs[r]);
            mv.variables[1].cells[r] = Cell::number(if r % 3 == 0 { 0.0 } else { 1.0 });
            mv.variables[2].cells[r] = Cell::number(12.0 + 5.5 * r as f64);
            mv.variables[3].cells[r] = Cell::number(1.5 + 0.4 * r as f64);
            mv.variables[4].cells[r] = Cell::text(arms[r % 3]);
        }
        mv
    };

    let mut mv_num = MultipleVariablesTable::new(4, 12).expect("mv_num");
    mv_num.variables[0].title = String::from("X");
    mv_num.variables[1].title = String::from("Y1");
    mv_num.variables[2].title = String::from("Y2");
    mv_num.variables[3].title = String::from("Z");
    for r in 0..12 {
        mv_num.variables[0].cells[r] = Cell::number(0.001 * 2.0_f64.powi(r as i32));
        mv_num.variables[1].cells[r] = Cell::number(10.0 + 4.0 * r as f64);
        mv_num.variables[2].cells[r] = Cell::number(12.0 + 3.5 * r as f64);
        mv_num.variables[3].cells[r] = Cell::number(2.0 + 0.5 * r as f64);
    }

    let raw_xs = [0.001, 0.003, 0.01, 0.03, 0.1, 0.3, 1.0, 3.0, 10.0, 30.0, 100.0, 300.0];
    let log_xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0, -3.5];

    vec![
        ("xy_raw", DataSheet::new("xy-raw", "XY Raw", TableArchetype::Xy(xy_raw)).expect("ds")),
        ("xy_log", DataSheet::new("xy-log", "XY Log", TableArchetype::Xy(xy_log)).expect("ds")),
        ("xy_binary", DataSheet::new("xy-bin", "XY Binary", TableArchetype::Xy(xy_binary)).expect("ds")),
        ("col_unpaired", DataSheet::new("col-unp", "Col Unpaired", TableArchetype::Column(col_unpaired)).expect("ds")),
        ("col_matched", DataSheet::new("col-mat", "Col Matched", TableArchetype::Column(col_matched)).expect("ds")),
        ("col_pvalues", DataSheet::new("col-p", "Col PValues", TableArchetype::Column(col_pvalues)).expect("ds")),
        ("grouped_2way", DataSheet::new("grp-2", "Grouped 2W", TableArchetype::Grouped(grouped_2way)).expect("ds")),
        ("grouped_3way", DataSheet::new("grp-3", "Grouped 3W", TableArchetype::Grouped(grouped_3way)).expect("ds")),
        ("contingency", DataSheet::new("cont-1", "Contingency", TableArchetype::Contingency(cont)).expect("ds")),
        ("cont_cmh", DataSheet::new("cont-cmh", "Contingency CMH", TableArchetype::Contingency(cont_cmh)).expect("ds")),
        ("survival_2", DataSheet::new("surv-2", "Survival 2", TableArchetype::Survival(surv2)).expect("ds")),
        ("survival_3", DataSheet::new("surv-3", "Survival 3", TableArchetype::Survival(surv3)).expect("ds")),
        ("nested", DataSheet::new("nest-1", "Nested", TableArchetype::Nested(nested)).expect("ds")),
        ("parts_of_whole", DataSheet::new("pow-1", "Parts", TableArchetype::PartsOfWhole(pow)).expect("ds")),
        ("mv_raw", DataSheet::new("mv-raw", "MV Raw", TableArchetype::MultipleVariables(build_mv(raw_xs))).expect("ds")),
        ("mv_log", DataSheet::new("mv-log", "MV Log", TableArchetype::MultipleVariables(build_mv(log_xs))).expect("ds")),
        ("mv_num", DataSheet::new("mv-num", "MV Num", TableArchetype::MultipleVariables(mv_num)).expect("ds")),
    ]
}

/// Normalize ONLY truly dynamic fields (`RandomSample.seed`) and runtime-inferred column bindings
/// (where catalog holds static column placeholders while Dialog/Engine bind concrete columns of the
/// sheet). Every algorithmic/statistical default (method, multiplicity, equation, alpha, seed,
/// noise, row_count, visible_metrics, etc.) is compared strictly without normalization.
fn normalize_dynamic_and_column_bindings(kind: &mut AnalysisKind, is_engine: bool) {
    match kind {
        AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed, .. }) => {
            if is_engine {
                assert!((1..=MAX_JS_SAFE_SEED).contains(seed), "engine random_sample seed out of JS-safe range: {seed}");
            }
            *seed = 0;
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_time_column, mv_status_column, mv_group_column, .. }) => {
            *mv_time_column = None;
            *mv_status_column = None;
            *mv_group_column = None;
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { time_column, status_column, predictor_columns, .. }) => {
            *time_column = 0;
            *status_column = 1;
            predictor_columns.clear();
        }
        AnalysisKind::NonlinearRegression(fit) => {
            fit.mv_x_columns.clear();
            fit.mv_y_column = None;
            fit.mv_group_columns.clear();
        }
        AnalysisKind::Ancova(anc) => {
            anc.response_column = 0;
            anc.group_column = 1;
            anc.covariate_columns.clear();
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            glm.response_column = 0;
            glm.predictor_columns.clear();
        }
        AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. }) => {
            *response_column = None;
            predictor_columns.clear();
        }
        AnalysisKind::Manova(manova) => {
            manova.group_column = None;
            manova.response_columns.clear();
        }
        AnalysisKind::CochranMantelHaenszel(cmh) => {
            cmh.exposure_column = None;
            cmh.outcome_column = None;
            cmh.stratum_column = None;
            cmh.count_column = None;
        }
        AnalysisKind::CompetingRisks(cr) => {
            cr.time_column = None;
            cr.status_column = None;
            cr.group_column = None;
        }
        AnalysisKind::BlandAltman(ba) => {
            ba.xy_compare_x_vs_y = None;
            ba.xy_y_column = None;
        }
        _ => {}
    }
}

fn collect_json_diffs(prefix: &str, a: &Value, b: &Value, out: &mut BTreeMap<String, (Value, Value)>) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(ma), Value::Object(mb)) => {
            let mut keys: BTreeSet<&str> = ma.keys().map(String::as_str).collect();
            keys.extend(mb.keys().map(String::as_str));
            for key in keys {
                let next = if prefix.is_empty() { key.to_owned() } else { format!("{prefix}.{key}") };
                match (ma.get(key), mb.get(key)) {
                    (Some(va), Some(vb)) => collect_json_diffs(&next, va, vb, out),
                    (va, vb) => {
                        out.insert(next, (va.cloned().unwrap_or(Value::Null), vb.cloned().unwrap_or(Value::Null)));
                    }
                }
            }
        }
        _ => {
            out.insert(prefix.to_owned(), (a.clone(), b.clone()));
        }
    }
}

fn run_engine_shorthand(sheet: &DataSheet, engine_cmd: &str, shorthand: &str) -> Result<AnalysisKind, String> {
    let mut doc = ProjectDocument::new("Parity").map_err(|e| e.to_string())?;
    doc.add_data_sheet(sheet.clone()).map_err(|e| e.to_string())?;
    let mut session = Session::from_document(doc);
    let out = session
        .execute(
            engine_cmd,
            json!({
                "sheet_id": "res-parity",
                "source_sheet_id": sheet.id.as_str(),
                "kind": shorthand,
                "allow_failed": true,
            }),
        )
        .map_err(|e| format!("{engine_cmd}({shorthand}) on {} failed: {e}", sheet.id.as_str()))?;
    let rs_id = out.payload.get("sheet_id").and_then(Value::as_str).unwrap_or("res-parity");
    session
        .document()
        .result_sheet(&SheetId::new(rs_id))
        .map(|rs| rs.analysis.kind.clone())
        .ok_or_else(|| format!("missing result sheet `{rs_id}` after {engine_cmd}({shorthand})"))
}

#[test]
fn analysis_catalog_dialog_and_engine_shorthand_parity_guard() {
    // 1. Assert exact 1-to-1 coverage of ANALYSIS_CATALOG.
    let catalog_ids: BTreeSet<&str> = ANALYSIS_CATALOG.iter().map(|item| item.id).collect();
    let mapped_ids: BTreeSet<&str> = CATALOG_ENGINE_MAP.iter().map(|m| m.catalog_id).collect();
    assert_eq!(CATALOG_ENGINE_MAP.len(), ANALYSIS_CATALOG.len(), "CATALOG_ENGINE_MAP length must match ANALYSIS_CATALOG");
    assert_eq!(mapped_ids, catalog_ids, "CATALOG_ENGINE_MAP IDs must match ANALYSIS_CATALOG 1-to-1");

    let fixtures = build_fixture_matrix();
    let allowlist: BTreeSet<(&str, &str, &str, &str)> = PINNED_DIVERGENCES.iter().copied().collect();
    let mut observed_allowlisted: BTreeSet<(&str, &str, &str, &str)> = BTreeSet::new();
    let mut unlisted_failures: Vec<String> = Vec::new();

    for mapping in CATALOG_ENGINE_MAP {
        let item = ANALYSIS_CATALOG.iter().find(|it| it.id == mapping.catalog_id).expect("catalog item");
        let mut tested_any_fixture = false;

        for (fixture_tag, sheet) in &fixtures {
            if !item.is_compatible_with(sheet.kind()) || skip_engine_for_fixture_domain(mapping.catalog_id, fixture_tag) {
                continue;
            }
            tested_any_fixture = true;

            let mut cat_kind = default_analysis_kind_for_sheet(mapping.catalog_id, sheet, &[])
                .unwrap_or_else(|| panic!("missing default_analysis_kind_for_sheet for `{}` on `{fixture_tag}`", mapping.catalog_id));
            let mut dlg = AnalyzeDialogState::default();
            dlg.open_for_data_sheet(sheet);
            dlg.select_catalog_entry(mapping.catalog_id);
            let mut dlg_kind = dlg
                .build_analysis_kind()
                .unwrap_or_else(|| panic!("missing AnalyzeDialogState::build_analysis_kind for `{}` on `{fixture_tag}`", mapping.catalog_id));
            let mut eng_kind = match run_engine_shorthand(sheet, mapping.engine_cmd, mapping.engine_shorthand) {
                Ok(k) => k,
                Err(e) => {
                    unlisted_failures.push(format!("ENGINE_ERR({}, {fixture_tag}): {e}", mapping.catalog_id));
                    continue;
                }
            };

            normalize_dynamic_and_column_bindings(&mut cat_kind, false);
            normalize_dynamic_and_column_bindings(&mut dlg_kind, false);
            normalize_dynamic_and_column_bindings(&mut eng_kind, true);

            let cat_v = serde_json::to_value(&cat_kind).expect("serialize cat");
            let dlg_v = serde_json::to_value(&dlg_kind).expect("serialize dlg");
            let eng_v = serde_json::to_value(&eng_kind).expect("serialize eng");

            for (pair_tag, lhs, rhs) in
                [("catalog_vs_dialog", &cat_v, &dlg_v), ("catalog_vs_engine", &cat_v, &eng_v), ("dialog_vs_engine", &dlg_v, &eng_v)]
            {
                let mut diffs = BTreeMap::new();
                collect_json_diffs("", lhs, rhs, &mut diffs);
                for (field_path, (lv, rv)) in diffs {
                    if let Some(allow_entry) = PINNED_DIVERGENCES
                        .iter()
                        .copied()
                        .find(|&(c, f, p, fp)| c == mapping.catalog_id && f == *fixture_tag && p == pair_tag && fp == field_path.as_str())
                    {
                        observed_allowlisted.insert(allow_entry);
                    } else {
                        unlisted_failures.push(format!("({}, {fixture_tag}, {pair_tag}, {field_path}): lhs={lv} vs rhs={rv}", mapping.catalog_id));
                    }
                }
            }
        }

        assert!(tested_any_fixture, "catalog entry `{}` matched zero fixtures in the 8-archetype matrix", mapping.catalog_id);
    }

    assert!(
        unlisted_failures.is_empty(),
        "UNLISTED UI-Catalog / Dialog / Engine divergences ({}):\n{}",
        unlisted_failures.len(),
        unlisted_failures.join("\n")
    );

    let stale: Vec<_> = allowlist.difference(&observed_allowlisted).copied().collect();
    assert!(stale.is_empty(), "STALE PINNED_DIVERGENCES entries that no longer diverge (remove them from allowlist!):\n{stale:#?}");
}

#[test]
fn ui_state_pass2_intent_builders_and_defaults_match_engine() {
    // 1. SimulateDistributionsDialogState default seed == 1 (matches Engine `table.simulateDistributions`).
    assert_eq!(SimulateDistributionsDialogState::default().seed, 1);

    // 2. `transform.random_sample` `build_create_new_intent` draws a valid JS-safe seed when `sample_seed` is `None`.
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 12).expect("col");
    let ds = DataSheet::new("d-col", "Cohort", TableArchetype::Column(col)).expect("ds");
    let mut az = AnalyzeDialogState::default();
    az.open_for_data_sheet(&ds);
    az.select_catalog_entry("transform.random_sample");
    az.sample_seed = None;
    let intent = az.build_create_new_intent().expect("random_sample intent");
    let seed = intent.params.pointer("/kind/Transform/RandomSample/seed").and_then(Value::as_u64).expect("seed u64");
    assert!((1..=MAX_JS_SAFE_SEED).contains(&seed), "seed out of JS-safe range: {seed}");

    // 3. `fit.nonlinear` on raw-positive vs log-X MV tables matches `AnalyzeDialogState`.
    let fixtures = build_fixture_matrix();
    let mv_raw = &fixtures.iter().find(|(tag, _)| *tag == "mv_raw").expect("mv_raw").1;
    let mv_log = &fixtures.iter().find(|(tag, _)| *tag == "mv_log").expect("mv_log").1;
    let Some(AnalysisKind::NonlinearRegression(raw_fit)) = default_analysis_kind_for_sheet("fit.nonlinear", mv_raw, &[]) else {
        panic!("expected nonlinear fit for mv_raw");
    };
    assert_eq!(raw_fit.equation_id, "agonist_vs_response_4pl");
    let Some(AnalysisKind::NonlinearRegression(log_fit)) = default_analysis_kind_for_sheet("fit.nonlinear", mv_log, &[]) else {
        panic!("expected nonlinear fit for mv_log");
    };
    assert_eq!(log_fit.equation_id, "log_agonist_vs_response_4pl");

    // 4. `default_km_multiplicity_for_sheet`: valid 3-level MV table -> HolmBonferroni; incomplete MV table (no status col) -> None.
    assert_eq!(default_km_multiplicity_for_sheet(mv_raw, &[], None, &[]), MultiplicityMethod::HolmBonferroni);
    let mut mv_incomplete = MultipleVariablesTable::new(2, 6).expect("mv_incomplete");
    mv_incomplete.variables[0].lock_role(VariableRole::Categorical);
    for r in 0..6 {
        mv_incomplete.variables[0].cells[r] = Cell::text(["A", "B", "C"][r % 3]);
        mv_incomplete.variables[1].cells[r] = Cell::number(10.0 + r as f64); // not 0/1 status
    }
    let ds_inc = DataSheet::new("mv-inc", "MV No Status", TableArchetype::MultipleVariables(mv_incomplete)).expect("ds");
    assert_eq!(default_km_multiplicity_for_sheet(&ds_inc, &[], None, &[]), MultiplicityMethod::None);

    // 5. `ExportDocxState::commit_params` omits `methods_scope` when `include_methods` is false, and `vector_format` when no figures selected.
    let mut doc = ProjectDocument::new("Docx Gate").expect("doc");
    doc.add_data_sheet(ds).expect("add ds");
    let docx_no_methods = ExportDocxState { include_methods: false, ..ExportDocxState::default() };
    let docx_params = docx_no_methods.commit_params(&doc);
    assert!(docx_params.get("methods_scope").is_none(), "methods_scope must be omitted when include_methods=false: {docx_params}");
    assert!(docx_params.get("vector_format").is_none(), "vector_format must be omitted when figure_sheet_ids is empty: {docx_params}");

    // 6. `ApplyPipelineState::commit_intent` omits graph-only flags when `apply_graphs == false`.
    let ap = ApplyPipelineState {
        donor_sheet_id: Some(SheetId::new("d-col")),
        target_sheet_ids: vec![SheetId::new("d-target")],
        apply_analyses: true,
        apply_graphs: false,
        apply_layouts: false,
        replace_uninitialized_graphs: true,
        reset_manual_axis_limits: true,
        ..ApplyPipelineState::default()
    };
    let ap_intent = ap.commit_intent().expect("applyPipeline intent");
    assert!(ap_intent.params.get("replace_uninitialized_graphs").is_none());
    assert!(ap_intent.params.get("reset_manual_axis_limits").is_none());

    // 7. `PairwiseComparisonsState`: `cld_commit_intent` forces `brackets_only` when disabling CLD.
    let cld_off = PairwiseComparisonsState {
        graph_sheet_id: Some(SheetId::new("g1")),
        cld_enabled: false,
        had_cld_on_graph: true,
        display_mode: PairwiseDisplayMode::CompactLetterDisplayOnly,
        ..PairwiseComparisonsState::default()
    };
    let cld_intent = cld_off.cld_commit_intent().expect("cld off intent");
    assert_eq!(cld_intent.params["enabled"], json!(false));
    assert_eq!(cld_intent.params["pairwise_display_mode"], json!("brackets_only"));
}

#[test]
fn normality_ignores_saved_descriptive_summary_defaults_and_commits_cleanly() {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 10).expect("col");
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        for r in 0..10 {
            ds.cells[r][0] = Cell::number(10.0 + (c * 5 + r) as f64);
        }
    }
    let ds = DataSheet::new("d-norm", "Assay", TableArchetype::Column(col)).expect("ds");
    let mut doc = ProjectDocument::new("Normality Defaults").expect("doc");
    doc.add_data_sheet(ds.clone()).expect("add ds");

    let saved_default = curvebook_doc::DescriptiveSpec {
        significant_digits: Some(4),
        custom_upper_percentile: Some(90.0),
        ..curvebook_doc::DescriptiveSpec::for_new_analysis()
    };
    let mut az = AnalyzeDialogState::default();
    az.open_for_data_sheet(&ds);
    az.apply_saved_descriptive_default(&saved_default);
    az.select_catalog_entry("stats.normality");

    let intent = az.build_create_new_intent().expect("normality intent");
    let mut session = Session::from_document(doc);
    let out = session
        .execute(&intent.command_id, intent.params)
        .expect("normality with saved descriptive defaults must execute cleanly against Session::execute");
    let rs_id = out.payload.get("sheet_id").and_then(Value::as_str).expect("result sheet_id");
    let rs = session.document().result_sheet(&SheetId::new(rs_id)).expect("result sheet");
    let AnalysisKind::DescriptiveStats(desc) = &rs.analysis.kind else {
        panic!("expected DescriptiveStats");
    };
    assert!(desc.normality_only);
    assert_eq!(desc.significant_digits, None);
    assert_eq!(desc.custom_upper_percentile, None);
}

#[test]
fn factorial_anova_multiplicity_switch_clears_inapplicable_posthoc_selectors_for_engine() {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).expect("grp");
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        for r in 0..3 {
            ds.cells[r][0] = Cell::number(10.0 + (c * 6 + r) as f64);
            ds.cells[r][1] = Cell::number(11.5 + (c * 6 + r) as f64);
        }
    }
    let ds = DataSheet::new("g-fac", "Two-Way", TableArchetype::Grouped(grp)).expect("ds");
    let mut doc = ProjectDocument::new("Factorial Post-Hoc").expect("doc");
    doc.add_data_sheet(ds).expect("add ds");

    let mut initial = curvebook_doc::FactorialAnovaSpec::default();
    initial.multiplicity.method = MultiplicityMethod::TukeyHsd;
    initial.all_pairs_factor = Some(0);
    let mut session = Session::from_document(doc);
    session
        .execute("analysis.run", json!({ "sheet_id": "r-fac", "source_sheet_id": "g-fac", "kind": AnalysisKind::FactorialAnova(initial) }))
        .expect("seed factorial anova");

    // 1. Switching from Tukey + all_pairs_factor to Dunnett clears all_pairs_factor and commits cleanly.
    let rs = session.document().result_sheet(&SheetId::new("r-fac")).expect("r-fac").clone();
    let mut edit = EditAnalysisParametersState::default();
    edit.open_for_result(&rs);
    edit.set_multiplicity_method(MultiplicityMethod::Dunnett { control_column: 0 }).expect("set Dunnett");
    let intent_dunnett = edit.commit_intent().expect("dunnett commit intent");
    session
        .execute(&intent_dunnett.command_id, intent_dunnett.params)
        .expect("FactorialAnova Dunnett commit after Tukey+all_pairs_factor must succeed");
    let rs_after_dunnett = session.document().result_sheet(&SheetId::new("r-fac")).expect("r-fac").clone();
    let AnalysisKind::FactorialAnova(fac_dunnett) = &rs_after_dunnett.analysis.kind else {
        panic!("expected FactorialAnova");
    };
    assert_eq!(fac_dunnett.all_pairs_factor, None);

    // 2. Switching to None clears control_factor, all_pairs_factor, and preselected_pairs and commits cleanly.
    let mut edit_none = EditAnalysisParametersState::default();
    edit_none.open_for_result(&rs_after_dunnett);
    if let Some(draft) = edit_none.draft.as_mut()
        && let AnalysisKind::FactorialAnova(fac) = &mut draft.kind
    {
        fac.control_factor = Some(1);
        fac.comparison_family_mode = curvebook_doc::FactorialComparisonFamilyMode::PreselectedPairs;
        fac.preselected_pairs = vec![(0, 1)];
    }
    edit_none.set_multiplicity_method(MultiplicityMethod::None).expect("set None");
    let intent_none = edit_none.commit_intent().expect("none commit intent");
    session.execute(&intent_none.command_id, intent_none.params).expect("FactorialAnova None commit must succeed after clearing post-hoc selectors");
    let rs_after_none = session.document().result_sheet(&SheetId::new("r-fac")).expect("r-fac");
    let AnalysisKind::FactorialAnova(fac_none) = &rs_after_none.analysis.kind else {
        panic!("expected FactorialAnova");
    };
    assert_eq!(fac_none.multiplicity.method, MultiplicityMethod::None);
    assert_eq!(fac_none.control_factor, None);
    assert_eq!(fac_none.all_pairs_factor, None);
    assert!(fac_none.preselected_pairs.is_empty());
}

#[test]
fn correlation_matrix_edit_commit_omits_dead_keys_and_spawns_heatmap_cleanly() {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 6).expect("col");
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        for r in 0..6 {
            ds.cells[r][0] = Cell::number(10.0 + (c * 3 + r) as f64);
        }
    }
    let ds = DataSheet::new("c-corr", "Assay", TableArchetype::Column(col)).expect("ds");
    let mut doc = ProjectDocument::new("Corr Edit").expect("doc");
    doc.add_data_sheet(ds).expect("add ds");

    let mut session = Session::from_document(doc);
    session
        .execute("stats.run", json!({ "sheet_id": "r-corr", "source_sheet_id": "c-corr", "kind": "correlation_matrix" }))
        .expect("seed correlation matrix");

    let rs = session.document().result_sheet(&SheetId::new("r-corr")).expect("r-corr").clone();
    let mut edit = EditAnalysisParametersState::default();
    edit.open_for_result(&rs);
    edit.set_correlation_all_pairs(true);
    edit.set_correlation_heatmap(true).expect("enable heatmap");

    let intents = edit.commit_intents(Some(session.document()));
    assert_eq!(intents.len(), 2, "expected analysis.updateParams + linked Heatmap graph.create");
    assert_eq!(intents[0].command_id, "analysis.updateParams");
    assert!(intents[0].params.get("correlation_all_pairs").is_none(), "must not emit dead correlation_all_pairs key");
    assert!(intents[0].params.get("correlation_heatmap").is_none(), "must not emit dead correlation_heatmap key");
    assert_eq!(intents[1].command_id, "graph.create");

    for intent in intents {
        session.execute(&intent.command_id, intent.params).expect("correlation edit intent must execute cleanly against Session::execute");
    }
    assert_eq!(session.document().graph_sheets.len(), 1, "linked correlation heatmap graph must be created");
}
