//! Nonlinear solver convergence, weighting, ROUT outlier detection, Poisson IRLS, bounds, Jacobian, inverse interpolation, and pre-summarized extraction.

use std::collections::HashMap;

use crate::common::{
    cell_num, cfg_fast, cfg_rules, dsl_compile, exec_lin, exec_nl, exec_nl_res, find_param, find_tab, fit_default, fit_with, mean_sd_n, mv_sheet_num,
    nl_fast, param_val, rule_col_title, rule_const, rule_local_bounds, rule_local_init, rule_per_ds, rule_shared, series_eval, series_xy, tab_row,
    xy_sheet, xy_sheet_single, xy_sheet_staggered,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ChecklistStatus, CiBound, ConfidenceLevel, DataSheet, FitMethod, GroupedTable, HookSource,
    LevelOrderSpec, LinearRegressionSpec, MultipleVariablesTable, NonlinearFitSpec, ResultCell, ResultSheet, ResultStatus, ResultTab, SheetId,
    SubcolumnMode, TableArchetype, VariableColumn, VariableRole, VariableSource, WeightingScheme, XColumnMode, XyTable,
};
use curvebook_fit::diagnostics::{anderson_darling_test, compute_covariance_diagnostics, rout_detect_outliers};
use curvebook_fit::error::{FitError, FitStatus, ParameterNote};
use curvebook_fit::library::ParametricModel;
use curvebook_fit::linear::{SimpleLinearOptions, compare_linear_lines, simple_linear_regression};
use curvebook_fit::result::{execute_analysis, execute_nonlinear_analysis};
use curvebook_fit::solver::{SolverConfig, fit_nonlinear};
use curvebook_fit::types::{
    DataPoint, EquationCategory, HookContext, MultivarExtractionSpec, UnknownResponse, extract_datasets_from_sheet,
    extract_datasets_from_sheet_with_options, parse_leading_number,
};
use curvebook_fit::{
    detect_dose_response_x_scale_mismatch, detect_log_x_scale_mismatch, detect_raw_non_log10_x_scale, format_model_equation_tex_for_dataset,
    format_polynomial_equation_tex, get_builtin_model, is_log_x_equation_id, log_x_counterpart_equation_id, non_log_counterpart_equation_id,
    suggested_default_dose_response_equation,
};
use curvebook_math::SafeClamp;
use curvebook_math::dist::{norm_ppf, student_t_two_sided_isf};
use curvebook_math::linalg::DenseMatrix;
use curvebook_testkit::metrics::assert_approx_eq;

#[test]
fn fa_sec07_02_irls_outer_convergence_iterations_and_poisson_deviance_guard() {
    let decay = get_builtin_model("one_phase_decay").unwrap();
    let ds_c = [series_xy(0, "CauchyCap", &[0.0, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[100.0, 72.0, 55.0, 31.0, 20.0, 14.0, 11.5, 10.2])];
    let cfg_cauchy = SolverConfig {
        method: FitMethod::RobustCauchy,
        max_iters: 1,
        use_simplex_warm_start: false,
        parameter_rules: vec![rule_local_init("Y0", 25.0)],
        ..SolverConfig::default()
    };
    let res_c = fit_with(decay.as_ref(), &ds_c, &cfg_cauchy);
    assert_eq!(res_c.status, FitStatus::HitMaxIters);
    assert!(res_c.iterations >= 2, "got {}", res_c.iterations);

    let sigmoid = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let ds_p = [series_xy(0, "Counts", &[-8.0, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0], &[5.0, 8.0, 22.0, 52.0, 82.0, 95.0, 99.0])];
    let cfg_pois_cap = SolverConfig {
        method: FitMethod::PoissonDeviance,
        max_iters: 1,
        use_simplex_warm_start: false,
        parameter_rules: [("Bottom", 1.0), ("Top", 40.0), ("LogEC50", -7.5), ("HillSlope", 0.5)]
            .into_iter()
            .map(|(n, v)| rule_local_init(n, v))
            .collect(),
        ..SolverConfig::default()
    };
    let res_p_cap = fit_with(sigmoid.as_ref(), &ds_p, &cfg_pois_cap);
    assert_eq!(res_p_cap.status, FitStatus::HitMaxIters);
    assert!(res_p_cap.iterations >= 2, "got {}", res_p_cap.iterations);

    let res_p_ok = fit_with(sigmoid.as_ref(), &ds_p, &SolverConfig { method: FitMethod::PoissonDeviance, ..SolverConfig::default() });
    assert_eq!(res_p_ok.status, FitStatus::Converged);
    assert!(res_p_ok.weighted_ss.is_finite() && res_p_ok.weighted_ss >= 0.0);
}

#[test]
fn fa_sec07_03_per_dataset_default_parameter_rules_xcenter_preserved() {
    let sheet = xy_sheet_staggered(
        "xy-xc",
        "CenteredMulti",
        &[("LowX", &[0.0, 1.0, 2.0, 3.0], &[2.0, 4.0, 6.0, 8.0]), ("HighX", &[10.0, 11.0, 12.0, 13.0], &[100.0, 103.0, 106.0, 109.0])],
    );
    let model = get_builtin_model("centered_poly_1").unwrap();
    let ds = extract_datasets_from_sheet(&sheet, &[]).unwrap();
    let fit = fit_default(model.as_ref(), &ds);
    assert_eq!(fit.status, FitStatus::Converged);
    assert!(fit.fixed_constants.iter().any(|(n, v, _)| n == "XCenter [DS1]" && (*v - 1.5).abs() < 1e-12));
    assert!(fit.fixed_constants.iter().any(|(n, v, _)| n == "XCenter [DS2]" && (*v - 11.5).abs() < 1e-12));

    let rs = exec_nl(&sheet, nl_fast("centered_poly_1"));
    assert_approx_eq(rs.lookup_scalar("XCenter", Some(0)).unwrap(), 1.5, 1e-12, 1e-12, "DS0 XCenter scalar");
    assert_approx_eq(rs.lookup_scalar("XCenter", Some(1)).unwrap(), 11.5, 1e-12, 1e-12, "DS1 XCenter scalar");
}

#[test]
fn fa_sec07_05_pre_summarized_weighting_honors_n_and_sd_moments() {
    let xs = [1.0, 2.0, 4.0, 8.0];
    let rep_ys = [[2.1, 1.9, 2.0], [4.2, 3.8, 4.0], [8.3, 7.7, 8.0], [15.6, 16.4, 16.0]];
    let mut xy_raw = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 4).unwrap();
    let mut xy_sum = XyTable::new(SubcolumnMode::MeanSdN, 1, 4).unwrap();
    for (r, (&x, reps)) in xs.iter().zip(rep_ys.iter()).enumerate() {
        xy_raw.set_x_cell(r, Cell::number(x)).unwrap();
        xy_sum.set_x_cell(r, Cell::number(x)).unwrap();
        for (c, &yv) in reps.iter().enumerate() {
            xy_raw.data_sets[0].cells[r][c] = Cell::number(yv);
        }
        let (mean, sd, n) = mean_sd_n(reps);
        xy_sum.data_sets[0].cells[r][0] = Cell::number(mean);
        xy_sum.data_sets[0].cells[r][1] = Cell::number(sd);
        xy_sum.data_sets[0].cells[r][2] = Cell::number(n);
    }
    let ds_raw = extract_datasets_from_sheet(&DataSheet::new(SheetId::new("raw-05"), "Raw", TableArchetype::Xy(xy_raw)).unwrap(), &[]).unwrap();
    let ds_sum = extract_datasets_from_sheet(&DataSheet::new(SheetId::new("sum-05"), "Sum", TableArchetype::Xy(xy_sum)).unwrap(), &[]).unwrap();
    let model = get_builtin_model("straight_line").unwrap();

    for scheme in [WeightingScheme::InverseX, WeightingScheme::InverseX2] {
        let cfg = SolverConfig { weighting: scheme, compute_lack_of_fit: true, compute_profile_ci: false, ..SolverConfig::default() };
        let f_raw = fit_with(model.as_ref(), &ds_raw, &cfg);
        let f_sum = fit_with(model.as_ref(), &ds_sum, &cfg);
        assert_eq!((f_sum.n_obs, f_sum.df), (f_raw.n_obs, f_raw.df), "scheme={scheme:?}");
        for (tag, got, exp) in [
            ("Slope", param_val(&f_sum, "Slope"), param_val(&f_raw, "Slope")),
            ("Intercept", param_val(&f_sum, "YIntercept"), param_val(&f_raw, "YIntercept")),
            ("RSS", f_sum.rss, f_raw.rss),
            ("R2", f_sum.r_squared, f_raw.r_squared),
            ("wSS", f_sum.weighted_ss, f_raw.weighted_ss),
            ("ds SS", f_sum.datasets[0].ss_residual, f_raw.datasets[0].ss_residual),
            ("ds sy_x", f_sum.datasets[0].sy_x, f_raw.datasets[0].sy_x),
        ] {
            assert_approx_eq(got, exp, 1e-10, 1e-10, &format!("{scheme:?} {tag}"));
        }
        let (lof_raw, lof_sum) = (f_raw.lack_of_fit.as_ref().unwrap(), f_sum.lack_of_fit.as_ref().unwrap());
        assert_eq!(lof_sum.df_pure_error, lof_raw.df_pure_error);
        assert_approx_eq(lof_sum.ss_pure_error, lof_raw.ss_pure_error, 1e-10, 1e-10, &format!("{scheme:?} LOF pure error"));
    }

    let cfg_y2 = SolverConfig { weighting: WeightingScheme::RelativeSquare, compute_profile_ci: false, ..SolverConfig::default() };
    let f_sum_y2 = fit_with(model.as_ref(), &ds_sum, &cfg_y2);
    assert_eq!((f_sum_y2.n_obs, f_sum_y2.df), (12, 10));
    let exp_w: f64 = ds_sum[0].points.iter().map(|pt| 2.0 * pt.sd.unwrap().powi(2) / (pt.y * pt.y)).sum();
    let exp_raw: f64 = ds_sum[0].points.iter().map(|pt| 2.0 * pt.sd.unwrap().powi(2)).sum();
    assert_approx_eq(f_sum_y2.weighted_ss, exp_w, 1e-10, 1e-10, "RelativeSquare MeanSdN weighted_ss");
    assert_approx_eq(f_sum_y2.rss, exp_raw, 1e-10, 1e-10, "RelativeSquare MeanSdN unweighted rss");
    assert_approx_eq(f_sum_y2.datasets[0].ss_residual, exp_raw, 1e-10, 1e-10, "RelativeSquare MeanSdN ds ss_residual");
}

#[test]
fn fa_sec07_07_mv_column_disjointness_and_numeric_role_guards() {
    let mut mv = MultipleVariablesTable::new(4, 4).unwrap();
    for (c, role) in [VariableRole::Label, VariableRole::Categorical, VariableRole::Continuous, VariableRole::Continuous].into_iter().enumerate() {
        mv.variables[c].lock_role(role);
    }
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::text(format!("ID{r}"));
        mv.variables[1].cells[r] = Cell::text(if r < 2 { "A" } else { "B" });
        mv.variables[2].cells[r] = Cell::number((r + 1) as f64);
        mv.variables[3].cells[r] = Cell::number((2 * (r + 1)) as f64);
    }
    let sheet = DataSheet::new(SheetId::new("mv-07"), "MV", TableArchetype::MultipleVariables(mv)).unwrap();
    for spec in [
        MultivarExtractionSpec { group_columns: &[], x_columns: &[2], y_column: Some(2) },
        MultivarExtractionSpec { group_columns: &[1], x_columns: &[1, 2], y_column: Some(3) },
        MultivarExtractionSpec { group_columns: &[1], x_columns: &[2], y_column: Some(1) },
        MultivarExtractionSpec { group_columns: &[], x_columns: &[2, 2], y_column: Some(3) },
        MultivarExtractionSpec { group_columns: &[1, 1], x_columns: &[2], y_column: Some(3) },
        MultivarExtractionSpec { group_columns: &[], x_columns: &[2], y_column: Some(0) },
        MultivarExtractionSpec { group_columns: &[], x_columns: &[1], y_column: Some(3) },
    ] {
        assert!(matches!(extract_datasets_from_sheet_with_options(&sheet, &[], &spec), Err(FitError::InvalidParameter { .. })));
    }

    let mut mv_1num = MultipleVariablesTable::new(2, 4).unwrap();
    mv_1num.variables[0].lock_role(VariableRole::Categorical);
    mv_1num.variables[1].lock_role(VariableRole::Continuous);
    for r in 0..4 {
        mv_1num.variables[0].cells[r] = Cell::number(r as f64);
        mv_1num.variables[1].cells[r] = Cell::number((2 * r + 1) as f64);
    }
    let sheet_1num = DataSheet::new(SheetId::new("mv-1n"), "OneNum", TableArchetype::MultipleVariables(mv_1num)).unwrap();
    assert_eq!(extract_datasets_from_sheet(&sheet_1num, &[]).unwrap_err(), FitError::InsufficientNumericColumns { required: 2, actual: 1 });
}

#[test]
fn fa_sec07_10_compute_jacobian_one_sided_domain_retry_at_upper_edge() {
    let model = dsl_compile("Y = A * sqrt(10.0 - K * X)");
    let xs = [1.0_f64, 2.0, 3.0, 4.0, 5.0];
    let ys: Vec<f64> = xs.iter().map(|&x| 3.0 * (10.0 - 1.999_999 * x).sqrt()).collect();
    let cfg = SolverConfig {
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        parameter_rules: vec![rule_local_init("A", 2.9), rule_local_bounds("K", Some(1.999_999_9), None, Some(2.0))],
        ..SolverConfig::default()
    };
    let res = fit_with(&model, &[series_xy(0, "Edge", &xs, &ys)], &cfg);
    assert_eq!(res.status, FitStatus::Converged);
    assert!(param_val(&res, "A").is_finite() && (param_val(&res, "A") - 3.0).abs() < 1e-4);
    assert!(res.parameters[0].se.is_finite() && res.parameters[1].se.is_finite());
}

#[test]
fn fa_sec07_11_curve_overlay_delta_grad_handles_domain_and_bound_edge() {
    let model = dsl_compile("Y = A * X + sqrt(2.0 - B)");
    let cfg = SolverConfig {
        compute_bands: true,
        compute_profile_ci: false,
        use_simplex_warm_start: false,
        parameter_rules: vec![rule_local_bounds("A", Some(2.0), Some(2.0), None), rule_local_bounds("B", Some(1.999_999_9), None, Some(2.0))],
        ..SolverConfig::default()
    };
    let res = fit_with(&model, &[series_xy(0, "Band", &[1.0, 2.0, 3.0, 4.0, 5.0], &[2.1, 4.0, 6.2, 7.9, 10.1])], &cfg);
    let overlay = res.datasets[0].curve_overlay.as_ref().unwrap();
    let mid = &overlay.points[overlay.points.len() / 2];
    assert!(mid.y.is_finite() && mid.ci_lower.is_none() && mid.ci_upper.is_none(), "SC-A4.4 #4: bound-active fit suppresses bands");
}

#[test]
fn fa_sec07_12_pre_summarized_non_moment_modes_extract_unknowns() {
    for mode in [SubcolumnMode::MeanLowHigh, SubcolumnMode::MedianIqr] {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, mode, 1, 5).unwrap();
        for (r, (x, y)) in [(1.0, 3.0), (2.0, 5.0), (3.0, 7.0)].into_iter().enumerate() {
            xy.set_x_cell(r, Cell::number(x)).unwrap();
            xy.data_sets[0].cells[r] = vec![Cell::number(y), Cell::number(y - 0.5), Cell::number(y + 0.5)];
        }
        xy.data_sets[0].cells[3] = vec![Cell::number(9.0), Cell::number(8.5), Cell::number(9.5)];
        xy.set_x_cell(4, Cell::number(5.0)).unwrap();

        let sheet = DataSheet::new(SheetId::new("xy-12"), "NonMoment", TableArchetype::Xy(xy)).unwrap();
        let extracted = extract_datasets_from_sheet(&sheet, &[]).unwrap();
        assert_eq!(extracted[0].unknowns_y.len(), 1, "mode={mode:?}");
        assert_eq!(extracted[0].unknowns_x, vec![(4, 5.0)], "mode={mode:?}");

        let rs = exec_nl(&sheet, NonlinearFitSpec { interpolate_unknowns: true, ..nl_fast("straight_line") });
        assert!(rs.tabs.iter().any(|t| t.id == "nonlinear_interpolated"));
    }
}

#[test]
fn fa_sec07_13_selected_data_sets_rejects_oob_and_duplicates() {
    let sheet_xy = xy_sheet("xy-13", "XY", &[1.0, 2.0, 3.0], &[("A", &[2.0, 4.0, 6.0]), ("B", &[3.0, 5.0, 7.0])]);
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 3).unwrap();
    for r in 0..3 {
        gt.data_sets[0].cells[r][0] = Cell::number(r as f64);
        gt.data_sets[1].cells[r][0] = Cell::number((r + 1) as f64);
    }
    let sheet_g = DataSheet::new(SheetId::new("g-13"), "G", TableArchetype::Grouped(gt)).unwrap();
    let sheet_mv = mv_sheet_num("mv-13", "MV", &[("X", &[1.0, 2.0, 3.0]), ("Y", &[2.0, 4.0, 6.0])]);

    for (tag, sheet, bads) in
        [("xy", &sheet_xy, [&[99][..], &[0, 0][..]]), ("grouped", &sheet_g, [&[5][..], &[1, 1][..]]), ("mv", &sheet_mv, [&[9][..], &[0, 0][..]])]
    {
        for bad in bads {
            let err = extract_datasets_from_sheet(sheet, bad).unwrap_err();
            assert!(matches!(err, FitError::InvalidParameter { name: "selected_data_sets", .. }), "{tag} bad={bad:?}: {err:?}");
        }
    }
}

#[test]
fn fa_sec07_14_plot_function_only_validates_eval_and_computes_gof() {
    let ds = [series_xy(0, "Line", &[1.0, 2.0, 3.0, 4.0], &[3.0, 5.0, 7.0, 9.0])];
    let undef = dsl_compile("Y = A * sqrt(-1.0 - X * X)");
    let cfg_plot = SolverConfig { plot_function_only: true, ..SolverConfig::default() };
    assert!(matches!(fit_nonlinear(&undef, &ds, &HookContext::default(), &cfg_plot), Err(FitError::BadInitialValues { .. })));

    let line = get_builtin_model("straight_line").unwrap();
    let cfg_bad = SolverConfig {
        plot_function_only: true,
        parameter_rules: vec![rule_const("Slope", 0.0), rule_const("YIntercept", 0.0)],
        ..SolverConfig::default()
    };
    let fit_plot = fit_with(line.as_ref(), &ds, &cfg_bad);
    assert_approx_eq(fit_plot.datasets[0].r_squared, 1.0 - 164.0 / 20.0, 1e-12, 1e-12, "plot_only ds R2");
    assert_approx_eq(fit_plot.datasets[0].sy_x, (164.0 / 4.0_f64).sqrt(), 1e-12, 1e-12, "plot_only ds sy_x");
    assert_eq!(fit_with(line.as_ref(), &[series_xy(0, "Empty", &[], &[])], &cfg_bad).n_obs, 0);
}

#[test]
fn fa_sec07_16_unified_rout_pipeline_parity() {
    let xs: Vec<f64> = (0..12).map(f64::from).collect();
    let mut ys: Vec<f64> = xs.iter().map(|&x| 2.0 + 3.0 * x).collect();
    ys[10] += 35.0;
    let ds = series_xy(0, "ROUT", &xs, &ys);
    let residuals: Vec<f64> = ds.points.iter().map(|p| p.y - (2.0 + 3.0 * p.x0())).collect();
    assert_eq!(rout_detect_outliers(&ds.points, &residuals, 2, 1.0).unwrap().outlier_indices, vec![10]);
}

#[test]
fn r1_s03_07_batch_underdetermined_curves_rejected_and_zero_df_emits_nan_se() {
    use curvebook_fit::FitStatus;
    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs0: Vec<f64> = (0..12).map(|i| -9.0 + (i as f64) * 0.5).collect();
    let ds0 = series_eval(model.as_ref(), 0, "Good", &xs0, &[10.0, 100.0, -6.0, 1.0]);
    let ds1_short = series_xy(1, "Underdetermined", &[-7.0, -6.0, -5.0], &[20.0, 55.0, 90.0]);

    let hooks = HookContext::default();
    let single_err = fit_nonlinear(model.as_ref(), std::slice::from_ref(&ds1_short), &hooks, &SolverConfig::default()).unwrap_err();
    assert!(matches!(single_err, FitError::InsufficientData { required: 4, actual: 3 }), "err={single_err:?}");

    // Independent multi-dataset fit isolates the underdetermined curve while keeping `ds0` converged.
    let batch_fit = fit_nonlinear(model.as_ref(), &[ds0.clone(), ds1_short.clone()], &hooks, &SolverConfig::default()).unwrap();
    assert_eq!(batch_fit.status, FitStatus::InsufficientData);
    assert_eq!(batch_fit.datasets[0].status, FitStatus::Converged);
    assert_eq!(batch_fit.datasets[1].status, FitStatus::InsufficientData);
    assert!(batch_fit.datasets[1].failure_reason.as_deref().is_some_and(|r| r.contains("need at least 4, got 3")));
    assert!(batch_fit.datasets[1].curve_overlay.as_ref().is_some_and(|ov| !ov.converged && ov.points.is_empty()));
    for p in batch_fit.parameters.iter().filter(|p| p.dataset_index == Some(1)) {
        assert!(!p.estimate.is_finite() && !p.se.is_finite());
        assert_eq!((p.ci_lower, p.ci_upper), (CiBound::Unavailable, CiBound::Unavailable));
    }

    let rout_cfg = SolverConfig { method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }, ..SolverConfig::default() };
    let rout_batch = fit_nonlinear(model.as_ref(), &[ds0.clone(), ds1_short.clone()], &hooks, &rout_cfg).unwrap();
    assert_eq!(rout_batch.status, FitStatus::InsufficientData);
    assert_eq!(rout_batch.datasets[0].status, FitStatus::Converged);
    assert_eq!(rout_batch.datasets[1].status, FitStatus::InsufficientData);
    assert!(matches!(fit_nonlinear(model.as_ref(), std::slice::from_ref(&ds1_short), &hooks, &rout_cfg), Err(FitError::InsufficientData { .. })));

    let ds1_exact = series_eval(model.as_ref(), 1, "Exact", &[-7.0, -6.5, -5.5, -5.0], &[10.0, 100.0, -6.0, 1.0]);
    let exact_fit = fit_default(model.as_ref(), &[ds0, ds1_exact]);
    for p in exact_fit.parameters.iter().filter(|p| p.dataset_index == Some(1)) {
        assert!(!p.se.is_finite(), "df=0 {} had finite SE {}", p.name, p.se);
        assert_eq!((p.ci_lower, p.ci_upper), (CiBound::Open, CiBound::Open));
    }
    assert!(!exact_fit.datasets[1].sy_x.is_finite());
}

fn excluded_cell(v: f64) -> Cell {
    let mut c = Cell::number(v);
    c.excluded = true;
    c
}

#[test]
fn r1_x2_03_excluded_x_rows_never_queue_or_emit_interpolated_unknowns() {
    let mut sheet = DataSheet::new("sheet-x2", "Standard", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 5).unwrap())).unwrap();
    let (xs, ys) = ([1.0, 2.0, 3.0, 4.0, 5.0], [2.0, 4.0, 6.0, 8.0, 10.0]);
    for r in 0..3 {
        sheet.set_x_or_time_cell(r, 0, Cell::number(xs[r])).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(ys[r])).unwrap();
    }
    sheet.set_x_or_time_cell(3, 0, excluded_cell(4.0)).unwrap();
    sheet.set_cell(CellCoord::new(3, 0, 0), Cell::number(99.0)).unwrap();
    sheet.set_x_or_time_cell(4, 0, excluded_cell(5.0)).unwrap();

    let extracted = extract_datasets_from_sheet(&sheet, &[0]).unwrap();
    assert_eq!((extracted.len(), extracted[0].points.len()), (1, 3));
    assert!(extracted[0].unknowns_y.is_empty() && extracted[0].unknowns_x.is_empty());

    let lin_res = exec_lin(&sheet, LinearRegressionSpec { interpolate_unknowns: true, ..Default::default() });
    assert!(lin_res.tabs.iter().all(|t| !t.title.to_ascii_lowercase().contains("interpolat")));
    let nl_res =
        exec_nl(&sheet, NonlinearFitSpec { interpolate_unknowns: true, weighting: WeightingScheme::None, ..NonlinearFitSpec::new("straight_line") });
    assert!(nl_res.tabs.iter().all(|t| !t.title.to_ascii_lowercase().contains("interpolat")));

    let mut rep_sheet =
        DataSheet::new("sheet-rep", "Replicates", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(2), 1, 6).unwrap())).unwrap();
    for r in 0..3 {
        rep_sheet.set_x_or_time_cell(r, 0, Cell::number(xs[r])).unwrap();
        rep_sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(ys[r])).unwrap();
        rep_sheet.set_cell(CellCoord::new(r, 0, 1), Cell::number(ys[r])).unwrap();
    }
    rep_sheet.set_cell(CellCoord::new(3, 0, 0), Cell::number(5.0)).unwrap();
    rep_sheet.set_x_or_time_cell(4, 0, excluded_cell(9.0)).unwrap();
    rep_sheet.set_cell(CellCoord::new(4, 0, 0), excluded_cell(18.0)).unwrap();
    rep_sheet.set_x_or_time_cell(5, 0, Cell::number(6.0)).unwrap();
    rep_sheet.set_cell(CellCoord::new(5, 0, 0), excluded_cell(12.0)).unwrap();
    rep_sheet.set_cell(CellCoord::new(5, 0, 1), excluded_cell(12.0)).unwrap();

    let rep_ext = extract_datasets_from_sheet(&rep_sheet, &[0]).unwrap();
    assert_eq!(rep_ext[0].unknowns_y, vec![UnknownResponse::Replicate { row: 3, subcol: 0, value: 5.0 }]);
    assert!(rep_ext[0].unknowns_x.is_empty());
}

#[test]
fn r1_s03_12_extrapolated_and_plateau_unknowns_are_flagged_cleanly() {
    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs: Vec<f64> = (0..9).map(|i| -9.0 + 0.5 * (i as f64)).collect();
    let mut ds = series_eval(model.as_ref(), 0, "4PL", &xs, &[0.0, 100.0, -7.0, 1.0]);
    ds.unknowns_y.extend([(99, 50.0), (100, 99.5), (101, 0.5), (102, 150.0), (103, -25.0)].into_iter().map(curvebook_fit::UnknownResponse::from));
    ds.unknowns_x.extend([(200, -7.0), (201, -4.0), (202, -10.5)]);

    let fit = fit_with(model.as_ref(), &[ds], &SolverConfig { interpolate_unknowns: true, ..cfg_fast() });
    assert_eq!((fit.interpolated_x.len(), fit.interpolated_y.len()), (5, 3));
    assert!(fit.interpolated_x[0].note.is_none());
    assert!(fit.interpolated_x[1].output_estimate > -5.0 && fit.interpolated_x[1].note.as_deref().unwrap_or("").contains("AboveTopPlateau"));
    assert!(fit.interpolated_x[2].output_estimate < -9.0 && fit.interpolated_x[2].note.as_deref().unwrap_or("").contains("BelowBottomPlateau"));
    assert!(
        fit.interpolated_x[3].output_estimate.is_nan()
            && fit.interpolated_x[3].note.as_deref().unwrap_or("").contains("AboveTopPlateau")
            && fit.interpolated_x[3].note.as_deref().unwrap_or("").contains("outside fitted curve range")
    );
    assert!(
        fit.interpolated_x[4].output_estimate.is_nan()
            && fit.interpolated_x[4].note.as_deref().unwrap_or("").contains("BelowBottomPlateau")
            && fit.interpolated_x[4].note.as_deref().unwrap_or("").contains("outside fitted curve range")
    );
    assert!(fit.interpolated_y[0].note.is_none() && fit.interpolated_y[1].note.is_some() && fit.interpolated_y[2].note.is_some());
}

#[test]
fn r1_s03_12_non_monotone_curve_warns_and_prefers_in_range_root() {
    let quad = dsl_compile("Y = a * X^2 + c");
    let xs: Vec<f64> = (-5..=5).map(|i| i as f64).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| x * x + 1.0).collect();
    let mut ds = series_xy(0, "Quad", &xs, &ys);
    ds.unknowns_y.push((10, 5.0).into());
    let fit = fit_with(&quad, &[ds], &SolverConfig { interpolate_unknowns: true, ..cfg_fast() });
    assert_eq!(fit.interpolated_x.len(), 1);
    let u = &fit.interpolated_x[0];
    assert!((-5.0..=5.0).contains(&u.output_estimate) && u.note.as_deref().unwrap_or("").contains("Non-monotone"));
}

fn collect_ds_params(result: &ResultSheet, ds_index: usize) -> Vec<(String, f64)> {
    let mut by_key: HashMap<String, f64> = HashMap::new();
    for want in [None, Some(ds_index)] {
        for s in &result.scalars {
            if s.data_set_index == want && s.value.is_finite() {
                by_key.insert(s.key.clone(), s.value);
            }
        }
    }
    by_key.into_iter().collect()
}

#[test]
fn r2_s03_03_narrowed_and_disjoint_plot_bounds_integrate_full_data_domain() {
    let xs = [0.0, 2.5, 5.0, 7.5, 10.0];
    let sheet = xy_sheet_single("ds-const", "Const", "Const", &xs, &[2.0; 5]);
    for (label, pmin, pmax) in [("full", None, None), ("narrowed", Some(5.0), Some(10.0)), ("disjoint", Some(20.0), Some(30.0))] {
        let res =
            exec_nl(&sheet, NonlinearFitSpec { custom_dsl: Some("Y = A".to_owned()), plot_x_min: pmin, plot_x_max: pmax, ..nl_fast("custom_dsl") });
        assert!((res.lookup_scalar("AUC (fitted curve)", Some(0)).unwrap() - 20.0).abs() < 1e-10, "{label} fit AUC");
        assert!((res.lookup_scalar("AUC (trapezoidal)", Some(0)).unwrap() - 20.0).abs() < 1e-12, "{label} emp AUC");
    }

    let ys2: Vec<f64> = xs.iter().map(|&x| 2.0 * x + 1.0).collect();
    let sheet2 = xy_sheet_single("ds-line", "Line", "Line", &xs, &ys2);
    let res_line = exec_nl(&sheet2, NonlinearFitSpec { plot_x_min: Some(5.0), plot_x_max: Some(8.0), ..nl_fast("straight_line") });
    assert!((res_line.lookup_scalar("AUC (fitted curve)", Some(0)).unwrap() - 110.0).abs() < 1e-10);
}

#[test]
fn r2_s03_04_multi_predictor_fits_omit_1d_auc_while_1d_mv_keeps_it() {
    let pairs = [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (1.0, 0.0), (1.0, 1.0), (1.0, 2.0), (2.0, 0.0), (2.0, 1.0), (2.0, 2.0)];
    let x1s: Vec<f64> = pairs.iter().map(|p| p.0).collect();
    let x2s: Vec<f64> = pairs.iter().map(|p| p.1).collect();
    let ys: Vec<f64> = pairs.iter().map(|&(a, b)| 3.0 * a + 2.0 * b).collect();
    let sheet_mv = mv_sheet_num("mv-2d", "MV 2D", &[("X1", &x1s), ("X2", &x2s), ("Response", &ys)]);

    let res_2d = exec_nl(
        &sheet_mv,
        NonlinearFitSpec {
            custom_dsl: Some("Y = A * X1 + B * X2".to_owned()),
            mv_x_columns: vec![0, 1],
            mv_y_column: Some(2),
            ..nl_fast("custom_dsl")
        },
    );
    assert_eq!(res_2d.status, ResultStatus::UpToDate);
    assert!((res_2d.lookup_scalar("A", Some(0)).unwrap() - 3.0).abs() < 1e-6);
    assert!((res_2d.lookup_scalar("B", Some(0)).unwrap() - 2.0).abs() < 1e-6);
    assert!(res_2d.scalars.iter().all(|s| !s.key.contains("AUC")));
    assert!(res_2d.tabs.iter().all(|t| t.id != "fit_auc"));

    let sheet_1d = mv_sheet_num("mv-1d", "MV 1D", &[("X1", &[0.0, 1.0, 2.0, 3.0]), ("Response", &[1.0, 3.0, 5.0, 7.0])]);
    let res_1d = exec_nl(&sheet_1d, NonlinearFitSpec { mv_x_columns: vec![0], mv_y_column: Some(1), ..nl_fast("straight_line") });
    assert!((res_1d.lookup_scalar("AUC (fitted curve)", Some(0)).unwrap() - 12.0).abs() < 1e-10);
    assert!(res_1d.tabs.iter().any(|t| t.id == "fit_auc"));
}

#[test]
fn r2_s03_09_per_dataset_constants_and_empty_linear_fallback() {
    assert_eq!(format_polynomial_equation_tex(1, false, &[], true, 4), "Y = \\text{Slope} \\cdot X + \\text{Intercept}");
    assert_eq!(format_polynomial_equation_tex(1, true, &[], true, 4), "Y = \\text{Slope} \\cdot X");
    assert_eq!(format_polynomial_equation_tex(2, false, &[], true, 4), "Y = b_0 + b_1 \\cdot X + b_2 \\cdot X^2");
    assert_eq!(format_polynomial_equation_tex(1, false, &[("YIntercept".to_owned(), 3.0)], true, 4), "Y = \\text{Slope} \\cdot X + 3");

    let gaddum = get_builtin_model("ec50_shift_gaddum_schild").unwrap();
    let xs_g = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0];
    let y_g0: Vec<f64> = xs_g.iter().map(|&x| gaddum.eval(&[x], &[0.0, 100.0, -7.0, 1.0, 8.0, 1.0, 0.0], 0).unwrap()).collect();
    let y_g1: Vec<f64> = xs_g.iter().map(|&x| gaddum.eval(&[x], &[0.0, 100.0, -7.0, 1.0, 8.0, 1.0, 1e-7], 1).unwrap()).collect();
    let sheet_g = xy_sheet("ds-gaddum", "Gaddum", &xs_g, &[("0", &y_g0), ("1e-7", &y_g1)]);
    let res_g = exec_nl(&sheet_g, NonlinearFitSpec { parameter_rules: vec![rule_col_title("AntagConc")], ..nl_fast("ec50_shift_gaddum_schild") });
    assert_eq!(res_g.lookup_scalar("AntagConc", Some(0)), Some(0.0));
    assert!((res_g.lookup_scalar("AntagConc", Some(1)).unwrap() - 1e-7).abs() < 1e-18);
    let eq_g0 = format_model_equation_tex_for_dataset("ec50_shift_gaddum_schild", None, &collect_ds_params(&res_g, 0), Some(0), true, 4);
    let eq_g1 = format_model_equation_tex_for_dataset("ec50_shift_gaddum_schild", None, &collect_ds_params(&res_g, 1), Some(1), true, 4);
    assert!(!eq_g0.contains("AntagConc") && !eq_g1.contains("AntagConc") && eq_g1.contains("10^{-7}"));

    let dep = get_builtin_model("one_site_competition_ligand_depletion").unwrap();
    let xs_d = [-11.0, -10.0, -9.0, -8.0, -7.0, -6.0, -5.0];
    let y_d0: Vec<f64> = xs_d.iter().map(|&x| dep.eval(&[x], &[5.0, 1.5, 1.0, -8.0, 0.25], 0).unwrap()).collect();
    let y_d1: Vec<f64> = xs_d.iter().map(|&x| dep.eval(&[x], &[5.0, 3.0, 1.0, -8.0, 0.25], 1).unwrap()).collect();
    let sheet_d = xy_sheet("ds-dep", "Depletion", &xs_d, &[("Hot1.5", &y_d0), ("Hot3.0", &y_d1)]);
    let res_d = exec_nl(
        &sheet_d,
        NonlinearFitSpec {
            parameter_rules: vec![rule_per_ds("HotNM", &[(0, 1.5), (1, 3.0)]), rule_const("KdNM", 1.0)],
            ..nl_fast("one_site_competition_ligand_depletion")
        },
    );
    assert_eq!(
        (res_d.lookup_scalar("HotNM", Some(0)), res_d.lookup_scalar("HotNM", Some(1)), res_d.lookup_scalar("KdNM", None)),
        (Some(1.5), Some(3.0), Some(1.0))
    );
    let eq_d0 = format_model_equation_tex_for_dataset("one_site_competition_ligand_depletion", None, &collect_ds_params(&res_d, 0), Some(0), true, 4);
    let eq_d1 = format_model_equation_tex_for_dataset("one_site_competition_ligand_depletion", None, &collect_ds_params(&res_d, 1), Some(1), true, 4);
    assert!(!eq_d0.contains("HotNM") && eq_d0.contains("1.5") && !eq_d1.contains("HotNM") && eq_d1.contains("3"));

    let suffixed = [("Rt", 5.0), ("HotNM [DS1]", 1.5), ("HotNM [DS2]", 3.0), ("KdNM", 1.0), ("LogKi", -8.0), ("NS", 0.25)]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect::<Vec<_>>();
    let eq_s0 = format_model_equation_tex_for_dataset("one_site_competition_ligand_depletion", None, &suffixed, Some(0), true, 4);
    let eq_s1 = format_model_equation_tex_for_dataset("one_site_competition_ligand_depletion", None, &suffixed, Some(1), true, 4);
    assert!(!eq_s0.contains("HotNM") && eq_s0.contains("1.5") && !eq_s1.contains("HotNM") && eq_s1.contains("3"));
}

#[test]
fn audit_51_runs_test_per_dataset_no_interleaving() {
    let xs: Vec<f64> = (0..=12).map(f64::from).collect();
    let ys_a: Vec<f64> = xs.iter().map(|&x| (x - 6.0).powi(2)).collect();
    let ys_b: Vec<f64> = xs.iter().map(|&x| 50.0 - (x - 6.0).powi(2)).collect();
    let model = get_builtin_model("straight_line").unwrap();
    let (ds_a, ds_b) = (series_xy(0, "CurveA", &xs, &ys_a), series_xy(1, "CurveB", &xs, &ys_b));

    for ds in [&ds_a, &ds_b] {
        let r = fit_default(model.as_ref(), std::slice::from_ref(ds)).runs_test.unwrap();
        assert!(r.runs == 3 && r.p_too_few_runs < 0.01 && r.deviates_significantly);
    }
    for rules in [vec![], vec![rule_shared("Slope")]] {
        let fit = fit_with(model.as_ref(), &[ds_a.clone(), ds_b.clone()], &cfg_rules(rules));
        assert_eq!(fit.datasets.len(), 2);
        for d in &fit.datasets {
            let r = d.runs_test.as_ref().unwrap();
            assert!(r.runs == 3 && r.p_too_few_runs < 0.01 && r.deviates_significantly);
        }
        let comb = fit.runs_test.as_ref().unwrap();
        assert!(comb.runs == 6 && comb.p_too_few_runs < 0.001 && comb.deviates_significantly);
    }

    let sheet = xy_sheet("xy-51", "XY Runs", &xs, &[("CurveA", &ys_a), ("CurveB", &ys_b)]);
    let rs = exec_nl(&sheet, NonlinearFitSpec::new("straight_line"));
    let gof = find_tab(&rs, "nonlinear_gof");
    assert_eq!(gof.column_headers, vec!["CurveA", "CurveB"]);
    let runs_row_idx = gof.row_labels.iter().position(|l| l == "Runs test P value").expect("per-dataset Runs test P value row");
    assert_eq!(gof.rows[runs_row_idx].len(), 2);
    let runs_checks: Vec<_> = rs.checklist.iter().filter(|c| c.assumption.starts_with("Runs test")).collect();
    assert_eq!(runs_checks.len(), 3);
    assert!(runs_checks.iter().all(|c| c.status == ChecklistStatus::Warn));
}

#[test]
fn audit_52_weighted_normality_and_homoscedasticity() {
    let n = 30_usize;
    let z_sorted: Vec<f64> = (0..n).map(|i| norm_ppf(((i as f64) + 0.375) / ((n as f64) + 0.25)).unwrap()).collect();
    let xs: Vec<f64> = (0..n).map(|i| 1.25_f64.powi(i as i32)).collect();
    let ys: Vec<f64> = xs.iter().enumerate().map(|(i, &x)| 2.0 * x * (1.0 + 0.05 * z_sorted[(i * 7 + 3) % n])).collect();

    let model = dsl_compile("Y = Slope * X\n# Inits: Slope=2.0");
    let cfg = SolverConfig {
        weighting: WeightingScheme::RelativeSquare,
        compute_profile_ci: false,
        compute_normality: true,
        compute_homoscedasticity: true,
        ..SolverConfig::default()
    };
    let fit = fit_with(&model, &[series_xy(0, "Heteroscedastic", &xs, &ys)], &cfg);
    let (sw, ad, ks, homo) = (
        fit.normality.as_ref().unwrap(),
        fit.normality_anderson_darling.as_ref().unwrap(),
        fit.normality_lilliefors_ks.as_ref().unwrap(),
        fit.homoscedasticity.as_ref().unwrap(),
    );
    assert!(sw.passed && sw.statistic > 0.96 && sw.p_value > 0.3, "{sw:?}");
    assert!(ad.passed && ad.p_value > 0.3, "{ad:?}");
    assert!(ks.passed && ks.p_value > 0.2, "{ks:?}");
    assert!(homo.homoscedastic && homo.spearman_rho.abs() < 0.35 && homo.p_value > 0.05, "{homo:?}");
}

#[test]
fn audit_80_rout_rejects_invalid_q_and_prints_exact_q() {
    let xs: Vec<f64> = (0..12).map(f64::from).collect();
    let mut ys: Vec<f64> = xs.iter().map(|&x| 1.0 + 2.0 * x).collect();
    ys[11] += 25.0;
    let ds = series_xy(0, "Outliers", &xs, &ys);
    let model = get_builtin_model("straight_line").unwrap();
    let res_vec: Vec<f64> = ys.iter().zip(xs.iter()).map(|(&y, &x)| y - (1.0 + 2.0 * x)).collect();

    for bad_q in [0.0, -0.5, 50.001, 80.0, 100.0, f64::NAN, f64::INFINITY] {
        let cfg = SolverConfig { method: FitMethod::RoutOutlierElimination { fdr_q_percent: bad_q }, ..SolverConfig::default() };
        assert!(matches!(
            fit_nonlinear(model.as_ref(), std::slice::from_ref(&ds), &HookContext::default(), &cfg),
            Err(FitError::InvalidParameter { .. })
        ));
        assert!(matches!(rout_detect_outliers(&ds.points, &res_vec, 2, bad_q), Err(FitError::InvalidParameter { .. })));
    }

    let sheet = xy_sheet_single("xy-80", "ROUT Exact Q", "Y", &xs, &ys);
    let rs = exec_nl(
        &sheet,
        NonlinearFitSpec { method: FitMethod::RoutOutlierElimination { fdr_q_percent: 0.001 }, ..NonlinearFitSpec::new("straight_line") },
    );
    let metric = rs.checklist.iter().find(|c| c.assumption == "ROUT outlier detection").unwrap().diagnostic_metric.as_deref().unwrap();
    assert!(metric.contains("Q = 0.001%"), "metric=`{metric}`");
}

#[test]
fn audit_93_mv_explicit_bindings_resist_added_calculated_variable() {
    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    for (c, title) in [(0, "Dose"), (1, "Resp")] {
        mv.variables[c].title = title.to_owned();
        mv.variables[c].lock_role(VariableRole::Continuous);
    }
    for (r, x) in [1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(2.0 * x + 1.0);
    }
    let sheet_before = DataSheet::new(SheetId::new("mv-93"), "MV", TableArchetype::MultipleVariables(mv.clone())).unwrap();
    mv.variables.push(VariableColumn {
        title: "DoseSq".to_owned(),
        role: VariableRole::Continuous,
        role_inferred: false,
        source: VariableSource::Calculated { formula: "[Dose]*[Dose]".to_owned() },
        level_order: LevelOrderSpec::default(),
        cells: [1.0, 4.0, 9.0, 16.0].into_iter().map(Cell::number).collect(),
        display_decimals: None,
    });
    let sheet_after = DataSheet::new(SheetId::new("mv-93"), "MV", TableArchetype::MultipleVariables(mv)).unwrap();

    let nl = NonlinearFitSpec { mv_x_columns: vec![0], mv_y_column: Some(1), ..NonlinearFitSpec::new("straight_line") };
    assert_approx_eq(exec_nl(&sheet_before, nl.clone()).lookup_scalar("Slope", None).unwrap(), 2.0, 1e-10, 1e-10, "NL before slope");
    let res_a = exec_nl(&sheet_after, nl);
    assert_approx_eq(res_a.lookup_scalar("Slope", None).unwrap(), 2.0, 1e-10, 1e-10, "NL after slope");
    assert_approx_eq(res_a.lookup_scalar("YIntercept", None).unwrap(), 1.0, 1e-10, 1e-10, "NL after intercept");

    let px = extract_datasets_from_sheet_with_options(
        &sheet_after,
        &[0, 1],
        &MultivarExtractionSpec { group_columns: &[], x_columns: &[0], y_column: None },
    )
    .unwrap();
    assert_approx_eq(px[0].points[2].y, 7.0, 1e-12, 1e-12, "partial X keeps col 1 Y");
    let py = extract_datasets_from_sheet_with_options(
        &sheet_after,
        &[0],
        &MultivarExtractionSpec { group_columns: &[], x_columns: &[], y_column: Some(1) },
    )
    .unwrap();
    assert_approx_eq(py[0].points[2].x[0], 3.0, 1e-12, 1e-12, "partial Y keeps col 0 X");

    let mut lin_spec = AnalysisSpec::new("lin-93", SheetId::new("mv-93"), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    lin_spec.selected_data_sets = vec![0, 1];
    let lin_after = execute_analysis(&lin_spec, &sheet_after, &HookContext::default()).unwrap();
    assert_approx_eq(lin_after.lookup_scalar("Slope", None).unwrap(), 2.0, 1e-10, 1e-10, "Linear slope");
    assert_approx_eq(lin_after.lookup_scalar("YIntercept", None).unwrap(), 1.0, 1e-10, 1e-10, "Linear intercept");
}

#[test]
fn audit_94_strict_column_title_numeric_hook() {
    for (title, expected) in
        [("10", 10.0), ("-2.5", -2.5), ("1e-7", 1e-7), ("10 nM", 10.0), ("[I] = 10 nM", 10.0), ("Conc = 2.5 uM", 2.5), ("5%", 5.0)]
    {
        assert_approx_eq(parse_leading_number(title).unwrap(), expected, 1e-12, 1e-12, title);
    }
    for bad in ["Inhibitor-10 nM", "IL-6 10 ng/mL", "CO2 5%", "Hot1.5", "10-20 nM", "10 20", "", "NaN", "inf"] {
        assert_eq!(parse_leading_number(bad), None, "bad=`{bad}`");
    }

    let sheet = xy_sheet_single("xy-94", "AmbiguousTitle", "Inhibitor-10 nM", &[0.0, 1.0, 2.0, 3.0], &[10.0, 12.0, 14.0, 16.0]);
    let ctx = HookContext { data_sheets: &[sheet], ..HookContext::default() };
    assert!(matches!(
        ctx.resolve(&HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("xy-94"), data_set_index: 0 }),
        Err(FitError::HookResolutionError { .. })
    ));

    let model = dsl_compile("Y = A + B*X");
    let ds = series_xy(0, "IL-6 10 ng/mL", &[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0]);
    assert!(matches!(
        fit_nonlinear(&model, &[ds], &HookContext::default(), &cfg_rules(vec![rule_col_title("A")])),
        Err(FitError::HookResolutionError { .. })
    ));
}

#[test]
fn audit_100_anderson_darling_monotone_for_large_a2_star() {
    let mut sparse = vec![0.0_f64; 1000];
    sparse[999] = 1.0;
    let ad_sparse = anderson_darling_test(&sparse).unwrap();
    assert!(ad_sparse.statistic > 350.0 && ad_sparse.p_value < 0.05 && !ad_sparse.passed);

    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_u01 = || -> f64 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (((state >> 11) as f64) + 0.5) / ((1_u64 << 53) as f64)
    };
    let mut lognorm = Vec::with_capacity(3000);
    for _ in 0..1500 {
        let r = (-2.0 * next_u01().clamp_or_lo(1e-12, 1.0 - 1e-12).ln()).sqrt();
        let theta = core::f64::consts::TAU * next_u01();
        lognorm.push((2.0 * r * theta.cos()).exp());
        lognorm.push((2.0 * r * theta.sin()).exp());
    }
    let ad_ln = anderson_darling_test(&lognorm).unwrap();
    assert!(ad_ln.statistic > 500.0 && ad_ln.p_value < 0.05 && !ad_ln.passed);

    let exp_sample = |n: usize| -> Vec<f64> { (0..n).map(|i| -(((i as f64) + 0.5) / (n as f64)).ln()).collect() };
    let (r_small, r_mid) = (anderson_darling_test(&exp_sample(1500)).unwrap(), anderson_darling_test(&exp_sample(3600)).unwrap());
    assert!(r_small.statistic < r_mid.statistic && r_mid.statistic < ad_sparse.statistic);
    assert!(r_small.p_value >= r_mid.p_value && r_mid.p_value >= ad_sparse.p_value);
}

#[test]
fn audit_114_parameter_rules_reject_unknown_and_duplicate() {
    let model = get_builtin_model("straight_line").unwrap();
    let ds = [series_xy(0, "Line", &[1.0, 2.0, 3.0, 4.0], &[3.0, 5.0, 7.0, 9.0])];
    for rules in [vec![rule_const("NotAParam", 1.0)], vec![rule_const("Slope", 2.0), rule_const("slope", 3.0)]] {
        let err = fit_nonlinear(model.as_ref(), &ds, &HookContext::default(), &cfg_rules(rules)).unwrap_err();
        assert!(matches!(err, FitError::InvalidParameter { name: "parameter_rules", .. }), "err={err:?}");
    }
}

#[test]
fn audit_115_poisson_infeasible_start_recovers_feasible_optimum() {
    let model = dsl_compile("Y = A + B*X");
    let xs: Vec<f64> = (-10..=-1).map(f64::from).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| 50.0 + 3.0 * x).collect();
    let ds = [series_xy(0, "Poisson", &xs, &ys)];

    for rules in [vec![], vec![rule_local_init("A", 1.0), rule_local_init("B", 1.0)], vec![rule_local_init("A", 0.0), rule_local_init("B", 1.0)]] {
        let cfg = SolverConfig { method: FitMethod::PoissonDeviance, parameter_rules: rules, ..SolverConfig::default() };
        let res = fit_with(&model, &ds, &cfg);
        assert_eq!(res.status, FitStatus::Converged);
        assert_approx_eq(param_val(&res, "A"), 50.0, 1e-8, 1e-8, "A");
        assert_approx_eq(param_val(&res, "B"), 3.0, 1e-8, 1e-8, "B");
        assert!(res.weighted_ss < 1e-10);
    }

    let cfg_no_rescue = SolverConfig {
        method: FitMethod::PoissonDeviance,
        use_simplex_warm_start: false,
        parameter_rules: vec![rule_local_init("A", 0.0), rule_local_init("B", 1.0)],
        ..SolverConfig::default()
    };
    assert!(matches!(fit_nonlinear(&model, &ds, &HookContext::default(), &cfg_no_rescue), Err(FitError::BadInitialValues { .. })));

    let cfg_imp = SolverConfig {
        method: FitMethod::PoissonDeviance,
        parameter_rules: vec![rule_const("A", -5.0), rule_const("B", 0.0)],
        ..SolverConfig::default()
    };
    assert!(matches!(fit_nonlinear(&model, &ds, &HookContext::default(), &cfg_imp), Err(FitError::ImpossibleWeights { .. })));

    // AUD-03-25: PoissonDeviance respects max_iters and converges with finite profile CI on one_phase_decay.
    let xs_p: [f64; 9] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    let ys_p: Vec<f64> = xs_p.iter().map(|&x| (200.0 * (-0.35 * x).exp() + 5.0).round()).collect();
    let fit_p = fit_with(
        get_builtin_model("one_phase_decay").unwrap().as_ref(),
        &[series_xy(0, "Counts", &xs_p, &ys_p)],
        &SolverConfig { method: FitMethod::PoissonDeviance, max_iters: 100, compute_profile_ci: true, ..cfg_fast() },
    );
    assert_eq!(fit_p.status, FitStatus::Converged);
    let pk = find_param(&fit_p, "K");
    // oracle: analytical (synthetic rounded Poisson-count one_phase_decay parameter recovery: K = 0.35)
    assert_approx_eq(pk.estimate, 0.35, 0.03, 0.1, "Poisson decay K");
    assert!(matches!((pk.ci_lower, pk.ci_upper), (CiBound::Finite(_), CiBound::Finite(_))));
}

#[test]
fn aud_03_10_11_15_36_37_solver_fd_inverse_interp_nonfirst_and_bounds() {
    // AUD-03-10: scale-aware FD on nanomolar box [1e-12, 1e-8] + BadGradLine NaN/Inf fallback to FD.
    let m_nm = dsl_compile("Y = Vmax * X / (Kd + X)\n# Inits: Vmax=90.0, Kd=2e-9");
    let xs_nm = [1e-10, 3e-10, 1e-9, 3e-9, 1e-8, 3e-8, 1e-7];
    let fit_nm = fit_with(
        &m_nm,
        &[series_xy(0, "nM", &xs_nm, &xs_nm.map(|x| 100.0 * x / (1e-9 + x)))],
        &SolverConfig { parameter_rules: vec![rule_local_bounds("Kd", Some(2e-9), Some(1e-12), Some(1e-8))], compute_profile_ci: true, ..cfg_fast() },
    );
    assert_eq!(fit_nm.status, FitStatus::Converged);
    assert_approx_eq(param_val(&fit_nm, "Vmax"), 100.0, 1e-5, 1e-5, "nM Vmax");
    assert_approx_eq(param_val(&fit_nm, "Kd"), 1e-9, 1e-14, 1e-5, "nM Kd");

    struct BadGradLine;
    impl ParametricModel for BadGradLine {
        fn id(&self) -> &'static str {
            "bad_grad_line"
        }
        fn name(&self) -> &'static str {
            "Bad Grad Line"
        }
        fn category(&self) -> EquationCategory {
            EquationCategory::StandardCurve
        }
        fn param_names(&self) -> &[String] {
            static P: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
            P.get_or_init(|| vec!["m".into(), "b".into()])
        }
        fn eval(&self, x: &[f64], p: &[f64], _: usize) -> Option<f64> {
            Some(p[0] * x[0] + p[1])
        }
        fn grad(&self, _: &[f64], _: &[f64], _: usize, out: &mut [f64]) -> bool {
            out[0] = f64::NAN;
            out[1] = f64::INFINITY;
            true
        }
        fn initial_guess(&self, _: &[DataPoint]) -> Vec<f64> {
            vec![0.1, 0.1]
        }
    }
    let fit_bg = fit_with(&BadGradLine, &[series_xy(0, "L", &[1.0, 2.0, 3.0, 4.0, 5.0], &[5.0, 8.0, 11.0, 14.0, 17.0])], &cfg_fast());
    assert_eq!(fit_bg.status, FitStatus::Converged);
    assert_approx_eq(param_val(&fit_bg, "m"), 3.0, 1e-8, 1e-8, "FD fallback m");
    assert_approx_eq(param_val(&fit_bg, "b"), 2.0, 1e-8, 1e-8, "FD fallback b");

    // AUD-03-11: inverse interpolation rejects poles, handles multi-decade & Gaussian flank CI coverage, and tiny-Y roots.
    let cfg_ix = SolverConfig { interpolate_unknowns: true, ..cfg_fast() };
    let xs_mm = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
    let mut ds_mm = series_xy(0, "MM", &xs_mm, &xs_mm.map(|x| 100.0 * x / (5.0 + x)));
    ds_mm.unknowns_y.push(UnknownResponse::Single((6, 120.0)));
    assert!(fit_with(get_builtin_model("michaelis_menten").unwrap().as_ref(), &[ds_mm], &cfg_ix).interpolated_x[0].output_estimate.is_nan());

    let x_dec = [1e-4, 1e-3, 1e-2, 0.1, 0.3, 0.5, 1.0, 3.0, 10.0, 100.0, 1000.0];
    let e_dec = [0.2, -0.1, 0.15, -0.2, 0.1, -0.15, 0.2, -0.1, 0.15, -0.2, 0.1];
    let mut ds_dec = series_xy(0, "MultiDec", &x_dec, &x_dec.iter().zip(e_dec).map(|(&x, e)| 100.0 * x / (0.5 + x) + e).collect::<Vec<_>>());
    ds_dec.unknowns_y.push(UnknownResponse::Single((11, 50.0)));
    let ix = &fit_with(get_builtin_model("agonist_vs_response_4pl").unwrap().as_ref(), &[ds_dec], &cfg_ix).interpolated_x[0];
    assert_approx_eq(ix.output_estimate, 0.5, 0.05, 0.1, "multi-decade EC50 root");
    let (CiBound::Finite(lo), CiBound::Finite(hi)) = (ix.ci_lower, ix.ci_upper) else { panic!("expected finite inverse CI") };
    assert!(lo <= ix.output_estimate && ix.output_estimate <= hi);

    let xg = [1.0, 2.0, 3.0, 4.0, 4.5, 5.0, 5.5, 6.0, 7.0, 8.0, 9.0];
    let eg = [0.1, -0.1, 0.2, -0.15, 0.1, -0.2, 0.15, -0.1, 0.2, -0.1, 0.1];
    let mut ds_g =
        series_xy(0, "Gauss", &xg, &xg.iter().zip(eg).map(|(&x, e)| 100.0 * (-0.5 * ((x - 5.0) / 1.5_f64).powi(2)).exp() + e).collect::<Vec<_>>());
    ds_g.unknowns_y.push(UnknownResponse::Single((11, 80.0)));
    let ig = &fit_with(get_builtin_model("gaussian").unwrap().as_ref(), &[ds_g], &cfg_ix).interpolated_x[0];
    assert!(ig.output_estimate.is_finite());
    assert!(matches!(ig.ci_lower, CiBound::Finite(v) if v <= ig.output_estimate) || !matches!(ig.ci_lower, CiBound::Finite(_)));
    assert!(matches!(ig.ci_upper, CiBound::Finite(v) if v >= ig.output_estimate) || !matches!(ig.ci_upper, CiBound::Finite(_)));

    let sl = get_builtin_model("straight_line").unwrap();
    let xs_t = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 10.0];
    let mut ds_t = series_xy(0, "TinyY", &xs_t, &xs_t.map(|x| 1e-14 * x));
    ds_t.unknowns_y.push(UnknownResponse::Single((7, 5e-14)));
    assert_approx_eq(fit_with(sl.as_ref(), &[ds_t], &cfg_ix).interpolated_x[0].output_estimate, 5.0, 1e-6, 1e-6, "tiny-Y inverse root");

    // AUD-03-15: non-first sheet columns work for both custom DSL (<C>=2) and built-in paired global binding ([2,3]).
    let dsl_c = dsl_compile("<A> Y = Top * X / (Kd + X)\n<C> Y = Slope * X + Base");
    let fit_c = fit_with(
        &dsl_c,
        &[series_xy(2, "ColC", &[1.0, 2.0, 3.0, 4.0, 5.0], &[5.0, 8.0, 11.0, 14.0, 17.0])],
        &SolverConfig { parameter_rules: vec![rule_const("Top", 1.0), rule_const("Kd", 1.0)], ..cfg_fast() },
    );
    assert_eq!(fit_c.status, FitStatus::Converged);
    assert_approx_eq(param_val(&fit_c, "Slope"), 3.0, 1e-6, 1e-6, "<C> Slope");
    assert_approx_eq(param_val(&fit_c, "Base"), 2.0, 1e-6, 1e-6, "<C> Base");
    let xs_b = [0.5, 1.0, 2.0, 5.0, 10.0, 20.0];
    let fit_b = fit_with(
        get_builtin_model("one_site_total_and_ns_global").unwrap().as_ref(),
        &[
            series_xy(2, "Total", &xs_b, &xs_b.map(|x| 100.0 * x / (2.5 + x) + 1.5 * x + 3.0)),
            series_xy(3, "NS", &xs_b, &xs_b.map(|x| 1.5 * x + 3.0)),
        ],
        &SolverConfig { parameter_rules: vec![rule_shared("Bmax"), rule_shared("Kd"), rule_shared("NS"), rule_shared("Background")], ..cfg_fast() },
    );
    assert_eq!(fit_b.status, FitStatus::Converged);
    for (p, exp) in [("Bmax", 100.0), ("Kd", 2.5), ("NS", 1.5), ("Background", 3.0)] {
        assert_approx_eq(param_val(&fit_b, p), exp, 1e-4, 1e-4, p);
    }

    // AUD-03-36 & AUD-03-37: Nelder-Mead escapes upper-bound start and GeneralPowerY(NaN) errors on all-1.0 Y.
    let fit_ub = fit_with(
        sl.as_ref(),
        &[series_xy(0, "UB", &[1.0, 2.0, 3.0, 4.0, 5.0], &[3.0, 5.0, 7.0, 9.0, 11.0])],
        &SolverConfig {
            use_simplex_warm_start: true,
            parameter_rules: vec![rule_local_bounds("Slope", Some(20.0), Some(0.05), Some(20.0))],
            ..cfg_fast()
        },
    );
    assert_eq!(fit_ub.status, FitStatus::Converged);
    assert_approx_eq(param_val(&fit_ub, "Slope"), 2.0, 1e-6, 1e-6, "escaped upper bound");
    let err_nan = fit_nonlinear(
        sl.as_ref(),
        &[series_xy(0, "Ones", &[1.0, 2.0, 3.0, 4.0], &[1.0; 4])],
        &HookContext::default(),
        &SolverConfig { weighting: WeightingScheme::GeneralPowerY(f64::NAN), ..cfg_fast() },
    )
    .unwrap_err();
    assert!(matches!(err_nan, FitError::ImpossibleWeights { .. } | FitError::InvalidParameter { .. }));
}

#[test]
fn ext_01_raw_x_scale_detection_and_nonlinear_checklist_warning() {
    for (id, counterpart) in [
        ("log_agonist_vs_response_4pl", Some("agonist_vs_response_4pl")),
        ("log_inhibitor_vs_response_4pl", Some("inhibitor_vs_response_4pl")),
        ("4pl", Some("agonist_vs_response_4pl")),
        ("absolute_ic50_4pl", Some("absolute_ic50_4pl_conc")),
        ("operational_model_depletion_log", Some("operational_model_depletion_conc")),
        ("one_site_fit_ki", None),
        ("one_site_fit_logic50", None),
        ("two_sites_fit_logic50", None),
        ("two_sites_fit_ki", None),
        ("homologous_one_site_competition", None),
        ("one_site_competition_ligand_depletion", None),
        ("allosteric_modulator_competition", None),
    ] {
        assert!(is_log_x_equation_id(id), "{id} must be recognized as log10(X)");
        assert_eq!(non_log_counterpart_equation_id(id), counterpart, "{id}");
        if let Some(non_log) = counterpart {
            let canonical_log = curvebook_fit::get_builtin_model(id).unwrap().id().to_owned();
            assert_eq!(log_x_counterpart_equation_id(non_log), Some(canonical_log.as_str()), "reverse counterpart for {non_log}");
        }
    }
    assert!(!is_log_x_equation_id("agonist_vs_response_4pl") && !is_log_x_equation_id("log_gaussian"));
    assert_eq!(log_x_counterpart_equation_id("michaelis_menten"), None);

    let raw_molar = [1e-9, 1e-8, 1e-7, 1e-6];
    for xs in [&raw_molar[..], &[0.01, 0.1, 1.0, 10.0][..], &[0.0, 10.0, 30.0, 100.0, 300.0][..]] {
        assert!(detect_raw_non_log10_x_scale(xs).is_some());
        assert_eq!(suggested_default_dose_response_equation(xs), "agonist_vs_response_4pl");
        assert_eq!(
            detect_log_x_scale_mismatch("log_agonist_vs_response_4pl", xs).unwrap().suggested_equation_id.as_deref(),
            Some("agonist_vs_response_4pl")
        );
        assert_eq!(
            detect_dose_response_x_scale_mismatch("log_agonist_vs_response_4pl", xs).unwrap().suggested_equation_id.as_deref(),
            Some("agonist_vs_response_4pl")
        );
        assert!(detect_dose_response_x_scale_mismatch("agonist_vs_response_4pl", xs).is_none());
        assert_eq!(detect_log_x_scale_mismatch("one_site_fit_ki", xs).unwrap().suggested_equation_id, None);
    }
    for log_xs in [&[-9.0, -8.0, -7.0, -6.0, -5.0][..], &[-3.0, -2.0, -1.0, 0.0, 1.0, 2.0][..]] {
        assert!(detect_raw_non_log10_x_scale(log_xs).is_none());
        assert_eq!(suggested_default_dose_response_equation(log_xs), "log_agonist_vs_response_4pl");
        assert!(detect_log_x_scale_mismatch("log_agonist_vs_response_4pl", log_xs).is_none());
        assert!(detect_dose_response_x_scale_mismatch("log_agonist_vs_response_4pl", log_xs).is_none());
        assert_eq!(
            detect_dose_response_x_scale_mismatch("agonist_vs_response_4pl", log_xs).unwrap().suggested_equation_id.as_deref(),
            Some("log_agonist_vs_response_4pl")
        );
    }
    for non_neg_small in [&[0.0, 1.0, 2.0, 3.0, 4.0][..], &[0.5, 1.0, 2.5, 5.0, 10.0, 20.0][..]] {
        assert!(detect_raw_non_log10_x_scale(non_neg_small).is_none());
        assert_eq!(suggested_default_dose_response_equation(non_neg_small), "log_agonist_vs_response_4pl");
        assert!(detect_log_x_scale_mismatch("log_agonist_vs_response_4pl", non_neg_small).is_none());
        assert!(detect_dose_response_x_scale_mismatch("agonist_vs_response_4pl", non_neg_small).is_none());
    }

    let sheet_molar = xy_sheet_single("xy-molar", "Molar", "Drug", &raw_molar, &raw_molar.map(|c| 10.0 + 90.0 * c / (3e-8 + c)));
    let nl = nl_fast("log_agonist_vs_response_4pl");
    let spec = AnalysisSpec::new("res-molar", "xy-molar", AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    let res = execute_nonlinear_analysis(&spec, &nl, &sheet_molar, &HookContext::default()).unwrap();
    assert!(res.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.explanation.contains("agonist_vs_response_4pl")));
    let res_ki = exec_nl(&sheet_molar, nl_fast("one_site_fit_logic50"));
    assert!(res_ki.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.explanation.contains("Transform X to log10(X)")));

    let log_out = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, 100.0];
    let mut nl_filt = nl_fast("log_agonist_vs_response_4pl");
    nl_filt.x_range_filter = Some((Some(-10.0), Some(-3.0)));
    let res_filt = exec_nl(
        &xy_sheet_single("xy-log-filt", "LogFilt", "Drug", &log_out, &log_out.map(|x| 10.0 + 90.0 / (1.0 + 10.0_f64.powf((-6.5 - x) * 1.2)))),
        nl_filt,
    );
    assert!(res_filt.checklist.iter().all(|c| !c.assumption.contains("X-axis scale")));

    let log_x = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let res_log = exec_nl(
        &xy_sheet_single("xy-log", "Log", "Drug", &log_x, &log_x.map(|x| 10.0 + 90.0 / (1.0 + 10.0_f64.powf((-6.5 - x) * 1.2)))),
        nl_fast("log_agonist_vs_response_4pl"),
    );
    assert!(res_log.checklist.iter().all(|c| !c.assumption.contains("X-axis scale")));
}

#[test]
fn audit_10_grouped_error_limits_and_median_iqr_extract_only_central_values() {
    for mode in [SubcolumnMode::UpperLowerLimits, SubcolumnMode::MeanLowHigh, SubcolumnMode::MedianIqr] {
        let mut gt = GroupedTable::new(mode, 1, 4).unwrap();
        gt.data_sets[0].title = "Curve".to_owned();
        gt.row_titles = ["1", "2", "3", "4"].into_iter().map(str::to_owned).collect();
        gt.row_numeric_spacing = Some(vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0)]);
        for r in 0..4 {
            let center = 10.0 + 2.0 * ((r + 1) as f64);
            gt.data_sets[0].cells[r] = match mode {
                SubcolumnMode::MeanLowHigh => vec![Cell::number(center), Cell::number(1.0), Cell::number(4.0)],
                SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
                    vec![Cell::number(center), Cell::number(center - 1.0), Cell::number(center + 4.0)]
                }
                _ => panic!("unexpected mode {mode:?}"),
            };
        }
        let sheet = DataSheet::new(format!("gt-{mode:?}"), "GroupedLimits", TableArchetype::Grouped(gt)).unwrap();
        let res = exec_nl(&sheet, NonlinearFitSpec::new("straight_line"));

        assert_approx_eq(cell_num(&tab_row(&res, "nonlinear_gof", "Number of points analyzed")[0]), 4.0, 1e-12, 1e-12, "n_obs");
        assert_approx_eq(res.scalars.iter().find(|s| s.key == "YIntercept").unwrap().value, 10.0, 1e-10, 1e-10, "intercept");
        assert_approx_eq(res.scalars.iter().find(|s| s.key == "Slope").unwrap().value, 2.0, 1e-10, 1e-10, "slope");

        let err = exec_nl_res(&sheet, NonlinearFitSpec { method: FitMethod::RobustCauchy, ..NonlinearFitSpec::new("straight_line") }).unwrap_err();
        assert!(matches!(err, FitError::RequiresRawReplicates { .. }), "{mode:?}: {err:?}");
    }
}

#[test]
fn audit_11_poisson_irls_rejects_infeasible_non_positive_means() {
    let (xs, ys) = ([1.0, 2.0, 3.0, 4.0], [1.0, 3.0, 2.0, 4.0]);
    let series = [series_xy(0, "Counts", &xs, &ys)];
    let model = dsl_compile("Y = A + B*X");

    for rules in [
        vec![rule_const("A", -1.0), rule_const("B", 0.0)],
        vec![rule_local_bounds("A", Some(-2.0), Some(-10.0), Some(-0.5)), rule_local_bounds("B", Some(-0.5), Some(-5.0), Some(-0.1))],
    ] {
        let cfg = SolverConfig { method: FitMethod::PoissonDeviance, parameter_rules: rules, ..SolverConfig::default() };
        assert!(matches!(fit_nonlinear(&model, &series, &HookContext::default(), &cfg), Err(FitError::ImpossibleWeights { .. })));
    }

    let sheet = xy_sheet_single("xy-pois", "PoissonNeg", "Y", &xs, &ys);
    let nl = NonlinearFitSpec {
        method: FitMethod::PoissonDeviance,
        parameter_rules: vec![rule_const("YIntercept", -1.0), rule_const("Slope", 0.0)],
        ..NonlinearFitSpec::new("straight_line")
    };
    assert!(matches!(exec_nl_res(&sheet, nl), Err(FitError::ImpossibleWeights { .. })));
}

#[test]
fn audit_12_equal_inclusive_bounds_behave_as_fixed_constant_zero_free_params() {
    let (xs, ys) = ([1.0, 2.0, 3.0, 4.0, 5.0], [5.1, 6.9, 9.05, 10.95, 13.02]);
    let series = [series_xy(0, "Line", &xs, &ys)];
    let model = dsl_compile("Y = B0 + B1*X");

    let fit_const = fit_with(&model, &series, &cfg_rules(vec![rule_const("B1", 2.0)]));
    let fit_eq = fit_with(&model, &series, &cfg_rules(vec![rule_local_bounds("B1", Some(5.0), Some(2.0), Some(2.0))]));

    assert_eq!((fit_const.status, fit_eq.status), (FitStatus::Converged, FitStatus::Converged));
    assert_eq!((fit_eq.k_free, fit_eq.df, fit_eq.parameters.len()), (1, 4, 1));
    assert_eq!((fit_eq.k_free, fit_eq.df), (fit_const.k_free, fit_const.df));
    assert_eq!(fit_eq.fixed_constants, vec![("B1".to_owned(), 2.0, vec![ParameterNote::Constant])]);
    assert_eq!((fit_eq.covariance.covariance_matrix.len(), fit_eq.covariance.covariance_matrix[0].len()), (1, 1));
    assert_approx_eq(fit_eq.parameters[0].estimate, fit_const.parameters[0].estimate, 1e-14, 1e-14, "B0 estimate");
    assert_approx_eq(fit_eq.parameters[0].se, fit_const.parameters[0].se, 1e-14, 1e-14, "B0 SE");
    assert_approx_eq(fit_eq.aic_c.unwrap(), fit_const.aic_c.unwrap(), 1e-14, 1e-14, "AICc");

    let sheet = xy_sheet_single("xy-eqb", "EqBounds", "Y", &xs, &ys);
    let nl =
        NonlinearFitSpec { parameter_rules: vec![rule_local_bounds("Slope", None, Some(2.0), Some(2.0))], ..NonlinearFitSpec::new("straight_line") };
    let res_eq = exec_nl(&sheet, nl);
    assert_approx_eq(cell_num(&tab_row(&res_eq, "nonlinear_gof", "Degrees of Freedom")[0]), 4.0, 1e-12, 1e-12, "ResultSheet df");
}

#[test]
fn rv37_heteroscedastic_inverse_y2_rout_and_robust_cauchy_use_weighted_residuals() {
    let xs = [1.0, 2.0, 3.0, 5.0, 8.0, 12.0, 20.0, 35.0, 50.0, 80.0, 120.0, 180.0, 260.0, 380.0, 520.0, 700.0, 850.0, 1000.0];
    let jitter =
        [0.015, -0.018, 0.020, -0.012, 0.016, -0.022, 0.019, -0.014, 0.021, -0.017, 0.013, -0.020, 0.018, -0.016, 0.022, -0.019, 0.021, -0.023];
    let mut ys: Vec<f64> = xs.iter().zip(jitter).map(|(&x, e)| (2.0 * x + 5.0) * (1.0 + e)).collect();
    ys[1] = 25.2;

    let line = get_builtin_model("straight_line").unwrap();
    let ds = series_xy(0, "HetCalib", &xs, &ys);
    let cfg_rout = SolverConfig {
        method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        weighting: WeightingScheme::RelativeSquare,
        ..SolverConfig::default()
    };
    let fit_rout = fit_with(line.as_ref(), std::slice::from_ref(&ds), &cfg_rout);
    assert_eq!(fit_rout.status, FitStatus::Converged);
    assert_eq!(fit_rout.rout.as_ref().unwrap().outlier_indices, vec![1]);
    assert!((param_val(&fit_rout, "Slope") - 2.0).abs() < 0.03 && (param_val(&fit_rout, "YIntercept") - 5.0).abs() < 0.15);

    let ds2 = series_xy(1, "HetCalib2", &xs, &ys);
    let fit_multi = fit_with(line.as_ref(), &[ds.clone(), ds2], &cfg_rout);
    assert_eq!(fit_multi.rout.as_ref().unwrap().outlier_indices, vec![1, xs.len() + 1]);

    let cfg_cauchy = SolverConfig { method: FitMethod::RobustCauchy, weighting: WeightingScheme::RelativeSquare, ..SolverConfig::default() };
    let fit_c = fit_with(line.as_ref(), &[ds], &cfg_cauchy);
    assert_eq!(fit_c.status, FitStatus::Converged);
    assert!((param_val(&fit_c, "Slope") - 2.0).abs() < 0.04 && (param_val(&fit_c, "YIntercept") - 5.0).abs() < 0.20);
    let rsdr = fit_c.rsdr.unwrap();
    assert!(rsdr > 0.005 && rsdr < 0.08, "rsdr={rsdr}");
}

#[test]
fn rv38_poisson_deviance_rejects_non_unweighted_schemes_and_explicit_weights() {
    let model = get_builtin_model("exponential_growth").unwrap();
    let ds = series_xy(0, "Counts", &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0], &[4.0, 7.0, 12.0, 20.0, 33.0, 55.0]);
    let ok_cfg = SolverConfig { method: FitMethod::PoissonDeviance, weighting: WeightingScheme::None, ..SolverConfig::default() };
    assert!(fit_nonlinear(model.as_ref(), std::slice::from_ref(&ds), &HookContext::default(), &ok_cfg).is_ok());

    for bad in [
        WeightingScheme::RelativeSquare,
        WeightingScheme::Relative,
        WeightingScheme::GeneralPowerY(2.0),
        WeightingScheme::InverseX,
        WeightingScheme::InverseX2,
        WeightingScheme::ObservedSd,
    ] {
        let cfg = SolverConfig { method: FitMethod::PoissonDeviance, weighting: bad, ..SolverConfig::default() };
        assert!(matches!(
            fit_nonlinear(model.as_ref(), std::slice::from_ref(&ds), &HookContext::default(), &cfg),
            Err(FitError::InvalidParameter { name: "weighting", .. })
        ));
    }
    let mut w_ds = ds;
    w_ds.points[0].explicit_weight = Some(2.0);
    assert!(matches!(
        fit_nonlinear(model.as_ref(), &[w_ds], &HookContext::default(), &ok_cfg),
        Err(FitError::InvalidParameter { name: "weighting", .. })
    ));
}

#[test]
fn rv40_rejected_inner_trust_region_steps_check_optimality_before_converged() {
    struct DomainWallStallModel(Vec<String>);
    impl ParametricModel for DomainWallStallModel {
        fn id(&self) -> &str {
            "domain_wall_stall"
        }
        fn name(&self) -> &str {
            "Domain wall stall test model"
        }
        fn category(&self) -> EquationCategory {
            EquationCategory::UserDefined
        }
        fn param_names(&self) -> &[String] {
            &self.0
        }
        fn eval(&self, x: &[f64], params: &[f64], _: usize) -> Option<f64> {
            (params[0] <= 1.0).then_some(params[0] * x[0])
        }
        fn grad(&self, x: &[f64], _: &[f64], _: usize, out: &mut [f64]) -> bool {
            out[0] = x[0];
            true
        }
        fn initial_guess(&self, _: &[DataPoint]) -> Vec<f64> {
            vec![1.0]
        }
    }
    let cfg = SolverConfig { use_simplex_warm_start: false, compute_profile_ci: false, ..SolverConfig::default() };
    let fit = fit_with(&DomainWallStallModel(vec!["a".to_owned()]), &[series_xy(0, "Stalled", &[1.0, 2.0, 3.0, 4.0], &[3.0, 6.0, 9.0, 12.0])], &cfg);
    assert_eq!(fit.status, FitStatus::Diverged);
    assert!(!fit.datasets[0].curve_overlay.as_ref().unwrap().converged);
}

#[test]
fn rv_section2_s3_notes_three_phase_bounds_and_covariance_t_critical() {
    let m3 = get_builtin_model("three_phase_decay").unwrap();
    assert_eq!(
        m3.default_bounds(),
        vec![(None, None), (None, None), (Some(0.0), Some(100.0)), (Some(0.0), Some(100.0)), (Some(0.0), None), (Some(0.0), None), (Some(0.0), None)]
    );

    let j = DenseMatrix::from_row_major(2, 1, vec![1.0, 1.0]).unwrap();
    let cov0 = compute_covariance_diagnostics(&j, 0.0, 0, &[5.0], ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(cov0.standard_errors[0].is_nan() && cov0.symmetric_ci_lower[0].is_nan() && cov0.symmetric_ci_upper[0].is_nan());

    let conf99 = ConfidenceLevel::new(99.0).unwrap();
    let cov1 = compute_covariance_diagnostics(&j, 2.0, 1, &[5.0], conf99).unwrap();
    let exp_half = student_t_two_sided_isf(conf99.alpha(), 1.0).unwrap() * cov1.standard_errors[0];
    assert!((cov1.symmetric_ci_upper[0] - (5.0 + exp_half)).abs() < 1e-10);
}

#[test]
fn r1_s03_03_rout_independent_curves_use_per_curve_scale_and_shared_pools() {
    let model = dsl_compile("Y = A + B*X");
    let xs: Vec<f64> = (0..12).map(f64::from).collect();
    let small = [0.01, -0.012, 0.008, -0.005, 0.011, -0.009, 0.004, -0.007, 0.006, -0.01, 0.003, -0.002];
    let mut quiet: Vec<f64> = xs.iter().zip(small).map(|(&x, e)| 1.0 + 2.0 * x + e).collect();
    quiet[5] += 1.0;
    let big = [5.0, -6.0, 4.0, -3.0, 7.0, -5.0, 2.0, -4.0, 6.0, -7.0, 3.0, -2.0];
    let noisy: Vec<f64> = xs.iter().zip(big).map(|(&x, e)| 1.0 + 2.0 * x + e).collect();
    let cfg = SolverConfig { method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }, ..SolverConfig::default() };

    assert_eq!(fit_with(&model, &[series_xy(0, "DS0", &xs, &quiet)], &cfg).n_outliers_excluded, 1);

    let both = fit_with(&model, &[series_xy(0, "DS0", &xs, &quiet), series_xy(1, "DS1", &xs, &noisy)], &cfg);
    assert!(both.n_outliers_excluded >= 1);
    assert!(both.rout.as_ref().unwrap().audit.iter().any(|a| a.data_set_index == 0 && a.row == 5 && a.is_outlier));
    assert_eq!(both.datasets[0].params.len(), 2);
    assert_approx_eq(both.datasets[0].params[0], 1.0, 0.05, 0.05, "quiet intercept");
    assert_approx_eq(both.datasets[0].params[1], 2.0, 0.05, 0.05, "quiet slope");

    let shared_cfg = SolverConfig { parameter_rules: vec![rule_shared("B")], ..cfg };
    assert_eq!(fit_with(&model, &[series_xy(0, "DS0", &xs, &quiet), series_xy(1, "DS1", &xs, &noisy)], &shared_cfg).k_free, 3);
}

fn assert_tabs_match(got: &ResultTab, exp: &ResultTab, max_rows: usize, num_tol: f64, ci_tol: f64, tag: &str) {
    assert_eq!(got.rows.len(), exp.rows.len(), "{tag} row count");
    for (r, (gr, er)) in got.rows.iter().zip(exp.rows.iter()).take(max_rows).enumerate() {
        for (c, (g, e)) in gr.iter().zip(er.iter()).enumerate() {
            match (g, e) {
                (ResultCell::Number { value: a, .. }, ResultCell::Number { value: b, .. }) => {
                    assert_approx_eq(*a, *b, num_tol, num_tol, &format!("{tag}[{r}][{c}]"));
                }
                (
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(al), upper: CiBound::Finite(ah) },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(bl), upper: CiBound::Finite(bh) },
                ) => {
                    assert_approx_eq(*al, *bl, ci_tol, ci_tol, &format!("{tag} CI lo[{r}]"));
                    assert_approx_eq(*ah, *bh, ci_tol, ci_tol, &format!("{tag} CI hi[{r}]"));
                }
                _ => assert_eq!(g, e, "{tag}[{r}][{c}]"),
            }
        }
    }
}

#[test]
fn r1_x2_02_mean_sd_sem_cv_n_match_raw_replicates_linear_and_nonlinear() {
    let reps: [&[f64]; 5] = [&[1.0, 2.0, 3.0], &[3.0, 4.0, 6.0], &[4.0, 5.0, 7.0], &[6.0, 8.0, 9.0], &[7.0, 9.0, 10.0, 11.0, 12.0, 14.0]];
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0];
    let mk_xy = |mode: SubcolumnMode| XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, mode, 1, 5).unwrap();
    let (mut raw, mut sum_sd, mut sum_sem, mut sum_cv) =
        (mk_xy(SubcolumnMode::RawReplicates(6)), mk_xy(SubcolumnMode::MeanSdN), mk_xy(SubcolumnMode::MeanSemN), mk_xy(SubcolumnMode::MeanCvN));
    for (r, &v) in reps.iter().enumerate() {
        for tbl in [&mut raw, &mut sum_sd, &mut sum_sem, &mut sum_cv] {
            tbl.set_x_cell(r, Cell::number(xs[r])).unwrap();
        }
        for (k, &y) in v.iter().enumerate() {
            raw.data_sets[0].cells[r][k] = Cell::number(y);
        }
        let (m, sd, n) = mean_sd_n(v);
        sum_sd.data_sets[0].cells[r] = vec![Cell::number(m), Cell::number(sd), Cell::number(n)];
        sum_sem.data_sets[0].cells[r] = vec![Cell::number(m), Cell::number(sd / n.sqrt()), Cell::number(n)];
        sum_cv.data_sets[0].cells[r] = vec![Cell::number(m), Cell::number(100.0 * sd / m.abs()), Cell::number(n)];
    }
    let raw = DataSheet::new("raw", "raw", TableArchetype::Xy(raw)).unwrap();
    let summaries = [
        ("MeanSdN", DataSheet::new("sum_sd", "sum_sd", TableArchetype::Xy(sum_sd)).unwrap()),
        ("MeanSemN", DataSheet::new("sum_sem", "sum_sem", TableArchetype::Xy(sum_sem)).unwrap()),
        ("MeanCvN", DataSheet::new("sum_cv", "sum_cv", TableArchetype::Xy(sum_cv)).unwrap()),
    ];

    let raw_lin = exec_lin(&raw, LinearRegressionSpec::default());
    let nl_spec = NonlinearFitSpec { weighting: WeightingScheme::None, ..NonlinearFitSpec::new("straight_line") };
    let raw_nl = exec_nl(&raw, nl_spec.clone());
    for (name, sheet) in &summaries {
        let sum_lin = exec_lin(sheet, LinearRegressionSpec::default());
        for key in ["Slope", "YIntercept", "R2"] {
            assert_approx_eq(
                sum_lin.lookup_scalar(key, Some(0)).unwrap(),
                raw_lin.lookup_scalar(key, Some(0)).unwrap(),
                1e-10,
                1e-10,
                &format!("lin {name} {key}"),
            );
        }
        assert_tabs_match(&sum_lin.tabs[0], &raw_lin.tabs[0], 9, 1e-10, 1e-10, &format!("lin {name}"));

        let sum_nl = exec_nl(sheet, nl_spec.clone());
        for (key, ds_idx) in [("YIntercept", Some(0)), ("Slope", Some(0)), ("R2", None), ("RSS", None)] {
            assert_approx_eq(
                sum_nl.lookup_scalar(key, ds_idx).unwrap(),
                raw_nl.lookup_scalar(key, ds_idx).unwrap(),
                1e-7,
                1e-7,
                &format!("nl {name} {key}"),
            );
        }
        assert!(sum_nl.tabs.len() >= 2 && raw_nl.tabs.len() >= 2);
        assert_tabs_match(&sum_nl.tabs[0], &raw_nl.tabs[0], usize::MAX, 1e-6, 1e-5, &format!("nl {name} t0"));
        assert_tabs_match(&sum_nl.tabs[1], &raw_nl.tabs[1], 7, 1e-6, 1e-5, &format!("nl {name} t1"));
    }

    let raw_a: Vec<DataPoint> =
        xs.iter().zip(reps).enumerate().flat_map(|(r, (&x, v))| v.iter().map(move |&y| DataPoint { row: r, ..DataPoint::xy(x, y) })).collect();
    let raw_b: Vec<DataPoint> = raw_a.iter().map(|p| DataPoint { y: p.y + 3.0, data_set_index: 1, ..p.clone() }).collect();
    let sum_a: Vec<DataPoint> = xs
        .iter()
        .zip(reps)
        .enumerate()
        .map(|(r, (&x, v))| {
            let (m, sd, n) = mean_sd_n(v);
            DataPoint { sd: Some(sd), n: Some(n), row: r, ..DataPoint::xy(x, m) }
        })
        .collect();
    let sum_b: Vec<DataPoint> = sum_a.iter().map(|p| DataPoint { y: p.y + 3.0, data_set_index: 1, ..p.clone() }).collect();

    let (lin_r, lin_s) = (
        simple_linear_regression(&raw_a, &SimpleLinearOptions::default()).unwrap(),
        simple_linear_regression(&sum_a, &SimpleLinearOptions::default()).unwrap(),
    );
    assert_eq!((lin_s.n, lin_s.df_residual), (lin_r.n, lin_r.df_residual));
    assert_approx_eq(lin_s.sy_x, lin_r.sy_x, 1e-10, 1e-10, "sy_x");
    assert_approx_eq(lin_s.r_squared, lin_r.r_squared, 1e-10, 1e-10, "r_squared");

    let (cmp_r, cmp_s) = (compare_linear_lines(&[&raw_a, &raw_b], false).unwrap(), compare_linear_lines(&[&sum_a, &sum_b], false).unwrap());
    assert_eq!(cmp_s.df_slopes, cmp_r.df_slopes);
    assert_approx_eq(cmp_s.f_slopes, cmp_r.f_slopes, 1e-10, 1e-10, "ANCOVA f_slopes");
    assert_approx_eq(cmp_s.f_intercepts.unwrap(), cmp_r.f_intercepts.unwrap(), 1e-10, 1e-10, "ANCOVA f_intercepts");

    for bad in [
        [
            DataPoint { sd: Some(0.5), n: Some(1.5), row: 0, ..DataPoint::xy(1.0, 2.0) },
            DataPoint { sd: Some(0.5), n: Some(3.0), row: 1, ..DataPoint::xy(2.0, 4.0) },
        ],
        [
            DataPoint { sd: Some(-0.5), n: Some(3.0), row: 0, ..DataPoint::xy(1.0, 2.0) },
            DataPoint { sd: Some(0.5), n: Some(3.0), row: 1, ..DataPoint::xy(2.0, 4.0) },
        ],
    ] {
        assert!(simple_linear_regression(&bad, &SimpleLinearOptions::default()).is_err());
    }
}

#[test]
fn solver_enforces_parameter_and_covariance_matrix_dimension_caps() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use curvebook_fit::{CompiledDslModel, MAX_FIT_FREE_PARAMETERS, MAX_MODEL_PARAMETERS, MAX_PLOT_ONLY_FREE_PARAMETERS};

    struct CustomParamCountModel {
        id: &'static str,
        params: Vec<String>,
        eval_calls: AtomicUsize,
        init_calls: AtomicUsize,
    }

    impl CustomParamCountModel {
        fn new(id: &'static str, count: usize) -> Self {
            Self { id, params: (0..count).map(|i| format!("theta_{i}")).collect(), eval_calls: AtomicUsize::new(0), init_calls: AtomicUsize::new(0) }
        }
    }

    impl ParametricModel for CustomParamCountModel {
        fn id(&self) -> &str {
            self.id
        }
        fn name(&self) -> &str {
            self.id
        }
        fn category(&self) -> EquationCategory {
            EquationCategory::UserDefined
        }
        fn param_names(&self) -> &[String] {
            &self.params
        }
        fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
            self.eval_calls.fetch_add(1, Ordering::Relaxed);
            Some(x.first().copied().unwrap_or(0.0) + params.iter().sum::<f64>())
        }
        fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
            self.init_calls.fetch_add(1, Ordering::Relaxed);
            vec![1.0; self.params.len()]
        }
    }

    assert_eq!(MAX_MODEL_PARAMETERS, 64);
    assert_eq!(MAX_PLOT_ONLY_FREE_PARAMETERS, 1_024);
    assert_eq!(MAX_FIT_FREE_PARAMETERS, 2_048);

    let single_ds = [series_xy(0, "A", &[0.0, 1.0, 2.0, 3.0], &[1.0, 3.0, 5.0, 7.0])];

    // 1. Custom ParametricModels with > 64 parameters fail immediately before evaluation or matrix allocation.
    for count in [65_usize, 2_000] {
        for plot_only in [false, true] {
            let model = CustomParamCountModel::new("oversized_custom", count);
            let cfg = SolverConfig { plot_function_only: plot_only, ..cfg_fast() };
            let err = fit_nonlinear(&model, &single_ds, &HookContext::default(), &cfg).expect_err("oversized custom model must be rejected");
            match err {
                FitError::InvalidParameter { name, reason } => {
                    assert_eq!(name, "parameters");
                    assert!(reason.contains(&count.to_string()) && reason.contains("64"), "unexpected reason: {reason}");
                }
                other => panic!("expected InvalidParameter for count={count} plot_only={plot_only}, got {other:?}"),
            }
            assert_eq!(model.init_calls.load(Ordering::Relaxed), 0, "must reject before initial_guess");
            assert_eq!(model.eval_calls.load(Ordering::Relaxed), 0, "must reject before eval");
        }
    }

    // 2. `plot_function_only: true` rejects k_free > 1,024 (e.g. 64 datasets x 20-parameter model = 1,280 > 1,024),
    //    while permitting <= 1,024 (e.g. 51 datasets x 20 = 1,020 <= 1,024).
    let terms_20: Vec<String> = (1..=20).map(|i| if i == 1 { format!("X * p{i}") } else { format!("p{i}") }).collect();
    let model_20 = CompiledDslModel::compile("m20", &format!("Y = {}", terms_20.join(" + "))).unwrap();
    let make_many_ds = |n: usize| -> Vec<_> { (0..n).map(|d| series_xy(d, &format!("DS{d}"), &[0.0, 1.0], &[19.0, 20.0])).collect() };

    let plot_fast = SolverConfig { plot_function_only: true, curve_overlay_segments: 0, ..cfg_fast() };
    let ok_1020 = fit_nonlinear(&model_20, &make_many_ds(51), &HookContext::default(), &plot_fast).expect("1,020 plot-only free slots within cap");
    assert_eq!(ok_1020.k_free, 1_020);
    assert_eq!(ok_1020.covariance.covariance_matrix.len(), 1_020);
    assert_eq!(ok_1020.covariance.correlation_matrix.len(), 1_020);

    let err_1280 =
        fit_nonlinear(&model_20, &make_many_ds(64), &HookContext::default(), &plot_fast).expect_err("1,280 > 1,024 plot-only free slots must fail");
    match err_1280 {
        FitError::InvalidParameter { name, reason } => {
            assert_eq!(name, "parameters");
            assert!(reason.contains("1280") && reason.contains("1024"), "unexpected reason: {reason}");
        }
        other => panic!("expected InvalidParameter for 1,280 plot-only params, got {other:?}"),
    }

    // 3. Regression layout cap (`MAX_FIT_FREE_PARAMETERS = 2,048`) and direct `compute_covariance_diagnostics` guard.
    let err_2060 =
        fit_nonlinear(&model_20, &make_many_ds(103), &HookContext::default(), &cfg_fast()).expect_err("2,060 > 2,048 free slots must fail");
    assert!(
        matches!(err_2060, FitError::InvalidParameter { name: "parameters", ref reason } if reason.contains("2060") && reason.contains("2048")),
        "got {err_2060:?}"
    );

    let dummy_j = DenseMatrix::zeros(1, 1).unwrap();
    let cov_err = compute_covariance_diagnostics(&dummy_j, 1.0, 1, &vec![0.0; MAX_FIT_FREE_PARAMETERS + 1], ConfidenceLevel::DEFAULT_95)
        .expect_err("direct covariance call > 2,048 must fail");
    assert!(matches!(cov_err, FitError::InvalidParameter { name: "parameters", .. }), "got {cov_err:?}");

    // 4. Small built-in fits continue to work in both regression and plot_function_only modes.
    let builtin_line = get_builtin_model("straight_line").unwrap();
    let fit_reg = fit_with(builtin_line.as_ref(), &single_ds, &cfg_fast());
    assert_eq!(fit_reg.status, FitStatus::Converged);
    // oracle: analytical (y = 1 + 2*x through (0,1), (1,3), (2,5), (3,7))
    assert_approx_eq(param_val(&fit_reg, "YIntercept"), 1.0, 1e-10, 1e-10, "built-in regression YIntercept");
    assert_approx_eq(param_val(&fit_reg, "Slope"), 2.0, 1e-10, 1e-10, "built-in regression Slope");

    let fit_plot = fit_with(
        builtin_line.as_ref(),
        &single_ds,
        &SolverConfig {
            plot_function_only: true,
            parameter_rules: vec![rule_local_init("YIntercept", 1.0), rule_local_init("Slope", 2.0)],
            ..cfg_fast()
        },
    );
    assert_eq!(fit_plot.status, FitStatus::NotFitted);
    assert_eq!(fit_plot.k_free, 2);
    assert_eq!(fit_plot.covariance.covariance_matrix.len(), 2);
    // oracle: analytical (exact line evaluation has zero RSS)
    assert_approx_eq(fit_plot.rss, 0.0, 1e-12, 1e-12, "built-in plot_function_only RSS");
}

#[test]
fn cb_320_unsorted_irls_fits_match_sorted_order_across_all_irls_modes() {
    use curvebook_doc::WeightingSource;

    let model = dsl_compile("Y = A * exp(-K * X) + B");
    let xs_sorted: [f64; 10] = [0.0, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 10.0, 12.0];
    let ys_clean: Vec<f64> =
        xs_sorted.iter().enumerate().map(|(i, &x)| 80.0 * (-0.35_f64 * x).exp() + 12.0 + if i % 2 == 0 { 0.4 } else { -0.4 }).collect();
    let mut ys_outlier = ys_clean.clone();
    ys_outlier[4] += 180.0;

    // Deterministic permutation scrambling X order (exercises precomputed `sweep_order` across all IRLS solvers).
    let perm = [7, 2, 9, 0, 5, 1, 8, 4, 3, 6];
    let xs_perm: Vec<f64> = perm.iter().map(|&i| xs_sorted[i]).collect();
    let ys_clean_perm: Vec<f64> = perm.iter().map(|&i| ys_clean[i]).collect();
    let ys_outlier_perm: Vec<f64> = perm.iter().map(|&i| ys_outlier[i]).collect();

    let base_rules = vec![
        rule_local_bounds("A", Some(60.0), Some(1.0), Some(500.0)),
        rule_local_bounds("K", Some(0.2), Some(1e-3), Some(5.0)),
        rule_local_bounds("B", Some(5.0), Some(0.1), Some(200.0)),
    ];

    let modes: [(&str, FitMethod, WeightingScheme, WeightingSource, bool); 5] = [
        ("RobustCauchy", FitMethod::RobustCauchy, WeightingScheme::None, WeightingSource::ObservedY, true),
        ("RobustCauchy+PredY", FitMethod::RobustCauchy, WeightingScheme::RelativeSquare, WeightingSource::PredictedY, true),
        ("ROUT", FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }, WeightingScheme::None, WeightingSource::ObservedY, true),
        ("PredictedY-LS", FitMethod::LeastSquares, WeightingScheme::RelativeSquare, WeightingSource::PredictedY, false),
        ("PoissonDeviance", FitMethod::PoissonDeviance, WeightingScheme::None, WeightingSource::ObservedY, false),
    ];

    for (label, method, weighting, weighting_source, use_outlier) in modes {
        let cfg = SolverConfig {
            method,
            weighting,
            weighting_source,
            use_simplex_warm_start: true,
            parameter_rules: base_rules.clone(),
            compute_profile_ci: false,
            compute_hougaard: false,
            compute_bands: false,
            ..SolverConfig::default()
        };
        let (ys_s, ys_p) = if use_outlier { (&ys_outlier, &ys_outlier_perm) } else { (&ys_clean, &ys_clean_perm) };
        let fit_sorted = fit_with(&model, &[series_xy(0, "Sorted", &xs_sorted, ys_s)], &cfg);
        let fit_unsorted = fit_with(&model, &[series_xy(0, "Unsorted", &xs_perm, ys_p)], &cfg);

        assert_eq!(fit_sorted.status, FitStatus::Converged, "{label} sorted did not converge");
        assert_eq!(fit_unsorted.status, FitStatus::Converged, "{label} unsorted did not converge");
        assert_eq!(fit_sorted.n_outliers_excluded, fit_unsorted.n_outliers_excluded, "{label} outlier count mismatch");
        for pname in ["A", "K", "B"] {
            assert_approx_eq(param_val(&fit_unsorted, pname), param_val(&fit_sorted, pname), 1e-8, 1e-8, &format!("{label} {pname}"));
        }
        assert_approx_eq(fit_unsorted.weighted_ss, fit_sorted.weighted_ss, 1e-8, 1e-8, &format!("{label} weighted_ss"));
    }

    // Unsorted ODE observations under RobustCauchy + Nelder-Mead warm start converge accurately to analytical decay.
    let ode_model = dsl_compile("Y0 = A0\ndY/dX = -k * Y");
    let ode_xs: [f64; 8] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let mut ode_ys: Vec<f64> = ode_xs.iter().map(|&x| 100.0 * (-0.4_f64 * x).exp()).collect();
    ode_ys[3] += 150.0;
    let ode_perm = [5, 1, 7, 0, 4, 2, 6, 3];
    let ode_xs_p: Vec<f64> = ode_perm.iter().map(|&i| ode_xs[i]).collect();
    let ode_ys_p: Vec<f64> = ode_perm.iter().map(|&i| ode_ys[i]).collect();
    let ode_cfg = SolverConfig {
        method: FitMethod::RobustCauchy,
        use_simplex_warm_start: true,
        parameter_rules: vec![rule_local_bounds("k", Some(0.25), Some(1e-3), Some(5.0)), rule_local_bounds("A0", Some(80.0), Some(1.0), Some(500.0))],
        compute_profile_ci: false,
        compute_hougaard: false,
        compute_bands: false,
        ..SolverConfig::default()
    };
    let ode_fit = fit_with(&ode_model, &[series_xy(0, "OdeUnsorted", &ode_xs_p, &ode_ys_p)], &ode_cfg);
    assert_eq!(ode_fit.status, FitStatus::Converged);
    // oracle: analytical (Y0 = 100, k = 0.4 with single outlier at x = 3)
    assert_approx_eq(param_val(&ode_fit, "A0"), 100.0, 1e-3, 1e-3, "unsorted ODE RobustCauchy A0");
    assert_approx_eq(param_val(&ode_fit, "k"), 0.4, 1e-4, 1e-4, "unsorted ODE RobustCauchy k");
}
