use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellValue, CmhSpec, ContingencySpec, ContingencyTable, CurveContrastAdjustment, CurveContrastFamily,
    CurveParameterContrastSpec, DataSheet, FactorialAnovaSpec, GlmFamily, GlmSpec, LevelNumbering, MultipleVariablesTable, MultivariateSpec,
    NonlinearFitSpec, NormalizeAnchor, SubcolumnMode, TableArchetype, TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec, VariableRole, XyTable,
};
use curvebook_fit::FitError;
use curvebook_stats::StatsError;
use curvebook_transform::TransformError;

use super::{enrich_fit_error, enrich_stats_error, enrich_transform_error};

#[test]
fn f39_and_f44_error_context_covers_nnt_xy_mv_factorial_and_poisoned_sentinels() {
    let poison = curvebook_doc::MAX_DATA_SETS + 1;

    // 1. `#293` #8: NNT `nnt_treatment_row` & `nnt_outcome_column` poisoned sentinels.
    let mut ct = ContingencyTable::new(2, 2).unwrap();
    ct.row_titles = vec![String::from("Placebo"), String::from("Treated")];
    ct.data_sets[0].title = String::from("Alive");
    ct.data_sets[1].title = String::from("Event");
    let ct_ds = DataSheet::new("ct-nnt", "NNT", TableArchetype::Contingency(ct)).unwrap();
    let ct_spec = AnalysisSpec::new("res-nnt", "ct-nnt", AnalysisKind::Contingency(ContingencySpec::default())).unwrap();
    let row_msg = enrich_stats_error(
        &ct_ds,
        &ct_spec,
        &StatsError::InvalidParameter { name: "nnt_treatment_row", value: poison as f64 },
        format!("invalid parameter `nnt_treatment_row` = {poison}"),
    );
    assert!(row_msg.contains("row deleted or invalidated") && !row_msg.contains("1025") && !row_msg.contains("1026"), "nnt row: {row_msg}");
    let col_msg = enrich_stats_error(
        &ct_ds,
        &ct_spec,
        &StatsError::InvalidParameter { name: "nnt_outcome_column", value: poison as f64 },
        format!("invalid parameter `nnt_outcome_column` = {poison}"),
    );
    assert!(col_msg.contains("column invalidated") && !col_msg.contains("1025") && !col_msg.contains("1026"), "nnt col: {col_msg}");

    // 2. `#293` #9: XY Multivariate `col_count` = 1 + xy.column_count() (valid last Y index 2 is NOT flagged OOB).
    let xy = XyTable::new(SubcolumnMode::Single, 2, 4).unwrap();
    let xy_ds = DataSheet::new("xy-mv", "XY MV", TableArchetype::Xy(xy)).unwrap();
    let mut pca_spec = AnalysisSpec::new(
        "res-pca",
        "xy-mv",
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: None,
            pcr_outcome_column: None,
            retention_rule: Default::default(),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    pca_spec.selected_data_sets = vec![0, 1, 2];
    let pca_msg = enrich_stats_error(
        &xy_ds,
        &pca_spec,
        &StatsError::InvalidParameter { name: "selected_data_sets", value: 2.0 },
        String::from("invalid parameter `selected_data_sets` = 2"),
    );
    assert!(!pca_msg.contains("out of range"), "valid last Y index 2 must not be flagged OOB: {pca_msg}");

    // 3. `#293` #10: MV FactorialAnova uses `all_pairs_factor` when `control_factor` is None.
    let mut mv = MultipleVariablesTable::new(3, 2).unwrap();
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[0].cells[0] = Cell::text("F0A");
    mv.variables[1].cells[0] = Cell::text("F1Target");
    let mv_ds = DataSheet::new("mv-fac", "MV Fac", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut fac_spec = AnalysisSpec::new(
        "res-fac",
        "mv-fac",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multifactor_columns: vec![0, 1],
            response_column: Some(2),
            control_factor: None,
            all_pairs_factor: Some(1),
            ..Default::default()
        }),
    )
    .unwrap();
    fac_spec.level_numbering = vec![LevelNumbering::single(0, vec![String::from("F0A")]), LevelNumbering::single(1, vec![String::from("F1Target")])];
    let fac_msg = enrich_stats_error(
        &mv_ds,
        &fac_spec,
        &StatsError::InvalidParameter { name: "control_column", value: 0.0 },
        String::from("invalid parameter `control_column` = 0"),
    );
    assert!(fac_msg.contains("F1Target"), "expected factor 1 level F1Target, got: {fac_msg}");

    // 4. F39 & `#293` #14: Poisoned Fit VsControl & Normalize ControlColumnMean never leak `1026`.
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.parameter_contrasts = Some(CurveParameterContrastSpec {
        family: CurveContrastFamily::VsControl { control_dataset_index: poison },
        adjustment: CurveContrastAdjustment::Holm,
        prefer_profile_ci: false,
        ..CurveParameterContrastSpec::default()
    });
    let nl_spec = AnalysisSpec::new("res-nl-p", "xy-mv", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let fit_msg = enrich_fit_error(
        &xy_ds,
        &nl_spec,
        &FitError::InvalidParameter { name: "control_dataset_index", reason: String::from("invalidated") },
        String::from("invalid parameter `control_dataset_index`: invalidated"),
    );
    assert!(fit_msg.contains("deleted or invalidated") && !fit_msg.contains("1026"), "fit poison: {fit_msg}");

    let norm_spec = AnalysisSpec::new(
        "res-norm-p",
        "xy-mv",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::ControlColumnMean { column: poison },
            output_percent: true,
            per_data_set: false,
        }),
    )
    .unwrap();
    let tr_msg = enrich_transform_error(
        &xy_ds,
        &norm_spec,
        &TransformError::InvalidSpec { message: String::from("control column 1026 out of bounds") },
        String::from("control column 1026 out of bounds"),
    );
    assert!(tr_msg.contains("deleted or invalidated") && !tr_msg.contains("1026"), "norm poison: {tr_msg}");

    let hooked_norm_spec = AnalysisSpec::new(
        "res-norm-hook-p",
        "xy-mv",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::Hooked(curvebook_doc::HookSource::ColumnTitleValue {
                data_sheet_id: curvebook_doc::SheetId::new("xy-mv"),
                data_set_index: poison,
            }),
            output_percent: true,
            per_data_set: false,
        }),
    )
    .unwrap();
    let hook_msg = enrich_transform_error(
        &xy_ds,
        &hooked_norm_spec,
        &TransformError::MissingHook { description: format!("column {poison} not found") },
        format!("missing hook: column {poison} not found"),
    );
    assert!(hook_msg.contains("deleted or invalidated") && !hook_msg.contains("1025") && !hook_msg.contains("1026"), "norm hook poison: {hook_msg}");

    // 5. F59a: `logistic_text_levels` names response column & excluded level, and default missing
    //    `reference_levels` names both predictor column & default baseline level.
    let mut mv_log = MultipleVariablesTable::new(2, 2).unwrap();
    mv_log.variables[0].title = String::from("Outcome");
    mv_log.variables[0].lock_role(VariableRole::Categorical);
    mv_log.variables[0].cells[0] = Cell { value: CellValue::Text(String::from("No")), excluded: true };
    mv_log.variables[0].cells[1] = Cell::text("Yes");
    mv_log.variables[1].title = String::from("Treatment");
    mv_log.variables[1].lock_role(VariableRole::Categorical);
    mv_log.variables[1].cells[0] = Cell { value: CellValue::Text(String::from("Control")), excluded: true };
    mv_log.variables[1].cells[1] = Cell::text("Drug");
    let mv_log_ds = DataSheet::new("mv-log", "MV Log", TableArchetype::MultipleVariables(mv_log)).unwrap();
    let glm_spec = AnalysisSpec::new(
        "res-glm-f59",
        "mv-log",
        AnalysisKind::GeneralizedLinearModel(GlmSpec { response_column: 0, predictor_columns: vec![1], ..Default::default() }),
    )
    .unwrap();
    let log_msg = enrich_stats_error(
        &mv_log_ds,
        &glm_spec,
        &StatsError::InvalidParameter { name: "logistic_text_levels", value: 1.0 },
        String::from("invalid parameter `logistic_text_levels` = 1"),
    );
    assert!(log_msg.contains("Outcome") && log_msg.contains("No") && log_msg.contains("Yes"), "logistic_text_levels: {log_msg}");
    let ref_msg = enrich_stats_error(
        &mv_log_ds,
        &glm_spec,
        &StatsError::InvalidParameter { name: "reference_levels", value: 1.0 },
        String::from("invalid parameter `reference_levels` = 1"),
    );
    assert!(ref_msg.contains("Treatment") && ref_msg.contains("Control") && ref_msg.contains("Drug"), "default reference_levels: {ref_msg}");
}

#[test]
fn f59d_pinned_binary_level_errors_name_column_and_missing_level() {
    let mut mv = MultipleVariablesTable::new(4, 4).unwrap();
    mv.variables[0].title = String::from("Exposure");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Outcome");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Stratum");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].title = String::from("Signal");

    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::text(if r < 2 { "Drug" } else { "Vehicle" });
        mv.variables[1].cells[r] = Cell::text(if r % 2 == 0 { "Event" } else { "Healthy" });
        mv.variables[2].cells[r] = Cell::text("Center1");
        mv.variables[3].cells[r] = Cell::number(10.0 + r as f64);
    }
    // Exclude all Vehicle rows in Exposure and all Event rows in Outcome.
    mv.variables[0].cells[2].excluded = true;
    mv.variables[0].cells[3].excluded = true;
    mv.variables[1].cells[0].excluded = true;
    mv.variables[1].cells[2].excluded = true;
    let ds = DataSheet::new("mv-pin", "Pinned MV", TableArchetype::MultipleVariables(mv)).unwrap();

    // 1. TwoGroupComparison `mv_group_level` names column `Exposure` and missing pinned level `Vehicle`.
    let mut tg_spec = AnalysisSpec::new(
        "res-tg-pin",
        "mv-pin",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::WelchT,
            mv_group_column: Some(0),
            mv_response_column: Some(3),
            ..Default::default()
        }),
    )
    .unwrap();
    tg_spec.level_numbering = vec![LevelNumbering::single(0, vec![String::from("Vehicle"), String::from("Drug")])];
    let tg_msg = enrich_stats_error(
        &ds,
        &tg_spec,
        &StatsError::InvalidParameter { name: "mv_group_level", value: 0.0 },
        String::from("invalid parameter `mv_group_level` = 0"),
    );
    assert!(tg_msg.contains("Exposure") && tg_msg.contains("Vehicle"), "mv_group_level: {tg_msg}");

    // 2. CMH `exposure_level` and `outcome_level` name column title and missing pinned level.
    let mut cmh_spec = AnalysisSpec::new(
        "res-cmh-pin",
        "mv-pin",
        AnalysisKind::CochranMantelHaenszel(CmhSpec {
            exposure_column: Some(0),
            outcome_column: Some(1),
            stratum_column: Some(2),
            ..Default::default()
        }),
    )
    .unwrap();
    cmh_spec.level_numbering = vec![
        LevelNumbering::single(0, vec![String::from("Vehicle"), String::from("Drug")]),
        LevelNumbering::single(1, vec![String::from("Event"), String::from("Healthy")]),
    ];
    let exp_msg = enrich_stats_error(
        &ds,
        &cmh_spec,
        &StatsError::InvalidParameter { name: "exposure_level", value: 0.0 },
        String::from("invalid parameter `exposure_level` = 0"),
    );
    assert!(exp_msg.contains("Exposure") && exp_msg.contains("Vehicle"), "exposure_level: {exp_msg}");
    let out_msg = enrich_stats_error(
        &ds,
        &cmh_spec,
        &StatsError::InvalidParameter { name: "outcome_level", value: 1.0 },
        String::from("invalid parameter `outcome_level` = 1"),
    );
    assert!(out_msg.contains("Outcome") && out_msg.contains("Event"), "outcome_level: {out_msg}");

    // 3. Logistic GLM `logistic_text_levels` with pinned outcome names `Outcome` and missing `Event`
    //    (and when a 3rd active level appears, reports the real active count rather than `resp_col`).
    let mut glm_spec = AnalysisSpec::new(
        "res-glm-pin",
        "mv-pin",
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Logistic,
            response_column: 1,
            predictor_columns: vec![3],
            ..Default::default()
        }),
    )
    .unwrap();
    glm_spec.level_numbering = vec![LevelNumbering::single(1, vec![String::from("Healthy"), String::from("Event")])];
    let log_missing = enrich_stats_error(
        &ds,
        &glm_spec,
        &StatsError::InvalidParameter { name: "logistic_text_levels", value: 1.0 },
        String::from("invalid parameter `logistic_text_levels` = 1"),
    );
    assert!(
        log_missing.contains("Outcome") && log_missing.contains("Event") && log_missing.contains("missing pinned"),
        "logistic missing: {log_missing}"
    );

    // 3b. Extra 3rd active level on pinned logistic outcome reports `3 active level(s)` (not `value = resp_col = 1`).
    let mut mv3 = MultipleVariablesTable::new(2, 3).unwrap();
    mv3.variables[0].title = String::from("Dose");
    mv3.variables[1].title = String::from("Outcome");
    mv3.variables[1].lock_role(VariableRole::Categorical);
    for (r, lbl) in ["Healthy", "Event", "Borderline"].into_iter().enumerate() {
        mv3.variables[0].cells[r] = Cell::number((r + 1) as f64);
        mv3.variables[1].cells[r] = Cell::text(lbl);
    }
    let ds3 = DataSheet::new("mv-pin-3", "Pinned 3", TableArchetype::MultipleVariables(mv3)).unwrap();
    let log_extra = enrich_stats_error(
        &ds3,
        &glm_spec,
        &StatsError::InvalidParameter { name: "logistic_text_levels", value: 1.0 },
        String::from("invalid parameter `logistic_text_levels` = 1"),
    );
    assert!(
        log_extra.contains("Outcome") && log_extra.contains("3 active level(s)") && log_extra.contains("Healthy") && log_extra.contains("Event"),
        "logistic extra 3rd level: {log_extra}"
    );
}
