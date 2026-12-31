#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::partial_omega_squared;

/// Closed-form identity for partial omega squared (Olejnik & Algina 2003; Maxwell & Delaney 2004):
/// `omega_p^2 = (SS_eff - df_eff * MS_err) / (SS_eff + (N - df_eff) * MS_err)`
///            `= df_eff * (F - 1) / (df_eff * (F - 1) + N)` where `F = (SS_eff / df_eff) / MS_err`.
#[test]
fn partial_omega_squared_matches_closed_form_f_identity_and_is_scale_invariant() {
    let cases = [
        // (df_eff, f_stat, n, expected = df*(F-1) / (df*(F-1) + N))
        (1.0, 4.0, 20_usize, 3.0 / 23.0),
        (2.0, 5.0, 30_usize, 8.0 / 38.0),
        (3.0, 10.0, 50_usize, 27.0 / 77.0),
        (4.0, 2.5, 40_usize, 6.0 / 46.0),
    ];
    for (df_eff, f_stat, n, expected) in cases {
        for ms_err in [1.0e-6, 1.0, 4.5, 1.0e4] {
            let ss_term = df_eff * f_stat * ms_err;
            let got = partial_omega_squared(ss_term, df_eff, ms_err, n);
            assert!((got - expected).abs() < 1e-12, "df={df_eff}, F={f_stat}, N={n}, ms_err={ms_err}: got {got}, expected {expected}");
            assert!((0.0..=1.0).contains(&got));
        }
    }
}

#[test]
fn partial_omega_squared_clamps_nonpositive_f_minus_1_and_handles_degenerates() {
    // F < 1 (SS_term < df_term * MS_err) and F == 1 clamp to 0.0 (never negative).
    assert_eq!(partial_omega_squared(1.5, 2.0, 1.0, 24), 0.0);
    assert_eq!(partial_omega_squared(2.0, 2.0, 1.0, 24), 0.0);
    assert_eq!(partial_omega_squared(0.0, 2.0, 3.0, 24), 0.0);

    // Zero error variance with positive effect SS yields 1.0.
    assert_eq!(partial_omega_squared(12.0, 2.0, 0.0, 24), 1.0);

    // Degenerate zero/non-finite inputs return 0.0 without panicking or producing NaN.
    assert_eq!(partial_omega_squared(0.0, 2.0, 0.0, 24), 0.0);
    assert_eq!(partial_omega_squared(f64::NAN, 2.0, 1.0, 24), 0.0);
    assert_eq!(partial_omega_squared(10.0, 2.0, f64::NAN, 24), 0.0);
    assert_eq!(partial_omega_squared(f64::INFINITY, 2.0, 1.0, 24), 0.0);
    assert_eq!(partial_omega_squared(10.0, 2.0, f64::INFINITY, 24), 0.0);
}

#[test]
fn fit_general_ancova_preserves_invariance_at_extreme_covariate_scales() {
    use super::{AncovaObservations, fit_general_ancova};
    use curvebook_doc::{MultiplicitySpec, SumOfSquaresType};
    use curvebook_math::ConfidenceLevel;

    let base_rows: Vec<(usize, Vec<f64>, f64)> = vec![
        (0, vec![1.0], 10.2),
        (0, vec![2.0], 12.1),
        (0, vec![3.0], 14.3),
        (0, vec![4.0], 16.0),
        (1, vec![1.5], 15.1),
        (1, vec![2.5], 17.4),
        (1, vec![3.5], 19.2),
        (1, vec![4.5], 21.5),
    ];
    let make_obs = |scale: f64| AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("Group"),
        group_levels: vec![String::from("Ctrl"), String::from("Trt")],
        covariate_names: vec![String::from("X")],
        rows: base_rows.iter().map(|(g, xs, y)| (*g, xs.iter().map(|&x| x * scale).collect(), *y)).collect(),
        omitted_rows: 0,
    };
    let mult = MultiplicitySpec::default();
    let base = fit_general_ancova(&make_obs(1.0), SumOfSquaresType::TypeIII, true, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
    for &scale in &[1e-160_f64, 1e160_f64] {
        let got = fit_general_ancova(&make_obs(scale), SumOfSquaresType::TypeIII, true, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!((got.group_term.f_statistic - base.group_term.f_statistic).abs() <= 1e-10 * base.group_term.f_statistic.max(1.0));
        assert!((got.group_term.p_value - base.group_term.p_value).abs() <= 1e-10);
        assert!((got.r_squared - base.r_squared).abs() <= 1e-11);
        assert!((got.adjusted_means[0].adjusted_mean - base.adjusted_means[0].adjusted_mean).abs() <= 1e-10);
        assert!((got.adjusted_means[1].adjusted_mean - base.adjusted_means[1].adjusted_mean).abs() <= 1e-10);
        let expected_slope = base.covariate_slopes[0].estimate / scale;
        assert!((got.covariate_slopes[0].estimate - expected_slope).abs() <= 1e-10 * expected_slope.abs());
    }
}

#[test]
fn fit_general_ancova_rejects_collinear_covariates_and_preserves_dunnett_at_extreme_y_scale() {
    use super::{AncovaObservations, fit_general_ancova};
    use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, SumOfSquaresType};
    use curvebook_math::{ConfidenceLevel, MathError};
    use curvebook_stats_core::error::StatsError;

    // 1. Collinear covariate (X2 = 2 * X1) must still fail cleanly with SingularMatrix via single QR pass.
    let collinear = AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("Group"),
        group_levels: vec![String::from("A"), String::from("B")],
        covariate_names: vec![String::from("X1"), String::from("X2")],
        rows: vec![
            (0, vec![1.0, 2.0], 5.0),
            (0, vec![2.0, 4.0], 7.1),
            (0, vec![3.0, 6.0], 8.9),
            (1, vec![1.5, 3.0], 8.2),
            (1, vec![2.5, 5.0], 10.0),
            (1, vec![3.5, 7.0], 12.1),
        ],
        omitted_rows: 0,
    };
    let err = fit_general_ancova(&collinear, SumOfSquaresType::TypeIII, false, &MultiplicitySpec::default(), ConfidenceLevel::DEFAULT_95)
        .expect_err("collinear ANCOVA covariates must return SingularMatrix");
    assert!(matches!(err, StatsError::Math(MathError::SingularMatrix { rank: 3, expected_rank: 4 })), "got {err:?}");

    // 2. Three-group Dunnett post-hoc stays scale-invariant and uses exact loadings (not SMM fallback) at extreme Y scale.
    let base_rows = vec![
        (0, vec![1.0], 10.0),
        (0, vec![2.0], 12.1),
        (0, vec![3.0], 13.8),
        (0, vec![4.0], 16.2),
        (1, vec![1.2], 14.5),
        (1, vec![2.2], 16.4),
        (1, vec![3.2], 18.7),
        (1, vec![4.2], 20.5),
        (2, vec![0.8], 18.0),
        (2, vec![1.8], 20.3),
        (2, vec![2.8], 22.1),
        (2, vec![3.8], 24.4),
    ];
    let make_obs = |y_scale: f64| AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("Group"),
        group_levels: vec![String::from("Ctrl"), String::from("Low"), String::from("High")],
        covariate_names: vec![String::from("X")],
        rows: base_rows.iter().map(|(g, xs, y)| (*g, xs.clone(), y * y_scale)).collect(),
        omitted_rows: 0,
    };
    let mult = MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() };
    let base = fit_general_ancova(&make_obs(1.0), SumOfSquaresType::TypeIII, false, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(base.pairwise_note.is_none(), "expected exact Dunnett loadings without fallback note: {:?}", base.pairwise_note);
    for &y_scale in &[1e-120_f64, 1e120_f64] {
        let got = fit_general_ancova(&make_obs(y_scale), SumOfSquaresType::TypeIII, false, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!(got.pairwise_note.is_none(), "scale={y_scale:e}: unexpected fallback note {:?}", got.pairwise_note);
        assert_eq!(got.pairwise_comparisons.len(), base.pairwise_comparisons.len());
        for (a, b) in got.pairwise_comparisons.iter().zip(base.pairwise_comparisons.iter()) {
            assert!((a.adjusted_p_or_q - b.adjusted_p_or_q).abs() < 1e-10, "scale={y_scale:e}: {} vs {}", a.adjusted_p_or_q, b.adjusted_p_or_q);
        }
    }
}

/// Cross-validated against R 4.5.2 (`lm(y ~ g + x)`, `drop1(..., test="F")`, `anova(lm(y ~ x + g))`,
/// `anova(lm(y ~ g + x), lm(y ~ g * x))`, `predict(..., se.fit=TRUE)`, and `p.adjust(..., "holm")`).
#[test]
fn d1_oracle_ancova_single_covariate_unbalanced_matches_r_4_5_2() -> Result<(), Box<dyn std::error::Error>> {
    use super::{AncovaObservations, fit_general_ancova};
    use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, SumOfSquaresType};
    use curvebook_math::ConfidenceLevel;
    use curvebook_testkit::oracle::CaseFile;

    let oracles = CaseFile::from_json_str("unit_oracles.json", include_str!("../../stats/tests/oracles/unit_oracles.json"))?;
    let c = oracles.case("ancova_single_covariate_unbalanced")?;
    let group_levels = c.input_str_vec(&oracles.file, "group_levels")?;
    let group_indices = c.input_usize_vec(&oracles.file, "group_indices")?;
    let xs = c.input_f64_vec(&oracles.file, "x")?;
    let ys = c.input_f64_vec(&oracles.file, "y")?;
    let rows: Vec<_> = group_indices.into_iter().zip(xs).zip(ys).map(|((g, x), y)| (g, vec![x], y)).collect();
    let obs = AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("Group"),
        group_levels,
        covariate_names: vec![String::from("X")],
        rows,
        omitted_rows: 0,
    };
    let mult = MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, ..MultiplicitySpec::default() };
    let res = fit_general_ancova(&obs, SumOfSquaresType::TypeIII, true, &mult, ConfidenceLevel::DEFAULT_95)?;
    let hom = res.homogeneity_of_slopes.as_ref().ok_or("missing homogeneity test")?;
    assert_eq!(res.pairwise_comparisons.len(), 3);
    let res_t1 = fit_general_ancova(&obs, SumOfSquaresType::TypeI, false, &MultiplicitySpec::default(), ConfidenceLevel::DEFAULT_95)?;

    oracles.assert_case(
        "ancova_single_covariate_unbalanced",
        &[
            ("r_squared", res.r_squared.into()),
            ("adjusted_r_squared", res.adjusted_r_squared.into()),
            ("ss_error", res.ss_error.into()),
            ("df_error", res.df_error.into()),
            ("ms_error", res.ms_error.into()),
            ("group_type3_ss", res.group_term.ss.into()),
            ("group_type3_f", res.group_term.f_statistic.into()),
            ("group_type3_p", res.group_term.p_value.into()),
            ("x_type3_ss", res.covariate_terms[0].ss.into()),
            ("x_type3_f", res.covariate_terms[0].f_statistic.into()),
            ("x_type3_p", res.covariate_terms[0].p_value.into()),
            ("x_slope", res.covariate_slopes[0].estimate.into()),
            ("x_se", res.covariate_slopes[0].se.into()),
            ("homogeneity_ss", hom.ss_interaction.into()),
            ("homogeneity_df1", hom.df_interaction.into()),
            ("homogeneity_df2", hom.df_residual_full.into()),
            ("homogeneity_f", hom.f_statistic.into()),
            ("homogeneity_p", hom.p_value.into()),
            ("emm_ctrl", res.adjusted_means[0].adjusted_mean.into()),
            ("emm_ctrl_se", res.adjusted_means[0].se.into()),
            ("emm_ctrl_ci_lo", res.adjusted_means[0].ci.0.into()),
            ("emm_ctrl_ci_hi", res.adjusted_means[0].ci.1.into()),
            ("emm_low", res.adjusted_means[1].adjusted_mean.into()),
            ("emm_low_se", res.adjusted_means[1].se.into()),
            ("emm_high", res.adjusted_means[2].adjusted_mean.into()),
            ("emm_high_se", res.adjusted_means[2].se.into()),
            ("pair_01_diff", res.pairwise_comparisons[0].mean_diff.into()),
            ("pair_01_se", res.pairwise_comparisons[0].se_diff.into()),
            ("pair_01_holm_p", res.pairwise_comparisons[0].adjusted_p_or_q.into()),
            ("pair_02_diff", res.pairwise_comparisons[1].mean_diff.into()),
            ("pair_02_holm_p", res.pairwise_comparisons[1].adjusted_p_or_q.into()),
            ("x_type1_ss", res_t1.covariate_terms[0].ss.into()),
            ("group_type1_ss", res_t1.group_term.ss.into()),
        ],
    );
    Ok(())
}

#[test]
fn ancova_handles_mv_xy_sheets_and_degenerate_inputs() -> Result<(), Box<dyn std::error::Error>> {
    use super::{AncovaObservations, fit_general_ancova, run_ancova_analysis};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AncovaSpec, Cell, DataSheet, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, SheetId,
        SubcolumnMode, SumOfSquaresType, TableArchetype, VariableRole, XyTable,
    };
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_core::error::StatsError;

    // MultipleVariables sheet end-to-end with Duncan post-hoc
    let mut mv = MultipleVariablesTable::new(3, 9)?;
    mv.variables[0].title = String::from("Response");
    mv.variables[1].title = String::from("Treatment");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Baseline");
    let data = [
        (10.0, "A", 1.0),
        (12.2, "A", 2.0),
        (14.1, "A", 3.0),
        (14.0, "B", 1.0),
        (16.1, "B", 2.0),
        (18.0, "B", 3.0),
        (20.0, "C", 1.0),
        (22.2, "C", 2.0),
        (24.1, "C", 3.0),
    ];
    for (r, (y, g, x)) in data.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(y);
        mv.variables[1].cells[r] = Cell::text(g);
        mv.variables[2].cells[r] = Cell::number(x);
    }
    let sheet = DataSheet::new(SheetId::new("mv-anc"), "ANCOVA MV", TableArchetype::MultipleVariables(mv))?;
    let anc_spec = AncovaSpec {
        response_column: 0,
        group_column: 1,
        covariate_columns: vec![2],
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Duncan, ..MultiplicitySpec::default() },
        ..AncovaSpec::default()
    };
    let spec = AnalysisSpec::new(SheetId::new("res-anc"), SheetId::new("mv-anc"), AnalysisKind::Ancova(anc_spec.clone()))?;
    let rs = run_ancova_analysis(&sheet, &spec, &anc_spec)?;
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-table"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-adjusted-means"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-covariate-slopes"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-homogeneity"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-posthoc"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-residuals"));
    assert_eq!(rs.pairwise_comparisons.len(), 3);
    fn find_sw(s: &curvebook_doc::ResultSheet) -> Option<&curvebook_doc::ChecklistItem> {
        s.checklist.iter().find(|c| c.assumption == "Residual normality (Shapiro-Wilk)")
    }
    let sw_item = find_sw(&rs).ok_or("missing Shapiro-Wilk residual checklist item")?;
    assert!(matches!(sw_item.status, curvebook_doc::ChecklistStatus::Info | curvebook_doc::ChecklistStatus::Warn));
    assert!(sw_item.diagnostic_metric.as_deref().is_some_and(|m| m.starts_with("Shapiro-Wilk W = ")));

    // XY sheet end-to-end
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4)?;
    xy.x_title = String::from("Dose");
    xy.data_sets[0].title = String::from("Control");
    xy.data_sets[1].title = String::from("Drug");
    for (r, (x, y0, y1)) in [(1.0, 5.0, 9.1), (2.0, 7.1, 11.0), (3.0, 8.9, 13.2), (4.0, 11.2, 15.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(y0);
        xy.data_sets[1].cells[r][0] = Cell::number(y1);
    }
    let xy_sheet = DataSheet::new(SheetId::new("xy-anc"), "ANCOVA XY", TableArchetype::Xy(xy))?;
    let xy_spec = AnalysisSpec::new(SheetId::new("res-xy-anc"), SheetId::new("xy-anc"), AnalysisKind::Ancova(AncovaSpec::default()))?;
    let xy_rs = run_ancova_analysis(&xy_sheet, &xy_spec, &AncovaSpec::default())?;
    assert!(xy_rs.lookup_scalar("Group F", None).is_some_and(|v| v > 100.0));
    let xy_sw = find_sw(&xy_rs).ok_or("missing XY Shapiro-Wilk residual checklist item")?;
    assert_eq!(xy_sw.status, curvebook_doc::ChecklistStatus::Info);
    assert!(xy_sw.explanation.starts_with("No violation detected"));
    assert!(xy_sw.diagnostic_metric.as_deref().is_some_and(|m| m.starts_with("Shapiro-Wilk W = ")));

    // Collinear constant covariate -> typed SingularMatrix error (no panic)
    let bad = AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("G"),
        group_levels: vec![String::from("A"), String::from("B")],
        covariate_names: vec![String::from("ConstX")],
        rows: vec![(0, vec![5.0], 1.0), (0, vec![5.0], 2.0), (1, vec![5.0], 3.0), (1, vec![5.0], 4.0)],
        omitted_rows: 0,
    };
    assert!(matches!(
        fit_general_ancova(&bad, SumOfSquaresType::TypeIII, true, &MultiplicitySpec::default(), ConfidenceLevel::DEFAULT_95),
        Err(StatsError::Math(curvebook_math::MathError::SingularMatrix { .. }))
    ));

    // Non-finite input -> typed DomainError (no panic)
    let nan_obs = AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("G"),
        group_levels: vec![String::from("A"), String::from("B")],
        covariate_names: vec![String::from("X")],
        rows: vec![(0, vec![1.0], f64::NAN), (0, vec![2.0], 2.0), (1, vec![1.0], 3.0), (1, vec![2.0], 4.0)],
        omitted_rows: 0,
    };
    assert!(fit_general_ancova(&nan_obs, SumOfSquaresType::TypeIII, true, &MultiplicitySpec::default(), ConfidenceLevel::DEFAULT_95).is_err());
    Ok(())
}

#[test]
fn structured_residuals_tabs_reconcile_membership_across_anova_and_ancova() -> Result<(), Box<dyn std::error::Error>> {
    use super::run_ancova_analysis;
    use crate::{run_factorial_anova, run_one_way_anova};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AncovaSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, FactorialAnovaSpec, GroupedTable, OneWayAnovaSpec,
        OneWayMethod, QqReferenceLineMode, ResultTabKind, SheetId, SubcolumnMode, TableArchetype,
    };

    let expected_headers = ["Observed", "Predicted", "Residual", "Absolute residual", "Row", "Expected normal quantile"];

    // 1. Ordinary one-way ANOVA emits QuartileLine + 9 reconciled rows (zero invented rows).
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 3, 3)?;
    for (c, vals) in [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]].into_iter().enumerate() {
        col.data_sets[c].title = format!("G{c}");
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let sh_col = DataSheet::new(SheetId::new("ow-r"), "OneWay", TableArchetype::Column(col))?;
    let spec_ord = AnalysisSpec::new(
        SheetId::new("r-ow-ord"),
        SheetId::new("ow-r"),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() }),
    )?;
    let rs_ord = run_one_way_anova(&sh_col, &spec_ord, &OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() })?;
    let tab_ord = rs_ord.tabs.iter().find(|t| t.id == "anova-residuals").ok_or("missing anova-residuals")?;
    assert_eq!(tab_ord.kind, ResultTabKind::Residuals);
    assert_eq!(tab_ord.column_headers, expected_headers);
    assert_eq!(tab_ord.rows.len(), rs_ord.observation_accounting.as_ref().unwrap().analyzed);
    assert_eq!(rs_ord.residual_definition.as_ref().unwrap().qq_reference_line, Some(QqReferenceLineMode::QuartileLine));

    // 2. Welch one-way ANOVA emits IdentityLine + standardized residuals.
    let spec_w = AnalysisSpec::new(
        SheetId::new("r-ow-w"),
        SheetId::new("ow-r"),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::WelchAnova, ..Default::default() }),
    )?;
    let rs_w = run_one_way_anova(&sh_col, &spec_w, &OneWayAnovaSpec { method: OneWayMethod::WelchAnova, ..Default::default() })?;
    assert_eq!(rs_w.tabs.iter().find(|t| t.id == "anova-residuals").ok_or("missing welch residuals")?.rows.len(), 9);
    assert_eq!(rs_w.residual_definition.as_ref().unwrap().qq_reference_line, Some(QqReferenceLineMode::IdentityLine));

    // 3. Summary-only one-way ANOVA omits residual tab with factual checklist reason.
    let mut sum_col = ColumnTable::new(ColumnDesignHint::default(), 3, 1)?;
    sum_col.subcolumn_mode = SubcolumnMode::MeanSdN;
    for (c, vals) in [[10.0, 2.0, 5.0], [12.0, 2.5, 5.0], [14.0, 1.8, 5.0]].into_iter().enumerate() {
        sum_col.data_sets[c].title = format!("S{c}");
        sum_col.data_sets[c].cells[0] = vals.into_iter().map(Cell::number).collect();
    }
    let sh_sum = DataSheet::new(SheetId::new("ow-s"), "Summary", TableArchetype::Column(sum_col))?;
    let spec_sum = AnalysisSpec::new(
        SheetId::new("r-ow-s"),
        SheetId::new("ow-s"),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() }),
    )?;
    let rs_sum = run_one_way_anova(&sh_sum, &spec_sum, &OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() })?;
    assert!(!rs_sum.tabs.iter().any(|t| t.id == "anova-residuals"));
    assert!(rs_sum.checklist.iter().any(|c| c.explanation == curvebook_stats_core::residuals::SUMMARY_ONLY_RESIDUALS_REASON));

    // 4. Saturated fixed-effects 2x2 factorial ANOVA emits reconciled factorial-residuals tab with
    //    Blom quantiles and sum(r^2) == SS_residual.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    grp.row_titles = vec![String::from("R0"), String::from("R1")];
    for (c, ds) in grp.data_sets.iter_mut().enumerate().take(2) {
        ds.title = format!("C{c}");
        for (r, row) in ds.cells.iter_mut().enumerate().take(2) {
            row[0] = Cell::number((c * 10 + r * 3 + 1) as f64);
            row[1] = Cell::number((c * 10 + r * 3 + 3) as f64);
        }
    }
    let sh_grp = DataSheet::new(SheetId::new("fac-r"), "Factorial", TableArchetype::Grouped(grp))?;
    let spec_fac = AnalysisSpec::new(SheetId::new("r-fac"), SheetId::new("fac-r"), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?;
    let rs_fac = run_factorial_anova(&sh_grp, &spec_fac, &FactorialAnovaSpec::default())?;
    let tab_fac = rs_fac.tabs.iter().find(|t| t.id == "factorial-residuals").ok_or("missing factorial-residuals")?;
    assert_eq!(tab_fac.column_headers, expected_headers);
    assert_eq!(tab_fac.rows.len(), 8);
    assert_eq!(tab_fac.rows.len(), rs_fac.observation_accounting.as_ref().unwrap().analyzed);
    assert_eq!(rs_fac.residual_definition.as_ref().unwrap().qq_reference_line, Some(QqReferenceLineMode::QuartileLine));
    let main_fac = rs_fac.tabs.iter().find(|t| t.id == "factorial-anova").ok_or("missing factorial-anova")?;
    let res_idx = main_fac.row_labels.iter().position(|l| l == "Residual").ok_or("missing Residual row")?;
    let ss_res = match main_fac.rows[res_idx][0] {
        curvebook_doc::ResultCell::Number { value, .. } => value,
        _ => return Err("expected numeric SS_residual".into()),
    };
    let rss: f64 = tab_fac
        .rows
        .iter()
        .map(|row| match row[2] {
            curvebook_doc::ResultCell::Number { value, .. } => value * value,
            _ => f64::NAN,
        })
        .sum();
    assert!((rss - ss_res).abs() < 1e-10, "sum(r^2)={rss} vs SS_residual={ss_res}");

    // 5. Classical repeated-measures and main-effects-only factorial ANOVAs do NOT emit mislabeled
    //    saturated cell-mean PooledRaw residual tabs.
    let rm_cfg = FactorialAnovaSpec { repeated_measures: curvebook_doc::RepeatedMeasuresDesign::RowFactorMatched, ..Default::default() };
    let spec_rm = AnalysisSpec::new(SheetId::new("r-fac-rm"), SheetId::new("fac-r"), AnalysisKind::FactorialAnova(rm_cfg.clone()))?;
    let rs_rm = run_factorial_anova(&sh_grp, &spec_rm, &rm_cfg)?;
    assert!(!rs_rm.tabs.iter().any(|t| t.id == "factorial-residuals"));
    assert!(rs_rm.residual_definition.is_none());

    let main_only_cfg = FactorialAnovaSpec { max_interaction_order: 1, ..Default::default() };
    let spec_mo = AnalysisSpec::new(SheetId::new("r-fac-mo"), SheetId::new("fac-r"), AnalysisKind::FactorialAnova(main_only_cfg.clone()))?;
    let rs_mo = run_factorial_anova(&sh_grp, &spec_mo, &main_only_cfg)?;
    assert!(!rs_mo.tabs.iter().any(|t| t.id == "factorial-residuals"));
    assert!(rs_mo.residual_definition.is_none());

    // 6. Additive ANCOVA emits reconciled 6-column ancova-residuals tab with QuartileLine.
    let mut xy = curvebook_doc::XyTable::new(SubcolumnMode::Single, 2, 4)?;
    xy.data_sets[0].title = String::from("Ctrl");
    xy.data_sets[1].title = String::from("Trt");
    for (r, (x, y0, y1)) in [(1.0, 2.0, 6.1), (2.0, 4.1, 7.9), (3.0, 5.9, 10.2), (4.0, 8.0, 11.8)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(y0);
        xy.data_sets[1].cells[r][0] = Cell::number(y1);
    }
    let sh_xy = DataSheet::new(SheetId::new("anc-r"), "ANCOVA", TableArchetype::Xy(xy))?;
    let spec_anc = AnalysisSpec::new(SheetId::new("r-anc"), SheetId::new("anc-r"), AnalysisKind::Ancova(AncovaSpec::default()))?;
    let rs_anc = run_ancova_analysis(&sh_xy, &spec_anc, &AncovaSpec::default())?;
    let tab_anc = rs_anc.tabs.iter().find(|t| t.id == "ancova-residuals").ok_or("missing ancova-residuals")?;
    assert_eq!(tab_anc.kind, ResultTabKind::Residuals);
    assert_eq!(tab_anc.column_headers, expected_headers);
    assert_eq!(tab_anc.rows.len(), 8);
    assert_eq!(tab_anc.rows.len(), rs_anc.observation_accounting.as_ref().unwrap().analyzed);
    assert_eq!(rs_anc.residual_definition.as_ref().unwrap().qq_reference_line, Some(QqReferenceLineMode::QuartileLine));
    Ok(())
}
